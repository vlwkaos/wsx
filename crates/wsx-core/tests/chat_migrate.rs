//! A log of before stored places is rewritten once: each row lands where the text matching put
//! it, from the stored fields. ref: docs/design/chat-places.md "Migration"

use serde_json::{json, Value};
use std::fs;
use std::time::Duration;
use wsx_core::task::chat::{self, chat_rows, Names};
use wsx_core::task::checks::{self, CheckItem};
use wsx_core::task::{chat_migrate, chats};

const PROJECT: &str = "migrate-0a1b2c3d";

#[test]
fn an_old_log_is_rewritten_to_the_places_it_showed() {
    let state = std::env::temp_dir().join(format!("wsx-chat-migrate-{}", std::process::id()));
    fs::create_dir_all(&state).unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", state.canonicalize().unwrap()) };
    let dir = chats::create(PROJECT, "demo", None, None, false).unwrap();
    let item: CheckItem = serde_json::from_value(json!({
        "id": "", "task": 7, "revision": 1, "commit": "abc", "check": "the row",
        "pass_if": "it is", "state": "open", "unix_ms": 5,
    }))
    .unwrap();
    checks::change(PROJECT, |_| Ok(vec![item])).unwrap();

    let events = |id: u64, task: u32| {
        json!({ "kind": "message", "id": id, "from": "events", "text": format!("#{task} landed"),
            "short": [{ "task": task, "text": format!("#{task} landed") }] })
    };
    let old = [
        json!({ "kind": "reply", "id": 1, "to": [], "text": "#617 is landing. Which screens?" }),
        // ^ 7239-7243: three messages, one in a thread that quotes a task's row; one reply.
        json!({ "kind": "message", "id": 2, "from": "owner", "text": "그리고 지금 문제" }),
        json!({ "kind": "message", "id": 3, "from": "owner", "thread": "task-617",
            "text": "> #617: Pick A or B\n\n지금도 오버뷰" }),
        json!({ "kind": "message", "id": 4, "from": "owner", "text": "also this" }),
        json!({ "kind": "reply", "id": 5, "to": [2, 3, 4], "quote": 2, "usage": {},
            "text": "> 그리고 지금 문제\n\nAll fixed.\n\n> 지금도 오버뷰\n\nGone.\n\n> also this\n\nDone." }),
        // ^ A Reply on the third part: its thread's key names the part.
        json!({ "kind": "message", "id": 6, "from": "owner", "quote": 5, "thread": "reply-5-2",
            "text": "> All fixed.\n\nonly in the notices" }),
        // ^ 7298-7303: two messages of a thread and one of the main chat; the question is last.
        json!({ "kind": "message", "id": 7, "from": "owner", "quote": 1, "thread": "task-617",
            "text": "> #617 is landing. Which screens?\n\n해줘" }),
        json!({ "kind": "message", "id": 8, "from": "owner", "quote": 1, "thread": "task-617",
            "text": "> #617 is landing. Which screens?\n\n맥락이 끊긴거같다" }),
        json!({ "kind": "message", "id": 9, "from": "owner", "text": "알림 Ux" }),
        json!({ "kind": "reply", "id": 10, "to": [7, 8, 9], "quote": 7, "asks": true, "usage": {},
            "text": "> 해줘\n\nI took it as yes.\n\n> 맥락이 끊긴거같다\n\nFound it.\n\n> 알림 Ux\n\nOne list. Should I go with B?" }),
        json!({ "kind": "message", "id": 11, "from": "owner", "quote": 10, "thread": "task-617",
            "text": "> I took it as yes.\n\nengineer this" }),
        // ^ No marker for the To check item's message: its place gets a pointer.
        json!({ "kind": "message", "id": 12, "from": "owner", "check": "c1",
            "text": "> the row\n\nlooks off" }),
        json!({ "kind": "message", "id": 13, "from": "owner", "text": "and the docs?" }),
        json!({ "kind": "reply", "id": 14, "to": [12, 13], "quote": 13, "usage": {},
            "text": "> and the docs?\n\nUpdated." }),
        // ^ Quiet by length goes; a quiet host post stays; `-` stays unshown.
        events(15, 3),
        json!({ "kind": "reply", "id": 16, "to": [15], "quiet": true, "text": "noted", "usage": {} }),
        json!({ "kind": "reply", "id": 17, "to": [], "quiet": true, "post": true, "text": "Skipped: x" }),
        events(18, 3),
        json!({ "kind": "reply", "id": 19, "to": [18], "text": "-", "usage": {} }),
        json!({ "kind": "message", "id": 20, "from": "owner", "thread": "deep-refactor",
            "text": "> a line of their own\n\nsee above" }),
        json!({ "kind": "thread_read", "key": "reply-10-2" }),
        json!({ "kind": "answered", "id": 10 }),
        json!({ "kind": "thread_open", "thread": "deep-refactor", "title": "Deep refactor" }),
    ];
    let lines: String = old
        .iter()
        .enumerate()
        .map(|(at, line)| {
            let mut line = line.clone();
            line["unix_ms"] = json!(1_000 + at);
            format!("{line}\n")
        })
        .collect();
    fs::write(dir.path.join("log.jsonl"), &lines).unwrap();

    // ^ A host that runs older code writes the folder: the chat waits for it to leave.
    let host = std::os::unix::net::UnixListener::bind(dir.socket_path()).unwrap();
    let swept = chat_migrate::sweep(None);
    assert!(swept.waiting && swept.problems.is_empty(), "{swept:?}");
    assert_eq!(
        fs::read_to_string(dir.path.join("log.jsonl")).unwrap(),
        lines
    );
    drop(host);
    fs::remove_file(dir.socket_path()).unwrap();

    assert!(chat_migrate::migrate(&dir).unwrap());
    // ^ Once: no old line is left, and the original stays aside.
    assert!(!chat_migrate::migrate(&dir).unwrap());
    assert_eq!(
        fs::read_to_string(dir.path.join("log.jsonl.pre-places")).unwrap(),
        lines
    );
    let written: Vec<Value> = fs::read_to_string(dir.path.join("log.jsonl"))
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert_eq!(written.last().unwrap()["kind"], "thread_open");

    // ^ (id, thread, quote) of every message and reply, and what each reply answers.
    let of = |id: u64| -> &Value {
        written
            .iter()
            .find(|line| {
                line["id"] == id && matches!(line["kind"].as_str(), Some("message" | "reply"))
            })
            .unwrap_or_else(|| panic!("{id}: {written:#?}"))
    };
    let placed = |id: u64| {
        let line = of(id);
        (
            line["thread"].clone(),
            line["quote"].clone(),
            line["answers"].clone(),
        )
    };
    let null = Value::Null;
    let task = json!("task-617");
    assert_eq!(
        placed(3),
        (
            task.clone(),
            json!({ "task": 617, "line": "#617: Pick A or B" }),
            null.clone()
        )
    );
    // ^ 5 keeps its id for the first part; 21 and 22 are the others, past `next_id`.
    assert_eq!(placed(5), (null.clone(), json!(2), json!([2])));
    assert_eq!(placed(21), (task.clone(), json!(3), json!([3])));
    assert_eq!(placed(22), (null.clone(), json!(4), json!([4])));
    assert_eq!(of(5)["text"], "All fixed.");
    assert!(of(5)["usage"].is_null() && of(22)["usage"].is_object());
    assert_eq!(placed(6), (json!("reply-22"), json!(22), null.clone()));
    assert_eq!(of(6)["text"], "only in the notices");

    assert_eq!(placed(10), (task.clone(), json!(7), json!([7])));
    assert_eq!(placed(23), (task.clone(), json!(8), json!([8])));
    assert_eq!(placed(24), (null.clone(), json!(9), json!([9])));
    // ^ The question is with its own words, not the thread's first part.
    assert!(of(10)["asks"].is_null() && of(23)["asks"].is_null());
    assert_eq!(of(24)["asks"], true);
    assert_eq!(placed(11), (task.clone(), json!(10), null.clone()));
    // ^ Message 11 closed the question by quoting the reply, so it stays closed: `answered`
    // follows it, as does the log's own dismiss, both naming the entry that asks.
    let answered: Vec<u64> = written
        .iter()
        .filter(|line| line["kind"] == "answered")
        .filter_map(|line| line["id"].as_u64())
        .collect();
    assert_eq!(answered, [24, 24]);
    assert!(written
        .iter()
        .any(|line| line["kind"] == "thread_read" && line["key"] == "reply-24"));

    assert_eq!(
        placed(12),
        (json!("task-7"), json!({ "check": "c1" }), null.clone())
    );
    assert_eq!(placed(14), (null.clone(), json!(13), json!([13])));
    let pointer = of(25);
    assert_eq!(
        (
            &pointer["thread"],
            &pointer["see"],
            &pointer["answers"],
            &pointer["text"]
        ),
        (&json!("task-7"), &json!(14), &json!([12]), &json!(""))
    );

    // ^ The muted line becomes a bubble, and its thread does not turn unread for it.
    assert!(of(16)["quiet"].is_null(), "{}", of(16));
    assert!(written
        .iter()
        .any(|line| line["kind"] == "thread_read" && line["key"] == "task-3"));
    assert_eq!(
        (&of(17)["quiet"], &of(19)["quiet"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(placed(16).0, json!("task-3"));
    assert_eq!(placed(20), (null.clone(), null.clone(), null.clone()));
    assert_eq!(of(20)["text"], "> a line of their own\n\nsee above");
    assert_eq!(dir.read_state().unwrap().next_id, 25);

    // ^ Read back, every line parses and the rows stand where the fields say.
    let log = dir.read_log().unwrap();
    let rows = chat_rows(
        &log.iter().collect::<Vec<_>>(),
        &[],
        &[],
        &[],
        &Names { own: "Atlas" },
    );
    let row = |key: &str| rows.iter().find(|row| row.key == key).unwrap();
    assert_eq!(row("reply-21").thread.as_deref(), Some("task-617"));
    assert_eq!(row("reply-21").quoted.as_deref(), Some("지금도 오버뷰"));
    assert_eq!(row("message-6").quoted.as_deref(), Some("Done."));
    assert!(chat::open_asks(&log, &[], "demo", 2_000).is_empty());

    // ^ Old lines beside rewritten ones, as a run that stopped between files leaves them: a
    // second run keeps what the first wrote. A reply over two places that quotes no message's
    // words keeps the quote it had, and the other message gets a pointer.
    let path = dir.path.join("log.jsonl");
    let mut text = fs::read_to_string(&path).unwrap();
    for line in [
        json!({ "unix_ms": 2_000, "kind": "message", "id": 30, "from": "owner", "text": "m" }),
        json!({ "unix_ms": 2_001, "kind": "message", "id": 31, "from": "owner", "text": "n",
            "thread": "task-3" }),
        json!({ "unix_ms": 2_002, "kind": "reply", "id": 32, "to": [30, 31], "quote": 30,
            "text": "> words of neither\n\nBoth." }),
    ] {
        text.push_str(&format!("{line}\n"));
    }
    fs::write(&path, text).unwrap();
    assert!(chat_migrate::migrate(&dir).unwrap());
    let again: Vec<Value> = fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let of = |id: u64| {
        again
            .iter()
            .find(|line| line["id"] == id && line["kind"] != "answered")
    };
    assert_eq!(of(12).unwrap()["quote"], json!({ "check": "c1" }));
    assert_eq!(of(3).unwrap()["quote"]["task"], 617);
    let both = of(32).unwrap();
    assert_eq!(
        (&both["text"], &both["quote"], &both["thread"]),
        (&json!("Both."), &json!(30), &json!("task-3"))
    );

    // ^ An old Reply on a To check item wrote the item and its verdict into the owner's words:
    // those lines go; words that name another item are the owner's own.
    let said = |id: u64, text: &str| {
        json!({ "unix_ms": 2_002, "kind": "message", "id": id, "from": "owner",
            "quote": { "check": "c1" }, "thread": "task-7", "text": text })
    };
    let text = fs::read_to_string(&path).unwrap();
    let lines = [
        said(33, "To check c1 replied: To check c2 replied 뭐야"),
        said(34, "To check c1 failed: cut off"),
        said(35, "To check c2 replied: typed by hand"),
    ];
    fs::write(
        &path,
        format!("{text}{}\n{}\n{}\n", lines[0], lines[1], lines[2]),
    )
    .unwrap();
    assert!(chat_migrate::migrate(&dir).unwrap());
    let words: Vec<String> = fs::read_to_string(&path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<Value>(line).unwrap())
        .filter(|line| {
            line["kind"] == "message"
                && line["id"]
                    .as_u64()
                    .is_some_and(|id| (33..=35).contains(&id))
        })
        .map(|line| line["text"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        words,
        [
            "To check c2 replied 뭐야",
            "cut off",
            "To check c2 replied: typed by hand"
        ]
    );
    assert!(!chat_migrate::migrate(&dir).unwrap());

    // ^ The web server's sweep: it comes back for a chat once its old host has left, and a
    // rewrite that fails then is said, not dropped.
    let after_the_host_left = |break_the_list: bool| -> Vec<String> {
        let old = json!({ "unix_ms": 2_003, "kind": "reply", "id": 40, "to": [], "text": "late" });
        let text = fs::read_to_string(&path).unwrap();
        fs::write(&path, format!("{text}{old}\n")).unwrap();
        let host = std::os::unix::net::UnixListener::bind(dir.socket_path()).unwrap();
        let (say, said) = std::sync::mpsc::channel();
        chat_migrate::sweep_until_done(Duration::from_millis(10), move |problem| {
            say.send(problem.to_string()).unwrap()
        });
        if break_the_list {
            let list = state.join("wsx/tasks").join(PROJECT).join("checks.jsonl");
            fs::remove_file(&list).unwrap();
            fs::create_dir(&list).unwrap();
        }
        drop(host);
        fs::remove_file(dir.socket_path()).unwrap();
        // ^ The channel closes when the sweep has ended.
        std::iter::from_fn(|| match said.recv_timeout(Duration::from_secs(20)) {
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => panic!("the sweep goes on"),
            problem => problem.ok(),
        })
        .collect()
    };
    let old_lines = || fs::read_to_string(&path).unwrap().contains(r#""to":["#);
    assert_eq!(after_the_host_left(false), Vec::<String>::new());
    assert!(!old_lines());
    let problems = after_the_host_left(true);
    assert!(
        problems.len() == 1 && problems[0].starts_with("cannot rewrite chat demo"),
        "{problems:?}"
    );
    assert!(old_lines());
    fs::remove_dir_all(&state).unwrap();
}
