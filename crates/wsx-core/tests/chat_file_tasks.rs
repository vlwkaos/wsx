//! The lead's reply files the tasks of its turn in the topic it announces them in
//! (`chat::file_tasks`): a task made while the turn ran goes under the turn's first reply; one made
//! before it only when a reply names it. An unrelated turn files nothing old.
//! ref: docs/tasks.md "Chat host"

use serde_json::json;
use std::fs;
use wsx_core::task::chat::file_tasks;
use wsx_core::task::chat_host::{ChatEvent, Thread};
use wsx_core::task::chats;
use wsx_core::task::store::{TaskDir, RECORD_FILE};

const PROJECT: &str = "filing-0a1b2c3d";

fn record(id: u32, created: u64) -> serde_json::Value {
    json!({
        "id": id, "project": "demo", "project_id": PROJECT, "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": format!("wsx/t{id}"),
        "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "m",
        "checks": [], "agent_session": null, "state": "working", "revision": 0,
        "created_by": "chat:demo", "created_unix_ms": created, "updated_unix_ms": created,
    })
}

fn reply(id: u64, text: &str) -> ChatEvent {
    serde_json::from_value(json!({ "kind": "reply", "id": id, "answers": [1], "text": text }))
        .unwrap()
}

#[test]
fn a_reply_files_the_tasks_of_its_turn_and_those_it_names_and_no_older_one() {
    let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("file-tasks-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    fs::create_dir_all(&state).unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", state.canonicalize().unwrap()) };
    let dir = chats::create(PROJECT, "demo", None, None, false).unwrap();
    // ^ Task 1 was made long before the turn, 2 and 3 while it ran (the owner's message 1 was
    // delivered at 500).
    for (id, created) in [(1, 100), (2, 520), (3, 530)] {
        let task = TaskDir::allocate(PROJECT).unwrap();
        assert_eq!(task.id, id);
        fs::write(
            task.file(RECORD_FILE),
            serde_json::to_vec(&record(id, created)).unwrap(),
        )
        .unwrap();
    }
    let log: Vec<_> = [
        json!({ "unix_ms": 490, "kind": "message", "id": 1, "from": "owner", "text": "do it" }),
        json!({ "unix_ms": 500, "kind": "delivered", "ids": [1] }),
    ]
    .into_iter()
    .map(|line| serde_json::from_value(line).unwrap())
    .collect();
    let topic = |id| {
        TaskDir::open(PROJECT, id)
            .unwrap()
            .read_record()
            .unwrap()
            .topic
    };
    // ^ A reply that names none: the turn's tasks go under it, the old task stays unfiled.
    let filed = file_tasks(&dir, &log, &[1], &[reply(5, "On it.")]);
    assert_eq!(filed.len(), 2, "{filed:?}");
    assert_eq!(
        (topic(1), topic(2), topic(3)),
        (None, Some(Thread::Reply(5)), Some(Thread::Reply(5)))
    );
    // ^ A later reply that names the old task files it, where that reply is.
    let filed = file_tasks(&dir, &log, &[1], &[reply(7, "Back to #1 now.")]);
    assert_eq!(filed, [(1, Thread::Reply(7))]);
    assert_eq!(topic(1), Some(Thread::Reply(7)));
}
