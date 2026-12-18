//! A task's look is posted once per round of work: the newest look of the round, when the task
//! becomes ready, blocked or waits on the owner. A step's look in the middle of a turn is kept with
//! the task (its pictures stay in `captures/`) and posts no message. Real host binary, fake Claude
//! (`scripts/fake-claude-stream.py`). ref: docs/tasks.md "Looks"

#![cfg(target_os = "macos")]

mod common;

use common::{owner_steps, Fixture};
use serde_json::Value;
use std::fs;
use std::path::Path;
use std::time::Duration;

/// The look messages of the main chat: from events, with pictures.
fn looks(fixture: &Fixture) -> Vec<Value> {
    fixture.json(&["chat", "read", "--json"])["entries"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|entry| {
            entry["from"] == "events"
                && entry["short"]
                    .as_array()
                    .is_some_and(|short| short.iter().any(|short| short["pictures"].is_array()))
        })
        .collect()
}

#[test]
fn three_steps_that_each_show_a_look_post_one_message_with_the_last() {
    let fixture = Fixture::new();
    owner_steps(
        &fixture,
        &[
            ("one", "WORK a.txt LOOK .work/look/one.png"),
            ("two", "NOOP LOOK .work/look/two.png"),
            ("three", "NOOP LOOK .work/look/three.png"),
        ],
    );
    let id = fixture.new_task("BGRESULT NOOP");
    let task = fixture.settled(&id);
    assert_eq!(task["state"], "ready", "{task}");
    let posted = loop {
        let found = looks(&fixture);
        if !found.is_empty() {
            break found;
        }
        std::thread::sleep(Duration::from_millis(200));
    };
    // ^ A second post would come from its own thread within moments of the first.
    std::thread::sleep(Duration::from_secs(3));
    let after = looks(&fixture);
    assert_eq!(after.len(), 1, "{after:?}");
    assert_eq!(posted[0]["id"], after[0]["id"]);
    let words = after[0]["short"][0]["text"].as_str().unwrap_or_default();
    assert!(words.contains("three.png"), "the last look: {after:?}");

    // ^ The pictures of every step stay with the task.
    let folder = Path::new(task["log"].as_str().expect("the log"))
        .parent()
        .expect("the task folder");
    let captures = folder.join("captures");
    assert_eq!(fs::read_dir(captures).unwrap().count(), 3);
    // ^ Posted, the held look is let go: a restarted host would not post it again.
    assert!(!folder.join("held-look.json").exists());
}
