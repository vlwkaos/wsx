//! One field that no longer parses is dropped with a note and its owner opens; a field whose loss
//! does harm (an id that would repeat, a task's identity) still fails the read.
//! ref: docs/saved-formats.md

use serde_json::json;
use std::path::Path;
use wsx_core::saved::tolerant;
use wsx_core::task::chat_host::{ChatState, Thread};
use wsx_core::task::TaskRecord;

fn record(extra: serde_json::Value) -> Vec<u8> {
    let mut record = json!({
        "id": 3, "project": "demo", "project_id": "demo-0a1b2c3d", "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": "wsx/t3", "working_copy": "/p-t",
        "pane_id": null, "adapter": "claude", "model": "m", "checks": [], "agent_session": null,
        "state": "ready", "revision": 2, "created_by": "owner", "created_unix_ms": 1,
        "updated_unix_ms": 1,
    });
    record
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    serde_json::to_vec(&record).unwrap()
}

#[test]
fn a_chat_state_drops_the_field_that_does_not_parse_and_keeps_the_rest() {
    let bytes =
        br#"{"next_id": 9, "agent_session": "s", "last_replies": [[5, "task-12"]], "limit": 4}"#;
    let state: ChatState = tolerant(bytes, Path::new("state.json"), &["next_id"]).unwrap();
    assert_eq!(state.next_id, 9);
    assert_eq!(state.agent_session.as_deref(), Some("s"));
    assert!(state.last_replies.is_empty() && state.limit.is_none());
    // ^ A place that did parse stays.
    let kept = br#"{"next_id": 9, "last_replies": [[5, "reply-2"]]}"#;
    let state: ChatState = tolerant(kept, Path::new("state.json"), &["next_id"]).unwrap();
    assert_eq!(state.last_replies, vec![(5, Some(Thread::Reply(2)))]);
}

#[test]
fn a_field_whose_loss_does_harm_still_stops_the_read() {
    let lost = br#"{"next_id": "nine"}"#;
    assert!(tolerant::<ChatState>(lost, Path::new("state.json"), &["next_id"]).is_err());
    assert!(tolerant::<ChatState>(b"[1]", Path::new("state.json"), &[]).is_err());
}

#[test]
fn a_task_record_drops_its_topic_that_does_not_parse_but_not_its_identity() {
    let strict = ["id", "project_id", "state", "revision"];
    let bytes = record(json!({"topic": "task-12", "plan": "yes"}));
    let task: TaskRecord = tolerant(&bytes, Path::new("task.json"), &strict).unwrap();
    assert!(task.topic.is_none());
    assert_eq!(task.id, 3);
    let bad_state = record(json!({"state": "gone"}));
    assert!(tolerant::<TaskRecord>(&bad_state, Path::new("task.json"), &strict).is_err());
}
