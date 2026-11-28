//! Starts of a chat's host and the repo's service that come at once leave one session each: a
//! start whose host does not answer takes the lock beside its socket and checks again, so a
//! second host never starts only to find the socket taken, exit, and stay as an exited
//! `<label>-2` session for good (the 2026-11-28 case: 39 of them in one repo). Through the real
//! CLI and the fake lead. ref: docs/tasks.md "Chat host"
mod common;

use common::Fixture;
use std::path::Path;

/// The host sessions of the fixture's project, by label, with whether each has exited.
fn hosts(fixture: &Fixture) -> Vec<(String, bool)> {
    let list = fixture.json(&["session", "list", "--json"]);
    let mut hosts: Vec<(String, bool)> = list
        .as_array()
        .expect("a session list")
        .iter()
        .filter_map(|session| {
            let label = session["display_name"].as_str()?;
            label.starts_with("task-").then(|| {
                let exited = session["panes"]
                    .as_array()
                    .is_some_and(|panes| panes.iter().all(|pane| pane["exited"] == true));
                (label.to_string(), exited)
            })
        })
        .collect();
    hosts.sort();
    hosts
}

#[test]
fn starts_at_once_leave_one_session_per_host() {
    let fixture = Fixture::new();
    // ^ wsxd and both hosts run once; then the hosts go, as after a deploy, and come back.
    let first = fixture.wsx(&["chat", "say", "first", "--json"]);
    assert!(first.status.success(), "{first:?}");
    for (label, _) in hosts(&fixture) {
        let deleted = fixture.wsx(&["session", "delete", &label]);
        assert!(deleted.status.success(), "{deleted:?}");
    }
    let says: Vec<_> = (0..4)
        .map(|n| {
            fixture
                .command(Path::new(env!("CARGO_BIN_EXE_wsx")))
                .args(["chat", "say", &format!("hello {n}"), "--json"])
                .spawn()
                .expect("run wsx")
        })
        .collect();
    for say in says {
        let output = say.wait_with_output().expect("wait for wsx");
        assert!(output.status.success(), "{output:?}");
    }
    let hosts = hosts(&fixture);
    let repo: Vec<_> = hosts
        .iter()
        .filter(|(label, _)| label.starts_with("task-repo-"))
        .collect();
    let lead: Vec<_> = hosts
        .iter()
        .filter(|(label, _)| label == "task-demo" || label.starts_with("task-demo-"))
        .collect();
    assert_eq!(repo.len(), 1, "{hosts:?}");
    assert_eq!(lead.len(), 1, "{hosts:?}");
    assert!(hosts.iter().all(|(_, exited)| !exited), "{hosts:?}");
}
