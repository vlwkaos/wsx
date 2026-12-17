//! The Threads list is made from the chat's whole log: a thread whose entries are all older than
//! the newest window (`CHAT_ENTRIES`) is listed, a task of an old thread is its chip, and a read of
//! the log takes only what was appended. ref: docs/tasks.md "Log window"

use std::io::Write;

use serde_json::{json, Value};
use wsx_core::task::chat::{page, ChatRow, Names, Window};
use wsx_core::task::chat_host::Thread;
use wsx_core::task::needs::{TaskThread, Word};
use wsx_core::task::store::ChatDir;
use wsx_core::task::thread::{arrange, listed, ThreadLife};

const DAY: u64 = 86_400_000;

/// A thread on the reply 2 (owner 1 asked, the lead answered 2, the owner went on in it, the
/// lead answered 4, the owner read it), then 250 messages of the main chat after it: more than the 256 KB a read of
/// the newest part starts with, so the log it reads does not hold the thread.
fn log() -> Vec<Value> {
    let mut lines = vec![
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "delivered", "ids": [1] }),
        json!({ "unix_ms": 120, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 130, "kind": "message", "id": 3, "from": "owner", "text": "which ones?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 140, "kind": "reply", "id": 4, "answers": [3], "text": "#3 and #4.", "thread": "reply-2" }),
        json!({ "unix_ms": 150, "kind": "thread_read", "key": "reply-2" }),
        json!({ "unix_ms": 160, "kind": "reply", "id": 5, "answers": [], "text": "A root with no replies." }),
    ];
    for id in 10..260u64 {
        lines.push(json!({ "unix_ms": 1_000 + id, "kind": "message", "id": id, "from": "owner", "text": format!("filler {id} {}", "x".repeat(1_200)) }));
    }
    lines
}

fn write(dir: &ChatDir, lines: &[Value]) {
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(dir.path.join("log.jsonl"), text).unwrap();
}

fn chat() -> (tempfile::TempDir, ChatDir) {
    let tmp = tempfile::tempdir().unwrap();
    let dir = ChatDir {
        project_id: "p".into(),
        path: tmp.path().to_path_buf(),
        chat: "demo".into(),
    };
    write(&dir, &log());
    (tmp, dir)
}

fn rows(dir: &ChatDir, window: &Window, tasks: &[TaskThread]) -> Vec<ChatRow> {
    let mut rows = page(dir, window, &Names { own: "Atlas" }, &[], 10 * DAY, |_| {})
        .unwrap()
        .rows;
    arrange(&mut rows, &[], &[], tasks, 10 * DAY, 3);
    rows
}

fn keys(rows: &[ChatRow]) -> Vec<&str> {
    listed(rows).iter().map(|row| row.key.as_str()).collect()
}

#[test]
fn a_thread_older_than_the_newest_window_is_listed() {
    let (_tmp, dir) = chat();
    // ^ The window the chat shows holds none of the thread: that read cannot list it.
    assert!(keys(&rows(&dir, &Window::Tail, &[])).is_empty());
    let all = rows(&dir, &Window::Threads(&[]), &[]);
    assert_eq!(keys(&all), ["reply-2"]);
    let root = all.iter().find(|row| row.key == "reply-2").unwrap();
    assert_eq!(
        root.text, "Two tasks run.",
        "a reply with a stored root: its own words"
    );
    assert_eq!(root.life, Some(ThreadLife::Past), "ten days of quiet");
    assert!(!root.unread, "its read mark is older than the window too");
    let last = root.last.as_ref().unwrap();
    assert_eq!((last.unix_ms, last.line.as_str()), (140, "#3 and #4."));
    assert_eq!(
        all.iter()
            .filter(|row| row.thread.as_deref() == Some("reply-2"))
            .count(),
        2,
        "both of its entries, in order"
    );
}

#[test]
fn a_task_of_an_old_thread_is_its_chip() {
    let (_tmp, dir) = chat();
    let task = TaskThread {
        id: 9,
        title: "Nine".into(),
        word: Word::InProgress,
        since_unix_ms: 9 * DAY,
        ended: None,
        topic: Thread::Reply(5),
    };
    // ^ Reply 5 has no reply in its thread: it is a row only when the read names it.
    let without = rows(&dir, &Window::Threads(&[]), std::slice::from_ref(&task));
    assert!(without.iter().all(|row| row.tasks.is_empty()));
    let with = rows(&dir, &Window::Threads(&[5]), std::slice::from_ref(&task));
    let root = with.iter().find(|row| row.key == "reply-5").unwrap();
    assert_eq!(
        root.tasks.iter().map(|chip| chip.id).collect::<Vec<_>>(),
        [9]
    );
    assert!(keys(&with).iter().all(|key| !key.starts_with("task-")));
    assert!(keys(&with).contains(&"reply-5"));
}

#[test]
fn a_read_after_an_append_sees_what_was_appended() {
    let (_tmp, dir) = chat();
    assert_eq!(
        rows(&dir, &Window::Threads(&[]), &[])
            .iter()
            .filter(|row| row.thread.is_some())
            .count(),
        2
    );
    let more = json!({ "unix_ms": 9 * DAY, "kind": "reply", "id": 300, "answers": [], "text": "More.", "thread": "reply-2" });
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(dir.path.join("log.jsonl"))
        .unwrap();
    writeln!(file, "{more}").unwrap();
    drop(file);
    let all = rows(&dir, &Window::Threads(&[]), &[]);
    let root = all.iter().find(|row| row.key == "reply-2").unwrap();
    assert_eq!(root.last.as_ref().unwrap().line, "More.");
    assert!(root.unread, "a lead's word after the read mark");
    // ^ A log rewritten from its start is read again from it.
    write(&dir, &log()[..4]);
    let all = rows(&dir, &Window::Threads(&[]), &[]);
    assert_eq!(all.iter().filter(|row| row.thread.is_some()).count(), 1);
}
