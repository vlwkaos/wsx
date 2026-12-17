//! `wsx chat move` stores one `Moved` event; the log is never rewritten, and every reader of the
//! log (the chat page, the thread list) puts the entries in their new place after a reload.
//! ref: docs/design/chat-places.md

use serde_json::json;
use wsx_core::task::chat::{self, page, Names, Window};
use wsx_core::task::chat_host::ChatEvent;
use wsx_core::task::chats;
use wsx_core::task::store::{TaskDir, RECORD_FILE};
use wsx_core::task::thread::rows_of;

const PROJECT: &str = "move-0a1b2c3d";

fn event(value: serde_json::Value) -> ChatEvent {
    serde_json::from_value(value).unwrap()
}

/// One state folder for the file's tests, set once before any of them reads the environment.
fn state() {
    static STATE: std::sync::OnceLock<tempfile::TempDir> = std::sync::OnceLock::new();
    STATE.get_or_init(|| {
        let tmp = tempfile::tempdir().unwrap();
        // SAFETY: set once, before a test of this file creates a chat.
        unsafe { std::env::set_var("XDG_STATE_HOME", tmp.path().canonicalize().unwrap()) };
        tmp
    });
}

#[test]
fn a_moved_entry_is_listed_in_its_new_place_and_not_in_its_old_one() {
    state();
    let dir = chats::create(PROJECT, "demo", None, None, false).unwrap();
    dir.append_all(vec![
        event(json!({ "kind": "reply", "id": 1, "answers": [], "text": "Hello" })),
        event(json!({ "kind": "message", "id": 2, "from": "owner", "text": "disk?", "thread": "reply-1" })),
        event(json!({ "kind": "reply", "id": 3, "answers": [2], "text": "It is fine.", "thread": "reply-1", "quote": 2 })),
        event(json!({ "kind": "message", "id": 4, "from": "owner", "text": "thanks" })),
    ])
    .unwrap();
    let names = Names { own: "Atlas" };
    let rows = |dir: &wsx_core::task::store::ChatDir| {
        page(dir, &Window::Tail, &names, &[], 1000, |_| {})
            .unwrap()
            .rows
    };
    let keys = |rows: &[wsx_core::task::chat::ChatRow], thread: &str| -> Vec<u64> {
        rows_of(rows, thread)
            .iter()
            .filter_map(|row| row.id)
            .collect()
    };
    let before = rows(&dir);
    assert_eq!(keys(&before, "reply-1"), [1, 2, 3]);

    let said = Some(4);
    // ^ Message 2 is in reply 1's thread: it is no thread's root.
    assert!(chat::move_entries(&dir, &[4], "message-2", said).is_err());
    let place = chat::move_entries(&dir, &[2, 3], "main", said).unwrap();
    assert_eq!(place, "in the main chat");
    // ^ Refused: already there, no such entry, a root that is not there, a task, which is no thread.
    for (ids, to) in [
        (vec![2], "main"),
        (vec![99], "main"),
        (vec![4], "reply-99"),
        (vec![4], "reply-4"),
        (vec![4], "task-7"),
    ] {
        assert!(
            chat::move_entries(&dir, &ids, to, said).is_err(),
            "{ids:?} {to}"
        );
    }

    // ^ A reload from disk: the entries are in the main chat, with their ids, quote and order.
    let reread = dir; // ^ Every read goes to the file.
    let after = rows(&reread);
    assert_eq!(keys(&after, "reply-1"), [1]);
    let ids: Vec<Option<u64>> = after
        .iter()
        .filter(|row| row.thread.is_none())
        .map(|row| row.id)
        .collect();
    assert_eq!(ids, [Some(1), Some(2), Some(3), Some(4)]);
    let log = reread.read_log().unwrap();
    assert_eq!(
        log.iter().filter(|entry| entry.thread().is_some()).count(),
        0
    );
    assert!(log
        .iter()
        .any(|entry| entry.id() == Some(3) && entry.quote().is_some()));

    // ^ Into a thread: message 4 under reply 1; the thread lists it and the main chat does not.
    chat::move_entries(&reread, &[4], "reply-1", said).unwrap();
    let last = rows(&reread);
    assert_eq!(keys(&last, "reply-1"), [1, 4]);
    assert!(!last
        .iter()
        .any(|row| row.id == Some(4) && row.thread.is_none()));
}

/// The owner's message in a task's topic hands the stop back to the lead; moved out of it, it
/// does not, and the lead's reply and question there count again.
#[test]
fn an_owner_message_moved_out_of_a_tasks_topic_no_longer_answers_the_stop() {
    state();
    let project = "move-1b2c3d4e";
    let dir = chats::create(project, "stop", None, None, false).unwrap();
    let task = TaskDir::allocate(project).unwrap();
    let body = json!({
        "id": task.id, "project": "stop", "project_id": project, "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": "wsx/t1", "working_copy": "/p-t",
        "pane_id": null, "adapter": "claude", "model": "m", "checks": [], "agent_session": null,
        "state": "waiting", "revision": 0, "created_by": "chat:stop", "created_unix_ms": 1,
        "updated_unix_ms": 2, "topic": "message-1",
    });
    std::fs::write(task.file(RECORD_FILE), serde_json::to_vec(&body).unwrap()).unwrap();
    // ^ The owner's message roots the topic of the task; the lead asks in it, and the owner writes
    // in it too.
    dir.append_all(vec![
        event(json!({ "kind": "message", "id": 1, "from": "owner", "text": "the install" })),
        event(
            json!({ "kind": "message", "id": 2, "from": "events", "text": "#1 failed",
            "short": [{ "text": "#1 failed", "task": 1 }] }),
        ),
        event(
            json!({ "kind": "reply", "id": 3, "answers": [2], "text": "Retry with B?",
            "asks": true, "thread": "message-1" }),
        ),
        event(
            json!({ "kind": "message", "id": 4, "from": "owner", "text": "disk?",
            "thread": "message-1" }),
        ),
    ])
    .unwrap();
    assert_eq!(chat::lead_replied(&dir, 1, 0).unwrap(), None);
    chat::move_entries(&dir, &[4], "main", Some(4)).unwrap();
    assert_eq!(
        chat::lead_replied(&dir, 1, 0).unwrap().as_deref(),
        Some("Retry with B?")
    );
    assert_eq!(
        chat::lead_asked(&dir, 1, 0).unwrap().map(|ask| ask.id),
        Some(3)
    );
}
