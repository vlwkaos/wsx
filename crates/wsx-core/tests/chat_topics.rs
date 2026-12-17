//! A task made for a thread (`TaskRecord::topic`) is a chip of that thread, not a row of the Threads
//! list: the thread's `tasks` run the owner's turn first, then working, then the rest newest first, and
//! the thread stands at its most urgent task. A topic that is not among the rows leaves its tasks as
//! rows of their own. ref: docs/tasks.md "Chat host"

use serde_json::json;
use wsx_core::task::chat::{chat_rows, ChatRow, Names};
use wsx_core::task::chat_host::ChatEntry;
use wsx_core::task::needs::{TaskThread, Word};
use wsx_core::task::thread::{arrange, listed, open_count, ThreadState};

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
