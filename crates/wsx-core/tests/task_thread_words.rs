//! A task thread that is the owner's turn says in its own line what to do, and under it which
//! task it is, so the Threads list needs no tap to tell them apart (`needs::rows`,
//! `thread::arrange`, `thread::set_life`). ref: docs/design/thread-row-words/README.md

use serde_json::json;
use wsx_core::task::chat::{chat_rows, ChatRow, Names};
use wsx_core::task::chat_host::ChatEntry;
use wsx_core::task::needs::{Ask, AskKind, TaskThread, Word};
use wsx_core::task::thread::{arrange, listed, ThreadState};

const TASK: u32 = 7;

fn item(id: &str, since: u64, check: &str) -> Ask {
    Ask {
        chat: "demo".into(),
        kind: AskKind::Check,
        task: Some(TASK),
        thread: format!("task-{TASK}"),
        title: "Row layout".into(),
        line: check.into(),
        since_unix_ms: since,
        id: Some(id.into()),
        ..Ask::default()
    }
}

fn ask(kind: AskKind, line: &str) -> Ask {
    Ask {
        kind,
        line: line.into(),
        since_unix_ms: 50,
        ..item("a1", 50, "")
    }
}

/// The chat's Threads row of task 7, arranged with `asks` as `Attention` hands them over.
fn root(asks: &[Ask], word: Word) -> ChatRow {
    let log: Vec<ChatEntry> = [
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "events",
        "text": "#7 ready", "short": [{ "task": TASK, "text": "#7 ready" }] }),
    ]
    .iter()
    .map(|line| serde_json::from_value(line.clone()).unwrap())
    .collect();
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let mut chat = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    let task = TaskThread {
        id: TASK,
        title: "Row layout".into(),
        word,
        since_unix_ms: 100,
        ended: None,
    };
    arrange(&mut chat, asks, &[], &[task], 200, 3);
    listed(&chat)
        .into_iter()
        .find(|row| row.key == "task-7")
        .cloned()
        .expect("the task is listed")
}

#[test]
fn open_items_are_the_line_and_the_task_is_under_it() {
    let one = [item("c1", 90, "**The row** is one block.\nSecond line.")];
    let three = [
        item("c1", 90, "The row is one block"),
        item("c2", 91, "The bar stays"),
        item("c3", 92, "Dark mode"),
    ];
    for (asks, line) in [
        (&one[..], "#7: check The row is one block."),
        (&three[..], "#7: check The row is one block · +2 more"),
    ] {
        let row = root(asks, Word::YourTurn);
        // ^ A row the list draws: its text is the title, its `last` the line under it.
        assert_eq!(row.text, line, "{asks:?}");
        assert_eq!(row.thread_state, Some(ThreadState::YourTurn));
        let last = row.last.expect("the task's name");
        assert_eq!((last.who, last.line.as_str()), (None, "#7 Row layout"));
        assert_eq!(last.unix_ms, 90);
    }
}

#[test]
fn a_question_keeps_its_words_and_the_task_is_named_under_them() {
    let question = ask(AskKind::Question, "#7: pick a layout");
    let row = root(&[question], Word::YourTurn);
    assert_eq!(row.text, "#7: pick a layout");
    assert_eq!(row.last.map(|last| last.line), Some("#7 Row layout".into()));
}

#[test]
fn a_task_that_is_not_your_turn_keeps_its_state_word() {
    let row = root(&[], Word::InProgress);
    assert_eq!(row.thread_state, Some(ThreadState::LeadWorking));
    assert_eq!(row.word, Some(Word::InProgress));
    assert!(row.turn.is_none());
    assert!(!row.text.contains("Check"), "{}", row.text);
    assert!(row.last.is_none());
}
