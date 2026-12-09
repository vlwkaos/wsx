//! A ready task says what to do, what to check and what lands, in one set of words
//! (`status::ready_ask`) that its chat row, For you, its thread and its status all read. One task
//! of each kind, as real files in a temp state folder. ref: docs/tasks.md "Ready"

use serde_json::{json, Value};
use std::fs;
use wsx_core::task::checks::{self, CheckItem};
use wsx_core::task::store::{TaskDir, RECORD_FILE, RESULT_FILE};
use wsx_core::task::{chats, ledger, needs, status, view, LogEvent, ReviewVerdict, TaskState};

const PROJECT: &str = "demo-0a1b2c3d";

/// The project's folder, whose config lands by hand.
fn project() -> std::path::PathBuf {
    std::path::PathBuf::from(std::env::var_os("XDG_STATE_HOME").unwrap()).join("p")
}

/// A ready task of 2 commits and 3 files whose one check passed; `extra` changes its record.
fn ready(extra: Value) -> TaskDir {
    let dir = TaskDir::allocate(PROJECT).unwrap();
    let mut record = json!({
        "id": dir.id, "project": "demo", "project_id": PROJECT, "project_path": project(),
        "default_branch": "main", "base": "abc", "branch": "wsx/t", "working_copy": "/p-t",
        "pane_id": null, "adapter": "claude", "model": "m", "checks": ["true"],
        "agent_session": null, "state": "ready", "revision": 1, "paths_total": 3, "commits": 2,
        "created_by": "owner", "created_unix_ms": 1, "updated_unix_ms": 2, "title": "Find by title",
    });
    record
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().cloned().unwrap_or_default());
    fs::write(dir.file(RECORD_FILE), serde_json::to_vec(&record).unwrap()).unwrap();
    let result = json!({
        "revision": 1,
        "result": { "summary": "Search matches titles.", "human_verify": [
            { "check": "the row", "captures": ["docs/row.png"] },
        ] },
        "checks": [{ "command": "true", "exit": 0, "timed_out": false, "output": "" }],
    });
    fs::write(dir.file(RESULT_FILE), serde_json::to_vec(&result).unwrap()).unwrap();
    dir
}

fn items(task: u32, state: &str, words: &[&str]) {
    let new = words.iter().map(|check| {
        serde_json::from_value::<CheckItem>(json!({
            "id": format!("c{task}-{check}"), "task": task, "revision": 1, "commit": "abc",
            "check": check, "pass_if": "it does", "state": state, "unix_ms": 5,
        }))
        .unwrap()
    });
    let new: Vec<CheckItem> = new.collect();
    checks::change(PROJECT, |_| Ok(new)).unwrap();
}

fn need(dir: &TaskDir) -> needs::Ask {
    needs::rows(&needs::Attention::read(PROJECT, false).asks)
        .into_iter()
        .find(|need| need.task == Some(dir.id))
        .unwrap_or_else(|| panic!("#{} is no need", dir.id))
}

fn label(dir: &TaskDir) -> (String, &'static str) {
    let record = dir.read_record().unwrap();
    let status = status::status(dir, &record, &Default::default(), 1000);
    (status.label, status.kind)
}

#[test]
fn each_kind_of_ready_task_says_what_to_do_check_and_land() {
    let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("ready-notice-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    fs::create_dir_all(&state).unwrap();
    let state = state.canonicalize().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", &state) };
    fs::create_dir_all(project()).unwrap();
    fs::write(
        project().join("wsx.config.yml"),
        "tasks:\n  land:\n    auto: false\n",
    )
    .unwrap();
    chats::create(PROJECT, "demo", None, None, false).unwrap();

    // Two items to check: the first is named, and the ask has no second copy of the pictures.
    let two = ready(json!({}));
    items(two.id, "open", &["The title fits", "The words stand out"]);
    let said = need(&two);
    assert_eq!(said.line, "#1: open, check 2 things, then Land");
    assert_eq!(said.check, "First: The title fits");
    assert_eq!(said.lands, "2 commits, 3 files");
    assert_eq!(
        said.text,
        "**Check the 2 things below, then Land.**\n\nLands 2 commits, 3 files on main.\n\n\
         Search matches titles."
    );
    assert_eq!(
        label(&two),
        ("Ready: check 2 things, then Land".into(), "ready")
    );
    let record = two.read_record().unwrap();
    let words = status::status(&two, &record, &Default::default(), 1000);
    assert!(
        words.rest().starts_with("Checks 1 of 1 passed"),
        "{}",
        words.sentence
    );

    // Nothing to check: the checks say so, and the result's pictures are in the ask.
    let none = ready(json!({}));
    let said = need(&none);
    assert_eq!(said.line, "#2: open and Land, nothing to check");
    assert_eq!(said.check, "The checks passed");
    assert!(
        said.text.ends_with("![the row](task/2/docs/row.png)"),
        "{}",
        said.text
    );
    assert_eq!(label(&none).0, "Ready: Land it, nothing to check");

    // Every item decided.
    let checked = ready(json!({}));
    items(checked.id, "passed", &["a", "b"]);
    let said = need(&checked);
    assert_eq!(
        (said.line.as_str(), said.check.as_str()),
        ("#3: open and Land", "All 2 checked")
    );

    // It changed nothing: a close ends it, not a land.
    let unchanged = ready(json!({ "paths_total": 0, "commits": 0 }));
    let said = need(&unchanged);
    assert_eq!(said.line, "#4: open and close it, it changed nothing");
    assert_eq!(
        (said.check.as_str(), said.lands.as_str(), said.close),
        ("", "", true)
    );
    let (_, kind) = label(&unchanged);
    assert_eq!(
        view::owner_actions(TaskState::Ready, None, Some(kind)),
        ["close", "hand"]
    );

    let held = ready(json!({ "hold": "try the new search on a phone" }));
    let said = need(&held);
    assert_eq!(said.line, "#5: open, try it, then Land");
    assert_eq!(said.check, "try the new search on a phone");

    // A hold has nothing to keep back: it is closed, and the hold's words are what to check.
    let empty = ready(json!({ "paths_total": 0, "commits": 0, "hold": "read the report" }));
    let said = need(&empty);
    assert_eq!(said.line, "#6: open and close it, it changed nothing");
    assert_eq!((said.check.as_str(), said.close), ("read the report", true));
    assert_eq!(label(&empty).1, "unchanged");

    let stopped = ready(json!({ "waiting": {
        "on": "land_stopped", "reason": "main has uncommitted changes", "since_unix_ms": 3,
    } }));
    let said = need(&stopped);
    assert_eq!(said.line, "#7: open: the land stopped");
    assert_eq!(said.check, "main has uncommitted changes");

    let refused = ready(json!({}));
    items(refused.id, "open", &["still open"]);
    refused
        .append(LogEvent::Review {
            revision: 1,
            round: 1,
            verdict: ReviewVerdict::Changes,
            findings: vec!["the test is missing".into()],
            agent: "m".into(),
            usage: None,
        })
        .unwrap();
    let said = need(&refused);
    assert_eq!(said.line, "#8: open: the review did not pass");
    assert_eq!(said.check, "the test is missing");

    // For you has the row's words, with the title beside them.
    let you = needs::rows(&needs::Attention::read(PROJECT, false).asks);
    let first = you.iter().find(|item| item.task == Some(two.id)).unwrap();
    assert_eq!(first.line, "#1: open, check 2 things, then Land");
    let title = first.title.clone();
    assert!(!title.is_empty(), "the title beside the words");

    // An agent reads neither the words nor the title of what waits in a private chat.
    let hidden = ledger::for_agent(json!({
        "chats": [{ "name": first.chat, "private": true }], "for_you": you,
    }));
    let hidden = hidden["for_you"].to_string();
    assert!(
        !hidden.contains(&title) && !hidden.contains("then Land"),
        "{hidden}"
    );
    // Many captures: the first picture of each item, four of them, and where the rest are.
    let many = ready(json!({}));
    let human_verify: Vec<Value> = (0..6)
        .map(|n| json!({ "check": format!("item {n}"), "captures": [format!("docs/{n}-a.png"), format!("docs/{n}-b.png")] }))
        .collect();
    let result = json!({ "revision": 1, "result": { "summary": "S.", "human_verify": human_verify },
        "checks": [{ "command": "true", "exit": 0, "timed_out": false, "output": "" }] });
    fs::write(many.file(RESULT_FILE), serde_json::to_vec(&result).unwrap()).unwrap();
    let text = need(&many).text;
    assert_eq!(text.matches("![").count(), 4, "{text}");
    assert!(
        text.contains(&format!("](task/{}/docs/3-a.png)", many.id)) && !text.contains("-b.png"),
        "{text}"
    );
    assert!(text.ends_with("2 more in `docs`"), "{text}");

    let _ = fs::remove_dir_all(&state);
}
