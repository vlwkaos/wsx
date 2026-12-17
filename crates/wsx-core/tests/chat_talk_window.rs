//! An exchange with another chat is one `Talk` row in every read, also in one that starts after the
//! id of its first message (the web reads after the newest id it has): the read places the rows it
//! brings among the newest part's, so the joined row comes whole and the client replaces its
//! earlier row by key. ref: docs/tasks.md "Chat host"

use serde_json::json;
use wsx_core::task::chat::{page, Names, RowKind, Window};
use wsx_core::task::store::ChatDir;

#[test]
fn a_reply_to_a_chat_after_its_message_comes_in_a_read_after_it_as_one_talk() {
    let tmp = tempfile::tempdir().unwrap();
    // SAFETY: nextest runs this test in its own process; nothing else reads the environment.
    unsafe { std::env::set_var("WSX_HOME", tmp.path()) };
    let log = [
        json!({ "unix_ms": 100, "kind": "message", "id": 8974, "from": "chat:iam-studio", "text": "How does it land?" }),
        json!({ "unix_ms": 110, "kind": "delivered", "ids": [8974] }),
        json!({ "unix_ms": 120, "kind": "sent", "to": "chat:iam-studio", "text": "It lands on main." }),
    ];
    let text: String = log.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(tmp.path().join("log.jsonl"), text).unwrap();
    let dir = ChatDir {
        project_id: "p".into(),
        path: tmp.path().to_path_buf(),
        chat: "demo".into(),
    };
    let names = Names { own: "Beaver" };
    let read = |window| {
        page(&dir, &window, &names, &[], 1_000, |_| {})
            .unwrap()
            .rows
    };

    let whole = read(Window::Tail);
    assert_eq!(whole.len(), 1, "the tail: {whole:?}");
    let talk = &whole[0];
    assert_eq!((talk.kind, talk.said.len()), (RowKind::Talk, 2));

    // ^ A read after the first message brings the row that holds the reply: the same key as the
    // row the client has, so it replaces it.
    let after = read(Window::After(8974));
    let talks: Vec<_> = after
        .iter()
        .filter(|row| row.kind == RowKind::Talk)
        .collect();
    assert_eq!(talks.len(), 1, "{after:?}");
    assert_eq!(talks[0].key, talk.key);
    assert_eq!(talks[0].said.len(), 2);
}
