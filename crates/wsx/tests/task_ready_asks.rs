//! What a ready or waiting task asks the owner for (`status::ready_ask`, the result's `question`
//! and `pull_request`), through the real host binary and fake Claude.
//! ref: docs/tasks.md "Ready"
#![cfg(target_os = "macos")]

mod common;

use common::Fixture;

// ^ A done result with a question is a blocked one: the task waits on the owner with the
// question as its row, and no revision is recorded for work that was not asked to be checked.
#[test]
fn a_done_result_that_asks_the_owner_waits_on_the_owner_with_its_question() {
    let fixture = Fixture::new();
    let id = fixture.new_task("OWNERQ WORK q.txt");
    let task = fixture.wait_task(&id, "the task waits on the owner", |task| {
        (task["state"] == "waiting").then(|| task.clone())
    });
    assert_eq!(task["record"]["waiting"]["on"], "owner", "{task}");
    assert_eq!(
        task["record"]["waiting"]["reason"], "Which of the two layouts do you want?",
        "{task}"
    );
    assert_eq!(task["result"]["result"]["status"], "blocked", "{task}");
    assert_eq!(task["status"]["kind"], "owner", "{task}");
    assert!(
        fixture
            .entries(&task)
            .iter()
            .all(|entry| entry["kind"] != "revision"),
        "{task}"
    );
}

// ^ A branch that carries the remote's own commits, declared as a pull request on a base in it,
// counts only its own work; its ready ask names the pull request, and the land ends the task
// without moving main.
#[test]
fn a_pull_request_task_counts_its_own_commits_and_names_the_pull_request() {
    let fixture = Fixture::new();
    let id = fixture.new_task("PRSTACK up.txt WORK own.txt");
    let task = fixture.settled(&id);
    assert_eq!(task["state"], "ready", "{task}");
    // ^ From main's fork point the branch has two commits: the remote's and the task's.
    assert_eq!(
        fixture.git(&["rev-list", "--count", &format!("main..wsx/t{id}")]),
        "2"
    );
    let record = &task["record"];
    assert_eq!(record["commits"], 1, "{task}");
    assert_eq!(record["paths"], serde_json::json!(["own.txt"]), "{task}");
    assert_eq!(
        record["pull_request"]["url"],
        "https://github.com/o/r/pull/33"
    );
    assert_eq!(
        task["status"]["label"], "Ready: GitHub PR 33: merge it?",
        "{task}"
    );
    let sentence = task["status"]["sentence"].as_str().unwrap_or_default();
    assert!(
        sentence.ends_with("it lands 1 commit, 1 file in GitHub PR 33."),
        "{sentence}"
    );

    let main = fixture.git(&["rev-parse", "main"]);
    fixture.json(&["task", "land", &id, "--json"]);
    fixture.wait_task(&id, "the task ends", |task| {
        (task["state"] == "landed").then_some(())
    });
    assert_eq!(fixture.git(&["rev-parse", "main"]), main);
}
