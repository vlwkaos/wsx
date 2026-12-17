//! The threads of ended tasks move into their topics (`chat::migrate_task_threads`): one stored
//! `Moved` per topic, the log is not rewritten. Verified by a dump of where every entry is before
//! and after: only the entries of an ended task with a topic changed place, none is lost or
//! moved twice, and a second run changes nothing. ref: docs/design/thread-model-refactor.md

use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use wsx_core::task::chat::migrate_task_threads;
use wsx_core::task::chat_host::{ChatEntry, ChatEvent};
use wsx_core::task::chats;
use wsx_core::task::store::{self, ChatDir, TaskDir, RECORD_FILE};

const PROJECT: &str = "threads-0a1b2c3d";

fn record(id: u32, state: &str, topic: Option<&str>) -> serde_json::Value {
    let mut record = json!({
        "id": id, "project": "demo", "project_id": PROJECT, "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": format!("wsx/t{id}"),
        "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "m",
        "checks": [], "agent_session": null, "state": state, "revision": 0,
        "created_by": "owner", "created_unix_ms": 1, "updated_unix_ms": 2,
    });
    if let Some(topic) = topic {
        record["topic"] = json!(topic);
    }
    record
}

/// Where each entry of the chat is, by id, as every reader of the log sees it.
fn dump(dir: &ChatDir) -> BTreeMap<u64, String> {
    dir.read_log()
        .unwrap()
        .iter()
        .filter_map(|entry: &ChatEntry| {
            Some((
                entry.id()?,
                entry
                    .thread()
                    .map_or("main".into(), |thread| thread.to_string()),
            ))
        })
        .collect()
}

#[test]
fn an_ended_tasks_thread_moves_into_its_topic_once() {
    let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("task-threads-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    fs::create_dir_all(&state).unwrap();
    let state = state.canonicalize().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", &state) };

    let dir = chats::create(PROJECT, "demo", None, None, false).unwrap();
    // ^ Tasks 1 (landed, topic reply-2), 2 (landed, no topic), 3 (working, topic reply-2),
    // 4 (landed, topic of a message that is not in the log).
    for (state, topic) in [
        ("landed", Some("reply-2")),
        ("landed", None),
        ("working", Some("reply-2")),
        ("landed", Some("reply-99")),
    ] {
        let task = TaskDir::allocate(PROJECT).unwrap();
        let body = record(task.id, state, topic);
        fs::write(task.file(RECORD_FILE), serde_json::to_vec(&body).unwrap()).unwrap();
    }
    assert_eq!(store::task_numbers(PROJECT).unwrap(), [1, 2, 3, 4]);
    let log: Vec<ChatEvent> = [
        json!({ "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "kind": "message", "id": 3, "from": "owner", "text": "fix it", "thread": "reply-2" }),
        json!({ "kind": "reply", "id": 4, "answers": [3], "text": "On it.", "thread": "task-1" }),
        json!({ "kind": "message", "id": 5, "from": "owner", "text": "thanks", "thread": "task-1" }),
        json!({ "kind": "reply", "id": 6, "answers": [5], "text": "Landed.", "thread": "task-2" }),
        json!({ "kind": "reply", "id": 7, "answers": [5], "text": "Working.", "thread": "task-3" }),
        json!({ "kind": "reply", "id": 8, "answers": [5], "text": "Lost topic.", "thread": "task-4" }),
        json!({ "kind": "message", "id": 9, "from": "owner", "text": "later" }),
    ]
    .into_iter()
    .map(|line| serde_json::from_value(line).unwrap())
    .collect();
    dir.append_all(log).unwrap();

    let before = dump(&dir);
    let moved = migrate_task_threads(&dir).unwrap();
    let after = dump(&dir);
    assert_eq!(
        moved
            .iter()
            .map(|(to, ids)| (to.to_string(), ids.clone()))
            .collect::<Vec<_>>(),
        [("reply-2".to_string(), vec![4, 5])]
    );
    // ^ The dump diff: only 4 and 5 changed place; the same ids are there, each once.
    let changed: Vec<u64> = before
        .keys()
        .copied()
        .filter(|id| before[id] != after[id])
        .collect();
    assert_eq!(changed, [4, 5]);
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    assert_eq!(
        (after[&4].as_str(), after[&5].as_str()),
        ("reply-2", "reply-2")
    );
    // ^ Kept: no topic, an open task, a topic that is not in the log.
    assert_eq!(
        [&after[&6], &after[&7], &after[&8]],
        ["task-2", "task-3", "task-4"]
    );
    // ^ A second run writes nothing.
    assert!(migrate_task_threads(&dir).unwrap().is_empty());
    assert_eq!(dump(&dir), after);
}
