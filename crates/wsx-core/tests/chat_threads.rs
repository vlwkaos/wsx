//! Threads are a view over the chat's rows (`thread::place`, run by `chat_rows`): a reply opens
//! a thread on the row it answers, a row that asks the owner is a thread from the start, and a
//! task's event lines fold into one row. ref: docs/design/task-threads.md "Threads"

use serde_json::json;
use std::collections::HashSet;
use wsx_core::task::chat::{chat_rows, Names, OpenAsk, RowKind};
use wsx_core::task::chat_host::ChatEntry;
use wsx_core::task::thread::{bars, in_main, rows_of};

#[test]
fn a_reply_an_ask_and_a_task_place_rows_in_threads() {
    let log: Vec<ChatEntry> = [
        // ^ a: the owner quotes the lead's answer; the lead's reply to that follows it.
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "to": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "> Two tasks run.\n\nwhich ones?", "quote": 2 }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "to": [3], "text": "#3 and #4." }),
        // ^ t: three event lines of #3 between them.
        json!({ "unix_ms": 140, "kind": "message", "id": 5, "from": "events", "text": "#3 started", "short": [{ "task": 3, "text": "#3 started" }] }),
        json!({ "unix_ms": 150, "kind": "message", "id": 6, "from": "events", "text": "#3 ready", "short": [{ "task": 3, "text": "#3 ready" }] }),
        // ^ c: the lead asks; the owner answers with no quote, and the lead asks again in it.
        json!({ "unix_ms": 160, "kind": "reply", "id": 7, "to": [6], "asks": true, "text": "Land #3?" }),
        json!({ "unix_ms": 170, "kind": "message", "id": 8, "from": "owner", "text": "after the check" }),
        json!({ "unix_ms": 180, "kind": "reply", "id": 9, "to": [8], "asks": true, "text": "Which check?" }),
        json!({ "unix_ms": 190, "kind": "message", "id": 10, "from": "events", "text": "#3 landed", "short": [{ "task": 3, "text": "#3 landed" }] }),
        // ^ a To check item's reply is in the item's thread.
        json!({ "unix_ms": 200, "kind": "message", "id": 11, "from": "owner", "text": "> c4 the menu\n\nlooks off", "check": "c4" }),
        json!({ "unix_ms": 210, "kind": "message", "id": 12, "from": "events", "text": "#5 started", "short": [{ "task": 5, "text": "#5 started" }] }),
    ]
    .iter()
    .map(|line| serde_json::from_value(line.clone()).unwrap())
    .collect();
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let asks = [OpenAsk {
        id: 9,
        unix_ms: 180,
        quote: "Which check?".into(),
    }];
    let rows = chat_rows(&refs, &[], &asks, &[], &Names { own: "Atlas" });
    let thread = |key: &str| {
        rows.iter()
            .find(|row| row.key == key)
            .unwrap()
            .thread
            .as_deref()
    };
    assert_eq!(thread("message-3"), Some("reply-2"), "{rows:#?}");
    assert_eq!(thread("reply-4"), Some("reply-2"));
    assert_eq!(thread("message-8"), Some("reply-7"));
    assert_eq!(thread("reply-9"), Some("reply-7"));
    assert_eq!(thread("message-11"), Some("check-c4"));
    // ^ t: #3's lines are one row, its newest.
    let lines: Vec<&str> = rows
        .iter()
        .filter(|row| row.kind == RowKind::Line)
        .map(|row| row.text.as_str())
        .collect();
    assert_eq!(lines, ["#3 landed", "#5 started"]);
    // ^ The main chat: no reply of a thread but its open ask, which comes last.
    let mut shown: HashSet<&str> = rows.iter().map(|row| row.key.as_str()).collect();
    shown.insert("check-c4");
    let main: Vec<&str> = rows
        .iter()
        .filter(|row| in_main(row, &shown))
        .map(|row| row.key.as_str())
        .collect();
    assert_eq!(
        main,
        [
            "message-1",
            "reply-2",
            "reply-7",
            "message-10-0",
            "message-12-0",
            "reply-9"
        ]
    );
    // ^ The thread view: its root, then its replies; a row's key opens the thread it is in.
    let opened: Vec<&str> = rows_of(&rows, "reply-9")
        .iter()
        .map(|row| row.key.as_str())
        .collect();
    assert_eq!(opened, ["reply-7", "message-8", "reply-9"]);
    let bars = bars(&rows);
    assert_eq!(
        (bars["reply-2"].replies, bars["reply-2"].newest.key.as_str()),
        (2, "reply-4")
    );
    assert_eq!(bars["check-c4"].replies, 1);
}
