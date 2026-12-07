//! A Claude token that expires: a worker or chat cannot save a refreshed one inside the boundary,
//! so its host asks outside it and sends the turn again (docs/tasks.md "Agents"). Real host
//! binaries, fake Claude (`scripts/fake-claude-stream.py`).

#![cfg(target_os = "macos")]

mod common;

use common::Fixture;
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    time::{Duration, Instant},
};

/// What the host's call outside the boundary meets: `saves` is the file it writes the fresh token
/// to (the fake's turns fail until it exists), or nothing when nobody is signed in. The call runs
/// in wsx's state folder, so the fake traces beside it.
fn outside(fixture: &Fixture, saves: Option<&PathBuf>) {
    let saves = saves.map_or(String::new(), |path| path.display().to_string());
    fs::write(fixture.root.join("state/fake-claude.trace.refresh"), saves)
        .expect("write the sign-in");
}

fn account_file(fixture: &Fixture, name: &str) -> PathBuf {
    fixture.root.join("state/wsx/tasks/agents").join(name)
}

fn chat_entries(fixture: &Fixture) -> Vec<Value> {
    fixture.json(&["chat", "read", "--json"])["entries"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// Whether the chat told the owner of a failed sign-in: the `stopped` entry or the alert.
fn told(entries: &[Value]) -> bool {
    entries
        .iter()
        .any(|entry| entry["kind"] == "stopped" || entry["level"] == "bad")
}

#[test]
fn a_refresh_outside_the_boundary_sends_the_turn_again() {
    let fixture = Fixture::new();
    let signed = fixture.root.join("signed");
    outside(&fixture, Some(&signed));
    let id = fixture.new_task(&format!("WKEYCHAIN {} WORK fresh.txt", signed.display()));
    let task = fixture.settled(&id);
    assert_eq!(task["state"], "ready", "{}", fixture.log(&task));
    let waits = fixture.entries(&task);
    assert_eq!(
        waits.iter().filter(|e| e["kind"] == "limit_wait").count(),
        1
    );
    let session = &task["record"]["agent_session"];
    let launches = fixture
        .traces()
        .iter()
        .filter(|trace| trace["launch"] == true && &trace["session"] == session)
        .count();
    assert_eq!(launches, 2, "the turn goes again in a new process");
    assert!(!account_file(&fixture, "claude.auth.json").exists());

    // ^ The chat's turn takes the same path, and says nothing of what the host fixed. Its call is
    // not held back by the worker's claim of the period.
    fs::remove_file(account_file(&fixture, "claude.probe.json")).expect("the probe's claim");
    let signed = fixture.root.join("signed-chat");
    outside(&fixture, Some(&signed));
    let text = format!("AUTHFAIL {} STATUS", signed.display());
    let said = fixture.json(&["chat", "say", &text, "--json"])["id"].clone();
    let deadline = Instant::now() + Duration::from_secs(30);
    let entries = loop {
        let entries = chat_entries(&fixture);
        if entries.iter().any(|e| {
            e["kind"] == "reply" && e["to"].as_array().is_some_and(|to| to.contains(&said))
        }) {
            break entries;
        }
        assert!(Instant::now() < deadline, "no reply: {entries:?}");
        std::thread::sleep(Duration::from_millis(200));
    };
    assert!(signed.exists() && !told(&entries), "{entries:?}");
    assert!(!account_file(&fixture, "claude.auth.json").exists());
}

#[test]
fn a_refresh_that_fails_leaves_the_sign_in_to_the_owner() {
    let fixture = Fixture::new();
    outside(&fixture, None);
    let never = fixture.root.join("never");
    fixture.new_task(&format!("WKEYCHAIN {} WORK stale.txt", never.display()));
    let record = account_file(&fixture, "claude.auth.json");
    let task = fixture.wait("the sign-in is the owner's", |task| {
        let on_record: Value = serde_json::from_slice(&fs::read(&record).ok()?).ok()?;
        (task["state"] == "waiting" && on_record["refused"] == true).then(|| task.clone())
    });
    let reason = task["record"]["waiting"]["reason"]
        .as_str()
        .unwrap_or_default();
    assert!(
        reason.starts_with("sign-in expired; tries again at"),
        "{task}"
    );

    // ^ A chat's own failed turn takes the same path. The task goes first, with its record and
    // claim, so the chat's failure is the one on record.
    let closed = fixture.wsx(&["task", "close", "1", "--discard"]);
    assert!(closed.status.success(), "{closed:?}");
    fs::remove_file(&record).expect("the record");
    fs::remove_file(account_file(&fixture, "claude.probe.json")).expect("the probe's claim");
    let text = format!("AUTHFAIL {} STATUS", never.display());
    fixture.json(&["chat", "say", &text, "--json"]);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let entries = chat_entries(&fixture);
        if entries.iter().any(|e| {
            e["kind"] == "stopped"
                && e["reason"]
                    .as_str()
                    .is_some_and(|reason| reason.contains("Sign in again"))
        }) {
            break;
        }
        assert!(Instant::now() < deadline, "never told: {entries:?}");
        std::thread::sleep(Duration::from_millis(200));
    }
}
