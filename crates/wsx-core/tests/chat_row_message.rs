//! Home's row names one message of its chat (`chats_home::row_message`): the words its second
//! line quotes and the thread a tap opens come from the same entry, whoever wrote it.
//! ref: docs/web-client-tasks.md "Home"

use serde_json::{json, Value};
use wsx_core::task::chat_host::ChatEntry;
use wsx_core::task::chats_home::row_message;

fn log(entries: Vec<Value>) -> Vec<ChatEntry> {
    entries
        .into_iter()
        .map(|entry| serde_json::from_value(entry).unwrap())
        .collect()
}

/// The row's words and thread after `last` is written at the end of a log whose older entries are
/// the lead's replies in thread `message-1` and in the main chat.
fn after(last: Value) -> (String, Option<String>) {
    let tail = log(vec![
        json!({"unix_ms": 1, "kind": "message", "id": 1, "from": "owner", "text": "ship it"}),
        json!({"unix_ms": 2, "kind": "reply", "id": 2, "answers": [1], "text": "On it"}),
        json!({"unix_ms": 3, "kind": "reply", "id": 3, "answers": [], "text": "Done", "thread": "message-1"}),
        last,
    ]);
    let row = row_message(&tail).expect("a message");
    (row.text, row.thread)
}

#[test]
fn the_words_and_the_thread_name_the_newest_message() {
    // ^ The lead's last reply is the newest: its words, its thread.
    assert_eq!(
        row_message(&log(vec![
            json!({"unix_ms": 1, "kind": "message", "id": 1, "from": "owner", "text": "ship it"}),
            json!({"unix_ms": 3, "kind": "reply", "id": 3, "answers": [], "text": "Done\nmore", "thread": "message-1"}),
        ])).map(|row| (row.text, row.thread)),
        Some(("in thread: ship it · Done".into(), Some("message-1".into())))
    );
    // ^ An event after it: the line is the event's, and so is the thread (the owner's report: the
    // line quoted the reply while the tap opened the event's place).
    let (text, thread) = after(
        json!({"unix_ms": 4, "kind": "message", "id": 4, "from": "events",
        "text": "#4 landed", "short": [{"text": "#4 landed", "task": 4}], "thread": "message-1"}),
    );
    assert_eq!(
        (text.as_str(), thread.as_deref()),
        ("in thread: ship it · #4 landed", Some("message-1"))
    );
    // ^ Another chat's say, in the main chat: its words headed by the chat, and no thread.
    let (text, thread) = after(
        json!({"unix_ms": 5, "kind": "message", "id": 5, "from": "chat:no-such-chat", "text": "look at this\nplease"}),
    );
    assert_eq!(
        (text.as_str(), thread),
        ("no-such-chat: look at this", None)
    );
    // ^ The owner's own words in a thread: "You", and that thread.
    let (text, thread) = after(
        json!({"unix_ms": 6, "kind": "message", "id": 6, "from": "owner", "text": "and #5?", "thread": "message-1"}),
    );
    assert_eq!(
        (text.as_str(), thread.as_deref()),
        ("You: in thread: ship it · and #5?", Some("message-1"))
    );
}

#[test]
fn what_is_no_message_names_nothing() {
    // ^ A quiet reply, a recap and an event that wakes nobody come after the message and are not it.
    let (text, thread) = {
        let tail = log(vec![
            json!({"unix_ms": 1, "kind": "message", "id": 1, "from": "owner", "text": "root"}),
            json!({"unix_ms": 2, "kind": "message", "id": 2, "from": "owner", "text": "hello", "thread": "message-1"}),
            json!({"unix_ms": 2, "kind": "reply", "id": 5, "answers": [], "text": "ping", "quiet": true, "thread": "message-1"}),
            json!({"unix_ms": 3, "kind": "message", "id": 3, "from": "recap", "text": "recap"}),
            json!({"unix_ms": 4, "kind": "message", "id": 4, "from": "events", "text": "#2 landed",
                "short": [{"text": "#2 landed", "task": 2, "wakes": false}]}),
        ]);
        let row = row_message(&tail).unwrap();
        (row.text, row.thread)
    };
    assert_eq!(
        (text.as_str(), thread.as_deref()),
        ("You: in thread: root · hello", Some("message-1"))
    );
    assert_eq!(row_message(&[]), None);
}
