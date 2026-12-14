//! A deploy or release by hand runs in a temporary copy of a default-branch commit and leaves a
//! record (docs/tasks.md "Deploy and release"). Real host binary, fake Claude
//! (`scripts/fake-claude-stream.py`) for the tasks that land.

#![cfg(target_os = "macos")]

mod common;

use common::Fixture;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// A deploy that logs its commit and folder beside the project, and a release that fails.
fn deploy_fixture() -> Fixture {
    Fixture::with_tasks_config(
        "  deploy:\n    command: 'printf \"%s %s\\n\" \"$WSX_DEPLOY_COMMIT\" \"$(pwd)\" >> {root}/deploy.log'\n\
         \x20 release:\n    command: 'seq 1 60; echo \"release broke here: Permission denied (publickey).\" >&2; exit 3'\n",
    )
}

fn until<T>(label: &str, test: impl FnMut() -> Option<T>) -> T {
    until_or(label, test, String::new)
}

/// `until`; a timeout also says `why`.
fn until_or<T>(
    label: &str,
    mut test: impl FnMut() -> Option<T>,
    why: impl FnOnce() -> String,
) -> T {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(value) = test() {
            return value;
        }
        assert!(Instant::now() < deadline, "{label} timeout\n{}", why());
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// A task that lands by hand.
fn land_by_hand(fixture: &Fixture, prompt: &str) -> String {
    let id = fixture.new_task(prompt);
    fixture.wait_task(&id, "ready", |task| {
        (task["state"] == "ready").then_some(())
    });
    let landed = fixture.json(&["task", "land", &id, "--json"]);
    assert_eq!(landed["state"], "landed", "{landed}");
    id
}

fn deployed(fixture: &Fixture) -> Value {
    fixture.json(&["project", "deployed", "--json"])
}

/// demo's store folder (docs/tasks.md "Store"), once wsx made it.
fn store(fixture: &Fixture) -> Option<PathBuf> {
    fs::read_dir(fixture.root.join("state/wsx/tasks"))
        .ok()?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("demo-"))
        })
}

fn records(fixture: &Fixture) -> Vec<Value> {
    store(fixture)
        .and_then(|store| fs::read_to_string(store.join("deploys.jsonl")).ok())
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// No deploy or release holds `deploy.lock`: its run has ended.
fn lock_free(fixture: &Fixture) -> bool {
    store(fixture)
        .and_then(|store| {
            fs::OpenOptions::new()
                .append(true)
                .create(true)
                .open(store.join("deploy.lock"))
                .ok()
        })
        .is_some_and(|lock| lock.try_lock().is_ok())
}

/// What a run that does not end shows: its records, whether its lock is free, the end of its
/// output and the processes of the fixture, so a failure names its cause (a run that never
/// started, one that failed before its record, or one still running or holding the lock).
fn run_state(fixture: &Fixture, before: usize) -> String {
    let root = fixture.root.to_string_lossy().into_owned();
    let ps = std::process::Command::new("ps")
        .args(["-axo", "pid=,stat=,etime=,command="])
        .output()
        .map(|out| String::from_utf8_lossy(&out.stdout).into_owned())
        .unwrap_or_default();
    let log = store(fixture)
        .and_then(|store| fs::read_to_string(store.join("follow-up.log")).ok())
        .unwrap_or_default();
    format!(
        "records {} (before {before}), lock free {}\nprocesses:\n{}\nfollow-up.log:\n{log}",
        records(fixture).len(),
        lock_free(fixture),
        ps.lines()
            .filter(|line| line.contains(&root))
            .collect::<Vec<_>>()
            .join("\n")
    )
}

/// Start a deploy or release by hand and wait for its detached run to end: its record is
/// written and its lock is free, so no run outlives the test. The record has the commit the
/// answer named.
fn started(fixture: &Fixture, args: &[&str]) -> Value {
    let before = records(fixture).len();
    let mut all = vec!["project"];
    all.extend(args);
    all.push("--json");
    let answer = fixture.json(&all);
    assert!(
        answer["started"] == true
            && answer["message"]
                .as_str()
                .is_some_and(|m| m.contains(" started; ")),
        "{answer}"
    );
    let record = until_or(
        "the detached run ends",
        || {
            let records = records(fixture);
            (records.len() > before && lock_free(fixture))
                .then(|| records[records.len() - 1].clone())
        },
        || run_state(fixture, before),
    );
    assert_eq!(answer["commit"], record["commit"], "{answer} {record}");
    answer
}

fn deploy_log(fixture: &Fixture) -> PathBuf {
    fixture.root.join("deploy.log")
}

/// The `deploy_ended` entries of the main chat's log, oldest first.
fn ended_events(fixture: &Fixture) -> Vec<Value> {
    fs::read_dir(fixture.root.join("state/wsx/tasks/chats"))
        .into_iter()
        .flatten()
        .filter_map(|dir| fs::read_to_string(dir.ok()?.path().join("log.jsonl")).ok())
        .flat_map(|log| log.lines().map(str::to_string).collect::<Vec<_>>())
        .filter_map(|line| serde_json::from_str::<Value>(&line).ok())
        .filter(|entry| entry["kind"] == "deploy_ended")
        .collect()
}

/// The copies of a deploy or release that are still on disk.
fn copies(fixture: &Fixture) -> Vec<String> {
    fixture
        .git(&["worktree", "list", "--porcelain"])
        .lines()
        .filter_map(|line| line.strip_prefix("worktree "))
        .filter(|path| path.contains("project-deploy-") || path.contains("project-release-"))
        .map(str::to_string)
        .collect()
}

// ref: docs/tasks.md "Deploy and release"
#[test]
fn a_deploy_without_a_command_is_refused_and_runs_nothing() {
    let fixture = Fixture::new();
    let said = fixture.refusal(&["project", "deploy"]);
    assert!(
        said.contains("tasks.deploy.command is not set") && said.contains("nothing was run"),
        "{said}"
    );
}

// ref: docs/tasks.md "Deploy and release"
#[test]
fn a_deploy_runs_in_a_copy_of_the_tip() {
    let fixture = deploy_fixture();
    let tip = fixture.git(&["rev-parse", "main"]);
    started(&fixture, &["deploy"]);
    until("the deploy is recorded", || {
        (deployed(&fixture)["deploy"]["commit"] == tip.as_str()).then_some(())
    });
    let line = fs::read_to_string(deploy_log(&fixture)).expect("the deploy command's log");
    let (commit, copy) = line.trim().split_once(' ').expect("commit and folder");
    assert_eq!(commit, tip);
    assert!(Path::new(copy) != fixture.root.join("project"), "{copy}");
    // ^ The temporary copy is gone once the run ends; only the main checkout stays.
    until("the copy is removed", || {
        (!Path::new(copy).exists() && copies(&fixture).is_empty()).then_some(())
    });
    assert_eq!(
        fixture
            .git(&["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        1
    );
    assert_eq!(deployed(&fixture)["deploy"]["behind"], 0);

    // ^ Each land puts main one commit ahead of the deployed one; a deploy of an older commit,
    // not the deployed one, records that commit.
    land_by_hand(&fixture, "WORK w1.txt");
    assert_eq!(deployed(&fixture)["deploy"]["behind"], 1);
    land_by_hand(&fixture, "WORK w2.txt");
    land_by_hand(&fixture, "WORK w3.txt");
    let older = fixture.git(&["rev-parse", "main~2"]);
    assert_ne!(older, tip);
    started(&fixture, &["deploy", "--commit", &older]);
    let status = deployed(&fixture);
    assert_eq!(status["deploy"]["commit"], older.as_str(), "{status}");
    assert_eq!(status["deploy"]["behind"], 2, "{status}");
    // ^ The second deploy's note starts its range at the first one's commit.
    let ends = until("both deploys note their end", || {
        Some(ended_events(&fixture)).filter(|ends| ends.len() == 2)
    });
    assert_eq!(ends[0].get("since"), None, "{ends:?}");
    assert_eq!(ends[1]["since"], tip.as_str(), "{ends:?}");
    assert_eq!(ends[1]["commit"], older.as_str(), "{ends:?}");
}

// ref: docs/tasks.md "Deploy and release"
#[test]
fn a_failed_release_is_recorded_with_the_end_of_its_output_and_the_ledger_shows_it() {
    let fixture = deploy_fixture();
    let tip = fixture.git(&["rev-parse", "main"]);
    started(&fixture, &["release"]);
    let status = until("the release is recorded", || {
        let status = deployed(&fixture);
        (status["release"]["failed"]["exit"] == 3).then_some(status)
    });
    let mut release = status["release"].clone();
    let failed = release.as_object_mut().unwrap().remove("failed").unwrap();
    assert_eq!(
        release,
        serde_json::json!({"commit": null, "failed_since": 1, "configured": true}),
        "{status}"
    );
    assert_eq!(failed["commit"], tip.as_str());
    // ^ The main chat says how the run ended: one entry, which the chat draws as the note
    // "release failed".
    let ended = until("the main chat notes the end", || {
        ended_events(&fixture).into_iter().next()
    });
    assert_eq!(
        (&ended["release"], &ended["ok"]),
        (&true.into(), &false.into()),
        "{ended}"
    );
    // ^ The note opens onto its record: `at` is the record's time, and a first run has no range.
    assert_eq!(ended["at"], failed["unix_ms"], "{ended} {failed}");
    assert!(ended.get("since").is_none(), "{ended}");
    // ^ The last 40 lines: the command's own end, then a line that says which ssh agent was asked
    // (or why none) as a refused push does.
    let lines: Vec<&str> = failed["output"].as_str().unwrap().lines().collect();
    let (agent_words, printed) = lines.split_last().unwrap();
    let expected: Vec<String> = (23..=60)
        .map(|n| n.to_string())
        .chain(["release broke here: Permission denied (publickey).".to_string()])
        .collect();
    assert_eq!(printed, expected, "{failed}");
    assert!(agent_words.starts_with("ssh "), "{agent_words}");
    let log = fs::read_dir(fixture.root.join("state/wsx/tasks"))
        .unwrap()
        .filter_map(|dir| fs::read_to_string(dir.unwrap().path().join("follow-up.log")).ok())
        .collect::<String>();
    assert!(log.contains("release broke here"), "{log}");
    assert_eq!(
        fixture.json(&["chat", "ledger", "--json"])["deploys"]["release"]["failed"],
        failed
    );
}

// ref: docs/tasks.md "Deploy and release"
#[test]
fn a_deploy_in_progress_reads_as_running_and_a_finished_or_killed_one_does_not() {
    // ^ The command runs until `go` exists, at most a minute.
    let fixture = Fixture::with_tasks_config(
        "  deploy:\n    command: 'i=0; while [ ! -e {root}/go ] && [ $i -lt 600 ]; do sleep 0.1; i=$((i+1)); done'\n",
    );
    let go = fixture.root.join("go");
    let running = || {
        let run = deployed(&fixture)["running"].clone();
        (!run.is_null()).then_some(run)
    };
    assert!(running().is_none());
    let answer = fixture.json(&["project", "deploy", "--json"]);
    let run = until("the deploy shows as running", running);
    assert_eq!(
        (&run["kind"], &run["commit"]),
        (&Value::from("deploy"), &answer["commit"]),
        "{run}"
    );
    assert!(run["since_unix_ms"].as_u64() > Some(0), "{run}");
    let ledger = fixture.json(&["chat", "ledger", "-p", "demo", "--json"]);
    assert_eq!(ledger["deploys"]["running"], run, "{ledger}");

    fs::write(&go, "").unwrap();
    until("the run ends", || {
        (records(&fixture).len() == 1 && lock_free(&fixture)).then_some(())
    });
    assert!(running().is_none());

    // ^ A killed run leaves its record behind.
    fs::remove_file(&go).unwrap();
    fixture.json(&["project", "deploy", "--json"]);
    until("the second deploy shows as running", running);
    let (record, mut left) = fixture.kill_deploy();
    until("the killed deploy reads as not running", || {
        running().is_none().then_some(())
    });
    assert!(record.exists(), "the dead process left its record");
    // ^ Its pid given out again, here to this test's own process, is not the run.
    left["pid"] = Value::from(std::process::id());
    fs::write(&record, left.to_string()).unwrap();
    assert!(running().is_none(), "{left}");
    fs::write(&go, "").unwrap();
}
