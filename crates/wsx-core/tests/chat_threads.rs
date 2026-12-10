//! Threads are a view over the chat's rows (`thread::place`, run by `chat_rows`): a reply opens
//! a thread on the row it answers, a row that asks the owner is a thread from the start, and a
//! task's event lines fold into one row. ref: docs/design/task-threads.md "Threads"

use serde_json::json;
use std::collections::HashSet;
use wsx_core::task::chat::{
    chat_rows, paused_until, waiting_task, ChatRow, Names, OpenAsk, RowKind,
};
use wsx_core::task::chat_host::{answering, take_thread, written_in, Answers, ChatEntry};
use wsx_core::task::checks::CheckItem;
use wsx_core::task::needs::{Ask, AskKind};
use wsx_core::task::thread::{
    bars, group_checks, in_main, listed, mark_unread, open_count, open_now, preview, read_since,
    reading, rows_of, MessageState, ThreadState,
};

#[test]
fn a_reply_an_ask_and_a_task_place_rows_in_threads() {
    let log: Vec<ChatEntry> = [
        // ^ a: the owner writes in the thread of the lead's answer; the lead's reply follows it.
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "to": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "> Two tasks run.\n\nwhich ones?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "to": [3], "text": "#3 and #4." }),
        // ^ t: three event lines of #3 between them.
        json!({ "unix_ms": 140, "kind": "message", "id": 5, "from": "events", "text": "#3 started", "short": [{ "task": 3, "text": "#3 started" }] }),
        json!({ "unix_ms": 150, "kind": "message", "id": 6, "from": "events", "text": "#3 ready", "short": [{ "task": 3, "text": "#3 ready" }] }),
        // ^ c: the lead's question about #3 after its events is in #3's thread; the owner answers
        // there, the lead asks again in it, and an unquoted message stays in the main chat.
        json!({ "unix_ms": 160, "kind": "reply", "id": 7, "to": [6], "asks": true, "text": "Land #3?" }),
        json!({ "unix_ms": 170, "kind": "message", "id": 8, "from": "owner", "text": "> Land #3?\n\nafter the check", "quote": 7 }),
        json!({ "unix_ms": 180, "kind": "reply", "id": 9, "to": [8], "asks": true, "text": "Which check?" }),
        json!({ "unix_ms": 185, "kind": "message", "id": 13, "from": "owner", "text": "and the docs?" }),
        // ^ A quote of a main-chat reply written in the main chat stays there, as its answer does.
        json!({ "unix_ms": 186, "kind": "message", "id": 16, "from": "owner", "text": "> #3 and #4.\n\nok", "quote": 4 }),
        json!({ "unix_ms": 187, "kind": "message", "id": 17, "from": "owner", "text": "> status?\n\nagain", "quote": 1 }),
        json!({ "unix_ms": 188, "kind": "reply", "id": 18, "to": [17], "text": "Same." }),
        json!({ "unix_ms": 190, "kind": "message", "id": 10, "from": "events", "text": "#3 landed", "short": [{ "task": 3, "text": "#3 landed" }] }),
        // ^ a To check item's reply is in the item's thread.
        json!({ "unix_ms": 200, "kind": "message", "id": 11, "from": "owner", "text": "> c4 the menu\n\nlooks off", "check": "c4" }),
        json!({ "unix_ms": 210, "kind": "message", "id": 12, "from": "events", "text": "#5 started", "short": [{ "task": 5, "text": "#5 started" }] }),
        // ^ A check-in about one task, and the lead's reply to it, are in that task's thread.
        json!({ "unix_ms": 220, "kind": "message", "id": 14, "from": "events", "text": "check-in: demo #5: look at the memory; add to #5 when free", "short": [{ "text": "check-in: demo #5: look at the memory" }] }),
        json!({ "unix_ms": 230, "kind": "reply", "id": 15, "to": [14], "text": "Still 10 GiB free.", "quiet": true }),
    ]
    .iter()
    .map(|line| serde_json::from_value(line.clone()).unwrap())
    .collect();
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let asks = [OpenAsk {
        id: 9,
        unix_ms: 180,
        quote: "Which check?".into(),
        text: "Which check?".into(),
    }];
    let mut rows = chat_rows(&refs, &[], &asks, &[], &Names { own: "Atlas" });
    group_checks(&mut rows, &[]);
    let thread = |key: &str| {
        rows.iter()
            .find(|row| row.key == key)
            .unwrap()
            .thread
            .as_deref()
    };
    assert_eq!(thread("message-3"), Some("reply-2"), "{rows:#?}");
    assert_eq!(thread("reply-4"), Some("reply-2"));
    for key in ["reply-7", "message-8", "reply-9"] {
        assert_eq!(thread(key), Some("task-3"), "{key}");
    }
    assert_eq!(thread("message-13"), None);
    // ^ message-16 quotes a row of a thread, so it was written there.
    assert_eq!(thread("message-16"), Some("reply-2"));
    assert_eq!((thread("message-17"), thread("reply-18")), (None, None));
    assert_eq!(thread("reply-15"), Some("task-5"));
    assert_eq!(thread("message-11"), Some("check-c4"));
    // ^ wsx's own lines have no row: a task's card is made from its asks and threads.
    assert!(rows
        .iter()
        .all(|row| row.kind != RowKind::Line || row.task.is_some()));
    assert!(rows.iter().all(|row| !row.key.starts_with("message-14")));
    // ^ The main chat: no reply of a thread, not even its open ask: the root's bar shows it. A
    // task's root stays as its record, also one that needs nothing (task-5).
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
            "task-3",
            "message-13",
            "message-17",
            "reply-18",
            "task-5"
        ]
    );
    // ^ The thread view: its root, then its replies; a row's key opens the thread it is in.
    let opened: Vec<&str> = rows_of(&rows, "reply-9")
        .iter()
        .map(|row| row.key.as_str())
        .collect();
    assert_eq!(opened, ["task-3", "reply-7", "message-8", "reply-9"]);
    let bars = bars(&rows);
    assert_eq!(
        (bars["reply-2"].replies, bars["reply-2"].newest.key.as_str()),
        (3, "message-16")
    );
    assert_eq!(bars["check-c4"].replies, 1);
    // ^ The thread that asks is `Asks`, the one the lead answered last `Done`.
    assert_eq!(bars["task-3"].state, Some(ThreadState::YourTurn));
    assert_eq!(bars["task-5"].state, Some(ThreadState::Done));
    assert_eq!(bars["reply-2"].state, Some(ThreadState::LeadWorking));
    // ^ Outside the chat a reply in a thread is named with it.
    let said = |id, text: &str| preview(&log, id, text, &[], 120);
    assert_eq!(
        said(9, "Which check?"),
        ("in thread: #3 · Which check?".into(), Some("task-3".into()))
    );
    assert_eq!(said(18, "Same."), ("Same.".into(), None));
}

fn entries(lines: &[serde_json::Value]) -> Vec<ChatEntry> {
    lines
        .iter()
        .map(|line| serde_json::from_value(line.clone()).unwrap())
        .collect()
}

#[test]
fn a_reply_to_messages_in_two_places_is_split_into_one_row_each() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "to": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "> Two tasks run.\n\nand the deploy?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "message", "id": 4, "from": "owner", "text": "also: the build?" }),
        // ^ One turn answers 3 (in the thread) and 4 (in the main chat); the host wrote each
        // marker as the first line of the message it names.
        json!({ "unix_ms": 140, "kind": "reply", "id": 5, "to": [3, 4], "quote": 3, "text": "> and the deploy?\n\nThe deploy is live.\n\n> also: the build?\n\nThe build passes." }),
        // ^ A reply that answers one place stays whole; so does one whose quotes are gone.
        json!({ "unix_ms": 150, "kind": "message", "id": 6, "from": "owner", "text": "ok" }),
        json!({ "unix_ms": 160, "kind": "reply", "id": 7, "to": [3, 6], "text": "Both are fine." }),
        // ^ The owner replies to reply 5: the Reply on either part sends id 5, and its line says the part.
        json!({ "unix_ms": 170, "kind": "message", "id": 8, "from": "owner", "quote": 5, "text": "> The build passes.\n\nthanks" }),
        json!({ "unix_ms": 180, "kind": "message", "id": 9, "from": "owner", "quote": 5, "text": "> The deploy is live.\n\nwhen?" }),
        json!({ "unix_ms": 190, "kind": "message", "id": 10, "from": "owner", "quote": 5, "text": "> a line that is in no part\n\nhm" }),
    ]);
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    let row = |key: &str| {
        rows.iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("{key}: {rows:#?}"))
    };
    assert_eq!(row("reply-5").thread.as_deref(), Some("reply-2"));
    assert_eq!(
        (
            row("reply-5").quoted.as_deref(),
            row("reply-5").text.as_str()
        ),
        (Some("and the deploy?"), "The deploy is live.")
    );
    assert_eq!(row("reply-5-1").thread, None);
    assert_eq!(row("reply-5-1").quoted_id, Some(4));
    assert_eq!(row("reply-5-1").text, "The build passes.");
    assert_eq!(row("reply-7").text, "Both are fine.");
    assert_eq!(row("reply-7").thread, None);
    // ^ No reply that answers a thread's message is left in the main chat.
    let shown: HashSet<&str> = rows.iter().map(|row| row.key.as_str()).collect();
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
            "message-4",
            "reply-5-1",
            "message-6",
            "reply-7",
            // ^ A quote of a part in the main chat stays there.
            "message-8",
            "message-10"
        ]
    );
    // ^ A quote of a part in reply-2's thread is there; of a part of the main chat, or of a line in
    // no part (then the last part's), it stays in the main chat.
    assert_eq!(row("message-8").thread, None);
    assert_eq!(row("message-9").thread.as_deref(), Some("reply-2"));
    assert_eq!(row("message-10").thread, None);
    let keys = |root: &str| -> Vec<&str> {
        rows_of(&rows, root)
            .iter()
            .map(|row| row.key.as_str())
            .collect()
    };
    assert!(keys("reply-2").contains(&"message-9"));
}

#[test]
fn an_unread_reply_lists_its_thread_until_the_owner_reads_it() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "to": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "> Two tasks run.\n\nwhich?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "to": [3], "text": "#3 and #4." }),
        json!({ "unix_ms": 140, "kind": "reply", "id": 5, "to": [1], "asks": true, "text": "Land #3?" }),
        json!({ "unix_ms": 150, "kind": "message", "id": 6, "from": "owner", "text": "> Land #3?\n\nwhen it is green", "quote": 5, "thread": "reply-5" }),
    ]);
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    mark_unread(&mut rows, &log);
    let keys = |rows: &[wsx_core::task::chat::ChatRow]| {
        listed(rows)
            .iter()
            .map(|row| (row.key.clone(), row.thread_state))
            .collect::<Vec<_>>()
    };
    // ^ reply-2's thread has the lead's newest reply (130) after the owner's last (120); reply-5's is the owner's.
    assert_eq!(
        keys(&rows),
        [
            ("reply-2".into(), Some(ThreadState::Done)),
            ("reply-5".into(), Some(ThreadState::LeadWorking))
        ]
    );
    // ^ Reading it clears the mark; the one the lead has not answered stays listed.
    let mut log = log;
    log.push(
        serde_json::from_value(json!({ "unix_ms": 200, "kind": "thread_read", "key": "reply-2" }))
            .unwrap(),
    );
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    mark_unread(&mut rows, &log);
    assert_eq!(
        keys(&rows),
        [("reply-5".into(), Some(ThreadState::LeadWorking))]
    );
    // ^ Home's news of a reply in a thread ends with that read, and a later reply is news again.
    assert!(read_since(&log, "reply-2", 130) && !read_since(&log, "reply-2", 201));
}

/// What wsx writes for its own upkeep is the lead's: the log keeps it, the owner's rows have none
/// of it, and the pause is the header's.
#[test]
fn the_owners_rows_hold_no_upkeep_and_the_pause_is_the_headers() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "hello" }),
        json!({ "unix_ms": 101, "kind": "delivered", "ids": [1] }),
        json!({ "unix_ms": 110, "kind": "message", "id": 2, "from": "events", "text": "#7 waiting", "short": [{ "task": 7, "text": "#7 waiting" }] }),
        // ^ The phone reminder is a post for the push watch, not a row.
        json!({ "unix_ms": 120, "kind": "reply", "id": 3, "to": [2], "post": true, "level": "warn", "text": "wsx #7 waits on you for 4 h: a question" }),
        json!({ "unix_ms": 130, "kind": "message", "id": 4, "from": "events", "text": "check-in: demo #7: look; add to #7 when free", "short": [{ "text": "check-in: demo #7: look" }] }),
        json!({ "unix_ms": 140, "kind": "message", "id": 5, "from": "events", "text": "pruned: removed a.log" }),
        // ^ A failed deploy wakes the lead (`failed_deploy` in the service); the owner's chat has no row of it.
        json!({ "unix_ms": 145, "kind": "message", "id": 7, "from": "events", "text": "deploy of 0123456789ab failed (exit 1)\nerror: port 4699 in use", "short": [{ "text": "deploy of 0123456789ab failed (exit 1)" }] }),
        json!({ "unix_ms": 150, "kind": "rotated", "tokens": 223000, "reason": "idle over 60 min" }),
        json!({ "unix_ms": 160, "kind": "limit", "until": "13:30" }),
        json!({ "unix_ms": 170, "kind": "reply", "id": 6, "to": [1], "text": "Hi." }),
    ]);
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    let keys: Vec<&str> = rows.iter().map(|row| row.key.as_str()).collect();
    assert_eq!(keys, ["message-1", "reply-6"], "{rows:#?}");
    assert_eq!(paused_until(&log).as_deref(), Some("13:30"));
    // ^ The pause ends with the limit's next entry, which says no time.
    let mut resumed = log;
    resumed.extend(entries(&[json!({ "unix_ms": 180, "kind": "limit" })]));
    assert_eq!(paused_until(&resumed), None);
    assert_eq!(
        waiting_task("wsx #7 waits on you for 4 h: a question"),
        Some(7)
    );
}

#[test]
fn a_tasks_check_items_and_the_talk_about_them_are_one_thread_under_its_row() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "events", "text": "#7 landed", "short": [{ "task": 7, "text": "#7 landed", "state": "landed" }] }),
        // ^ Three items of #7, each answered by the owner (one answer has a lead reply).
        json!({ "unix_ms": 110, "kind": "message", "id": 2, "from": "owner", "text": "> item one\n\nlooks fine", "check": "c1" }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "> item two\n\ngood", "check": "c2" }),
        json!({ "unix_ms": 130, "kind": "message", "id": 4, "from": "owner", "text": "> item three\n\nshow it in one place", "check": "c3" }),
        json!({ "unix_ms": 140, "kind": "reply", "id": 5, "to": [4], "text": "> show it in one place\n\nIt is one thread now." }),
        // ^ Another task's line and a message of the main chat stay.
        json!({ "unix_ms": 150, "kind": "message", "id": 6, "from": "events", "text": "#8 started", "short": [{ "task": 8, "text": "#8 started" }] }),
        json!({ "unix_ms": 160, "kind": "message", "id": 7, "from": "owner", "text": "and #8?" }),
    ]);
    let item = |id: &str, state: &str| -> CheckItem {
        serde_json::from_value(json!({ "id": id, "task": 7, "revision": 1, "commit": "abc", "check": format!("item {id}"),
            "pass_if": "it is", "state": state, "unix_ms": 90, "added_unix_ms": 90 })).unwrap()
    };
    let items = [
        item("c1", "passed"),
        item("c2", "replied"),
        item("c3", "open"),
    ];
    // ^ Outside the chat, a reply about a To check item is named by the item's task.
    assert_eq!(
        preview(&log, 5, "It is one thread now.", &items, 120),
        (
            "in thread: #7 · It is one thread now.".into(),
            Some("task-7".into())
        )
    );
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    group_checks(&mut rows, &items);
    let thread = |key: &str| {
        rows.iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("{key}: {rows:#?}"))
            .thread
            .as_deref()
    };
    for key in ["message-2", "message-3", "message-4", "reply-5"] {
        assert_eq!(thread(key), Some("task-7"), "{key}");
    }
    // ^ The main chat: the task's one row (it says how many items wait) and the message.
    let shown: HashSet<&str> = rows.iter().map(|row| row.key.as_str()).collect();
    let main: Vec<(&str, &str)> = rows
        .iter()
        .filter(|row| in_main(row, &shown))
        .map(|row| (row.key.as_str(), row.text.as_str()))
        .collect();
    assert_eq!(
        main,
        [("task-7", "#7 · 1 to check"), ("message-7", "and #8?")]
    );
    let bar = &bars(&rows)["task-7"];
    assert_eq!((bar.replies, bar.state), (4, Some(ThreadState::YourTurn)));
    // ^ A message written in the thread itself quotes its newest item (`check`), what the web's
    // thread composer and the TUI send: it is in the task's thread, and so is the lead's answer.
    let mut more = log.clone();
    more.extend(entries(&[
        json!({ "unix_ms": 170, "kind": "message", "id": 8, "from": "owner", "text": "> item c3\n\nand the last one?", "check": "c3" }),
        json!({ "unix_ms": 180, "kind": "reply", "id": 9, "to": [8], "text": "> and the last one?\n\nIt is open." }),
    ]));
    let refs_more: Vec<&ChatEntry> = more.iter().collect();
    let mut again = chat_rows(&refs_more, &[], &[], &[], &Names { own: "Atlas" });
    group_checks(&mut again, &items);
    for key in ["message-8", "reply-9"] {
        let row = again.iter().find(|row| row.key == key).unwrap();
        assert_eq!(row.thread.as_deref(), Some("task-7"), "{key}");
    }
    // ^ All decided: the same thread, no item waits.
    let done = [
        item("c1", "passed"),
        item("c2", "replied"),
        item("c3", "passed"),
    ];
    let mut answered = log.clone();
    answered.extend(entries(&[
        json!({ "unix_ms": 190, "kind": "reply", "id": 10, "to": [2, 3], "text": "Noted." }),
    ]));
    let refs: Vec<&ChatEntry> = answered.iter().collect();
    let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    group_checks(&mut rows, &done);
    let root = rows.iter().find(|row| row.key == "task-7").unwrap();
    assert_eq!(
        (root.text.as_str(), root.thread_state),
        ("#7 · all checked", Some(ThreadState::Done))
    );
}

/// A mark's key, thread, ask and To check item.
type Placed<'a> = (&'a str, Option<&'a str>, Option<AskKind>, Option<&'a str>);

/// The web places nothing: what it lays over its rows (`thread::open_now`) carries the task's
/// row that asks, each ask in its thread, each To check item and the Threads list.
#[test]
fn what_is_open_comes_placed_with_its_rows() {
    let log: Vec<ChatEntry> = [
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "events", "text": "#7 ready", "short": [{ "task": 7, "text": "#7 ready" }] }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "to": [1], "asks": true, "text": "#7 asks for a push too. Land it?" }),
    ]
    .iter()
    .map(|line| serde_json::from_value(line.clone()).unwrap())
    .collect();
    let item: CheckItem = serde_json::from_value(json!({
        "id": "c1", "task": 7, "revision": 1, "commit": "abc", "check": "the row",
        "pass_if": "it is", "state": "open", "unix_ms": 90, "added_unix_ms": 90,
    }))
    .unwrap();
    let ask = |kind: AskKind, since: u64, reply: Option<u64>, text: &str| Ask {
        chat: "demo".into(),
        kind,
        task: Some(7),
        thread: "task-7".into(),
        line: "#7: land it".into(),
        since_unix_ms: since,
        ask: reply,
        text: text.into(),
        ..Ask::default()
    };
    // ^ In `Attention`'s order: the most urgent kind first.
    let asks = [
        ask(AskKind::Approval, 120, None, "Approve push of #7"),
        ask(AskKind::Land, 110, Some(2), "Land it?"),
        ask(AskKind::Check, 90, None, ""),
    ];
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    group_checks(&mut rows, std::slice::from_ref(&item));
    let (marks, threads) = open_now(rows, &asks, &[item]);
    let placed: Vec<Placed> = marks
        .iter()
        .map(|row| {
            (
                row.key.as_str(),
                row.thread.as_deref(),
                row.turn.as_ref().map(|turn| turn.kind),
                row.check_item.as_deref(),
            )
        })
        .collect();
    assert_eq!(
        placed,
        [
            // ^ The task's one row, the lead's reply that asks the land, the approval, the item.
            ("task-7", None, Some(AskKind::Approval), None),
            ("reply-2", Some("task-7"), Some(AskKind::Land), None),
            (
                "ask-task-7-0",
                Some("task-7"),
                Some(AskKind::Approval),
                None
            ),
            ("check-c1", Some("task-7"), None, Some("c1")),
        ]
    );
    let listed: Vec<(&str, Option<ThreadState>)> = threads
        .iter()
        .map(|row| (row.key.as_str(), row.thread_state))
        .collect();
    assert_eq!(listed, [("task-7", Some(ThreadState::YourTurn))]);
}

/// Reply on a message of the main chat opens that message's thread: what the owner writes there
/// (the web's say route and the terminal write the same text) and the lead's answer to it stay in
/// the thread, and the main chat shows the root once, with its bar. ref: docs/design/task-threads/README.md
#[test]
fn a_reply_from_the_main_chat_lands_in_that_messages_thread() {
    for (root, quote, key) in [
        (1, "status?", "message-1"),
        (2, "Two tasks run.", "reply-2"),
    ] {
        let sent = written_in(
            answering("which ones?", Some(&Answers::Message(root))),
            Some(key),
        );
        let (thread, text) = take_thread(sent);
        assert_eq!(thread.as_deref(), Some(key));
        let log = entries(&[
            json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
            json!({ "unix_ms": 110, "kind": "reply", "id": 2, "to": [1], "text": "Two tasks run." }),
            json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": format!("> {quote}\n\n{text}"), "quote": root, "thread": thread }),
            json!({ "unix_ms": 130, "kind": "reply", "id": 4, "to": [3], "text": "#3 and #4." }),
            json!({ "unix_ms": 140, "kind": "message", "id": 5, "from": "owner", "text": "a new message" }),
        ]);
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        let place = |key: &str| {
            rows.iter()
                .find(|row| row.key == key)
                .unwrap()
                .thread
                .as_deref()
        };
        assert_eq!(
            (place("message-3"), place("reply-4")),
            (Some(key), Some(key))
        );
        assert_eq!(
            place("message-5"),
            None,
            "the main composer writes a new message"
        );
        let shown: HashSet<&str> = rows.iter().map(|row| row.key.as_str()).collect();
        let main: Vec<&str> = rows
            .iter()
            .filter(|row| in_main(row, &shown))
            .map(|row| row.key.as_str())
            .collect();
        assert_eq!(main, ["message-1", "reply-2", "message-5"]);
        let bar = &bars(&rows)[key];
        assert_eq!((bar.replies, bar.newest.key.as_str()), (2, "reply-4"));
    }
}

#[test]
fn a_messages_state_says_where_it_stands_and_its_thread_follows() {
    let mut lines = vec![
        json!({ "unix_ms": 100, "kind": "reply", "id": 1, "to": [], "text": "Header only." }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "to": [], "text": "Three sounds." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "> Header only.\n\nin the TUI too?", "quote": 1, "thread": "reply-1" }),
        json!({ "unix_ms": 130, "kind": "message", "id": 4, "from": "owner", "text": "> Three sounds.\n\ncan one be off?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 140, "kind": "delivered", "ids": [3, 4] }),
        // ^ Sent during the final text: no turn has it.
        json!({ "unix_ms": 150, "kind": "message", "id": 5, "from": "owner", "text": "and today?" }),
    ];
    let read = |lines: &[serde_json::Value]| {
        let log = entries(lines);
        let refs: Vec<&ChatEntry> = log.iter().collect();
        chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" })
    };
    let state = |rows: &[ChatRow], key: &str| {
        let row = rows.iter().find(|row| row.key == key).unwrap();
        (row.message_state, row.thread_state)
    };
    use MessageState::{Answered, Read, Waiting};
    use ThreadState::{Done, LeadWorking};

    let rows = read(&lines);
    for (message, root) in [("message-3", "reply-1"), ("message-4", "reply-2")] {
        assert_eq!(state(&rows, message).0, Some(Read), "{rows:#?}");
        assert_eq!(state(&rows, root).1, Some(LeadWorking));
    }
    assert_eq!(state(&rows, "message-5").0, Some(Waiting));
    assert_eq!(reading(&rows), [Some("reply-1"), Some("reply-2")]);
    assert_eq!(open_count(&rows), 2);

    // ^ A turn that ends with no reply leaves its messages waiting, and their threads working.
    let mut limited = lines.clone();
    limited.push(json!({ "unix_ms": 155, "kind": "limit", "until": "11:00" }));
    let rows = read(&limited);
    assert_eq!(state(&rows, "message-3").0, Some(Waiting));
    assert_eq!(state(&rows, "reply-1").1, Some(LeadWorking));
    // ^ The owner's stop drops what a turn had: no turn takes it again.
    limited.push(
        json!({ "unix_ms": 156, "kind": "stopped", "reason": "the owner stopped the project" }),
    );
    let rows = read(&limited);
    assert_eq!(state(&rows, "message-3").0, None);
    assert_eq!(state(&rows, "reply-1").1, Some(Done));
    assert_eq!(state(&rows, "message-5").0, Some(Waiting));

    // ^ One reply quoting both lands in both; the late message is read by the next turn.
    lines.push(json!({ "unix_ms": 160, "kind": "reply", "id": 6, "to": [3, 4], "quote": 3, "text": "> in the TUI too?\n\nYes.\n\n> can one be off?\n\nYes, per sound." }));
    lines.push(json!({ "unix_ms": 170, "kind": "delivered", "ids": [5] }));
    let rows = read(&lines);
    for (message, root, part) in [
        ("message-3", "reply-1", "reply-6"),
        ("message-4", "reply-2", "reply-6-1"),
    ] {
        assert_eq!(state(&rows, message).0, Some(Answered), "{rows:#?}");
        assert_eq!(state(&rows, root).1, Some(Done));
        let part = rows.iter().find(|row| row.key == part).unwrap();
        assert_eq!(part.thread.as_deref(), Some(root));
    }
    assert_eq!(state(&rows, "message-5").0, Some(Read));
    assert_eq!(reading(&rows), [None]);
}
