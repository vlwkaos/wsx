//! The review job's reader's pass: its prompt holds it when the diff changes what a person reads
//! or clicks (`skills::kinds` names `ui`), and not otherwise. ref: docs/tasks.md "Review"

use std::path::Path;
use wsx_core::task::{review_instructions, READER_PASS};

fn prompt(paths: &[&str], project: &str) -> String {
    let paths: Vec<String> = paths.iter().map(|path| path.to_string()).collect();
    review_instructions(("main", Path::new("/copy")), project, &paths)
}

#[test]
fn a_presentation_diff_gets_the_readers_pass_and_another_does_not() {
    for paths in [
        &["crates/wsx-core/src/task/status.rs"][..],
        &["crates/wsx-web/web/asks.js"],
        &["src/lib.rs", "web/app.css"],
        &["app/locales/en.json"],
    ] {
        assert!(prompt(paths, "").contains(READER_PASS), "{paths:?}");
    }
    for paths in [
        &["crates/wsx-core/src/task/copy.rs"][..],
        &["src/main.rs", "Cargo.toml"],
        &["docs/tasks.md"],
        &[],
    ] {
        assert!(!prompt(paths, "").contains(READER_PASS), "{paths:?}");
    }
}

#[test]
fn the_pass_asks_for_the_changed_words_with_real_examples_and_a_changes_finding() {
    let pass = prompt(&["status.rs"], "Keep it short.");
    for part in [
        "real current examples",
        "without opening anything",
        "a finding",
        "better words",
    ] {
        assert!(pass.contains(part), "{part}");
    }
    // ^ The project's own review words follow the built-in prompt, never replace it.
    assert!(pass.ends_with("The project says: Keep it short."));
}
