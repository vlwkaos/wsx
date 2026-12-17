//! A task's own rows (its looks and its state lines) are rows of its topic's thread in the one read
//! every client uses (`chat::read_for`), never of the main chat: no client has to place them. The
//! rows come with no stored thread, as a log written before the task had a topic holds them.
//! ref: docs/tasks.md "Looks"

use serde_json::{json, Value};
use std::fs;
use wsx_core::model::workspace::TaskConfig;
use wsx_core::task::chat::{read_for, Reading, RowKind, Window};
use wsx_core::task::store::{TaskDir, RECORD_FILE};
use wsx_core::task::thread::{arrange, card_key, in_main};
use wsx_core::task::{chats, owner};

const PROJECT: &str = "place-0a1b2c3d";

fn record(id: u32) -> Value {
    json!({
        "id": id, "project": "place", "project_id": PROJECT, "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": format!("wsx/t{id}"),
        "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "m",
        "checks": [], "agent_session": null, "state": "working", "revision": 0,
        "created_by": "owner", "created_unix_ms": 1, "updated_unix_ms": 2,
        "topic": "message-7",
    })
}

#[test]
fn a_look_and_a_state_line_of_a_task_are_rows_of_its_topic_in_the_read() {
    let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("place-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    fs::create_dir_all(&state).unwrap();
    let state = state.canonicalize().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", &state) };

    let chat = chats::create(PROJECT, "demo", None, None, false).unwrap();
    let task = TaskDir::allocate(PROJECT).unwrap();
    fs::write(
        task.file(RECORD_FILE),
        serde_json::to_vec(&record(task.id)).unwrap(),
    )
    .unwrap();
    let id = task.id;
    for line in [
        json!({ "kind": "message", "id": 7, "unix_ms": 10, "from": "owner", "text": "make it nicer" }),
        json!({ "kind": "reply", "id": 8, "unix_ms": 11, "answers": [7], "text": "On it." }),
        json!({ "kind": "message", "id": 9, "unix_ms": 20, "from": "events", "text": "showed",
            "short": [{ "task": id, "text": "it looks like this", "wakes": false,
                        "pictures": ["captures/l1-0.png"] }] }),
        json!({ "kind": "message", "id": 10, "unix_ms": 30, "from": "events", "text": "ready",
            "short": [{ "task": id, "text": "ready", "wakes": true }] }),
        json!({ "kind": "reply", "id": 11, "unix_ms": 31, "answers": [10],
            "post": true, "text": format!("#{id} is ready") }),
    ] {
        chat.append(serde_json::from_value(line).unwrap()).unwrap();
    }

    let settings = TaskConfig::default();
    let Reading {
        page,
        approvals,
        asks,
        tasks,
        ..
    } = read_for(
        Some(&chat),
        ("place", PROJECT),
        &settings,
        &Window::Threads(&[]),
        |_| {},
    )
    .unwrap();
    let topic = tasks[0].topic.to_string();
    assert_eq!(topic, "message-7");
    let own: Vec<_> = (page.rows.iter().filter(|row| row.task == Some(id)))
        .cloned()
        .collect();
    assert!(
        own.iter().any(|row| row.kind == RowKind::Message),
        "the look"
    );
    assert!(own.len() >= 2, "the look and the state line: {own:?}");
    for row in &own {
        assert_eq!(row.thread.as_deref(), Some(topic.as_str()), "{}", row.key);
    }

    // ^ The main chat holds none of them: only the owner's message and the lead's reply.
    let mut rows = page.rows;
    let asked = owner::asked(&approvals);
    arrange(&mut rows, &asks, &asked, &tasks, 100, 3);
    let shown: std::collections::HashSet<&str> = rows.iter().map(|row| row.key.as_str()).collect();
    let main: Vec<&str> = rows
        .iter()
        .filter(|row| in_main(row, &shown))
        .map(|row| row.key.as_str())
        .collect();
    assert!(
        main.iter()
            .all(|key| !own.iter().any(|row| row.key == *key)),
        "{main:?}"
    );
    // ^ One card stands for the task, in its topic.
    let cards: Vec<_> = rows.iter().filter(|row| row.key == card_key(id)).collect();
    assert_eq!(cards.len(), 1);
    assert_eq!(cards[0].thread.as_deref(), Some(topic.as_str()));
    fs::remove_dir_all(&state).unwrap();
}
