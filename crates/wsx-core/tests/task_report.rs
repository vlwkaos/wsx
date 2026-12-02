//! `report.md` holds the git facts only; the report every reader sees (`report::compose`) takes
//! the state from the record and the summary, evidence, To check items and left-open items from
//! `result.json`, so a change to either shows without the file being written again. Real files in
//! a temp state folder, through the store. ref: docs/tasks.md "Checks, revisions and report"

use serde_json::json;
use std::fs;
use wsx_core::task::report;
use wsx_core::task::store::{TaskDir, LOG_FILE, RECORD_FILE, REPORT_FILE, RESULT_FILE};

const PROJECT: &str = "demo-0a1b2c3d";

fn record(id: u32, state: &str) -> serde_json::Value {
    json!({
        "id": id, "project": "demo", "project_id": PROJECT, "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": format!("wsx/t{id}"),
        "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "m",
        "checks": [], "agent_session": null, "state": state, "revision": 1,
        "created_by": "owner", "created_unix_ms": 1, "updated_unix_ms": 2,
    })
}

#[test]
fn the_report_reads_the_result_when_asked_and_the_file_holds_git_facts_only() {
    let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("report-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    fs::create_dir_all(&state).unwrap();
    let state = state.canonicalize().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", &state) };

    let dir = TaskDir::allocate(PROJECT).unwrap();
    let write = |name: &str, body: String| fs::write(dir.file(name), body).unwrap();
    write(RECORD_FILE, record(dir.id, "ready").to_string());
    write(
        LOG_FILE,
        json!({ "unix_ms": 1, "kind": "revision", "revision": 1, "commit": "0123456789abcdef" })
            .to_string()
            + "\n",
    );
    write(REPORT_FILE, "## Changes\n\nNo commits.\n".into());
    let result = |summary: &str, left: &str| {
        json!({ "result": {
            "status": "done", "summary": summary,
            "evidence": [{ "check": "it runs", "proof": "cargo test" }],
            "human_verify": [{ "check": "look at it", "pass_if": "it looks right" }],
            "left_open": [left],
        }})
        .to_string()
    };
    write(RESULT_FILE, result("first words", "one thing"));

    let report_of = |dir: &TaskDir| report::compose(dir, &dir.read_record().unwrap()).unwrap();
    let first = report_of(&dir);
    let headings: Vec<&str> = first.lines().filter(|l| l.starts_with("## ")).collect();
    assert_eq!(
        headings,
        [
            "## Summary",
            "## Changes",
            "## Evidence",
            "## To check",
            "## Left open"
        ],
        "{first}"
    );
    for part in [
        "State `ready`",
        "first words",
        "No commits.",
        "- it runs: `cargo test`",
        "- [ ] look at it (pass if: it looks right)",
        "- one thing",
    ] {
        assert!(first.contains(part), "{part}: {first}");
    }

    // ^ The result and the state change; the file is not written again, the report follows.
    write(RESULT_FILE, result("second words", "another thing"));
    write(RECORD_FILE, record(dir.id, "landed").to_string());
    let second = report_of(&dir);
    assert!(
        second.contains("State `landed`")
            && second.contains("second words")
            && second.contains("- another thing")
            && !second.contains("first words"),
        "{second}"
    );
    assert_eq!(
        fs::read_to_string(dir.file(REPORT_FILE)).unwrap(),
        "## Changes\n\nNo commits.\n"
    );
    // ^ No revision, no report.
    fs::remove_file(dir.file(REPORT_FILE)).unwrap();
    assert!(report::compose(&dir, &dir.read_record().unwrap()).is_none());
    let _ = fs::remove_dir_all(&state);
}
