//! The mode is the command: `wsx chat` opens chat mode (Home with the open chats of every project,
//! a row opens its chat, `Esc` comes back) and a bare `wsx` still opens the workspace. The real
//! binary in a private PTY over a fixture of two projects. ref: docs/tasks.md "TUI"

#![cfg(target_os = "macos")]

mod common;

use common::{Fixture, Pty};
use std::path::Path;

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
