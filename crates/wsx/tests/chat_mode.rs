//! The mode is the command: `wsx chat` opens chat mode (Home with the open chats of every project,
//! a row opens its chat, `Esc` comes back) and a bare `wsx` still opens the workspace; `d` `y`
//! closes a chat, and an open chat reads only the end of its log. The real binary in a private
//! PTY over a fixture of two projects. ref: docs/tasks.md "TUI"

#![cfg(target_os = "macos")]

mod common;

use common::{Fixture, Pty};
use std::{
    io::Write,
    path::{Path, PathBuf},
};

/// Two projects, `demo` with a second chat `side` and `other` with its main chat.
fn two_projects() -> Fixture {
    let fixture = Fixture::new();
    let other = fixture.root.join("other");
    std::fs::create_dir_all(&other).unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["commit", "-q", "--allow-empty", "-m", "start"],
    ] {
        let done = fixture
            .command(Path::new("git"))
            .current_dir(&other)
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
        "[[projects]]\nname = \"other\"\npath = {:?}\n",
        other.to_str().unwrap()
    );
    std::fs::write(&config, text).unwrap();
    for args in [
        &["chat", "new", "other", "-p", "other"][..],
        &["chat", "new", "side"],
    ] {
        let made = fixture.wsx(args);
        assert!(made.status.success(), "{args:?}: {made:?}");
    }
    fixture
}

fn screen(fixture: &Fixture, args: &[&str]) -> Pty {
    Pty::start({
        let mut command = fixture.command(Path::new(env!("CARGO_BIN_EXE_wsx")));
        command.args(args);
        command
    })
}

#[test]
fn wsx_chat_opens_home_and_a_row_opens_its_chat() {
    let fixture = two_projects();
    let mut tui = screen(&fixture, &["chat"]);
    // ^ Home lists the open chats of both projects: `demo` and `side`, then `other`.
    let home = tui.wait(0, "HOME");
    let home = if ["demo", "side", "other"]
        .iter()
        .all(|name| home.contains(name))
    {
        home
    } else {
        tui.wait(0, "other")
    };
    for name in ["demo", "side", "other"] {
        assert!(home.contains(name), "Home lists {name}: {home:?}");
    }
    assert!(
        !home.contains("WORKSPACE"),
        "chat mode is not the workspace: {home:?}"
    );
    // ^ Enter opens the first row's chat; Esc comes back to Home.
    let mark = tui.mark();
    tui.send("\r");
    let opened = tui.wait(mark, "message");
    assert!(
        opened.contains("LEAD") || opened.contains("CHAT"),
        "{opened:?}"
    );
    let mark = tui.mark();
    tui.send("\x1b");
    tui.wait(mark, "HOME");
    tui.send("q");
    assert!(tui.ended(), "q ends wsx chat on Home");
}

#[test]
fn a_bare_wsx_still_opens_the_workspace() {
    let fixture = two_projects();
    let mut tui = screen(&fixture, &[]);
    let seen = tui.wait(0, "WORKSPACE");
    assert!(!seen.contains("HOME"), "{seen:?}");
    tui.send("q");
    assert!(tui.ended(), "q ends the workspace");
}

/// The folder of the chat `name` under `at`.
fn chat_dir(at: &Path, name: &str) -> Option<PathBuf> {
    let found = at.join("chats").join(name);
    if found.is_dir() {
        return Some(found);
    }
    std::fs::read_dir(at)
        .ok()?
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .find_map(|entry| chat_dir(&entry.path(), name))
}

/// The log rolls over at 8 MiB: a chat of 7.5 MiB shows its end and a new entry with no read of
/// the whole log. `d` then `y` on its row closes it, as `wsx chat close` does.
#[test]
fn a_big_chat_reads_only_its_end_and_closes_from_its_row() {
    let fixture = two_projects();
    let path = chat_dir(&fixture.root, "side")
        .expect("side's folder")
        .join("log.jsonl");
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
        .unwrap();
    // ^ Its messages are the newest of all, so its row is the first.
    let base = wsx_core::task::now_unix_ms() + 60_000;
    let line = |n: u64, text: &str| {
        let entry = serde_json::json!({ "unix_ms": base + n, "kind": "message", "id": 100 + n,
                                        "from": "owner", "text": text });
        format!("{entry}\n")
    };
    let filler = "lorem ipsum dolor sit amet ".repeat(11);
    let mut written = 0;
    let mut count = 0;
    while written < 15 << 19 {
        let line = line(count, &format!("old-{count:05} {filler}"));
        log.write_all(line.as_bytes()).unwrap();
        written += line.len();
        count += 1;
    }
    let mut command = fixture.command(Path::new(env!("CARGO_BIN_EXE_wsx")));
    command.arg("chat").env("WSX_TRACE_READ_LOG", "1");
    let mut tui = Pty::start(command);
    tui.wait(0, "HOME");
    // ^ The one row that is no main chat: its second line starts with its project.
    tui.wait(0, "demo · ");
    let mark = tui.mark();
    tui.send("\r");
    // ^ One word: an unchanged space is not written again.
    tui.wait(mark, "lorem");
    let stderr = fixture.root.join("home/Library/Caches/wsx/ui-stderr.log");
    let traced_from = std::fs::metadata(&stderr).expect("the TUI's stderr").len() as usize;
    let mark = tui.mark();
    log.write_all(line(count, "QQQQQQQQ").as_bytes()).unwrap();
    tui.wait(mark, "QQQQQQQQ");
    let traced =
        String::from_utf8_lossy(&std::fs::read(&stderr).unwrap()[traced_from..]).into_owned();
    assert!(
        !traced
            .lines()
            .any(|line| line.starts_with("wsx-trace read_log ") && line.ends_with("/chats/side")),
        "the chat read its whole log: {traced}"
    );
    let mark = tui.mark();
    tui.send("\x1b");
    tui.wait(mark, "HOME");
    let mark = tui.mark();
    tui.send("d");
    tui.wait(mark, "Close");
    tui.send("y");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
    loop {
        let listed = fixture.json(&["chat", "list", "--json"]);
        let side = listed["chats"]
            .as_array()
            .unwrap()
            .iter()
            .find(|chat| chat["name"] == "side")
            .unwrap();
        if side["state"] == "closed" {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "side stayed open: {listed}"
        );
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
}
