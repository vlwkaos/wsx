//! A turn held by a usage limit gets its messages again: the log says they were delivered again,
//! so the chats show them read until its reply. Through the real CLI and the fake lead.
//! ref: docs/tasks.md "Chat host"
mod common;

use common::Fixture;
use serde_json::Value;
use std::time::{Duration, Instant};

#[test]
fn a_retried_turn_marks_its_held_messages_delivered_again() {
    let fixture = Fixture::new();
    let id = fixture.json(&["chat", "say", "LIMIT 2 hello", "--json"])["id"]
        .as_u64()
        .expect("message id");
    let log = fixture.root.join("state/wsx/tasks/chats/demo/log.jsonl");
    let holds = |entry: &Value, key: &str| {
        entry[key]
            .as_array()
            .is_some_and(|ids| ids.contains(&id.into()))
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    let entries = loop {
        let entries: Vec<Value> = std::fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        if entries
            .iter()
            .any(|entry| entry["kind"] == "reply" && holds(entry, "answers"))
        {
            break entries;
        }
        assert!(Instant::now() < deadline, "no reply: {entries:?}");
        std::thread::sleep(Duration::from_millis(200));
    };
    let limit = entries
        .iter()
        .position(|entry| entry["kind"] == "limit")
        .expect("the limit");
    assert!(
        entries[limit..]
            .iter()
            .any(|entry| entry["kind"] == "delivered" && holds(entry, "ids")),
        "{entries:?}"
    );
}
