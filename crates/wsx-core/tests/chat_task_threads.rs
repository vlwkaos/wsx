//! Every task the lead made gets the thread of the owner message its turn answered as its topic,
//! and the threads of ended tasks move into their topics (`chat::migrate_task_threads`): one stored
//! `Moved` per topic, the log is not rewritten. Verified by a dump of where every entry is before
//! and after: only the entries of an ended task with a topic changed place, none is lost or
//! moved twice, and a second run changes nothing. ref: docs/design/thread-model-refactor.md

use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use wsx_core::task::chat::migrate_task_threads;
use wsx_core::task::chat_host::ChatEntry;
use wsx_core::task::chats;
use wsx_core::task::store::{ChatDir, TaskDir, RECORD_FILE};

const PROJECT: &str = "threads-0a1b2c3d";

fn record(id: u32, state: &str, by: &str, created: u64, topic: Option<&str>) -> serde_json::Value {
    let mut record = json!({
        "id": id, "project": "demo", "project_id": PROJECT, "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": format!("wsx/t{id}"),
        "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "m",
        "checks": [], "agent_session": null, "state": state, "revision": 0,
        "created_by": by, "created_unix_ms": created, "updated_unix_ms": created,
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
fn every_task_thread_ends_up_under_its_topic_and_a_second_run_changes_nothing() {
    let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("task-threads-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    fs::create_dir_all(&state).unwrap();
    let state = state.canonicalize().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", &state) };

    let dir = chats::create(PROJECT, "demo", None, None, false).unwrap();
    // ^ The tasks, with the time each was made (the turn it was made in is the log's):
    // 1 landed and 3 working, made while the lead answered a message in thread reply-2, which
    // 2 (landed) answered in the main chat; 4 is the owner's own; 5 was made in a turn that
    // answered messages in two places; 6 has its topic from `--thread`; 7 landed, made by the
    // lead in a turn of only events.
    let tasks = [
        ("landed", "chat:demo", 130, None),
        ("landed", "chat:demo", 250, None),
        ("working", "chat:demo", 330, None),
        ("landed", "owner", 340, None),
        ("landed", "chat:demo", 450, None),
        ("landed", "chat:demo", 100, Some("reply-2")),
        ("landed", "chat:demo", 550, None),
    ];
    for (state, by, created, topic) in tasks {
        let task = TaskDir::allocate(PROJECT).unwrap();
        let body = record(task.id, state, by, created, topic);
        fs::write(task.file(RECORD_FILE), serde_json::to_vec(&body).unwrap()).unwrap();
    }
    let lines = [
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "fix it", "thread": "reply-2" }),
        json!({ "unix_ms": 125, "kind": "delivered", "ids": [3] }),
        json!({ "unix_ms": 140, "kind": "reply", "id": 4, "answers": [3], "text": "On it.", "thread": "task-1" }),
        json!({ "unix_ms": 150, "kind": "message", "id": 5, "from": "owner", "text": "thanks", "thread": "task-1" }),
        json!({ "unix_ms": 240, "kind": "message", "id": 6, "from": "owner", "text": "do b" }),
        json!({ "unix_ms": 245, "kind": "delivered", "ids": [6] }),
        json!({ "unix_ms": 260, "kind": "reply", "id": 7, "answers": [6], "text": "b is on.", "thread": "task-2" }),
        json!({ "unix_ms": 320, "kind": "message", "id": 8, "from": "owner", "text": "and c", "thread": "reply-2" }),
        json!({ "unix_ms": 325, "kind": "delivered", "ids": [8] }),
        json!({ "unix_ms": 360, "kind": "reply", "id": 9, "answers": [8], "text": "c is on.", "thread": "task-3" }),
        json!({ "unix_ms": 370, "kind": "reply", "id": 10, "answers": [8], "text": "Hand.", "thread": "task-4" }),
        json!({ "unix_ms": 430, "kind": "message", "id": 11, "from": "owner", "text": "d" }),
        json!({ "unix_ms": 431, "kind": "message", "id": 12, "from": "owner", "text": "e", "thread": "reply-2" }),
        json!({ "unix_ms": 435, "kind": "delivered", "ids": [11, 12] }),
        json!({ "unix_ms": 460, "kind": "reply", "id": 13, "answers": [11, 12], "text": "Both.", "thread": "task-5" }),
        json!({ "unix_ms": 470, "kind": "reply", "id": 14, "answers": [], "text": "Old.", "thread": "task-6" }),
        json!({ "unix_ms": 540, "kind": "message", "id": 15, "from": "events", "text": "#7 changed" }),
        json!({ "unix_ms": 545, "kind": "delivered", "ids": [15] }),
        json!({ "unix_ms": 560, "kind": "reply", "id": 16, "answers": [15], "text": "Seven.", "thread": "task-7" }),
    ];
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(dir.path.join("log.jsonl"), text).unwrap();
    let topics = || -> Vec<Option<String>> {
        (1..=7)
            .map(|id| {
                TaskDir::open(PROJECT, id)
                    .unwrap()
                    .read_record()
                    .unwrap()
                    .topic
            })
            .collect()
    };

    let before = dump(&dir);
    let moved = migrate_task_threads(&dir).unwrap();
    let after = dump(&dir);
    // ^ Each task made in a turn that answered one place has that place for its topic, an open
    // one too; the owner's, the two-place turn's and the events-only turn's have none.
    let text = |topic: &str| Some(topic.to_string());
    assert_eq!(
        topics(),
        [
            text("reply-2"),
            text("message-6"),
            text("reply-2"),
            None,
            None,
            text("reply-2"),
            None
        ]
    );
    // ^ The dump diff: the entries of the ended tasks with a topic (1, 2, 6) changed place, the
    // others did not, and the same ids are there, each once.
    let changed: Vec<u64> = before
        .keys()
        .copied()
        .filter(|id| before[id] != after[id])
        .collect();
    assert_eq!(changed, [4, 5, 7, 14]);
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    assert_eq!(
        [&after[&4], &after[&5], &after[&7], &after[&14]],
        ["reply-2", "reply-2", "message-6", "reply-2"]
    );
    // ^ Kept: an open task's entries, the owner's, the two-place turn's and the events-only turn's.
    assert_eq!(
        [&after[&9], &after[&10], &after[&13], &after[&16]],
        ["task-3", "task-4", "task-5", "task-7"]
    );
    assert_eq!(moved.iter().map(|(_, ids)| ids.len()).sum::<usize>(), 4);
    // ^ A second run writes nothing.
    assert!(migrate_task_threads(&dir).unwrap().is_empty());
    assert_eq!(dump(&dir), after);
    assert_eq!(topics().iter().flatten().count(), 4);
}
