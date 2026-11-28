//! The status of a task that waits on the owner keeps the whole question for the page and one
//! line for its sentence. Real files in a temp state folder, through the store.

use serde_json::json;
use std::fs;
use wsx_core::task::status;
use wsx_core::task::store::{TaskDir, RECORD_FILE};
use wsx_core::task::{LogEvent, TaskRecord};

const PROJECT: &str = "demo-0a1b2c3d";
const SUMMARY: &str = "Three questions for you:\n1. Which type?\n2. Keep the name?\n3. Land it?";

fn task(on: &str, reason: &str, summary: &str) -> (TaskDir, TaskRecord) {
    let dir = TaskDir::allocate(PROJECT).unwrap();
    let record = json!({
        "id": dir.id, "project": "demo", "project_id": PROJECT, "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": format!("wsx/t{}", dir.id),
        "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "m",
        "checks": [], "agent_session": null, "state": "waiting", "revision": 0,
        "created_by": "owner", "created_unix_ms": 1, "updated_unix_ms": 2,
        "waiting": { "on": on, "reason": reason },
    });
    fs::write(dir.file(RECORD_FILE), serde_json::to_vec(&record).unwrap()).unwrap();
    dir.append(LogEvent::Result {
        status: "blocked".into(),
        summary: summary.into(),
        usage: None,
        denials: vec![],
        step: None,
        trigger: None,
        reexec: false,
    })
    .unwrap();
    let record = dir.read_record().unwrap();
    (dir, record)
}

#[test]
fn a_question_is_one_line_in_the_sentence_and_whole_on_the_page() {
    let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("cut-reason-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    fs::create_dir_all(&state).unwrap();
    let state = state.canonicalize().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", &state) };

    let (dir, record) = task("owner", SUMMARY, SUMMARY);

    // The sentence has one line; the question for the page has all of them.
    let shown = status::status(&dir, &record, &Default::default(), 10_000);
    assert!(!shown.sentence.contains('\n'), "{}", shown.sentence);
    assert_eq!(shown.ask().as_deref(), Some(SUMMARY));
    assert!(
        shown.rest().starts_with("Answer its chat"),
        "{}",
        shown.rest()
    );
    // ^ A pass leaves no folder; a failed run keeps it to read.
    let _ = fs::remove_dir_all(&state);
}
