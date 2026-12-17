//! The words a ready or waiting task asks the owner with (`status::ready_ask`, `status::status`),
//! rendered from copies of real records: ir #32 (its deliverable is a GitHub pull request), ir #33
//! (its done result asked the owner a question) and wsx #556 (an ordinary task). The records are
//! trimmed and their paths replaced; ir #32's `pull_request` and #33's `question` are what the
//! worker's result carries once it follows the new instructions. ref: docs/tasks.md "Ready"

use serde_json::Value;
use std::fs;
use std::path::Path;
use wsx_core::task::needs::{AskKind, Press};
use wsx_core::task::status::{self, Facts};
use wsx_core::task::store::{TaskDir, RECORD_FILE, RESULT_FILE};
use wsx_core::task::view;
use wsx_core::task::{ResultFile, TaskRecord, WorkerResult};

const PROJECT: &str = "demo-0a1b2c3d";

/// A copy of a real task: its record and result written into a task folder of the temp store.
fn task(name: &str) -> (TaskDir, TaskRecord, ResultFile) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(format!("tests/fixtures/ready-asks/{name}.json"));
    let copy: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    let dir = TaskDir::allocate(PROJECT).unwrap();
    let mut record = copy["record"].clone();
    record["id"] = dir.id.into();
    fs::write(dir.file(RECORD_FILE), serde_json::to_vec(&record).unwrap()).unwrap();
    let result: ResultFile = serde_json::from_value(copy["result"].clone()).unwrap();
    // ^ What the host writes: a done result that asks is normalized to blocked first.
    let result = ResultFile {
        result: result.result.normalized(),
        ..result
    };
    fs::write(dir.file(RESULT_FILE), serde_json::to_vec(&result).unwrap()).unwrap();
    let record = dir.read_record().unwrap();
    (dir, record, result)
}

fn ask(dir: &TaskDir, record: &TaskRecord) -> status::ReadyAsk {
    let outcomes = view::read_result(dir).map(|file| view::check_outcomes(&file));
    status::ready_ask(dir, record, &outcomes.unwrap_or_default())
}

#[test]
fn each_ready_and_waiting_task_says_what_it_is_and_the_one_decision_it_needs() {
    let state = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("ready-words-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    fs::create_dir_all(&state).unwrap();
    // SAFETY: this file has one test that reads the store; nothing else reads the environment.
    unsafe { std::env::set_var("XDG_STATE_HOME", state.canonicalize().unwrap()) };

    // ^ ir #32: the pull request, with its own commit and file count, not the 17 commits and
    // 13 files of the branch moved onto GitHub's main. "No check proves it here": its checks are
    // empty, and GitHub's CI is not read.
    let (dir, mut record, _) = task("ir-32");
    record.state = wsx_core::task::TaskState::Ready;
    let pr = ask(&dir, &record);
    println!("ir #32 row:   {}", pr.row);
    println!("ir #32 label: Ready: {}", pr.label);
    println!("ir #32 lands: {} {}", pr.lands, status::target(&record));
    assert_eq!(
        pr.row,
        "GitHub PR 33 (CI - evaluation: live HuggingFace checks survive HTTP 429): no check proves it; merge it?"
    );
    assert_eq!(pr.label, "GitHub PR 33: merge it?");
    assert_eq!(pr.lands, "1 commit, 4 files");
    assert_eq!(status::target(&record), "in GitHub PR 33");
    assert!(pr.merge && !pr.close);
    // ^ Its one button ends the task here, in plain words: the merge is the owner's, on the remote.
    let merged = AskKind::Land.buttons((pr.close, pr.merge), true);
    assert_eq!(merged, [Press::Merged]);
    assert_eq!(merged[0].label(), "I merged it: end the task");
    let facts = Facts::default();
    let status = status::status(&dir, &record, &facts, record.updated_unix_ms + 60_000);
    println!("ir #32 status: {}", status.sentence);
    assert!(
        status
            .sentence
            .ends_with("GitHub PR 33 has 1 commit, 4 files."),
        "{}",
        status.sentence
    );
    assert_eq!(status.label, "Ready: GitHub PR 33: merge it?");

    // ^ ir #33: its done result carried a question. The host settles it as a blocked one
    // (`normalized`) and the question is what the owner is asked; the move into the owner's wait
    // is the host's (tests/task_ready_asks.rs, OWNERQ).
    let (_, record, file) = task("ir-33");
    assert_eq!(record.state, wsx_core::task::TaskState::Ready);
    assert_eq!(file.result.status, "blocked");
    assert_eq!(
        file.result.asked(),
        "May I push wsx/t33, and will you push the workflow commit 95e16d9?"
    );

    // ^ wsx #556: one line of what it changed, then the decision, and the checks that proved it.
    let (dir, mut record, _) = task("wsx-556");
    record.state = wsx_core::task::TaskState::Ready;
    let plain = ask(&dir, &record);
    println!("wsx #556 row:   {}", plain.row);
    println!("wsx #556 label: Ready: {}", plain.label);
    println!("wsx #556 check: {}", plain.check);
    assert_eq!(
        plain.row,
        "Owner waits keep the worker's whole question: land it on main?"
    );
    assert_eq!(plain.label, "land it on main?");
    assert_eq!(plain.lands, "8 files");
    assert!(!plain.merge && !plain.close);
    // ^ A plain ready task's one button says what it does.
    let land = AskKind::Land.buttons((plain.close, plain.merge), true);
    assert_eq!(
        land.iter().map(|press| press.label()).collect::<Vec<_>>(),
        ["Put into main"]
    );
}

/// The words of a button go to the web with it, so web, TUI and the ledger draw one text; a task's
/// option pick has its options and no button of wsx's own (docs/tasks.md "Ready").
#[test]
fn a_button_carries_its_words_and_an_option_pick_has_none() {
    assert_eq!(
        AskKind::Question.buttons((false, false), true),
        &[] as &[Press]
    );
    assert_eq!(
        AskKind::Question.buttons((false, false), false),
        [Press::Dismiss]
    );
    assert_eq!(AskKind::Land.buttons((true, false), true), [Press::Close]);
    let sent = serde_json::to_value(AskKind::Land.buttons((false, false), true)).unwrap();
    assert_eq!(
        sent,
        serde_json::json!([{ "press": "land", "label": "Put into main", "doing": "Putting into main…" }])
    );
}

#[test]
fn a_done_result_with_a_question_is_a_blocked_one() {
    let done = WorkerResult {
        status: "done".into(),
        summary: "Built it.".into(),
        question: "Push the branch?".into(),
        ..WorkerResult::default()
    };
    assert_eq!(done.asked(), "Push the branch?");
    assert_eq!(done.clone().normalized().status, "blocked");
    // ^ No question: the status and the summary stay.
    let plain = WorkerResult {
        question: " ".into(),
        ..done
    };
    assert_eq!(plain.asked(), "Built it.");
    assert_eq!(plain.normalized().status, "done");
}

#[test]
fn every_adapters_result_schema_has_the_question_and_the_pull_request() {
    let schema = wsx_core::task::worker_result_schema();
    for field in ["question", "pull_request"] {
        assert!(schema["properties"][field].is_object(), "{field}");
        assert!(
            schema["required"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f == field),
            "{field}"
        );
    }
    assert_eq!(
        schema["properties"]["pull_request"]["required"],
        serde_json::json!(["url", "base"])
    );
}

#[test]
fn a_pull_requests_address_and_base_are_trimmed_once() {
    let result = WorkerResult {
        pull_request: wsx_core::task::PullRequest {
            url: " https://github.com/o/r/pull/3\n".into(),
            base: "360cc9a\n".into(),
        },
        ..WorkerResult::default()
    }
    .normalized();
    assert_eq!(result.pull_request.url, "https://github.com/o/r/pull/3");
    assert_eq!(result.pull_request.base, "360cc9a");
}

/// A client that names the task says the same words with its number in them (docs/tasks.md
/// "Ready"); every press without one is the plain label.
#[test]
fn a_press_names_its_task_in_the_same_words() {
    assert_eq!(Press::Land.label_for(718), "Put #718 into main");
    assert_eq!(
        Press::Close.label_for(718),
        "Close #718: it changed nothing"
    );
    assert_eq!(Press::Merged.label_for(718), "I merged #718: end the task");
    assert_eq!(Press::Approve.label_for(718), Press::Approve.label());
}
