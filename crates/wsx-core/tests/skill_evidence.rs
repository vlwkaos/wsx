//! Evidence of a repeated workflow: the same run of commands in several landed tasks' logs.
//! ref: docs/skills.md "Evidence"

use serde_json::json;
use std::fs;
use std::path::Path;
use wsx_core::skill::evidence::find;
use wsx_core::task::store::{TaskDir, RECORD_FILE};
use wsx_core::task::LogEvent;

const PROJECT: &str = "demo-0a1b2c3d";

/// A task of the project in `state` whose log holds one tool line per entry of `lines`.
fn task(state: &str, lines: &[&str]) -> u32 {
    let dir = TaskDir::allocate(PROJECT).unwrap();
    let record = json!({
        "id": dir.id, "project": "demo", "project_id": PROJECT, "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": format!("wsx/t{}", dir.id),
        "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "m",
        "checks": [], "agent_session": null, "state": state, "revision": 1,
        "created_unix_ms": 1, "updated_unix_ms": 2,
    });
    fs::write(dir.file(RECORD_FILE), serde_json::to_vec(&record).unwrap()).unwrap();
    for line in lines {
        dir.append(LogEvent::Agent {
            text: line.to_string(),
            said: false,
        })
        .unwrap();
    }
    dir.id
}

#[test]
fn a_run_of_commands_that_three_landed_tasks_share_is_a_candidate() {
    let home = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("skill-evidence-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    fs::create_dir_all(&home).unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("WSX_HOME", home.canonicalize().unwrap()) };

    // The release steps, each task with its own glue, paths and flags.
    let a = task(
        "landed",
        &[
            "Bash cd /Users/someone/ws/app; cargo build -p wsx && cargo nextest run --workspace",
            "Bash sed -n 1,5p crates/a.rs | head -3",
            "Bash scripts/release.sh --dry-run",
            "Bash git commit -qm one",
        ],
    );
    let b = task(
        "landed",
        &[
            "Bash cargo build --release",
            "Read crates/x.rs",
            "Bash ls -la; cargo nextest run -p wsx-core",
            "Bash scripts/release.sh",
            "Bash git commit -qm two",
        ],
    );
    let c = task(
        "landed",
        &[
            "Bash cargo build",
            "Bash cargo build",
            "Bash cargo nextest run",
            "Bash scripts/release.sh --execute",
            "Bash git commit -qm three",
        ],
    );
    // Landed with nothing alike, and a task still in review with the same run.
    task("landed", &["Bash git commit -qm four"]);
    task(
        "ready",
        &[
            "Bash cargo build",
            "Bash cargo nextest run",
            "Bash scripts/release.sh",
        ],
    );

    let found = find(PROJECT, 3);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        found[0].steps,
        ["cargo build", "cargo nextest", "scripts/release.sh"],
        "glue, flags and paths are dropped; a commit every task makes tells nothing"
    );
    assert_eq!(found[0].sources, [a, b, c].map(|id| format!("task:{id}")));
    assert!(
        !serde_json::to_string(&found).unwrap().contains("/Users"),
        "no path of a task reaches a candidate"
    );
    assert!(find(PROJECT, 4).is_empty(), "three tasks are not four");
}
