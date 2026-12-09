//! The For you list and the chat's pill counts are one answer (`needs::Attention`):
//! a chat with one task that waits for an answer, one approval, one open question and one To check
//! item has four items, three of them needs and one check, and the counts say the same, also summed for the project (the TUI's Workspace marks, the web's Home). Real files
//! in a temp state folder, read through the store. A task that waits is one row that says what to
//! do (`needs::task_needs`), and an answer that quotes it is in its thread. ref: docs/web-client-tasks.md "Home"

use serde_json::json;
use std::fs;
use wsx_core::task::chat_host::{ApprovalLine, ChatEvent};
use wsx_core::task::chats;
use wsx_core::task::checks::{self, CheckItem};
use wsx_core::task::needs::{self, YouSource};
use wsx_core::task::store::{self, TaskDir, RECORD_FILE, RESULT_FILE};
use wsx_core::task::{chat, stall, status, thread, LogEvent};

const PROJECT: &str = "demo-0a1b2c3d";

fn record(id: u32, state: &str, extra: serde_json::Value) -> serde_json::Value {
    let mut record = json!({
        "id": id, "project": "demo", "project_id": PROJECT, "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": format!("wsx/t{id}"),
        "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "m",
        "checks": [], "agent_session": null, "state": state, "revision": 0,
        "created_by": "owner", "created_unix_ms": 1, "updated_unix_ms": 2,
    });
    record
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().cloned().unwrap_or_default());
    record
}

#[test]
fn the_list_and_the_counts_of_a_chat_agree() {
    let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("for-you-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    fs::create_dir_all(&state).unwrap();
    let state = state.canonicalize().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", &state) };

    // ^ The project's first chat is its main chat, which owns what no other chat does.
    let home = chats::create(PROJECT, "demo", None, None, false).unwrap();
    // ^ One task that waits for the owner's answer, one landed task whose To check item is open.
    let waits = TaskDir::allocate(PROJECT).unwrap();
    let body = record(
        waits.id,
        "waiting",
        json!({ "waiting": { "on": "owner", "reason": "**Pick a layout** for the list\n\n- Wide rows\n- Two columns" } }),
    );
    fs::write(waits.file(RECORD_FILE), serde_json::to_vec(&body).unwrap()).unwrap();
    let result = json!({ "result": { "human_verify": [
        { "check": "the list", "captures": ["/p-t/docs/a b.png", "/elsewhere/c.png", "notes.txt"] },
    ] } });
    fs::write(
        waits.file(RESULT_FILE),
        serde_json::to_vec(&result).unwrap(),
    )
    .unwrap();
    let landed = TaskDir::allocate(PROJECT).unwrap();
    let body = record(landed.id, "landed", json!({}));
    fs::write(landed.file(RECORD_FILE), serde_json::to_vec(&body).unwrap()).unwrap();
    let item: CheckItem = serde_json::from_value(json!({
        "id": "", "task": landed.id, "revision": 0, "commit": "abc", "check": "look at it",
        "pass_if": "it looks right", "state": "open", "unix_ms": 5,
    }))
    .unwrap();
    checks::change(PROJECT, |_| Ok(vec![item])).unwrap();
    // ^ One request nobody decided, one reply that asks and nobody answered.
    let request: ApprovalLine = serde_json::from_value(
        json!({ "kind": "request", "id": "", "action": "deploy", "unix_ms": 6 }),
    )
    .unwrap();
    store::append_approval(PROJECT, request).unwrap();
    let ask: ChatEvent = serde_json::from_value(
        json!({ "kind": "reply", "id": 1, "to": [], "text": "Which one?", "asks": true }),
    )
    .unwrap();
    home.append(ask).unwrap();

    let attention = needs::Attention::read(PROJECT, false);
    let you = attention.items.clone();
    let mut kinds: Vec<&str> = you.iter().map(|item| item.kind).collect();
    kinds.sort_unstable();
    assert_eq!(kinds, ["approval", "ask", "check", "waiting"], "{you:?}");
    assert!(you.iter().all(|item| item.chat == home.name()), "{you:?}");
    assert!(you
        .iter()
        .any(|item| item.source == YouSource::Task(waits.id)));

    // ^ One entry per task: what to do first, the choices apart, the pictures of its copy.
    let tasks = needs::task_needs(PROJECT, false);
    let lines: Vec<&str> = tasks.iter().map(|(_, need)| need.line.as_str()).collect();
    assert_eq!(
        lines,
        ["#1: Pick a layout for the list", "#2: check look at it"]
    );
    let asked = &tasks[0].1;
    assert_eq!(asked.options, ["Wide rows", "Two columns"]);
    assert_eq!(
        asked.text,
        "**Pick a layout** for the list\n\n![the list](task/1/docs/a%20b.png)"
    );
    // ^ The answer quotes the task's line, so it is in the task's thread, under its one row.
    let answer: ChatEvent = serde_json::from_value(json!({
        "kind": "message", "id": 2, "from": "owner", "text": format!("> {}\n\nWide rows", asked.line),
    }))
    .unwrap();
    home.append(answer).unwrap();
    let log = home.read_log().unwrap();
    let names = chat::Names { own: "Atlas" };
    let mut rows = chat::chat_rows(&log.iter().collect::<Vec<_>>(), &[], &[], &[], &names);
    thread::group_checks(&mut rows, &[]);
    let needs: Vec<_> = tasks.into_iter().map(|(_, need)| need).collect();
    thread::mark_needs(&mut rows, &needs);
    let shown: Vec<&str> = thread::rows_of(&rows, "task-1")
        .iter()
        .map(|row| row.text.as_str())
        .collect();
    assert_eq!(shown.first(), Some(&"#1: Pick a layout for the list"));
    assert!(shown.contains(&"Wide rows"), "{shown:?}");
    assert!(
        shown.iter().any(|text| text.ends_with("2) Two columns")),
        "{shown:?}"
    );
    let keys = rows.iter().map(|row| row.key.as_str()).collect();
    let main: Vec<&str> = rows
        .iter()
        .filter(|row| thread::in_main(row, &keys))
        .map(|row| row.text.as_str())
        .collect();
    assert_eq!(
        main,
        [
            "#2: check look at it",
            "Which one?",
            "#1: Pick a layout for the list"
        ]
    );

    let own = attention.counts[home.name()];
    assert_eq!(
        attention.total(),
        own,
        "one open chat: the project's marks are its pills"
    );
    assert_eq!(
        (own.needs, own.check),
        (
            you.iter().filter(|item| item.kind != "check").count(),
            you.iter().filter(|item| item.kind == "check").count()
        ),
        "{own:?} {you:?}"
    );
    assert_eq!((own.needs, own.check, own.open), (3, 1, 1), "{own:?}");
    // ^ A task with a pending approval of its own is that one row: its approval, counted once.
    let land: ApprovalLine = serde_json::from_value(
        json!({ "kind": "request", "id": "", "action": "land", "task": waits.id, "unix_ms": 7 }),
    )
    .unwrap();
    store::append_approval(PROJECT, land).unwrap();
    let both = needs::Attention::read(PROJECT, false);
    let own = both.counts[home.name()];
    assert_eq!((own.needs, own.open), (3, 1), "{own:?}");
    assert!(
        !both.items.iter().any(|item| item.task == Some(waits.id)),
        "{both:?}"
    );
    assert!(!needs::task_needs(PROJECT, false)
        .iter()
        .any(|(_, need)| need.task == waits.id));

    // ^ A stop its chat is woken to answer (an orphan) waits on the lead: no For you row and no
    // reminder of the owner's, until the lead asks the owner about it.
    let orphan = TaskDir::allocate(PROJECT).unwrap();
    let reason = "the worker waits on a check-run, and none is out";
    let body = record(
        orphan.id,
        "waiting",
        json!({ "moved_to": home.name(), "waiting": { "on": "owner", "reason": reason },
            "state_unix_ms": wsx_core::task::now_unix_ms() }),
    );
    fs::write(orphan.file(RECORD_FILE), serde_json::to_vec(&body).unwrap()).unwrap();
    orphan
        .append(LogEvent::Orphan {
            reason: reason.into(),
        })
        .unwrap();
    let of_owner = || {
        let record = orphan.read_record().unwrap();
        let on = status::waits_on(&orphan, &record, false).unwrap().kind;
        let reminded =
            stall::owner_wait(&orphan, &record, &Default::default(), u64::MAX / 2).is_some();
        let items = needs::Attention::read(PROJECT, false).items;
        let row = items.iter().any(|item| item.task == Some(orphan.id));
        (on, reminded, row)
    };
    assert_eq!(of_owner(), (status::Holder::Lead, false, false));
    let said =
        |event: serde_json::Value| home.append(serde_json::from_value(event).unwrap()).unwrap();
    let question = format!("#{} needs 18 GiB of free memory. Close an app?", orphan.id);
    said(json!({ "kind": "reply", "id": 3, "to": [], "text": question, "asks": true }));
    assert_eq!(of_owner(), (status::Holder::Owner, true, true));
    // ^ The task's row is the one item: the lead's question is no second one.
    let items = needs::Attention::read(PROJECT, false).items;
    assert_eq!(items.iter().filter(|item| item.kind == "ask").count(), 1);
    let need = needs::task_needs(PROJECT, false)
        .into_iter()
        .find(|(_, need)| need.task == orphan.id)
        .unwrap()
        .1;
    assert_eq!(
        (need.line.as_str(), need.ask),
        ("#3: needs 18 GiB of free memory. Close an app?", Some(3))
    );
    // ^ An answer to the row answers the question: the lead's turn again.
    let answer = format!("> {}\n\nlater", need.line);
    said(json!({ "kind": "message", "id": 4, "from": "owner", "text": answer }));
    assert_eq!(of_owner(), (status::Holder::Lead, false, false));

    // ^ A read after an id places a message in the thread of the older row it quotes.
    said(json!({ "kind": "reply", "id": 5, "to": [], "text": "Two tasks run." }));
    said(
        json!({ "kind": "message", "id": 6, "from": "owner", "text": "> Two tasks run.\n\nwhich?", "quote": 5, "thread": "reply-5" }),
    );
    let after = chat::Window::After(5);
    let now = wsx_core::task::now_unix_ms();
    let page = chat::page(&home, &after, &names, &[], &[], now, |_| {}).unwrap();
    let placed: Vec<(&str, Option<&str>)> = page
        .rows
        .iter()
        .map(|row| (row.key.as_str(), row.thread.as_deref()))
        .collect();
    assert_eq!(placed, [("reply-5", None), ("message-6", Some("reply-5"))]);

    // ^ A project with no open chat (its tasks come from the CLI): no chat row and no For you
    // item, but its marks still count a failed task, a task at work and a pending approval.
    let other = "other-1b2c3d4e";
    for (state, extra) in [("failed", json!({})), ("working", json!({}))] {
        let dir = TaskDir::allocate(other).unwrap();
        let mut body = record(dir.id, state, extra);
        body["project_id"] = json!(other);
        fs::write(dir.file(RECORD_FILE), serde_json::to_vec(&body).unwrap()).unwrap();
    }
    let request: ApprovalLine = serde_json::from_value(
        json!({ "kind": "request", "id": "", "action": "deploy", "unix_ms": 6 }),
    )
    .unwrap();
    store::append_approval(other, request).unwrap();
    let loose = needs::Attention::read(other, false);
    assert!(
        loose.items.is_empty() && loose.counts.is_empty(),
        "{loose:?}"
    );
    let all = loose.total();
    assert_eq!((all.needs, all.running), (2, 1), "{all:?}");
    let _ = fs::remove_dir_all(&state);
}
