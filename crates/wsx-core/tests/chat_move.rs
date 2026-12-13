//! `wsx chat move` stores one `Moved` event; the log is never rewritten, and every reader of the
//! log (the chat page, the thread list) puts the entries in their new place after a reload.
//! ref: docs/design/chat-places.md

use serde_json::json;
use wsx_core::task::chat::{self, page, Names, Window};
use wsx_core::task::chat_host::ChatEvent;
use wsx_core::task::chats;
use wsx_core::task::thread::rows_of;

const PROJECT: &str = "move-0a1b2c3d";

fn event(value: serde_json::Value) -> ChatEvent {
    serde_json::from_value(value).unwrap()
}

#[test]
fn a_moved_entry_is_listed_in_its_new_place_and_not_in_its_old_one() {
    let tmp = tempfile::tempdir().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", tmp.path().canonicalize().unwrap()) };
    let dir = chats::create(PROJECT, "demo", None, None, false).unwrap();
    dir.append_all(vec![
        event(json!({ "kind": "reply", "id": 1, "answers": [], "text": "Hello" })),
        event(json!({ "kind": "message", "id": 2, "from": "owner", "text": "disk?", "thread": "task-5" })),
        event(json!({ "kind": "reply", "id": 3, "answers": [2], "text": "It is fine.", "thread": "task-5", "quote": 2 })),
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
    assert_eq!(keys(&before, "task-5"), [2, 3]);

    let said = Some(4);
    let place = chat::move_entries(&dir, &[2, 3], "main", said).unwrap();
    assert_eq!(place, "in the main chat");
    // ^ Refused: already there, no such entry, a root that is not there, an unknown task.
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
    assert_eq!(keys(&after, "task-5"), Vec::<u64>::new());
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
