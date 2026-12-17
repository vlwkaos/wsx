//! The lead's usage limit as the chats draw it: what waits for the lead and where, who wrote a
//! stand-in's reply, and which stand-in replies the lead has since answered. All derived from the
//! log by wsx-core; the clients only draw. ref: docs/design/stand-in-mark/README.md

use serde_json::json;
use wsx_core::task::chat::{chat_rows, limit_line, paused_until, waiting_ids, ChatRow, Names};
use wsx_core::task::chat_host::{ChatEntry, Thread};
use wsx_core::task::compose::compose_reply;
use wsx_core::task::thread::{replying, MessageState, ThreadState};

const NAMES: Names = Names { own: "Rowan" };

fn entries(lines: &[serde_json::Value]) -> Vec<ChatEntry> {
    lines
        .iter()
        .map(|line| serde_json::from_value(line.clone()).unwrap())
        .collect()
}

fn rows(log: &[ChatEntry]) -> Vec<ChatRow> {
    let refs: Vec<&ChatEntry> = log.iter().collect();
    chat_rows(&refs, &[], &[], &waiting_ids(log), &NAMES)
}

fn row<'a>(rows: &'a [ChatRow], key: &str) -> &'a ChatRow {
    rows.iter()
        .find(|row| row.key == key)
        .unwrap_or_else(|| panic!("no row {key}: {rows:#?}"))
}

/// A main-chat message and a thread's (the thread `reply-1`), the limit, a stand-in's reply to
/// the thread's (the model only on the run's last entry), and a message after it.
fn limited() -> Vec<serde_json::Value> {
    vec![
        json!({ "unix_ms": 100, "kind": "reply", "id": 1, "answers": [], "text": "Deploy is queued." }),
        json!({ "unix_ms": 110, "kind": "limit", "until": "14:00", "agent": "claude", "stand_in": true }),
        json!({ "unix_ms": 120, "kind": "message", "id": 2, "from": "owner", "text": "any news?", "quote": 1, "thread": "reply-1" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 3, "answers": [2], "text": "Not known.", "thread": "reply-1", "provisional": "Lfm" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [5], "text": "Wait.", "provisional": "Lfm", "usage": { "model": "lfm3-1.7b" } }),
        json!({ "unix_ms": 140, "kind": "message", "id": 5, "from": "owner", "text": "which model?" }),
    ]
}

#[test]
fn a_message_written_under_the_limit_is_held_in_its_place_until_the_lead_answers() {
    let mut lines = limited();
    let log = entries(&lines);
    let shown = rows(&log);
    // ^ Held in the main chat and in the thread, in the order written; a stand-in answer changes nothing.
    for key in ["message-2", "message-5"] {
        assert_eq!(row(&shown, key).message_state, Some(MessageState::Held));
        assert!(!row(&shown, key).queued);
    }
    assert_eq!(row(&shown, "reply-1").thread_state, Some(ThreadState::Held));
    assert!(waiting_ids(&log).is_empty());
    // ^ The main chat names the held thread; its own held message is marked where it is.
    let words = replying(&shown).expect("the held thread is named");
    assert_eq!((words.thread.as_str(), words.held), ("reply-1", true));
    assert_eq!(
        limit_line(&log, "Rowan").as_deref(),
        Some("Claude is limited until 14:00 \u{b7} a local stand-in answers meanwhile")
    );

    // ^ The limit lifts: the held messages wait for the lead's turn, which marks them read.
    lines.push(json!({ "unix_ms": 150, "kind": "limit", "agent": "claude" }));
    let log = entries(&lines);
    let shown = rows(&log);
    assert_eq!(
        row(&shown, "message-2").message_state,
        Some(MessageState::Waiting)
    );
    assert_eq!(limit_line(&log, "Rowan"), None);
    assert!(replying(&shown).is_none());
    assert_eq!(row(&shown, "limit-150").text, "Claude is back");
    assert_eq!(
        row(&shown, "limit-110").text,
        "Claude is limited until 14:00 \u{b7} a local stand-in answers meanwhile"
    );
    // ^ A lead's reply with usage ends a limit whose lifting was never logged.
    lines.pop();
    lines.push(json!({ "unix_ms": 160, "kind": "reply", "id": 6, "answers": [2, 5], "text": "Both.", "usage": {} }));
    let shown = rows(&entries(&lines));
    assert_eq!(
        row(&shown, "message-5").message_state,
        Some(MessageState::Answered)
    );
}

#[test]
fn a_limit_with_no_stand_in_says_its_cause_once_in_the_note_and_keeps_the_rest_short() {
    let log = entries(&[
        json!({ "unix_ms": 110, "kind": "limit", "until": "10:30", "agent": "claude", "why": "the local model does not answer at http://127.0.0.1:8090" }),
        json!({ "unix_ms": 120, "kind": "message", "id": 2, "from": "owner", "text": "any news?" }),
    ]);
    // ^ The headline's time is a time and nothing else; the line over the composer says only that none answers.
    assert_eq!(paused_until(&log).as_deref(), Some("10:30"));
    assert_eq!(
        limit_line(&log, "Rowan").as_deref(),
        Some("Claude is limited until 10:30 \u{b7} no stand-in answers")
    );
    // ^ The cause is in the log's note, which wraps.
    assert_eq!(
        row(&rows(&log), "limit-110").text,
        "Claude is limited until 10:30 \u{b7} no stand-in answers: the local model does not answer at http://127.0.0.1:8090"
    );
    // ^ An entry without a cause (written before it existed) still says no stand-in answers.
    let older = entries(&[json!({ "unix_ms": 110, "kind": "limit", "until": "10:30" })]);
    assert_eq!(
        row(&rows(&older), "limit-110").text,
        "Rowan is limited until 10:30 \u{b7} no stand-in answers"
    );
}

#[test]
fn a_limit_saved_with_its_cause_in_until_reads_as_a_time_and_a_cause() {
    // ^ The raw JSON an older wsx wrote: the cause sits in brackets after the time.
    let log = entries(&[
        json!({ "unix_ms": 110, "kind": "limit", "until": "01:30 (no stand-in answers; the local model does not answer at http://127.0.0.1:8090: the key file is missing or empty)", "agent": "claude" }),
    ]);
    assert_eq!(paused_until(&log).as_deref(), Some("01:30"));
    assert_eq!(
        limit_line(&log, "Rowan").as_deref(),
        Some("Claude is limited until 01:30 \u{b7} no stand-in answers")
    );
    assert_eq!(
        row(&rows(&log), "limit-110").text,
        "Claude is limited until 01:30 \u{b7} no stand-in answers: the local model does not answer at http://127.0.0.1:8090: the key file is missing or empty"
    );
    // ^ The repeated-stop row's "next try" is the time too.
    let stops = entries(&[
        json!({ "unix_ms": 100, "kind": "stopped", "reason": "limit" }),
        json!({ "unix_ms": 110, "kind": "stopped", "reason": "limit" }),
        json!({ "unix_ms": 120, "kind": "limit", "until": "01:30 (no stand-in answers; down)", "agent": "claude" }),
    ]);
    let folded = rows(&stops);
    assert!(
        folded
            .iter()
            .any(|row| row.text.ends_with("next try 01:30")),
        "{:?}",
        folded.iter().map(|row| &row.text).collect::<Vec<_>>()
    );
}

#[test]
fn a_stand_in_reply_is_named_by_its_stored_model_and_folds_under_the_leads_answer() {
    let mut lines = limited();
    let shown = rows(&entries(&lines));
    // ^ The run's first entry has no usage: it takes the model of the run's last.
    for key in ["reply-3", "reply-4"] {
        let reply = row(&shown, key);
        assert_eq!(reply.name.as_deref(), Some("Stand-in \u{b7} lfm3-1.7b"));
        assert_eq!(reply.superseded_by, None);
    }
    lines.push(json!({ "unix_ms": 160, "kind": "limit" }));
    lines.push(json!({ "unix_ms": 170, "kind": "reply", "id": 6, "answers": [2], "text": "Not yet.", "thread": "reply-1", "usage": {} }));
    let shown = rows(&entries(&lines));
    assert_eq!(row(&shown, "reply-3").superseded_by, Some(6));
    // ^ The main chat's stand-in reply waits for the lead's answer to its own message.
    assert_eq!(row(&shown, "reply-4").superseded_by, None);
}

#[test]
fn one_stand_in_reply_answers_each_held_message_in_its_place() {
    let log = entries(&limited()[..2]);
    let log: Vec<ChatEntry> = log
        .into_iter()
        .chain(entries(&[
            json!({ "unix_ms": 120, "kind": "message", "id": 2, "from": "owner", "text": "any news?", "thread": "reply-1" }),
            json!({ "unix_ms": 140, "kind": "message", "id": 5, "from": "owner", "text": "which model?" }),
            json!({ "unix_ms": 150, "kind": "message", "id": 6, "from": "owner", "text": "and today?" }),
        ]))
        .collect();
    let mut next = 6;
    let mut next_id = || {
        next += 1;
        next
    };
    // ^ Marked, as the call asks: one entry per place, each answering its own messages.
    let marked = "> message 2\nNot known.\n> message 5\n> message 6\nA small local model.";
    let (written, notes) = compose_reply(marked, &[2, 5, 6], &log, |_| None, &mut next_id);
    assert!(notes.is_empty(), "{notes:?}");
    let places: Vec<(Option<Thread>, Vec<u64>)> = written
        .iter()
        .map(|entry| match entry {
            wsx_core::task::chat_host::ChatEvent::Reply {
                thread, answers, ..
            } => (*thread, answers.clone()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        places,
        [(Some(Thread::Reply(1)), vec![2]), (None, vec![5, 6])]
    );
    // ^ Unmarked, the one text is in one place and the other holds a pointer: never a copy.
    let (written, _) = compose_reply(
        "A small local model.",
        &[2, 5, 6],
        &log,
        |_| None,
        &mut next_id,
    );
    let texts = written
        .iter()
        .filter(|entry| {
            matches!(entry, wsx_core::task::chat_host::ChatEvent::Reply { text, .. } if !text.is_empty())
        })
        .count();
    assert_eq!((written.len(), texts), (2, 1));
}
