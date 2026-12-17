//! Every task of a chat gets a topic, and what was written in a task's own thread (`task-<n>`) moves
//! into it (`chat_topics::migrate_topics`): a dump of where every entry is before and after shows
//! that only the entries of a task thread changed place, none is lost or moved twice, no log line
//! names a task's thread any more, and a second run changes nothing.
//! ref: docs/tasks.md "Chat host"

use serde_json::json;
use std::collections::BTreeMap;
use std::fs;
use wsx_core::task::chat_host::{ChatEntry, Thread};
use wsx_core::task::chat_topics::migrate_topics;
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
fn every_task_ends_up_in_a_topic_and_its_thread_moves_there_and_a_second_run_changes_nothing() {
    let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("task-topics-{}", std::process::id()));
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
    // lead in a turn of only events about it; 8 was made in a turn of only events of 7, which
    // has its topic by then; 9 in a turn of no owner message and no event, under the reply that
    // names it.
    let tasks = [
        ("landed", "chat:demo", 130, None),
        ("landed", "chat:demo", 250, None),
        ("working", "chat:demo", 330, None),
        ("landed", "owner", 340, None),
        ("landed", "chat:demo", 450, None),
        ("landed", "chat:demo", 100, Some("reply-2")),
        ("landed", "chat:demo", 550, None),
        ("landed", "chat:demo", 650, None),
        ("working", "chat:demo", 750, None),
        // ^ 10 moved to another chat, whose log holds its topic: a `task-10` place in this log is
        // not that thread.
        ("working", "chat:other", 800, Some("reply-90")),
    ];
    chats::create(PROJECT, "other", None, None, false).unwrap();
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
        json!({ "unix_ms": 540, "kind": "message", "id": 15, "from": "events", "text": "#7 changed", "short": [{ "text": "#7 changed", "task": 7 }] }),
        json!({ "unix_ms": 545, "kind": "delivered", "ids": [15] }),
        json!({ "unix_ms": 560, "kind": "reply", "id": 16, "answers": [15], "text": "Seven.", "thread": "task-7" }),
        json!({ "unix_ms": 640, "kind": "message", "id": 17, "from": "events", "text": "#7 live", "short": [{ "text": "#7 live", "task": 7 }] }),
        json!({ "unix_ms": 645, "kind": "delivered", "ids": [17] }),
        json!({ "unix_ms": 660, "kind": "reply", "id": 18, "answers": [17], "text": "Live.", "thread": "task-7" }),
        json!({ "unix_ms": 740, "kind": "message", "id": 19, "from": "chat:ir", "text": "from another chat" }),
        json!({ "unix_ms": 745, "kind": "delivered", "ids": [19] }),
        json!({ "unix_ms": 760, "kind": "reply", "id": 20, "answers": [19], "text": "Started #9 for it." }),
    ];
    let lines: Vec<_> = lines
        .into_iter()
        .chain([json!({ "unix_ms": 770, "kind": "reply", "id": 21, "answers": [], "text": "Not here.", "thread": "task-10" })])
        .collect();
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    fs::write(dir.path.join("log.jsonl"), text).unwrap();
    let topics = || -> Vec<Option<Thread>> {
        (1..=9)
            .map(|id| {
                TaskDir::open(PROJECT, id)
                    .unwrap()
                    .read_record()
                    .unwrap()
                    .topic
            })
            .collect()
    };

    // ^ An older host's state names its last reply's places, `task-<n>` among them: the host of
    // today drops that field with a note (`saved::tolerant`) and starts, but the move still
    // rewrites the places it can, so no reply's place is lost.
    let state = json!({
        "next_id": 22,
        "last_replies": [[16, "task-7"], [18, "task-7"], [21, "task-10"], [13, "reply-2"], [20, null]],
    });
    fs::write(
        dir.path.join("state.json"),
        serde_json::to_vec_pretty(&state).unwrap(),
    )
    .unwrap();
    assert!(dir.read_state().unwrap().last_replies.is_empty());

    assert!(migrate_topics(&dir).unwrap());
    let after = dump(&dir);
    // ^ Each reply of the state is where its log line is now: 16 roots its topic in no thread.
    let state = dir.read_state().unwrap();
    assert_eq!(
        state.last_replies,
        [
            (16, None),
            (18, Some("reply-16".parse::<Thread>().unwrap())),
            (21, None),
            (13, Some("reply-2".parse::<Thread>().unwrap())),
            (20, None),
        ]
    );
    assert_eq!(state.next_id, 22);
    assert!(dir.path.join("state.json.pre-topics").exists());
    assert!(!wsx_core::task::chat_topics::holds_task_places(&dir));
    // ^ Each task has the topic its creating turn names: the owner's messages' thread (the
    // newest when they are in two), else the one task its events are about, else the reply that
    // announces it, which roots it.
    let at = |key: &str| Some(key.parse::<Thread>().unwrap());
    assert_eq!(
        topics(),
        [
            at("reply-2"),
            at("message-6"),
            at("reply-2"),
            at("reply-2"),
            at("reply-2"),
            at("reply-2"),
            at("reply-16"),
            at("reply-16"),
            at("reply-20"),
        ]
    );
    // ^ What each task's own thread held is in its topic; the reply that roots a topic is in no
    // thread, and no entry is in a thread of a task.
    assert_eq!(after[&4], "reply-2");
    assert_eq!(after[&5], "reply-2");
    assert_eq!(after[&7], "message-6");
    assert_eq!(after[&9], "reply-2");
    assert_eq!(after[&10], "reply-2");
    assert_eq!(after[&13], "reply-2");
    assert_eq!(after[&14], "reply-2");
    assert_eq!(after[&16], "main");
    assert_eq!(after[&18], "reply-16");
    assert_eq!(after[&20], "main");
    assert_eq!(
        after[&21], "main",
        "a task of another chat is not this chat's thread"
    );
    assert!(after.values().all(|place| !place.starts_with("task-")));
    let log = fs::read_to_string(dir.path.join("log.jsonl")).unwrap();
    assert!(!log.contains("\":\"task-"), "{log}");
    assert!(dir.path.join("log.jsonl.pre-topics").exists());
    // ^ A second run writes nothing.
    assert!(!migrate_topics(&dir).unwrap());
    assert_eq!(dump(&dir), after);
}
