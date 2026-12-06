//! The mode is the command: `wsx chat` opens chat mode (Home with the open chats of every project,
//! a row opens its chat, `Esc` comes back) and a bare `wsx` still opens the workspace. The real
//! binary in a private PTY over a fixture of two projects. ref: docs/tasks.md "TUI"

#![cfg(target_os = "macos")]

mod common;

use common::Fixture;
use std::{
    io::{Read, Write},
    os::{fd::FromRawFd, unix::process::CommandExt},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// A program on a PTY, its output kept as bytes: a screen is repainted by changed cells only, so a
/// test waits for text that a key makes the program draw, after `mark`.
struct Pty {
    master: std::fs::File,
    child: Child,
    out: Arc<Mutex<Vec<u8>>>,
}

impl Pty {
    fn start(mut command: Command) -> Self {
        let mut size = libc::winsize {
            ws_row: 30,
            ws_col: 100,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let (mut master, mut slave) = (0, 0);
        // SAFETY: openpty fills the two descriptors; they are wrapped once, below.
        let opened = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            )
        };
        assert_eq!(opened, 0, "openpty failed");
        // SAFETY: both descriptors are open and owned here.
        let (master, slave) = unsafe {
            (
                std::fs::File::from_raw_fd(master),
                std::fs::File::from_raw_fd(slave),
            )
        };
        command
            .env("TERM", "xterm-256color")
            .stdin(Stdio::from(slave.try_clone().expect("dup the slave")))
            .stdout(Stdio::from(slave.try_clone().expect("dup the slave")))
            .stderr(Stdio::from(slave));
        // SAFETY: only async-signal-safe calls run between fork and exec.
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                libc::ioctl(0, libc::TIOCSCTTY as _, 0);
                Ok(())
            });
        }
        let child = command.spawn().expect("start the program on a PTY");
        let out = Arc::new(Mutex::new(Vec::new()));
        let (mut reader, kept) = (master.try_clone().expect("dup the master"), out.clone());
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            while let Ok(read @ 1..) = reader.read(&mut chunk) {
                kept.lock().unwrap().extend_from_slice(&chunk[..read]);
            }
        });
        Self { master, child, out }
    }

    /// Where the output ends now.
    fn mark(&self) -> usize {
        self.out.lock().unwrap().len()
    }

    fn send(&mut self, keys: &str) {
        self.master.write_all(keys.as_bytes()).expect("send keys");
    }

    /// The output after `from` once it holds `text`; the test fails with what came instead.
    fn wait(&self, from: usize, text: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(40);
        loop {
            let seen = String::from_utf8_lossy(&self.out.lock().unwrap()[from..]).into_owned();
            if seen.contains(text) {
                return seen;
            }
            assert!(Instant::now() < deadline, "no {text:?} in {seen:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Whether the program ended by itself in time, after `q`.
    fn ended(&mut self) -> bool {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if self
                .child
                .try_wait()
                .expect("wait for the program")
                .is_some()
            {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        false
    }
}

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
