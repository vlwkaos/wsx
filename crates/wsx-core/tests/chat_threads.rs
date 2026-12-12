//! Threads are a view over the chat's rows (`thread::place`, run by `chat_rows`): a reply opens
//! a thread on the row it answers, a row that asks the owner is a thread from the start, and a
//! task's event lines fold into one row. ref: docs/design/task-threads.md "Threads"

use serde_json::json;
use std::collections::{HashMap, HashSet};
use wsx_core::task::chat::{
    chat_rows, open_asks, page, paused_until, waiting_task, ChatRow, Names, OpenAsk, RowKind,
    Window,
};
use wsx_core::task::chat_host::{ChatEntry, ChatEvent, Quote, Thread};
use wsx_core::task::checks::CheckItem;
use wsx_core::task::compose::{compose_reply, named};
use wsx_core::task::feed;
use wsx_core::task::needs::{Ask, AskKind, TaskThread, Word};
use wsx_core::task::store::ChatDir;
use wsx_core::task::thread::{
    arrange, bars, follow_tasks, group_checks, in_main, listed, mark_unread, open_count, open_now,
    preview, read_since, reading, rows_of, set_life, to_queue, MessageState, ThreadLife,
    ThreadState,
};

#[test]
fn a_reply_an_ask_and_a_task_place_rows_in_threads() {
    let log: Vec<ChatEntry> = [
        // ^ a: the owner writes in the thread of the lead's answer; the lead's reply follows it.
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which ones?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "text": "#3 and #4.", "thread": "reply-2" }),
        // ^ t: three event lines of #3 between them.
        json!({ "unix_ms": 140, "kind": "message", "id": 5, "from": "events", "text": "#3 started", "short": [{ "task": 3, "text": "#3 started" }] }),
        json!({ "unix_ms": 150, "kind": "message", "id": 6, "from": "events", "text": "#3 ready", "short": [{ "task": 3, "text": "#3 ready" }] }),
        // ^ c: the lead's question about #3 after its events is in #3's thread; the owner answers
        // there, the lead asks again in it, and an unquoted message stays in the main chat.
        json!({ "unix_ms": 160, "kind": "reply", "id": 7, "answers": [6], "asks": true, "text": "Land #3?", "thread": "task-3" }),
        json!({ "unix_ms": 170, "kind": "message", "id": 8, "from": "owner", "text": "after the check", "quote": 7, "thread": "task-3" }),
        json!({ "unix_ms": 180, "kind": "reply", "id": 9, "answers": [8], "asks": true, "text": "Which check?", "thread": "task-3" }),
        json!({ "unix_ms": 185, "kind": "message", "id": 13, "from": "owner", "text": "and the docs?" }),
        // ^ A quote of a main-chat reply written in the main chat stays there, as its answer does.
        json!({ "unix_ms": 186, "kind": "message", "id": 16, "from": "owner", "text": "ok", "quote": 4, "thread": "reply-2" }),
        json!({ "unix_ms": 187, "kind": "message", "id": 17, "from": "owner", "text": "again", "quote": 1 }),
        json!({ "unix_ms": 188, "kind": "reply", "id": 18, "answers": [17], "text": "Same." }),
        json!({ "unix_ms": 190, "kind": "message", "id": 10, "from": "events", "text": "#3 landed", "short": [{ "task": 3, "text": "#3 landed" }] }),
        // ^ a To check item's reply is in the item's thread.
        json!({ "unix_ms": 200, "kind": "message", "id": 11, "from": "owner", "text": "looks off", "quote": {"check": "c4"}, "thread": "task-4" }),
        json!({ "unix_ms": 210, "kind": "message", "id": 12, "from": "events", "text": "#5 started", "short": [{ "task": 5, "text": "#5 started" }] }),
        // ^ A check-in about one task, and the lead's reply to it, are in that task's thread.
        json!({ "unix_ms": 220, "kind": "message", "id": 14, "from": "events", "text": "check-in: demo #5: look at the memory; add to #5 when free", "short": [{ "text": "check-in: demo #5: look at the memory" }] }),
        json!({ "unix_ms": 230, "kind": "reply", "id": 15, "answers": [14], "text": "Still 10 GiB free.", "thread": "task-5" }),
    ]
    .iter()
    .map(|line| serde_json::from_value(line.clone()).unwrap())
    .collect();
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let asks = [OpenAsk {
        id: 9,
        unix_ms: 180,
        quote: "Which check?".into(),
        thread: Some(Thread::Task(3)),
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
    assert_eq!(thread("message-11"), Some("task-4"));
    // ^ wsx's own lines have no row: a task's card is made from its asks and threads.
    assert!(rows
        .iter()
        .all(|row| row.kind != RowKind::Line || row.task.is_some()));
    assert!(rows.iter().all(|row| !row.key.starts_with("message-14")));
    // ^ The main chat: no reply of a thread, not even its open ask: the root's bar shows it. A
    // task's root stays as its record, also one that needs nothing (task-5).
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
            "task-3",
            "message-13",
            "message-17",
            "reply-18",
            "task-4",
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
    assert_eq!(bars["task-4"].replies, 1);
    // ^ The thread that asks is `Asks`, the one the lead answered last `Done`.
    assert_eq!(bars["task-3"].state, Some(ThreadState::YourTurn));
    assert_eq!(bars["task-5"].state, Some(ThreadState::Done));
    assert_eq!(bars["reply-2"].state, Some(ThreadState::LeadWorking));
    // ^ Outside the chat a reply in a thread is named with it.
    let said = |id| {
        preview(
            &log,
            log.iter().find(|entry| entry.id() == Some(id)).unwrap(),
            120,
        )
    };
    assert_eq!(
        said(9),
        ("in thread: #3 · Which check?".into(), Some("task-3".into()))
    );
    assert_eq!(said(18), ("Same.".into(), None));
}

fn entries(lines: &[serde_json::Value]) -> Vec<ChatEntry> {
    lines
        .iter()
        .map(|line| serde_json::from_value(line.clone()).unwrap())
        .collect()
}

#[test]
fn an_unread_reply_lists_its_thread_until_the_owner_reads_it() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "text": "#3 and #4.", "thread": "reply-2" }),
        json!({ "unix_ms": 140, "kind": "reply", "id": 5, "answers": [1], "asks": true, "text": "Land #3?" }),
        json!({ "unix_ms": 150, "kind": "message", "id": 6, "from": "owner", "text": "when it is green", "quote": 5, "thread": "reply-5" }),
    ]);
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    mark_unread(&mut rows, &log);
    set_life(&mut rows, 200, 3);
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
    // ^ Reading it clears the mark: it stays listed, quiet, below the one the lead has not answered.
    let mut log = log;
    log.push(
        serde_json::from_value(json!({ "unix_ms": 200, "kind": "thread_read", "key": "reply-2" }))
            .unwrap(),
    );
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    mark_unread(&mut rows, &log);
    set_life(&mut rows, 200, 3);
    assert_eq!(
        keys(&rows),
        [
            ("reply-5".into(), Some(ThreadState::LeadWorking)),
            ("reply-2".into(), Some(ThreadState::Done))
        ]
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
        json!({ "unix_ms": 120, "kind": "reply", "id": 3, "answers": [2], "post": true, "level": "warn", "text": "wsx #7 waits on you for 4 h: a question" }),
        json!({ "unix_ms": 130, "kind": "message", "id": 4, "from": "events", "text": "check-in: demo #7: look; add to #7 when free", "short": [{ "text": "check-in: demo #7: look" }] }),
        json!({ "unix_ms": 140, "kind": "message", "id": 5, "from": "events", "text": "pruned: removed a.log" }),
        // ^ A failed deploy wakes the lead (`failed_deploy` in the service); the owner's chat has no row of it.
        json!({ "unix_ms": 145, "kind": "message", "id": 7, "from": "events", "text": "deploy of 0123456789ab failed (exit 1)\nerror: port 4699 in use", "short": [{ "text": "deploy of 0123456789ab failed (exit 1)" }] }),
        json!({ "unix_ms": 150, "kind": "rotated", "tokens": 223000, "reason": "idle over 60 min" }),
        json!({ "unix_ms": 160, "kind": "limit", "until": "13:30" }),
        json!({ "unix_ms": 170, "kind": "reply", "id": 6, "answers": [1], "text": "Hi." }),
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
        json!({ "unix_ms": 110, "kind": "message", "id": 2, "from": "owner", "text": "looks fine", "quote": {"check": "c1"}, "thread": "task-7" }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "good", "quote": {"check": "c2"}, "thread": "task-7" }),
        json!({ "unix_ms": 130, "kind": "message", "id": 4, "from": "owner", "text": "show it in one place", "quote": {"check": "c3"}, "thread": "task-7" }),
        json!({ "unix_ms": 140, "kind": "reply", "id": 5, "answers": [4], "text": "It is one thread now.", "thread": "task-7" }),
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
    // ^ The turn text says the owner's verdict from the item: their stored words hold none.
    for (message, id, said) in [
        (&log[2], "c2", "To check c2 replied; the item: \"item c2\""),
        (&log[3], "c3", "replying to To check c3: \"item c3\""),
    ] {
        assert_eq!(
            named(message, &log, &items),
            format!(
                "message {}, in thread task-7, {said}",
                message.id().unwrap()
            ),
            "{id}"
        );
    }
    // ^ Outside the chat, a reply about a To check item is named by the item's task.
    assert_eq!(
        preview(&log, &log[4], 120),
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
    // ^ A Reply on an item is in the task's thread, and so is the lead's answer.
    let mut more = log.clone();
    more.extend(entries(&[
        json!({ "unix_ms": 170, "kind": "message", "id": 8, "from": "owner", "text": "and the last one?", "quote": {"check": "c3"}, "thread": "task-7" }),
        json!({ "unix_ms": 180, "kind": "reply", "id": 9, "answers": [8], "text": "It is open.", "thread": "task-7" }),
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
        json!({ "unix_ms": 190, "kind": "reply", "id": 10, "answers": [2, 3], "text": "Noted.", "thread": "task-7" }),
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
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "asks": true, "text": "#7 asks for a push too. Land it?", "thread": "task-7" }),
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
    arrange(&mut rows, &asks, &[], &[], 200, 3);
    let (marks, threads) = open_now(rows, &[item]);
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
    // ^ The server says how each is drawn, and which row of an earlier read the root replaces.
    let drawn: Vec<(RowKind, Option<&str>)> = marks
        .iter()
        .map(|row| (row.kind, row.supersedes.as_deref()))
        .collect();
    assert_eq!(
        drawn,
        [
            (RowKind::Need, None),
            (RowKind::Ask, None),
            (RowKind::Ask, None),
            (RowKind::Check, None),
        ]
    );
    let listed: Vec<(&str, Option<ThreadState>)> = threads
        .iter()
        .map(|row| (row.key.as_str(), row.thread_state))
        .collect();
    assert_eq!(listed, [("task-7", Some(ThreadState::YourTurn))]);
}

/// A task's line no item grouped becomes the task's root when it asks; the mark says which row
/// of an earlier read it takes the place of.
#[test]
fn a_task_root_that_asks_names_the_line_it_replaces() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "events", "text": "#7 ready", "short": [{ "task": 7, "text": "#7 ready" }] }),
        json!({ "unix_ms": 105, "kind": "reply", "id": 2, "answers": [1], "post": true, "level": "warn", "text": "#7 needs a look" }),
    ]);
    let ask = Ask {
        chat: "demo".into(),
        kind: AskKind::Land,
        task: Some(7),
        thread: "task-7".into(),
        line: "#7: land it".into(),
        since_unix_ms: 110,
        text: "Land it?".into(),
        ..Ask::default()
    };
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    group_checks(&mut rows, &[]);
    arrange(&mut rows, &[ask], &[], &[], 200, 3);
    let (marks, _) = open_now(rows, &[]);
    let root = marks.iter().find(|row| row.key == "task-7").unwrap();
    assert_eq!(
        (root.kind, root.supersedes.as_deref()),
        (RowKind::Need, Some("reply-2"))
    );
}

/// Reply on a message of the main chat opens that message's thread: what the owner writes there
/// and the lead's answer to it are stored in the thread, and the main chat shows the root once, with its bar. ref: docs/design/task-threads/README.md
#[test]
fn a_reply_from_the_main_chat_lands_in_that_messages_thread() {
    for (root, key) in [(1, "message-1"), (2, "reply-2")] {
        let log = entries(&[
            json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
            json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
            json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which ones?", "quote": root, "thread": key }),
            json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "text": "#3 and #4.", "thread": key }),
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
        json!({ "unix_ms": 100, "kind": "reply", "id": 1, "answers": [], "text": "Header only." }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [], "text": "Three sounds." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "in the TUI too?", "quote": 1, "thread": "reply-1" }),
        json!({ "unix_ms": 130, "kind": "message", "id": 4, "from": "owner", "text": "can one be off?", "quote": 2, "thread": "reply-2" }),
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

    // ^ A turn that answers both writes one entry in each place; the late message is read by the
    // next turn.
    lines.push(json!({ "unix_ms": 160, "kind": "reply", "id": 6, "answers": [3], "quote": 3, "thread": "reply-1", "text": "Yes." }));
    lines.push(json!({ "unix_ms": 160, "kind": "reply", "id": 7, "answers": [4], "quote": 4, "thread": "reply-2", "text": "Yes, per sound.", "usage": {} }));
    lines.push(json!({ "unix_ms": 170, "kind": "delivered", "ids": [5] }));
    let rows = read(&lines);
    for (message, root, part) in [
        ("message-3", "reply-1", "reply-6"),
        ("message-4", "reply-2", "reply-7"),
    ] {
        assert_eq!(state(&rows, message).0, Some(Answered), "{rows:#?}");
        assert_eq!(state(&rows, root).1, Some(Done));
        let part = rows.iter().find(|row| row.key == part).unwrap();
        assert_eq!(part.thread.as_deref(), Some(root));
    }
    assert_eq!(state(&rows, "message-5").0, Some(Read));
    assert_eq!(reading(&rows), [None]);
}

// ref: docs/tasks.md "Chat host"
#[test]
fn a_restarted_host_queues_what_no_turn_ended_with() {
    let message = |id: u64, from: &str| json!({ "unix_ms": id, "kind": "message", "id": id, "from": from, "text": "x" });
    let mut lines = vec![
        message(1, "owner"),
        message(2, "events"),
        message(3, "owner"),
        message(4, "events"),
        message(5, "owner"),
        // ^ A turn has 1 to 4; a stand-in answers 3, and the limit holds 4.
        json!({ "unix_ms": 20, "kind": "delivered", "ids": [1, 2, 3, 4] }),
        json!({ "unix_ms": 21, "kind": "reply", "id": 6, "answers": [3], "text": "Me.", "provisional": "Pi" }),
    ];
    let queued = |lines: &[serde_json::Value], held: &[u64]| {
        let mut queued: Vec<u64> = to_queue(&entries(lines), held).into_iter().collect();
        queued.sort_unstable();
        queued
    };
    assert_eq!(queued(&lines, &[4]), [1, 2, 5]);
    // ^ The owner's stop: only an owner message no turn had stays.
    lines.push(
        json!({ "unix_ms": 30, "kind": "stopped", "reason": "the owner stopped the project" }),
    );
    assert_eq!(queued(&lines, &[]), [5]);
}

/// The turn's reply is written as one entry per place: the 7240/7243 shape and 7298-7303 of the
/// chat that showed them, with the ids of the log kept small.
#[test]
fn a_reply_is_written_as_one_entry_in_each_place_it_answers() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "reply", "id": 1, "answers": [], "text": "#617 is landing. Which screens?" }),
        json!({ "unix_ms": 110, "kind": "message", "id": 2, "from": "owner", "text": "그리고 지금 문제" }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "지금도 오버뷰", "thread": "task-617" }),
        json!({ "unix_ms": 130, "kind": "message", "id": 4, "from": "owner", "text": "also this" }),
        json!({ "unix_ms": 200, "kind": "message", "id": 5, "from": "owner", "text": "해줘", "quote": 1, "thread": "task-617" }),
        json!({ "unix_ms": 210, "kind": "message", "id": 6, "from": "owner", "text": "맥락이 끊긴거같은데", "quote": 1, "thread": "task-617" }),
        json!({ "unix_ms": 220, "kind": "message", "id": 7, "from": "owner", "text": "알림 Ux 검토해줘" }),
    ]);
    let mut next = 7;
    let mut write = |words: &str, to: &[u64]| {
        let (written, notes) = compose_reply(words, to, &log, || {
            next += 1;
            next
        });
        assert_eq!(notes, Vec::<String>::new());
        written
    };
    // ^ (id, answers, thread, text, asks, see)
    type Entry = (u64, Vec<u64>, Option<Thread>, String, bool, Option<u64>);
    let shape = |written: &[ChatEvent]| -> Vec<Entry> {
        written
            .iter()
            .map(|event| match event {
                ChatEvent::Reply {
                    id,
                    answers,
                    thread,
                    text,
                    asks,
                    see,
                    ..
                } => (*id, answers.clone(), *thread, text.clone(), *asks, *see),
                other => panic!("{other:?}"),
            })
            .collect()
    };
    let task = Some(Thread::Task(617));

    let first = write(
        "> message 2\nAll three are fixed.\n\n> message 3\nGone.\n\n> message 4\nDone.",
        &[2, 3, 4],
    );
    assert_eq!(
        shape(&first),
        [
            (8, vec![2], None, "All three are fixed.".into(), false, None),
            (9, vec![3], task, "Gone.".into(), false, None),
            (10, vec![4], None, "Done.".into(), false, None),
        ]
    );

    // ^ Two answers in one thread are two entries, and the question stays with its own words.
    let second = write(
        "> message 5\nI took it as yes.\n\n> message 6\nFound where it broke.\n\n> message 7\nOne list. Should I go with B?",
        &[5, 6, 7],
    );
    assert_eq!(
        shape(&second)
            .iter()
            .map(|entry| (entry.1.clone(), entry.2, entry.4))
            .collect::<Vec<_>>(),
        [
            (vec![5], task, false),
            (vec![6], task, false),
            (vec![7], None, true)
        ]
    );

    // ^ A marker with no words after it shares the words before, which keep their place.
    let trailing = write("> message 3\nGone.\n\n> message 2", &[2, 3]);
    assert_eq!(
        shape(&trailing)
            .iter()
            .map(|entry| (entry.1.clone(), entry.2))
            .collect::<Vec<_>>(),
        [(vec![3], task), (vec![2], None)]
    );

    // ^ A message the lead gave no marker: with a part in its place it joins that part, with none
    // its place gets a pointer to the answer.
    let joined = write("> message 5\nBoth done.", &[5, 6]);
    assert_eq!(shape(&joined)[0].1, [5, 6]);
    let pointed = write("Both done.", &[3, 4]);
    assert_eq!(
        shape(&pointed),
        [
            (17, vec![4], None, "Both done.".into(), false, None),
            (18, vec![3], task, String::new(), false, Some(17)),
        ]
    );

    // ^ Drawn: each entry in its stored place; a pointer is its quote line, which says where.
    let mut all = log.clone();
    all.extend(pointed.into_iter().map(|event| ChatEntry {
        unix_ms: 300,
        event,
    }));
    let refs: Vec<&ChatEntry> = all.iter().collect();
    let rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    let pointer = rows.iter().find(|row| row.key == "reply-18").unwrap();
    assert_eq!(
        (
            pointer.thread.as_deref(),
            pointer.text.as_str(),
            pointer.quoted.as_deref(),
            pointer.quoted_id
        ),
        (
            Some("task-617"),
            "",
            Some("Answered in the main chat: Both done."),
            Some(17)
        )
    );

    // ^ The turn text names the place and what is quoted.
    assert_eq!(
        named(&log[4], &log, &[]),
        "message 5, in thread task-617, replying to reply 1 in the main chat: \"#617 is landing. Which screens?\""
    );
    let asked: ChatEntry = ChatEntry {
        unix_ms: 400,
        event: ChatEvent::Message {
            id: 20,
            from: wsx_core::task::chat_host::Author::Owner,
            text: "x".into(),
            short: Vec::new(),
            quote: Some(Quote::Task {
                task: 617,
                line: "#617: Pick A or B".into(),
            }),
            for_owner: Vec::new(),
            thread: task,
        },
    };
    assert_eq!(
        named(&asked, &log, &[]),
        "message 20, in thread task-617, answering #617: Pick A or B"
    );
}

/// The lead's `> link` line is stored on the reply it is in, which stays where its answer is:
/// the thread of a task or of a message, never the thread the words are already in.
#[test]
fn a_link_line_is_written_as_the_replys_thread() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "reply", "id": 1, "answers": [], "text": "Two tasks run." }),
        json!({ "unix_ms": 110, "kind": "message", "id": 2, "from": "owner", "text": "which?", "quote": 1, "thread": "reply-1" }),
        json!({ "unix_ms": 200, "kind": "message", "id": 3, "from": "owner", "text": "and #617?" }),
        json!({ "unix_ms": 210, "kind": "message", "id": 4, "from": "owner", "text": "here too", "thread": "task-617" }),
    ]);
    let write = |words: &str, to: u64| {
        let mut next = 10;
        let (written, notes) = compose_reply(words, &[to], &log, || {
            next += 1;
            next
        });
        let said: Vec<_> = written
            .into_iter()
            .filter_map(|event| match event {
                ChatEvent::Reply {
                    text,
                    thread,
                    about,
                    ..
                } => Some((text, thread, about)),
                _ => None,
            })
            .collect();
        (said, notes)
    };
    let one = |words: &str, to, about| {
        let thread = (to == 4).then_some(Thread::Task(617));
        assert_eq!(
            write(words, to),
            (vec![("Merged.".to_string(), thread, about)], Vec::new()),
            "{words}"
        );
    };
    one("Merged.\n> link task 617", 3, Some(Thread::Task(617)));
    one("Merged.\n> link message 4", 3, Some(Thread::Task(617)));
    one("Merged.\n> link message 2", 3, Some(Thread::Reply(1)));
    one("> link message 3\nMerged.", 3, Some(Thread::Message(3)));
    one("Merged.\n> link task 617", 4, None);
    assert_eq!(
        write("Merged.\n> link message 99", 3).1,
        ["no message 99 to link: line dropped"]
    );
}

/// A task's root that no log entry wrote says the task's number and title, never the number
/// alone: with To check items, and with the owner's messages only. One that asks keeps the ask.
#[test]
fn a_task_root_with_no_line_says_the_tasks_title() {
    let item = |id: &str, task: u32| -> CheckItem {
        serde_json::from_value(
            json!({ "id": id, "task": task, "revision": 1, "commit": "abc",
            "check": "the row", "pass_if": "it is", "state": "open", "unix_ms": 90,
            "added_unix_ms": 90 }),
        )
        .unwrap()
    };
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "yes", "thread": "task-2" }),
    ]);
    let task = |id, title: &str, word| TaskThread {
        id,
        title: title.into(),
        word,
        ..TaskThread::default()
    };
    let tasks = [
        task(1, "Search by title", Word::YourTurn),
        task(2, "Web push", Word::Live),
        task(3, "Sign in", Word::Stopped),
    ];
    let asks = [Ask {
        chat: "lead".into(),
        kind: AskKind::Fix,
        task: Some(3),
        thread: "task-3".into(),
        line: "#3: sign in again".into(),
        ..Ask::default()
    }];
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    group_checks(&mut rows, &[item("c1", 1), item("c2", 3)]);
    // ^ The read names the roots (`chat::read_for`), before `arrange`.
    follow_tasks(&mut rows, &HashMap::new(), &tasks);
    arrange(&mut rows, &asks, &[], &tasks, 200, 3);
    let mut said: Vec<(&str, &str)> = listed(&rows)
        .iter()
        .map(|row| (row.key.as_str(), row.text.as_str()))
        .collect();
    said.sort_unstable();
    assert_eq!(
        said,
        [
            ("task-1", "#1 Search by title · 1 to check"),
            ("task-2", "#2 Web push"),
            ("task-3", "#3: sign in again"),
        ]
    );
}

/// One value decides what is listed: Active while something waits or a reply is unread, Quiet
/// once read, Past after `threadPastDays` with no new message, Active again with one. An open
/// task is a thread also with no row in the window, and only the list shows it.
#[test]
fn a_thread_is_active_quiet_then_past_and_a_new_message_brings_it_back() {
    const DAY: u64 = 24 * 60 * 60 * 1000;
    let asked = [
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "text": "#3 and #4.", "thread": "reply-2" }),
    ];
    let read = json!({ "unix_ms": 140, "kind": "thread_read", "key": "reply-2" });
    let again = json!({ "unix_ms": 10 * DAY, "kind": "reply", "id": 5, "answers": [], "text": "#4 landed.", "thread": "reply-2" });
    let tasks = [TaskThread {
        id: 9,
        title: "a build".into(),
        word: Word::InProgress,
        since_unix_ms: 90,
        ended: None,
    }];
    let life = |lines: &[&serde_json::Value], now: u64| {
        let log: Vec<ChatEntry> = lines
            .iter()
            .map(|line| serde_json::from_value((*line).clone()).unwrap())
            .collect();
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        mark_unread(&mut rows, &log);
        arrange(&mut rows, &[], &[], &tasks, now, 3);
        listed(&rows)
            .iter()
            .map(|row| (row.key.clone(), row.life.unwrap()))
            .collect::<Vec<_>>()
    };
    let all: Vec<&serde_json::Value> = asked.iter().collect();
    let task = ("task-9".to_string(), ThreadLife::Active);
    let thread = |life| ("reply-2".to_string(), life);

    assert_eq!(
        life(&all, 200),
        [thread(ThreadLife::Active), task.clone()],
        "unread"
    );
    let mut seen = all.clone();
    seen.push(&read);
    assert_eq!(life(&seen, 200), [task.clone(), thread(ThreadLife::Quiet)]);
    assert_eq!(
        life(&seen, 4 * DAY),
        [task.clone(), thread(ThreadLife::Past)]
    );
    // ^ A past thread is out of the activity feed too; a main-chat reply that links to it brings
    // it up again, as a message in it does.
    let said = |lines: &[&serde_json::Value], now: u64| {
        let log = entries(&lines.iter().map(|line| (*line).clone()).collect::<Vec<_>>());
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        arrange(&mut rows, &[], &[], &[], now, 3);
        feed::of_chat(&rows, &[])
            .into_iter()
            .filter_map(|event| event.thread)
            .collect::<Vec<_>>()
    };
    assert_eq!(said(&seen, 200), ["reply-2"]);
    assert_eq!(said(&seen, 4 * DAY), [""; 0]);
    let up = json!({ "unix_ms": 10 * DAY, "kind": "reply", "id": 5, "answers": [], "text": "That one again.", "about": "reply-2" });
    let path = std::env::temp_dir().join(format!("wsx-thread-up-{}", std::process::id()));
    std::fs::create_dir_all(&path).unwrap();
    let lines: String = seen
        .iter()
        .chain([&&up])
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(path.join("log.jsonl"), lines).unwrap();
    let dir = ChatDir {
        project_id: "p".into(),
        path: path.clone(),
        chat: "demo".into(),
    };
    // ^ A real read: `page` fills the card's words before it says who has read what.
    let names = Names { own: "Atlas" };
    let mut rows = page(&dir, &Window::Tail, &names, &[], &[], 10 * DAY, |_| {})
        .unwrap()
        .rows;
    let card = rows.iter().find_map(|row| row.about.as_ref()).unwrap();
    assert_eq!(
        (card.thread.as_str(), card.words.as_deref()),
        ("reply-2", Some("Two tasks run."))
    );
    arrange(&mut rows, &[], &[], &[], 10 * DAY, 3);
    let up: Vec<_> = listed(&rows)
        .iter()
        .map(|row| (row.key.clone(), row.life))
        .collect();
    assert_eq!(up, [("reply-2".to_string(), Some(ThreadLife::Active))]);
    std::fs::remove_dir_all(&path).unwrap();

    seen.push(&again);
    assert_eq!(life(&seen, 10 * DAY), [thread(ThreadLife::Active), task]);
}

/// The Threads list keeps a thread through each turn of it, and its line is the newest message:
/// the owner's answer too, which the activity feed leaves out.
#[test]
fn a_listed_thread_says_what_happened_last_at_each_step() {
    let lines = [
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "asks": true, "text": "**Ship** #3 first?\nIt is ready.", "thread": "reply-2" }),
        json!({ "unix_ms": 140, "kind": "message", "id": 5, "from": "owner", "text": "yes", "quote": 4, "thread": "reply-2" }),
        json!({ "unix_ms": 150, "kind": "reply", "id": 6, "answers": [5], "text": "#3 landed.", "thread": "reply-2" }),
    ];
    let after = |count: usize| {
        let log = entries(&lines[..count]);
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let asks = open_asks(&log, &[], "demo", 200);
        let mut rows = chat_rows(&refs, &[], &asks, &[], &Names { own: "Atlas" });
        mark_unread(&mut rows, &log);
        arrange(&mut rows, &[], &[], &[], 200, 3);
        let row = listed(&rows)[0];
        let last = row.last.clone().unwrap();
        assert_eq!(row.key, "reply-2");
        let who = last.who.unwrap();
        (
            row.thread_state.unwrap(),
            row.unread,
            format!("{who}: {}", last.line),
            last.unix_ms,
        )
    };
    let step = |state, unread, line: &str, at| (state, unread, line.to_string(), at);
    assert_eq!(
        after(4),
        step(ThreadState::YourTurn, true, "Atlas: Ship #3 first?", 130)
    );
    assert_eq!(
        after(5),
        step(ThreadState::LeadWorking, false, "You: yes", 140)
    );
    assert_eq!(
        after(6),
        step(ThreadState::Done, true, "Atlas: #3 landed.", 150)
    );
}

/// The activity feed says the newest thing told the owner in each place: the main chat and each
/// thread by its title, newest first; the owner's own words and a pointer are none.
#[test]
fn the_feed_holds_the_newest_line_of_each_place() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "text": "#3 and #4.\nBoth build.", "thread": "reply-2" }),
        json!({ "unix_ms": 140, "kind": "reply", "id": 5, "answers": [3], "text": "", "see": 4 }),
        json!({ "unix_ms": 150, "kind": "message", "id": 6, "from": "owner", "text": "ok" }),
    ]);
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    mark_unread(&mut rows, &log);
    let said: Vec<_> = feed::of_chat(&rows, &[])
        .into_iter()
        .map(|event| (event.thread, event.title, event.who, event.line))
        .collect();
    let line = |thread: Option<&str>, title: &str, line: &str| {
        (
            thread.map(str::to_string),
            title.to_string(),
            "Atlas".to_string(),
            line.to_string(),
        )
    };
    assert_eq!(
        said,
        [
            line(Some("reply-2"), "Two tasks run.", "#3 and #4."),
            line(None, "main", "Two tasks run."),
        ]
    );
}

/// A question of no task is answered in the thread of the reply that asks, so that reply carries
/// the ask. A dismiss leaves one line there; a question settled by an answer leaves none.
#[test]
fn a_main_chat_question_is_asked_on_its_reply_and_a_dismiss_leaves_its_line() {
    let path = std::env::temp_dir().join(format!("wsx-thread-ask-{}", std::process::id()));
    std::fs::create_dir_all(&path).unwrap();
    let dir = ChatDir {
        project_id: "p".into(),
        path: path.clone(),
        chat: "demo".into(),
    };
    let ask = Ask {
        chat: "demo".into(),
        kind: AskKind::Question,
        thread: "reply-2".into(),
        ask: Some(2),
        options: vec!["Wide".into(), "Narrow".into()],
        ..Ask::default()
    };
    let read = |dismissed: Option<bool>| {
        let mut lines = vec![
            json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "rows?" }),
            json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "asks": true, "text": "Which?" }),
        ];
        lines.extend(dismissed.map(
            |dismissed| json!({ "unix_ms": 120, "kind": "answered", "id": 2, "dismissed": dismissed }),
        ));
        let lines: String = lines.iter().map(|line| format!("{line}\n")).collect();
        std::fs::write(path.join("log.jsonl"), lines).unwrap();
        let names = Names { own: "Atlas" };
        page(&dir, &Window::Tail, &names, &[], &[], 200, |_| {})
            .unwrap()
            .rows
    };
    let mut rows = read(None);
    arrange(&mut rows, std::slice::from_ref(&ask), &[], &[], 200, 3);
    let reply = rows.iter().find(|row| row.key == "reply-2").unwrap();
    assert_eq!(reply.thread, None);
    assert_eq!(reply.turn.as_deref(), Some(&ask));

    let left = |rows: Vec<ChatRow>| {
        rows.into_iter()
            .filter(|row| row.thread.as_deref() == Some("reply-2"))
            .map(|row| row.text)
            .collect::<Vec<_>>()
    };
    assert_eq!(left(read(Some(true))), ["Dismissed"]);
    assert_eq!(left(read(Some(false))), [""; 0]);
    std::fs::remove_dir_all(&path).unwrap();
}
