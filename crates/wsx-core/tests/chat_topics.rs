//! A task is data inside the topic thread it was made for (`TaskRecord::topic`): a chip of that
//! thread, never a row of the Threads list. The thread's `tasks` run the owner's turn first, then
//! working, then the rest newest first, and the thread stands at its most urgent task. The topic of
//! a new task is decided in one place (`view::topic_of_turn`) and, with no owner message at all, by
//! the lead's reply that announces it (`chat::announcing`). ref: docs/tasks.md "Chat host"

use serde_json::json;
use wsx_core::task::chat::{announcing, chat_rows, ChatRow, Names};
use wsx_core::task::chat_host::{ChatEntry, ChatEvent, Thread};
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

fn task(id: u32, word: Word, since: u64, topic: Thread) -> TaskThread {
    TaskThread {
        id,
        title: format!("Task {id}"),
        word,
        since_unix_ms: since,
        ended: None,
        topic,
    }
}

#[test]
fn a_threads_tasks_are_its_chips_in_the_order_of_what_needs_the_owner() {
    let mut rows = rows();
    let topic = Thread::Reply(2);
    let tasks = [
        task(4, Word::Live, 500, topic),
        task(5, Word::InProgress, 400, topic),
        task(6, Word::Stopped, 100, topic),
        task(7, Word::Live, 600, topic),
        task(8, Word::Closed, 700, topic),
        task(9, Word::InProgress, 300, Thread::Message(1)),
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
    // ^ The Threads list holds the two topics and no row of a task.
    let keys: Vec<&str> = listed(&rows).iter().map(|row| row.key.as_str()).collect();
    assert!(
        keys.contains(&"reply-2") && keys.contains(&"message-1"),
        "{keys:?}"
    );
    assert!(keys.iter().all(|key| !key.starts_with("task-")), "{keys:?}");
    assert_eq!(
        open_count(&rows),
        2,
        "the two threads that have an open task"
    );
}

#[test]
fn a_task_whose_topic_is_not_among_the_rows_has_no_chip_and_no_row() {
    let mut rows = rows();
    let tasks = [task(5, Word::InProgress, 400, Thread::Reply(99))];
    arrange(&mut rows, &[], &[], &tasks, 1_000, 3);
    assert!(rows.iter().all(|row| row.tasks.is_empty()));
    assert!(listed(&rows)
        .iter()
        .all(|row| !row.key.starts_with("task-")));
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
    let reply = |id| Thread::Reply(id);
    assert_eq!(
        root("reply-4").unwrap(),
        reply(2),
        "a reply inside the thread"
    );
    assert_eq!(
        root("message-3").unwrap(),
        reply(2),
        "an owner message inside it"
    );
    assert_eq!(root("reply-2").unwrap(), reply(2), "the root itself");
    assert_eq!(
        root("message-1").unwrap(),
        Thread::Message(1),
        "a message that roots one"
    );
    assert!(root("reply-9").unwrap_err().contains("not in this chat"));
    assert!(root("task-3").is_err(), "a task is no thread");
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
    assert_eq!(default_topic(&dir).unwrap(), Some(Thread::Reply(2)));
    // ^ Two messages of one thread are one place; a main chat message roots its own.
    let (_keep, dir) = with(&[json!({ "unix_ms": 130, "kind": "delivered", "ids": [3, 4] })]);
    assert_eq!(default_topic(&dir).unwrap(), Some(Thread::Reply(2)));
    let (_keep, dir) = with(&[json!({ "unix_ms": 130, "kind": "delivered", "ids": [5] })]);
    assert_eq!(default_topic(&dir).unwrap(), Some(Thread::Message(5)));
    // ^ Two places: refused until the lead names one.
    let (_keep, dir) = with(&[json!({ "unix_ms": 130, "kind": "delivered", "ids": [3, 5] })]);
    let refused = default_topic(&dir).unwrap_err().to_string();
    assert!(
        refused.contains("reply-2, message-5") && refused.contains("--thread"),
        "{refused}"
    );
    // ^ No turn runs (the lead's reply ended it): no topic yet.
    let (_keep, dir) = with(&[
        json!({ "unix_ms": 130, "kind": "delivered", "ids": [3] }),
        json!({ "unix_ms": 140, "kind": "reply", "id": 6, "answers": [3], "text": "ok", "thread": "reply-2" }),
    ]);
    assert_eq!(default_topic(&dir).unwrap(), None);
}

/// A task the owner makes by hand has no lead's turn: it goes where the owner wrote newest, so its
/// ask has a thread to stand in (`view::home_topic`); with no owner message there is none yet.
#[test]
fn a_task_the_owner_makes_by_hand_goes_where_the_owner_wrote_newest() {
    use wsx_core::task::view::home_topic;
    let log = |lines: &[serde_json::Value]| {
        let (keep, dir) = chat_of(lines);
        let log = dir.read_log().unwrap();
        drop(keep);
        log
    };
    let main = log(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
    ]);
    assert_eq!(home_topic(&main), Some(Thread::Message(1)));
    let in_thread = log(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "fix it", "thread": "reply-2" }),
    ]);
    assert_eq!(home_topic(&in_thread), Some(Thread::Reply(2)));
    assert_eq!(home_topic(&[]), None);
}

/// A turn with no owner message files its task by its events, or leaves it to the reply that
/// announces it: events of one task are that task's topic; another chat's message, or events of
/// several tasks, name none, and the reply that names `#<n>` roots the topic.
#[test]
fn a_task_of_a_turn_with_no_owner_message_is_filed_by_its_events_or_its_announcing_reply() {
    use wsx_core::task::view::topic_of_turn;
    let log = |lines: &[serde_json::Value]| -> Vec<ChatEntry> {
        lines
            .iter()
            .map(|line| serde_json::from_value(line.clone()).unwrap())
            .collect()
    };
    let topic_of = |task: u32| (task == 7).then_some(Thread::Reply(40));
    let event = |id: u64, task: u32| json!({ "unix_ms": 100 + id, "kind": "message", "id": id, "from": "events", "text": "x", "short": [{ "task": task, "text": "x" }] });
    let delivered = |ids: &[u64]| json!({ "unix_ms": 200, "kind": "delivered", "ids": ids });
    // ^ Events of task 7 only: its topic.
    let one = log(&[event(1, 7), event(2, 7), delivered(&[1, 2])]);
    assert_eq!(
        topic_of_turn(&one, topic_of).unwrap(),
        Some(Thread::Reply(40))
    );
    // ^ Events of two tasks, or another chat's message: none; the announcing reply decides.
    let two = log(&[event(1, 7), event(2, 8), delivered(&[1, 2])]);
    assert_eq!(topic_of_turn(&two, topic_of).unwrap(), None);
    let peer = log(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "chat:ir", "text": "from ir" }),
        delivered(&[1]),
    ]);
    assert_eq!(topic_of_turn(&peer, topic_of).unwrap(), None);

    let replies: Vec<ChatEvent> = [
        json!({ "kind": "reply", "id": 10, "answers": [1], "text": "Looking." }),
        json!({ "kind": "reply", "id": 11, "answers": [1], "text": "Started #9 for it.", "thread": "reply-3" }),
        json!({ "kind": "reply", "id": 12, "answers": [2], "text": "", "see": 11 }),
    ]
    .into_iter()
    .map(|line| serde_json::from_value(line).unwrap())
    .collect();
    let all: Vec<&ChatEvent> = replies.iter().collect();
    // ^ The reply that names `#9` roots it, in the thread it is in; `#90` is not `#9`.
    assert_eq!(
        announcing(9, &all, |_| false, false),
        Some(Thread::Reply(3))
    );
    assert_eq!(announcing(90, &all, |_| false, false), None);
    // ^ Else the reply that answers an event of it; else, for a task made in this turn, the first.
    assert_eq!(
        announcing(5, &all, |id| id == 1, false),
        Some(Thread::Reply(10))
    );
    assert_eq!(
        announcing(5, &all, |_| false, true),
        Some(Thread::Reply(10))
    );
    assert_eq!(announcing(5, &all, |_| false, false), None);
}
