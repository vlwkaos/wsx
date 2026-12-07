//! The TUI's one clock (docs/design/tui-refresh): a live state changes only when its owner's
//! data does, a key draws while a read hangs, and a moved selection reads its preview at once.
//! The real binary in a private PTY.

#![cfg(target_os = "macos")]

mod common;

use common::{Fixture, Pty};
use serde_json::json;
use std::{
    io::{Read, Write},
    os::unix::{fs::PermissionsExt, net::UnixListener},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
    sync::Arc,
    time::{Duration, Instant},
};

/// How a stand-in chat host answers its status: busy, at once or after a while.
#[derive(Clone, Copy)]
enum Host {
    /// Every second answer comes after the TUI stopped waiting (`STATUS_TIMEOUT`, 2 s).
    LateEverySecond,
    /// No answer comes while the test runs.
    Silent,
}

/// A project `live` whose main chat `live` has a few messages and a host that stands in for the
/// chat runner on its socket. The socket file goes with the returned guard.
fn live_chat(fixture: &Fixture, host: Host) -> SocketGuard {
    let path = fixture.root.join("live");
    std::fs::create_dir_all(&path).unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["commit", "-q", "--allow-empty", "-m", "start"],
    ] {
        let done = fixture
            .command(Path::new("git"))
            .current_dir(&path)
            .args(args)
            .output()
            .unwrap();
        assert!(done.status.success(), "git {args:?}: {done:?}");
    }
    let config = fixture
        .root
        .join("home/Library/Application Support/wsx/config-v2.toml");
    let mut text = std::fs::read_to_string(&config).unwrap();
    text += &format!(
        "[[projects]]\nname = \"live\"\npath = {:?}\n",
        path.to_str().unwrap()
    );
    std::fs::write(&config, text).unwrap();
    let id = wsx_core::task::store::project_id("live", &path);
    let tasks = fixture.root.join("state/wsx/tasks");
    let chat = tasks.join("chats/live");
    std::fs::create_dir_all(&chat).unwrap();
    std::fs::write(chat.join("chat.json"), json!({"repos": [id]}).to_string()).unwrap();
    std::fs::create_dir_all(tasks.join(&id)).unwrap();
    std::fs::write(
        tasks.join(&id).join("home.json"),
        json!({"chat": "live"}).to_string(),
    )
    .unwrap();
    // ^ Newer than any other chat: Home's first row.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    let log: String = (0..40u64)
        .map(|i| {
            format!(
                "{}\n",
                json!({"unix_ms": now + i, "kind": "message", "id": i + 1, "from": "owner",
                       "text": format!("line {i} of the live chat")})
            )
        })
        .collect();
    std::fs::write(chat.join("log.jsonl"), log).unwrap();
    SocketGuard::serve(fixture, &chat, host)
}

struct SocketGuard(PathBuf);

impl SocketGuard {
    /// Listen where the chat's host listens (`store::socket_for`: the socket folder of `TMPDIR`,
    /// `m-<16 hex of sha256(<chat folder>/manager.sock)>.sock`).
    fn serve(fixture: &Fixture, chat: &Path, host: Host) -> Self {
        let logical = chat.join("manager.sock");
        let digest = Command::new("shasum")
            .args(["-a", "256"])
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .and_then(|mut child| {
                child
                    .stdin
                    .take()
                    .unwrap()
                    .write_all(logical.as_os_str().as_encoded_bytes())?;
                child.wait_with_output()
            })
            .expect("shasum");
        let hash = String::from_utf8_lossy(&digest.stdout)[..16].to_string();
        let tmp = fixture.root.join("t");
        let base = if tmp.as_os_str().len() <= 64 {
            tmp
        } else {
            PathBuf::from("/tmp")
        };
        // SAFETY: geteuid has no preconditions.
        let folder = base.join(format!("wsx-{}", unsafe { libc::geteuid() }));
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o700)).unwrap();
        let socket = folder.join(format!("m-{hash}.sock"));
        let _ = std::fs::remove_file(&socket);
        let listener = UnixListener::bind(&socket).expect("bind the stand-in host");
        let calls = Arc::new(AtomicUsize::new(0));
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                let call = calls.fetch_add(1, Ordering::SeqCst);
                std::thread::spawn(move || {
                    let mut line = Vec::new();
                    let _ = stream.read_to_end(&mut line);
                    let wait = match host {
                        Host::LateEverySecond if call % 2 == 1 => Duration::from_millis(2600),
                        Host::LateEverySecond => Duration::ZERO,
                        Host::Silent => Duration::from_secs(60),
                    };
                    std::thread::sleep(wait);
                    let answer =
                        json!({"ok": true, "busy": true, "message": "0 message(s) waiting"});
                    let _ = stream.write_all(answer.to_string().as_bytes());
                });
            }
        });
        Self(socket)
    }
}

impl Drop for SocketGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// `wsx chat` with the live chat open, and where the output stood before it opened.
fn open_live_chat(fixture: &Fixture) -> (Pty, usize) {
    let mut tui = Pty::start({
        let mut command = fixture.command(Path::new(env!("CARGO_BIN_EXE_wsx")));
        command.arg("chat");
        command
    });
    tui.wait(0, "live");
    let mark = tui.mark();
    tui.send("\r");
    tui.wait(mark, "line 39 of the");
    (tui, mark)
}

#[test]
fn a_late_status_answer_leaves_the_lead_working() {
    let fixture = Fixture::new();
    let _host = live_chat(&fixture, Host::LateEverySecond);
    let (tui, opened) = open_live_chat(&fixture);
    tui.wait(opened, "working");
    // ^ The host stays busy: its answers, late or not, are one state. Several late answers
    // come within 7 s (one check a second, every second answer 2.6 s late). A frame repaints
    // changed cells only, so the test looks for the words "not running" leaves in new cells.
    std::thread::sleep(Duration::from_secs(7));
    let shown = tui.since(opened);
    assert!(
        !shown.contains("a message starts it"),
        "a late answer showed the lead as not running: {shown:?}"
    );
}

#[test]
fn a_key_draws_while_a_read_hangs() {
    let fixture = Fixture::new();
    let _host = live_chat(&fixture, Host::Silent);
    let (mut tui, _) = open_live_chat(&fixture);
    // ^ Each check of the chat waits on the host that never answers; keys still draw at once.
    let mut slowest = Duration::ZERO;
    for key in ["k", "j"].repeat(10) {
        let mark = tui.mark();
        tui.send(key);
        let took = tui
            .next_frame(mark, Duration::from_secs(2))
            .unwrap_or_else(|| panic!("no frame after {key:?}"));
        slowest = slowest.max(took);
        std::thread::sleep(Duration::from_millis(30));
    }
    assert!(
        slowest < Duration::from_millis(500),
        "slowest key: {slowest:?}"
    );
}

#[test]
fn a_moved_selection_reads_its_preview_at_once() {
    let fixture = Fixture::new();
    // ^ Each move lands on a session not shown before: no frame of it is kept yet.
    let markers: Vec<String> = (0..7u8)
        .map(|n| format!("{0}{0}{0}{0}{1}{1}{1}{1}", (b'A' + n) as char, n + 1))
        .collect();
    for (n, marker) in markers.iter().enumerate() {
        let made = fixture.wsx(&[
            "session",
            "create",
            "--name",
            &format!("s{n}"),
            "--command",
            &format!("echo {marker}"),
        ]);
        assert!(made.status.success(), "{made:?}");
    }
    let mut tui = Pty::start(fixture.command(Path::new(env!("CARGO_BIN_EXE_wsx"))));
    tui.wait(0, "s6");
    // ^ The project, its worktree, then s0 to s6.
    tui.send("kkkkkkkkkkjj");
    tui.wait(0, &markers[0]);
    std::thread::sleep(Duration::from_millis(700));
    let mut times = Vec::new();
    for marker in &markers[1..] {
        let mark = tui.mark();
        let sent = Instant::now();
        tui.send("j");
        while !tui.since(mark).contains(marker.as_str()) {
            assert!(sent.elapsed() < Duration::from_secs(5), "no {marker}");
            std::thread::sleep(Duration::from_millis(1));
        }
        times.push(sent.elapsed());
        // ^ Past the selection interval, so a move is not helped by a read already due.
        std::thread::sleep(Duration::from_millis(600));
    }
    times.sort();
    let median = times[times.len() / 2];
    // ^ The 0.5 s interval read showed it after 0.25 s in the median; a move reads at once
    // (docs/design/tui-refresh: 15 ms in the median).
    assert!(
        median < Duration::from_millis(100),
        "key to preview: {times:?}"
    );
}
