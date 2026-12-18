//! A look is a plain message of a task in its thread (`Short::look`), with the pictures inline.
//! What makes it the owner's turn comes from the log alone: the newest look of a task that the
//! owner has not answered in the task's thread, while the task is open. Nothing is stored per
//! picture, and nothing reads `checks.jsonl` any more. ref: docs/tasks.md "Looks"

use serde_json::{json, Value};
use std::fs;
use wsx_core::task::chat::{chat_rows, Names, RowKind};
use wsx_core::task::chat_host::{ChatEntry, Thread};
use wsx_core::task::needs::{AskKind, Attention};
use wsx_core::task::store::{TaskDir, RECORD_FILE};
use wsx_core::task::thread::waiting_looks;
use wsx_core::task::{chats, media, pictures, WorkerResult};

const PROJECT: &str = "look-0a1b2c3d";

fn log(lines: &[Value]) -> Vec<ChatEntry> {
    lines
        .iter()
        .map(|line| serde_json::from_value(line.clone()).unwrap())
        .collect()
}

fn look(id: u64, at: u64, task: u32, say: &str) -> Value {
    json!({ "kind": "message", "id": id, "unix_ms": at, "from": "events", "text": "showed",
        "short": [{ "task": task, "text": say, "wakes": false, "pictures": ["captures/l1-0.png"] }] })
}

fn owner(id: u64, at: u64, thread: Option<&str>) -> Value {
    json!({ "kind": "message", "id": id, "unix_ms": at, "from": "owner", "text": "nice",
        "thread": thread })
}

#[test]
fn a_result_with_pictures_is_one_message_of_the_task_in_its_thread() {
    let entries = log(&[
        // ^ An event line of the task with no picture is no message.
        json!({ "kind": "message", "id": 1, "unix_ms": 1, "from": "events", "text": "#7 ready",
            "short": [{ "task": 7, "text": "#7 ready" }] }),
        look(
            2,
            2,
            7,
            "it's changed; it should look like this now, check it",
        ),
    ]);
    let rows = chat_rows(
        &entries.iter().collect::<Vec<_>>(),
        &[],
        &[],
        &[],
        &Names { own: "lead" },
    );
    assert_eq!(rows.len(), 1, "{rows:?}");
    let row = &rows[0];
    assert_eq!(row.kind, RowKind::Message);
    assert_eq!(row.name.as_deref(), Some("#7"));
    // ^ It is in the task's topic once the chat is arranged (`thread::arrange`).
    assert_eq!(row.task, Some(7));
    assert_eq!(
        row.text,
        "it's changed; it should look like this now, check it"
    );
    assert_eq!(row.pictures, ["captures/l1-0.png"]);
}

#[test]
fn the_newest_look_waits_until_the_owner_writes_in_its_thread() {
    // ^ Task 7 is in topic reply-40, task 8 in reply-41.
    let topic_of = |task: u32| match task {
        7 => Some(Thread::Reply(40)),
        8 => Some(Thread::Reply(41)),
        _ => None,
    };
    let say = |entries: &[Value]| -> Vec<(u32, String)> {
        waiting_looks(&log(entries), topic_of)
            .into_iter()
            .map(|look| (look.task, look.say))
            .collect()
    };
    // ^ Waits: the look is the newest message of the task's thread.
    assert_eq!(say(&[look(1, 1, 7, "a")]), [(7, "a".into())]);
    // ^ A newer look replaces the older one: one wait for each task.
    assert_eq!(
        say(&[look(1, 1, 7, "a"), look(2, 2, 7, "b")]),
        [(7, "b".into())]
    );
    // ^ The owner writing in the topic ends it; writing in the main chat or another topic does not.
    assert!(say(&[look(1, 1, 7, "a"), owner(2, 2, Some("reply-40"))]).is_empty());
    assert_eq!(
        say(&[
            look(1, 1, 7, "a"),
            owner(2, 2, None),
            owner(3, 3, Some("reply-41"))
        ]),
        [(7, "a".into())]
    );
    // ^ A look after the owner's words is a new wait.
    assert_eq!(
        say(&[
            look(1, 1, 7, "a"),
            owner(2, 2, Some("reply-40")),
            look(3, 3, 7, "c")
        ]),
        [(7, "c".into())]
    );
}

fn record(id: u32, state: &str) -> Value {
    json!({
        "id": id, "project": "look", "project_id": PROJECT, "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": format!("wsx/t{id}"),
        "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "m",
        "checks": [], "agent_session": null, "state": state, "revision": 0,
        "created_by": "owner", "created_unix_ms": 1, "updated_unix_ms": 2,
        "topic": "message-7",
    })
}

#[test]
fn a_look_asks_while_its_task_is_open_and_no_file_of_old_checks_is_read() {
    let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("look-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    fs::create_dir_all(&state).unwrap();
    let state = state.canonicalize().unwrap();
    // SAFETY: this file has one test that reads the environment; nothing else does meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", &state) };

    let home = chats::create(PROJECT, "demo", None, None, false).unwrap();
    let open = TaskDir::allocate(PROJECT).unwrap();
    fs::write(
        open.file(RECORD_FILE),
        serde_json::to_vec(&record(open.id, "working")).unwrap(),
    )
    .unwrap();
    let landed = TaskDir::allocate(PROJECT).unwrap();
    fs::write(
        landed.file(RECORD_FILE),
        serde_json::to_vec(&record(landed.id, "landed")).unwrap(),
    )
    .unwrap();
    // ^ A list of the old To check items is left in the project's folder: nothing reads it.
    let tasks = open.path.parent().unwrap();
    fs::write(
        tasks.join("checks.jsonl"),
        "not json at all\n{\"id\":\"c1\",\"state\":\"open\"}\n",
    )
    .unwrap();

    let read = |home: &wsx_core::task::store::ChatDir| {
        let asks = Attention::read(PROJECT, false).of(home.name());
        asks.iter()
            .map(|ask| (ask.kind, ask.task, ask.line.clone()))
            .collect::<Vec<_>>()
    };
    assert!(read(&home).is_empty());
    home.append(serde_json::from_value(look(1, 10, open.id, "it will change like this")).unwrap())
        .unwrap();
    home.append(serde_json::from_value(look(2, 11, landed.id, "it changed")).unwrap())
        .unwrap();
    assert_eq!(
        read(&home),
        [(
            AskKind::Look,
            Some(open.id),
            format!("#{}: it will change like this", open.id)
        )],
        "the landed task asks nothing"
    );
    home.append(serde_json::from_value(owner(3, 12, Some("message-7"))).unwrap())
        .unwrap();
    assert!(read(&home).is_empty(), "the owner's words end the wait");

    // ^ Only an image or a video inside the working copy is kept with the task.
    let base = state.join("copy");
    let (copy, elsewhere) = (base.join("in"), base.join("out"));
    fs::create_dir_all(&copy).unwrap();
    fs::create_dir_all(&elsewhere).unwrap();
    let png = [b"\x89PNG\r\n\x1a\n".as_slice(), &[0; 32]].concat();
    fs::write(copy.join("a.png"), &png).unwrap();
    fs::write(copy.join("notes.txt"), "words").unwrap();
    fs::write(elsewhere.join("b.png"), &png).unwrap();
    std::os::unix::fs::symlink(elsewhere.join("b.png"), copy.join("link.png")).unwrap();
    let load = |path: &str| pictures::load(&copy, path);
    let first = load("a.png").unwrap();
    let kept = pictures::save(&open, 1700, 0, &first).unwrap();
    assert_eq!(kept, "captures/l1700-0.png");
    assert!(!pictures::removed(&open, &kept));
    assert_eq!(pictures::read(&open, &kept).unwrap().1, "image/png");
    for refused in ["notes.txt", "link.png", "../out/b.png", "missing.png"] {
        assert!(load(refused).is_err(), "{refused}");
    }
    // ^ A new picture written over the same path is a new look; the same bytes repeat it,
    // whatever the words.
    let same = pictures::signature(&[load("a.png").unwrap()]);
    assert_eq!(same, pictures::signature(&[first]));
    fs::write(copy.join("a.png"), [png.as_slice(), &[1]].concat()).unwrap();
    assert_ne!(same, pictures::signature(&[load("a.png").unwrap()]));

    // ^ A round's look is held in the task's folder until it posts, so a host that restarts finds it.
    assert!(pictures::held(&open).is_none());
    let held = pictures::Held {
        signature: pictures::signature(&[load("a.png").unwrap()]),
        parts: pictures::parts("it changed", &[("a.png".to_string(), kept.clone())]),
    };
    pictures::hold(&open, &held).unwrap();
    assert_eq!(pictures::held(&open), Some(held));
    pictures::release(&open);
    assert!(pictures::held(&open).is_none());

    // ^ The media list marks a look's picture gone once its file is: this one is kept, the other task's is not.
    pictures::save(&open, 1, 0, &load("a.png").unwrap()).unwrap();
    let page = media::list(PROJECT, &media::Filter::default(), &copy).unwrap();
    let gone: Vec<_> = page
        .items
        .iter()
        .map(|item| (item.task, item.gone))
        .collect();
    assert_eq!(gone, [(Some(landed.id), true), (Some(open.id), false)]);
    assert!(pictures::read(&open, "captures/../record.json").is_err());
    fs::remove_dir_all(&state).unwrap();
}

#[test]
fn a_result_of_before_looks_still_reads_and_shows_nothing() {
    let old: WorkerResult = serde_json::from_value(json!({
        "status": "done", "summary": "s",
        "human_verify": [{ "check": "x", "captures": ["a.png"] }],
    }))
    .unwrap();
    assert!(old.look.pictures.is_empty() && old.look.say.is_empty());
    let new: WorkerResult = serde_json::from_value(json!({
        "status": "done", "look": { "say": "like this", "pictures": ["a.png"] },
    }))
    .unwrap();
    assert_eq!(
        (new.look.say.as_str(), new.look.pictures.len()),
        ("like this", 1)
    );
}

fn named(paths: &[&str]) -> Vec<(String, String)> {
    paths
        .iter()
        .enumerate()
        .map(|(k, path)| (path.to_string(), format!("captures/l9-{k}.png")))
        .collect()
}

fn text(words: &str) -> pictures::Part {
    pictures::Part::Text { text: words.into() }
}

fn picture(k: usize) -> pictures::Part {
    pictures::Part::Picture {
        name: format!("captures/l9-{k}.png"),
    }
}

#[test]
fn a_marker_puts_its_picture_after_its_paragraph_and_unnamed_pictures_go_last() {
    let say = "Home opens first.\n![](.work/look/home.png)\n\nSettings: one card.\n![the card](settings.png)\nThread: a word in the bar.";
    let parts = pictures::parts(
        say,
        &named(&[
            ".work/look/home.png",
            ".work/look/settings.png",
            ".work/look/extra.png",
        ]),
    );
    assert_eq!(
        parts,
        [
            text("Home opens first."),
            picture(0),
            text("Settings: one card."),
            picture(1),
            text("Thread: a word in the bar."),
            picture(2),
        ]
    );
    assert_eq!(
        pictures::words(&parts),
        "Home opens first.\n\nSettings: one card.\n\nThread: a word in the bar."
    );
    assert_eq!(
        pictures::names(&parts),
        [
            "captures/l9-0.png",
            "captures/l9-1.png",
            "captures/l9-2.png"
        ]
    );
}

#[test]
fn words_without_a_marker_keep_all_pictures_after_them_and_a_foreign_marker_stays_words() {
    let parts = pictures::parts("See ![x](nowhere.png) here.", &named(&["a.png", "b.png"]));
    assert_eq!(
        parts,
        [text("See ![x](nowhere.png) here."), picture(0), picture(1)]
    );
    // ^ A picture named twice sits at its first marker only.
    let twice = pictures::parts("![](a.png) and ![](a.png)", &named(&["a.png"]));
    assert_eq!(twice, [picture(0), text("and ![](a.png)")]);
}

#[test]
fn a_look_row_carries_the_stored_parts_and_an_older_look_has_none() {
    let parts = vec![text("one"), picture(0), text("two"), picture(1)];
    let stored =
        serde_json::to_value(wsx_core::task::chat_host::Short::look(7, parts.clone())).unwrap();
    assert_eq!(stored["text"], "one\n\ntwo");
    assert_eq!(
        stored["pictures"],
        json!(["captures/l9-0.png", "captures/l9-1.png"])
    );
    let entries = log(&[
        json!({ "kind": "message", "id": 2, "unix_ms": 2, "from": "events",
        "text": "showed", "short": [stored] }),
        look(3, 3, 8, "older"),
    ]);
    let rows = chat_rows(
        &entries.iter().collect::<Vec<_>>(),
        &[],
        &[],
        &[],
        &Names { own: "lead" },
    );
    assert_eq!(rows[0].parts, parts);
    assert_eq!(rows[0].text, "one\n\ntwo");
    assert!(rows[1].parts.is_empty() && rows[1].pictures == ["captures/l1-0.png"]);
}
