//! An approval the lead asked shows once in a chat: as the tag of the lead's reply
//! (`chat_rows`), never as a second row. A log from a host that also posted "Asked you: ..." after
//! the turn shows no extra row either. A read of the entries after an id (the open page's
//! poll) hangs it on no later reply. ref: docs/tasks.md "Approvals"

use serde_json::json;
use wsx_core::task::chat::{chat_rows, open_asks, page, Names, RowKind, Window};
use wsx_core::task::chat_host::{ApprovalLine, ChatEntry};
use wsx_core::task::needs::{TaskThread, Word};
use wsx_core::task::owner::asked;
use wsx_core::task::store::ChatDir;
use wsx_core::task::thread::arrange;

fn entries(lines: &[serde_json::Value]) -> Vec<ChatEntry> {
    lines
        .iter()
        .map(|line| serde_json::from_value(line.clone()).unwrap())
        .collect()
}

#[test]
fn an_asked_approval_is_one_row_with_one_tag() {
    let owner =
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "push it" });
    // ^ The agent asked in its turn (the request is older than its reply) and said so in its reply.
    let reply = json!({ "unix_ms": 300, "kind": "reply", "id": 2, "answers": [1], "text": "Asked: force push." });
    // ^ What an older host added 5 ms after the reply: an events message and a post reply to it.
    let old_event = json!({ "unix_ms": 305, "kind": "message", "id": 3, "from": "events",
        "text": "asked the owner: Approve force push (a3)" });
    let old_post = json!({ "unix_ms": 305, "kind": "reply", "id": 4, "answers": [3], "text": "Asked you: Approve force push (a3).",
        "post": true, "approval": "a3" });
    let request: ApprovalLine = serde_json::from_value(
        json!({ "kind": "request", "id": "a3", "action": "push", "lease": "abc", "unix_ms": 250 }),
    )
    .unwrap();
    let names = Names { own: "manager" };
    for (what, log) in [
        ("one reply", vec![owner.clone(), reply.clone()]),
        (
            "an old ask-line pair after it",
            vec![owner, reply, old_event, old_post],
        ),
    ] {
        let log = entries(&log);
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let rows = chat_rows(&refs, &[&request], &[], &[], &names);
        assert_eq!(rows.len(), 2, "{what}: {rows:?}");
        assert_eq!(rows[1].approvals, ["a3"], "{what}: {rows:?}");
        assert!(rows.iter().all(|row| !row.post), "{what}: {rows:?}");
        assert!(
            rows.iter().all(|row| !row.text.contains("Asked you")),
            "{what}: {rows:?}"
        );
    }
}

#[test]
fn a_read_after_an_id_hangs_no_approval_on_a_later_reply() {
    let path = std::env::temp_dir().join(format!("wsx-chat-after-{}", std::process::id()));
    std::fs::create_dir_all(&path).unwrap();
    // ^ The owner asks, the turn asks a3 and replies; then an events turn answers in a line.
    let log = [
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "land it" }),
        json!({ "unix_ms": 300, "kind": "reply", "id": 2, "answers": [1], "text": "Asked: land #3." }),
        json!({ "unix_ms": 400, "kind": "message", "id": 3, "from": "events", "text": "#7 landed r1" }),
        json!({ "unix_ms": 500, "kind": "reply", "id": 4, "answers": [3], "text": "noted events" }),
    ];
    let lines: String = log.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(path.join("log.jsonl"), lines).unwrap();
    let dir = ChatDir {
        project_id: "p".into(),
        path: path.clone(),
        chat: "manager".into(),
    };
    let request: ApprovalLine = serde_json::from_value(
        json!({ "kind": "request", "id": "a3", "action": "land", "task": 3, "unix_ms": 250 }),
    )
    .unwrap();
    let names = Names { own: "manager" };
    let read = |window: &Window| {
        page(&dir, window, &names, &[&request], &[], 600, |_| {})
            .unwrap()
            .rows
            .into_iter()
            .map(|row| (row.key, row.kind, row.approvals))
            .collect::<Vec<_>>()
    };
    // ^ A short reply to events is a bubble like any other: no length makes it a muted line.
    let later = (
        "reply-4".to_string(),
        RowKind::Message,
        Vec::<String>::new(),
    );
    // ^ The whole chat: the asking reply carries a3, the reply to events carries none.
    let tail = read(&Window::Tail);
    assert_eq!(tail.last(), Some(&later), "{tail:?}");
    assert!(
        tail.iter().any(|row| row.0 == "reply-2" && row.2 == ["a3"]),
        "{tail:?}"
    );
    // ^ The page's poll after the events message: the same row, no tag.
    assert_eq!(read(&Window::After(3)), [later]);
    // ^ A poll that holds the asking reply still tags it.
    let after_owner = read(&Window::After(1));
    assert!(
        after_owner
            .iter()
            .any(|row| row.0 == "reply-2" && row.2 == ["a3"]),
        "{after_owner:?}"
    );
    std::fs::remove_dir_all(&path).unwrap();
}

#[test]
fn an_approval_asked_after_its_turn_replied_shows_on_that_reply_at_once() {
    // ^ kaos 99-102: the turn replied, then Claude's own turn (a background job ended) asked a1
    // and ended with no reply; the next reply belongs to the owner's later message.
    let request: ApprovalLine = serde_json::from_value(
        json!({ "kind": "request", "id": "a1", "action": "run", "chat": "kaos", "unix_ms": 350 }),
    )
    .unwrap();
    let names = Names { own: "lead" };
    let turn = [
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "events", "text": "#7 waiting r0" }),
        json!({ "unix_ms": 300, "kind": "reply", "id": 2, "answers": [1], "text": "Downloading it myself." }),
    ];
    let later = [
        json!({ "unix_ms": 400, "kind": "message", "id": 3, "from": "owner", "text": "downloaded?" }),
        json!({ "unix_ms": 500, "kind": "reply", "id": 4, "answers": [3], "text": "Not yet: approve a1?" }),
    ];
    for (what, log) in [
        ("before the owner writes", turn.to_vec()),
        (
            "after the next turn",
            turn.iter().chain(&later).cloned().collect(),
        ),
    ] {
        let log = entries(&log);
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let rows = chat_rows(&refs, &[&request], &[], &[], &names);
        let tagged: Vec<_> = rows
            .iter()
            .filter(|row| !row.approvals.is_empty())
            .collect();
        assert_eq!(tagged.len(), 1, "{what}: {rows:?}");
        assert_eq!(tagged[0].id, Some(2), "{what}: {rows:?}");
    }
}

/// A reply whose turn made a request with a card is no question, also when a limit held the turn
/// after the request and it ran again.
#[test]
fn a_retried_turn_keeps_the_request_it_made_before_the_limit() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "push it" }),
        json!({ "unix_ms": 110, "kind": "delivered", "ids": [1] }),
        json!({ "unix_ms": 130, "kind": "limit", "until": "11:00" }),
        json!({ "unix_ms": 200, "kind": "delivered", "ids": [1] }),
        json!({ "unix_ms": 220, "kind": "reply", "id": 2, "answers": [1], "asks": true, "text": "Push?" }),
    ]);
    let request: ApprovalLine = serde_json::from_value(json!({ "kind": "request", "id": "a1",
        "action": "push", "lease": "abc", "chat": "demo", "unix_ms": 120 }))
    .unwrap();
    assert_eq!(open_asks(&log, &[request], "demo", 230), []);
}

/// A decided approval keeps its place: the reply that asked still carries it, with one line of
/// what came of it, and a task's thread keeps that line where its buttons were.
#[test]
fn a_decided_approval_stays_where_it_was_asked() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "land it" }),
        json!({ "unix_ms": 300, "kind": "reply", "id": 2, "answers": [1], "text": "Asked: run the install." }),
    ]);
    let line = |value| serde_json::from_value::<ApprovalLine>(value).unwrap();
    // ^ The lead's own run, and a land of #7 it asked in the same reply.
    let run = line(json!({ "kind": "request", "id": "a5", "action": "run",
        "run": { "argv": ["bun", "install"], "cwd": "/p" }, "unix_ms": 250 }));
    let land =
        line(json!({ "kind": "request", "id": "a6", "action": "land", "task": 7, "unix_ms": 260 }));
    let denied = line(json!({ "kind": "decision", "id": "a6", "approved": false,
        "state": "not_run", "outcome": "denied", "unix_ms": 450 }));
    let approved = line(json!({ "kind": "decision", "id": "a5", "approved": true,
        "state": "running", "outcome": "running in session 4", "unix_ms": 400 }));
    let ran = line(json!({ "kind": "ran", "id": "a5", "exit": 1, "tail": "no", "unix_ms": 500 }));

    let waiting = asked(std::slice::from_ref(&run));
    assert_eq!(
        (waiting[0].done.as_deref(), waiting[0].failed),
        (None, false)
    );

    let lines = [run, land, approved, ran, denied];
    let decided = asked(&lines);
    let done = decided[0].done.as_deref().unwrap();
    assert!(done.starts_with("Approved run"), "{done}");
    assert!(
        done.ends_with("failed (exit 1)") && decided[0].failed,
        "{done}"
    );

    let refs: Vec<&ChatEntry> = log.iter().collect();
    let all: Vec<&ApprovalLine> = lines.iter().collect();
    let mut rows = chat_rows(&refs, &all, &[], &[], &Names { own: "manager" });
    assert_eq!(rows[1].approvals, ["a5", "a6"], "{rows:?}");
    let tasks = [TaskThread {
        id: 7,
        title: "install".into(),
        word: Word::InProgress,
        since_unix_ms: 90,
        ..TaskThread::default()
    }];
    arrange(&mut rows, &[], &decided, &tasks, 600, 3);
    let left: Vec<_> = rows
        .iter()
        .filter(|row| row.thread.as_deref() == Some("task-7"))
        .map(|row| row.approvals.clone())
        .collect();
    assert_eq!(left, [vec!["a6".to_string()]], "{rows:?}");
}

/// A worker's `wsx task run` is its task thread's: no reply of the lead asked it, so none holds
/// its buttons.
#[test]
fn a_workers_run_is_asked_in_no_reply_of_the_lead() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 300, "kind": "reply", "id": 2, "answers": [1], "text": "#7 builds." }),
    ]);
    let run: ApprovalLine = serde_json::from_value(
        json!({ "kind": "request", "id": "a9", "action": "run", "task": 7, "chat": "manager",
            "run": { "argv": ["make", "install"], "cwd": "/w" }, "unix_ms": 400 }),
    )
    .unwrap();
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let rows = chat_rows(&refs, &[&run], &[], &[], &Names { own: "manager" });
    assert!(rows.iter().all(|row| row.approvals.is_empty()), "{rows:?}");
}
