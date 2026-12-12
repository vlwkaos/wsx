//! A task thread is two lines in the Threads list: what it is about (`#<n> <title>`, the row's
//! `quote`) and where it stands (`last`): the owner's turn says what to do, so no tap is needed
//! to tell the threads apart (`needs::rows`, `thread::arrange`). ref: docs/design/thread-row-words/README.md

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

/// The two lines a list draws: the title and the words under it.
fn lines(row: &ChatRow) -> (String, Option<String>) {
    let title = row.quote.as_deref().unwrap_or(&row.text).to_string();
    (title, row.last.as_ref().map(|last| last.line.clone()))
}

#[test]
fn open_items_say_their_count_and_the_first_under_the_task() {
    let one = [item("c1", 90, "**The row** is one block.\nSecond line.")];
    let three = [
        item("c1", 90, "The row is one block"),
        item("c2", 91, "The bar stays"),
        item("c3", 92, "Dark mode"),
    ];
    for (asks, second) in [
        (&one[..], "Check 1: The row is one block."),
        (&three[..], "Check 3: The row is one block"),
    ] {
        let row = root(asks, Word::YourTurn);
        assert_eq!(row.thread_state, Some(ThreadState::YourTurn));
        assert_eq!(
            lines(&row),
            ("#7 Row layout".into(), Some(second.into())),
            "{asks:?}"
        );
        // ^ The age under it is the item's wait.
        assert_eq!(
            row.last.map(|last| (last.who, last.unix_ms)),
            Some((None, 90))
        );
    }
}

#[test]
fn a_question_is_the_second_line_and_the_task_the_first() {
    let question = ask(AskKind::Question, "#7: pick a layout");
    let row = root(&[question], Word::YourTurn);
    assert_eq!(
        lines(&row),
        ("#7 Row layout".into(), Some("pick a layout".into()))
    );
}

#[test]
fn a_task_that_is_not_your_turn_is_named_and_stands_at_its_state() {
    let row = root(&[], Word::InProgress);
    assert_eq!(row.thread_state, Some(ThreadState::LeadWorking));
    assert_eq!(row.word, Some(Word::InProgress));
    assert!(row.turn.is_none());
    // ^ No message after its root: the list draws the state word under the name.
    assert_eq!(lines(&row), ("#7 Row layout".into(), None));
}
