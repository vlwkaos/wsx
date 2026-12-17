//! A session wsx launches for its own program ends with it (docs/tasks.md "Host"): the end of a
//! task or of a chat leaves no `task-<n>` or `task-<chat>` session in the list.
#![cfg(target_os = "macos")]

mod common;

use common::Fixture;
use std::time::{Duration, Instant};

fn listed(fixture: &Fixture, label: &str) -> bool {
    fixture
        .json(&["session", "list", "--json"])
        .to_string()
        .contains(&format!("\"{label}\""))
}

fn until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !done() {
        assert!(Instant::now() < deadline, "{what} timeout");
        std::thread::sleep(Duration::from_millis(200));
    }
}

#[test]
fn closing_a_task_leaves_no_host_session() {
    let fixture = Fixture::new();
    let hold = fixture.root.join("hold");
    fixture.json(&["task", "new", &format!("WAIT {}", hold.display()), "--json"]);
    until("the host has a session", || listed(&fixture, "task-1"));
    let closed = fixture.wsx(&["task", "close", "1", "--json"]);
    assert!(closed.status.success(), "{closed:?}");
    until("the host session ends", || !listed(&fixture, "task-1"));
}

#[test]
fn closing_a_chat_leaves_no_host_session() {
    let fixture = Fixture::new();
    let made = fixture.wsx(&["chat", "new", "alpha"]);
    assert!(made.status.success(), "{made:?}");
    // ^ The message starts the chat's host; whether its agent answers does not matter here.
    let said = fixture.wsx(&["chat", "say", "--to", "alpha", "HELLO"]);
    assert!(said.status.success(), "{said:?}");
    until("the chat's host has a session", || {
        listed(&fixture, "task-alpha")
    });
    let closed = fixture.wsx(&["chat", "close", "alpha"]);
    assert!(closed.status.success(), "{closed:?}");
    until("the chat's host session ends", || {
        !listed(&fixture, "task-alpha")
    });
}
