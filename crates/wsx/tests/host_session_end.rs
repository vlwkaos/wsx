//! A session wsx launches for its own program ends with it (docs/tasks.md "Host"): the end of a
//! task or of a chat leaves no `task-<n>` or `task-<chat>` session in the list, and a wsxd cold
//! start brings an open task's host back by itself.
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

/// True when the session `label` is listed with a pane whose program runs.
fn running(fixture: &Fixture, label: &str) -> bool {
    fixture
        .json(&["session", "list", "--json"])
        .as_array()
        .into_iter()
        .flatten()
        .filter(|session| session["display_name"] == label)
        .any(|session| {
            session["panes"]
                .as_array()
                .is_some_and(|panes| panes.iter().any(|pane| pane["exited"] == false))
        })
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

/// A cold start does not recreate a session wsx launched; the daemon starts the hosts of the
/// open tasks and the repo's service itself, so a task that waits on a limit, the check queue
/// or an `after` dependency is not stuck until someone sends it a request.
#[test]
fn a_cold_start_brings_an_open_task_host_back_without_a_request() {
    let fixture = Fixture::new();
    let hold = fixture.root.join("hold");
    let prompt = format!("WAIT {}", hold.display());
    // ^ Task 2 waits for task 1 to land: only its host can end that wait.
    fixture.json(&["task", "new", &prompt, "--json"]);
    fixture.json(&[
        "task",
        "new",
        &prompt,
        "--after",
        "1",
        "--because",
        "needs",
        "--json",
    ]);
    until("the waiting task's host runs", || {
        running(&fixture, "task-2")
    });
    // ^ A crash or a reboot ends the hosts without a word: kill them, so the tasks stay as they were.
    let id = wsx_core::task::store::project_id("demo", &fixture.root.join("project"));
    let killed = std::process::Command::new("pkill")
        .args(["-9", "-f", &format!("task host {id} ")])
        .status()
        .expect("run pkill");
    assert!(killed.success(), "no host of the tasks ran: {killed:?}");
    let stopped = fixture.wsx(&["daemon", "stop", "--force"]);
    assert!(stopped.status.success(), "{stopped:?}");
    // ^ Any command starts wsxd again; none of them is sent to a task.
    let listed = fixture.wsx(&["session", "list", "--json"]);
    assert!(listed.status.success(), "{listed:?}");
    until("the waiting task's host runs again", || {
        running(&fixture, "task-2")
    });
    let services = fixture.json(&["session", "list", "--json"]).to_string();
    assert!(services.contains("\"task-repo-"), "{services}");
}

/// The pass that brings the hosts back runs beside a stop: a stop right after a cold start ends
/// wsxd within the client's 5 s limit, with open tasks and a repo service still to start.
#[test]
fn a_stop_right_after_a_cold_start_does_not_wait_for_the_hosts_to_return() {
    let fixture = Fixture::new();
    let hold = fixture.root.join("hold");
    let prompt = format!("WAIT {}", hold.display());
    fixture.json(&["task", "new", &prompt, "--json"]);
    fixture.json(&[
        "task",
        "new",
        &prompt,
        "--after",
        "1",
        "--because",
        "needs",
        "--json",
    ]);
    until("the waiting task's host runs", || {
        running(&fixture, "task-2")
    });
    let id = wsx_core::task::store::project_id("demo", &fixture.root.join("project"));
    std::process::Command::new("pkill")
        .args(["-9", "-f", &format!("task host {id} ")])
        .status()
        .expect("run pkill");
    let stopped = fixture.wsx(&["daemon", "stop", "--force"]);
    assert!(stopped.status.success(), "{stopped:?}");
    // ^ Each task's socket takes a connection and never answers, so the pass spends 2 s on each
    // task and is still running when the stop comes.
    let silent: Vec<_> = ["1", "2"]
        .into_iter()
        .map(|task| {
            let shown = fixture.json(&["task", "show", task, "--json"]);
            let path = std::path::PathBuf::from(shown["socket"].as_str().expect("a socket path"));
            let _ = std::fs::remove_file(&path);
            std::os::unix::net::UnixListener::bind(&path).expect("bind the task socket")
        })
        .collect();
    let listed = fixture.wsx(&["session", "list", "--json"]);
    assert!(listed.status.success(), "{listed:?}");
    let started = Instant::now();
    let stopped = fixture.wsx(&["daemon", "stop", "--force"]);
    assert!(stopped.status.success(), "{stopped:?}");
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "the stop took {:?}",
        started.elapsed()
    );
    drop(silent);
}
