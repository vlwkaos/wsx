//! A language's edit loop is a profile in config (docs/tasks.md "Profiles"): a project whose
//! tree matches a profile's `detect` has its `quick` and `scoped` commands in the worker's start
//! block, and `wsx task scoped` answers the worker, through its host's broker, with the
//! `scoped` command over the parts its edits touched. Real host binary, fake Claude
//! (`scripts/fake-claude-stream.py`).

#![cfg(target_os = "macos")]

mod common;

use common::Fixture;
use serde_json::Value;
use std::fs;

/// Files of the fixture's project, committed before the task starts.
fn commit_files(fixture: &Fixture, files: &[(&str, &str)]) {
    for (path, text) in files {
        let path = fixture.root.join("project").join(path);
        fs::create_dir_all(path.parent().unwrap()).expect("folder");
        fs::write(path, text).expect("write a file");
    }
    fixture.git(&["add", "."]);
    fixture.git(&["commit", "-q", "-m", "files"]);
}

/// What the worker was told at its start, and what `wsx task scoped` answered it.
fn worker(fixture: &Fixture, prompt: &str) -> (String, Value) {
    let id = fixture.new_task(prompt);
    let task = fixture.settled(&id);
    assert_eq!(task["state"], "ready", "{}", fixture.log(&task));
    let traces = fixture.traces();
    let instructions = traces
        .iter()
        .find_map(|t| {
            t["instructions"]
                .as_str()
                .filter(|text| text.starts_with("You are a task worker"))
        })
        .expect("a worker launch")
        .to_string();
    let scoped = traces
        .iter()
        .rev()
        .find_map(|t| t.get("scoped").cloned())
        .expect("a scoped trace");
    (instructions, scoped)
}

const CRATES: [(&str, &str); 4] = [
    ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
    ("crates/a/Cargo.toml", "[package]\nname = \"alpha\"\n"),
    ("crates/b/Cargo.toml", "[package]\nname = \"beta\"\n"),
    (
        "crates/b/inner/Cargo.toml",
        "[package]\nname = \"beta-inner\"\n",
    ),
];

// ref: docs/tasks.md "Profiles"
#[test]
fn a_project_with_a_cargo_toml_gets_the_rust_profile_and_its_touched_units() {
    let fixture = Fixture::new();
    commit_files(&fixture, &CRATES);
    let (instructions, scoped) = worker(&fixture, "SCOPED WORK crates/a/new.txt");
    assert!(
        instructions.contains(
            "Edit loop (rust): after each edit run `CARGO_INCREMENTAL=1 cargo check --workspace --all-targets --locked`. \
             To test what you touched run `wsx task scoped`"
        ),
        "{instructions}"
    );
    assert!(instructions.contains("Leave the full build and all the checks to the host"));
    assert_eq!(scoped[0], 0, "{scoped}");
    assert_eq!(scoped[1], "cargo nextest run --locked -p alpha\n");
}

#[test]
fn a_project_with_no_marker_gets_no_profile() {
    let fixture = Fixture::new();
    let (instructions, scoped) = worker(&fixture, "SCOPED WORK a.txt");
    assert!(!instructions.contains("Edit loop"), "{instructions}");
    assert!(
        scoped[1].as_str().unwrap().starts_with("no touched part"),
        "{scoped}"
    );
}

#[test]
fn a_profile_added_only_in_config_is_detected_and_used_without_code() {
    let fixture = Fixture::with_tasks_config(
        "  profiles:\n    go:\n      detect: [\"**/go.mod\"]\n      quick: go vet ./...\n      \
         scoped: go test {units}\n      unit: { marker: go.mod, arg: \"{dir}/...\" }\n",
    );
    commit_files(
        &fixture,
        &[
            ("svc/go.mod", "module example.com/svc\n"),
            ("svc/pkg/x.go", "package pkg\n"),
        ],
    );
    let (instructions, scoped) = worker(&fixture, "SCOPED WORK svc/pkg/new.txt");
    assert!(
        instructions.contains("Edit loop (go): after each edit run `go vet ./...`. "),
        "{instructions}"
    );
    assert!(!instructions.contains("(rust)"), "{instructions}");
    assert_eq!(scoped[1], "go test ./svc/...\n");
}

#[test]
fn a_project_turns_a_shipped_profile_off_and_a_profile_env_reaches_the_worker() {
    let off = Fixture::with_tasks_config("  profiles:\n    rust: { detect: [] }\n");
    commit_files(&off, &CRATES);
    let (instructions, _) = worker(&off, "SCOPED WORK crates/a/new.txt");
    assert!(!instructions.contains("Edit loop"), "{instructions}");

    // ^ `tasks.env` wins over a profile's own variable of the same name.
    let env = Fixture::with_tasks_config(
        "  env: { SHARED: tasks }\n  profiles:\n    rust: { env: { SHARED: profile, ONLY: profile } }\n",
    );
    commit_files(&env, &CRATES);
    let id = env.new_task("WORK e.txt");
    let task = env.settled(&id);
    assert_eq!(task["record"]["env"]["SHARED"], "tasks");
    assert_eq!(task["record"]["env"]["ONLY"], "profile");
}

#[test]
fn a_profile_that_cannot_run_is_refused_by_name() {
    let fixture = Fixture::with_tasks_config("  profiles:\n    go: { scoped: go test }\n");
    let said = fixture.refusal(&["task", "new", "WORK a.txt"]);
    assert!(
        said.contains("tasks.profiles.go.scoped must hold {units}"),
        "{said}"
    );
}
