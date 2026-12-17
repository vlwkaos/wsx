//! A task made for a thread (`TaskRecord::topic`) is a chip of that thread, not a row of the Threads
//! list: the thread's `tasks` run the owner's turn first, then working, then the rest newest first, and
//! the thread stands at its most urgent task. A topic that is not among the rows leaves its tasks as
//! rows of their own. ref: docs/tasks.md "Chat host"

use serde_json::json;
use wsx_core::task::chat::{chat_rows, ChatRow, Names};
use wsx_core::task::chat_host::ChatEntry;
use wsx_core::task::needs::{TaskThread, Word};
use wsx_core::task::thread::{arrange, listed, open_count, rows_of, ThreadState};

fn rows() -> Vec<ChatRow> {
    let log: Vec<ChatEntry> = [
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which ones?", "quote": 2, "thread": "reply-2" }),
    ]
    .into_iter()
    .map(|line| serde_json::from_value(line).unwrap())
    .collect();
    let refs: Vec<&ChatEntry> = log.iter().collect();
    chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" })
}

fn task(id: u32, word: Word, since: u64, topic: Option<&str>) -> TaskThread {
    TaskThread {
        id,
        title: format!("Task {id}"),
        word,
        since_unix_ms: since,
        ended: None,
        topic: topic.map(String::from),
    }
}

#[test]
fn a_threads_tasks_are_its_chips_in_the_order_of_what_needs_the_owner() {
    let mut rows = rows();
    let tasks = [
        task(4, Word::Live, 500, Some("reply-2")),
        task(5, Word::InProgress, 400, Some("reply-2")),
        task(6, Word::Stopped, 100, Some("reply-2")),
        task(7, Word::Live, 600, Some("reply-2")),
        task(8, Word::Closed, 700, Some("reply-2")),
        task(9, Word::InProgress, 300, None),
    ];
    arrange(&mut rows, &[], &[], &tasks, 1_000, 3);
    let root = rows.iter().find(|row| row.key == "reply-2").unwrap();
    let chips: Vec<u32> = root.tasks.iter().map(|chip| chip.id).collect();
    assert_eq!(
        chips,
        [6, 5, 7, 4],
        "stopped, working, then newest first; closed has none"
    );
    assert_eq!(root.thread_state, Some(ThreadState::YourTurn));
    // ^ A task with a topic that is a row is no row of the list; one with none is its own thread.
    let mut chipped: Vec<&str> = rows
        .iter()
        .filter(|row| row.in_topic)
        .map(|row| row.key.as_str())
        .collect();
    chipped.sort();
    assert_eq!(
        chipped,
        ["task-5", "task-6"],
        "a landed task has no root of its own to hide"
    );
    // ^ A task of the thread is in the thread's page, and a tap on it names the thread.
    let page: Vec<&str> = rows_of(&rows, "task-5")
        .iter()
        .map(|row| row.key.as_str())
        .collect();
    assert_eq!(page.first(), Some(&"reply-2"), "{page:?}");
    assert!(
        page.contains(&"task-5") && page.contains(&"task-6"),
        "{page:?}"
    );
    assert!(!rows_of(&rows, "task-9")
        .iter()
        .any(|row| row.key == "reply-2"));
    let keys: Vec<&str> = listed(&rows).iter().map(|row| row.key.as_str()).collect();
    assert!(keys.contains(&"task-9"), "{keys:?}");
    assert!(chipped.iter().all(|key| !keys.contains(key)), "{keys:?}");
    assert!(keys.contains(&"reply-2"), "{keys:?}");
    assert_eq!(open_count(&rows), 2, "the thread and #9");
}

#[test]
fn a_task_whose_thread_is_not_among_the_rows_stays_a_row_of_its_own() {
    let mut rows = rows();
    let tasks = [task(5, Word::InProgress, 400, Some("reply-99"))];
    arrange(&mut rows, &[], &[], &tasks, 1_000, 3);
    assert!(rows.iter().all(|row| row.tasks.is_empty() && !row.in_topic));
}

/// The lead names the reply it is at: a reply inside a thread is the thread's, not a thread of its
/// own, so the task is a chip of the real thread.
#[test]
fn a_task_names_the_root_of_the_thread_of_the_reply_it_is_given() {
    use wsx_core::task::store::ChatDir;
    use wsx_core::task::view::topic_root;
    let log = [
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which?", "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "text": "#3 and #4.", "thread": "reply-2" }),
        json!({ "unix_ms": 140, "kind": "message", "id": 5, "from": "owner", "text": "about the task", "thread": "task-3" }),
    ];
    let tmp = tempfile::tempdir().unwrap();
    let text: String = log.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(tmp.path().join("log.jsonl"), text).unwrap();
    let dir = ChatDir {
        project_id: "p".into(),
        path: tmp.path().to_path_buf(),
        chat: "demo".into(),
    };
    let root = |key| topic_root(&dir, key).map_err(|error| error.to_string());
    assert_eq!(
        root("reply-4").unwrap(),
        "reply-2",
        "a reply inside the thread"
    );
    assert_eq!(
        root("message-3").unwrap(),
        "reply-2",
        "an owner message inside it"
    );
    assert_eq!(root("reply-2").unwrap(), "reply-2", "the root itself");
    assert_eq!(
        root("message-1").unwrap(),
        "message-1",
        "a message that roots one"
    );
    assert!(root("reply-9").unwrap_err().contains("not in this chat"));
    assert!(root("message-5").unwrap_err().contains("task #3"));
    assert!(root("task-3").is_err());
}

/// A chat whose log is `log`, one JSON line each.
fn chat_of(log: &[serde_json::Value]) -> (tempfile::TempDir, wsx_core::task::store::ChatDir) {
    let tmp = tempfile::tempdir().unwrap();
    let text: String = log.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(tmp.path().join("log.jsonl"), text).unwrap();
    let dir = wsx_core::task::store::ChatDir {
        project_id: "p".into(),
        path: tmp.path().to_path_buf(),
        chat: "demo".into(),
    };
    (tmp, dir)
}

#[test]
fn a_task_without_a_thread_belongs_to_where_the_turns_owner_message_is() {
    use wsx_core::task::view::default_topic;
    let base = vec![
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "fix it", "thread": "reply-2" }),
        json!({ "unix_ms": 125, "kind": "message", "id": 4, "from": "owner", "text": "and the docs", "thread": "reply-2" }),
        json!({ "unix_ms": 126, "kind": "message", "id": 5, "from": "owner", "text": "unrelated" }),
    ];
    let with = |tail: &[serde_json::Value]| {
        let mut log = base.clone();
        log.extend_from_slice(tail);
        chat_of(&log)
    };
    // ^ One owner message in a thread: that thread's root.
    let (_keep, dir) = with(&[json!({ "unix_ms": 130, "kind": "delivered", "ids": [3] })]);
    assert_eq!(default_topic(&dir).unwrap().as_deref(), Some("reply-2"));
    // ^ Two messages of one thread are one place; a main chat message roots its own.
    let (_keep, dir) = with(&[json!({ "unix_ms": 130, "kind": "delivered", "ids": [3, 4] })]);
    assert_eq!(default_topic(&dir).unwrap().as_deref(), Some("reply-2"));
    let (_keep, dir) = with(&[json!({ "unix_ms": 130, "kind": "delivered", "ids": [5] })]);
    assert_eq!(default_topic(&dir).unwrap().as_deref(), Some("message-5"));
    // ^ Two places: refused until the lead names one.
    let (_keep, dir) = with(&[json!({ "unix_ms": 130, "kind": "delivered", "ids": [3, 5] })]);
    let refused = default_topic(&dir).unwrap_err().to_string();
    assert!(
        refused.contains("reply-2, message-5") && refused.contains("--thread"),
        "{refused}"
    );
    // ^ No turn runs (the lead's reply ended it), or the turn has only events: no topic.
    let (_keep, dir) = with(&[
        json!({ "unix_ms": 130, "kind": "delivered", "ids": [3] }),
        json!({ "unix_ms": 140, "kind": "reply", "id": 6, "answers": [3], "text": "ok", "thread": "reply-2" }),
    ]);
    assert_eq!(default_topic(&dir).unwrap(), None);
}
