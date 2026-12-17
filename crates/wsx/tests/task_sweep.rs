//! The repo service's sweep of stale worktrees tells each thing it did when it did it, not when
//! the whole sweep ends, and a replaced wsx binary does not restart the service in the middle of
//! it. A process that holds an ended task's copy is never stopped; the copy staying is told once
//! from its record, also by the next service when the one that found it ended first.
//! ref: docs/tasks.md "Stale worktrees"
mod common;

use common::Fixture;
use serde_json::Value;
use std::{
    fs,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime},
};

/// Held worktrees: the sweep gives each one's `git status` 10 s, so it stays held this many
/// times as long.
const HELD: usize = 4;

#[test]
fn a_held_sweep_has_told_its_hold_and_a_replaced_binary_waits_for_it() {
    let fixture = Fixture::with_tasks_config(
        "  prune: { idleDays: 0.00002, removeDays: 0.00002, scratchDays: 0 }\n",
    );
    let task = fixture.new_task("NOOP");
    let copy = fixture.settled(&task)["record"]["working_copy"]
        .as_str()
        .expect("a working copy")
        .to_string();
    let closed = fixture.wsx(&["task", "close", &task, "--discard"]);
    assert!(closed.status.success(), "{closed:?}");

    // ^ `git status` of a held worktree calls this hook: it returns at once until the process in
    // `pid` is gone, then waits. That process is gone from the start, so the sweep is held at its
    // first worktree; it looks at the processes in the copy before that.
    let hook = fixture.root.join("hold");
    common::link_script("hold-sweep", &hook);
    for n in 0..HELD {
        let path = fixture.root.join(format!("held{n}"));
        let name = format!("held{n}");
        fixture.git(&["worktree", "add", "-q", "-b", &name, path.to_str().unwrap()]);
        // ^ Dirty: the sweep flags it and keeps it.
        fs::write(path.join("mine"), "mine\n").expect("dirty the worktree");
    }
    fixture.git(&["config", "core.fsmonitor", hook.to_str().unwrap()]);

    let left = leftover(&copy);
    let mut gone = Command::new("true").spawn().expect("start a process");
    gone.wait().expect("end it");
    fs::write(fixture.root.join("pid"), gone.id().to_string()).expect("name the process");

    // ^ The worktrees are idle after 1 s (the config says days).
    std::thread::sleep(Duration::from_secs(2));
    // ^ Starts the repo's service, whose first tick sweeps; no message, so no turn reads git.
    // It runs from its own wsx, which the test replaces below.
    let installed = fixture.root.join("installed");
    fs::create_dir_all(&installed).expect("the install folder");
    let wsx = installed.join("wsx");
    fs::copy(env!("CARGO_BIN_EXE_wsx"), &wsx).expect("install wsx");
    let started = fixture
        .command(&wsx)
        .args(["chat", "lead"])
        .output()
        .expect("run the installed wsx");
    assert!(started.status.success(), "{started:?}");

    // ^ Well under the `HELD` x 10 s the sweep is held for. A failed assert leaves no hook
    // behind: it ends once the fixture's folder is gone.
    let heard = within(Duration::from_secs(25), || told(&fixture, &task) > 0);
    assert!(
        !left.reaped.is_finished(),
        "the sweep stopped the leftover process"
    );
    assert!(
        heard,
        "the chat heard nothing of the hold while the sweep was held: {}",
        chat_log(&fixture)
    );

    let service = service_label(&fixture);
    let service = service.as_str();
    let restarts = || {
        let screen = fixture.wsx(&["session", "peek", service, "--trim"]);
        assert!(screen.status.success(), "{screen:?}");
        String::from_utf8_lossy(&screen.stdout).contains("binary was replaced")
    };
    // ^ As an install does: another file takes the name.
    let new = installed.join("wsx.new");
    fs::copy(&wsx, &new).expect("copy wsx");
    fs::File::options()
        .write(true)
        .open(&new)
        .and_then(|file| file.set_modified(SystemTime::now()))
        .expect("date the new wsx");
    fs::rename(&new, &wsx).expect("replace wsx");
    // ^ Several of the service's 1 s ticks.
    assert!(
        !within(Duration::from_secs(4), restarts),
        "the service restarted in the middle of its sweep"
    );
    fs::write(fixture.root.join("release"), "").expect("release the hook");
    assert!(
        within(Duration::from_secs(30), restarts),
        "the service did not restart after its sweep"
    );
}

/// The service that found a leftover process in the copy ends before it sends the line, as a
/// kill, a crash or a replaced service does: the next service tells the hold from its record in
/// the task's log, once. The first service is this test's child with a 60 s event quiet, so its line cannot
/// go before the kill; the next one is started as usual, with the 3 s quiet.
/// ref: docs/tasks.md "Stale worktrees"
#[test]
fn a_hold_is_told_once_when_its_service_ends_before_telling() {
    let fixture = Fixture::new();
    let task = fixture.new_task("NOOP");
    let settled = fixture.settled(&task);
    let record = settled["record"].clone();
    let copy = record["working_copy"]
        .as_str()
        .expect("a working copy")
        .to_string();
    let project_id = record["project_id"].as_str().expect("a project id");
    let closed = fixture.wsx(&["task", "close", &task, "--discard"]);
    assert!(closed.status.success(), "{closed:?}");
    let _left = leftover(&copy);
    // ^ The repo's service, whose first tick sweeps.
    let mut service = fixture
        .command(std::path::Path::new(env!("CARGO_BIN_EXE_wsx")))
        .args(["task", "repo-host", project_id])
        .env("WSX_TEST_EVENT_QUIET_SECS", "60")
        .stdout(Stdio::null())
        .spawn()
        .expect("start the repo's service");
    if !within(Duration::from_secs(30), || {
        fixture.log(&settled).contains("copy_held")
    }) {
        let _ = service.kill();
        panic!("the sweep did not record the leftover process");
    }
    // ^ The record is written before the line is queued: then the kill.
    std::thread::sleep(Duration::from_secs(2));
    service.kill().expect("kill the service");
    let ended = service.wait().expect("reap the service");
    assert!(!ended.success(), "the service ended by itself: {ended:?}");
    assert_eq!(
        told(&fixture, &task),
        0,
        "the line went before the kill; the test proves nothing"
    );
    let lead = fixture.wsx(&["chat", "lead"]);
    assert!(lead.status.success(), "{lead:?}");
    assert!(
        within(Duration::from_secs(20), || told(&fixture, &task) > 0),
        "the stop was never told: {}",
        chat_log(&fixture)
    );
    // ^ Past the next service's quiet and a few ticks: no second line comes.
    std::thread::sleep(Duration::from_secs(6));
    assert_eq!(told(&fixture, &task), 1, "{}", chat_log(&fixture));
}

/// A copy a process holds is removed soon after the process ends, not at the next sweep an hour
/// later: the sweep that found the hold looks again every `WSX_TEST_HELD_LOOK_SECS`.
/// ref: docs/tasks.md "Close"
#[test]
fn a_held_copy_is_removed_when_its_holder_ends() {
    let fixture = Fixture::new();
    let task = fixture.new_task("NOOP");
    let settled = fixture.settled(&task);
    let copy = settled["record"]["working_copy"]
        .as_str()
        .expect("a working copy")
        .to_string();
    let project_id = settled["record"]["project_id"]
        .as_str()
        .expect("a project id");
    let closed = fixture.wsx(&["task", "close", &task, "--discard"]);
    assert!(closed.status.success(), "{closed:?}");
    let left = leftover(&copy);
    let mut service = fixture
        .command(std::path::Path::new(env!("CARGO_BIN_EXE_wsx")))
        .args(["task", "repo-host", project_id])
        .env("WSX_TEST_HELD_LOOK_SECS", "1")
        .stdout(Stdio::null())
        .spawn()
        .expect("start the repo's service");
    let held = within(Duration::from_secs(30), || {
        fixture.log(&settled).contains("copy_held")
    });
    let _ = Command::new("kill").arg(left.pid.to_string()).status();
    let gone = held
        && within(Duration::from_secs(30), || {
            !std::path::Path::new(&copy).exists()
        });
    let _ = service.kill();
    let _ = service.wait();
    assert!(held, "the sweep did not record the holder");
    assert!(gone, "the copy stayed after its holder ended: {copy}");
}

/// The leftover process, in the closed task's copy: this test binary, run from there. Its pid,
/// and the thread that reaps it as it ends (an unreaped child still answers `kill -0`). It ends
/// with the test.
struct Leftover {
    pid: u32,
    reaped: std::thread::JoinHandle<std::io::Result<std::process::ExitStatus>>,
}

impl Drop for Leftover {
    fn drop(&mut self) {
        let _ = Command::new("kill").arg(self.pid.to_string()).status();
    }
}

fn leftover(copy: &str) -> Leftover {
    fs::create_dir_all(copy).expect("the copy's folder");
    let left = std::path::Path::new(copy).join("left-behind");
    fs::copy(std::env::current_exe().expect("this test"), &left).expect("copy a program");
    let mut child = Command::new(&left)
        .args(["sleeper", "--exact", "--ignored"])
        .stdout(Stdio::null())
        .spawn()
        .expect("start the leftover");
    Leftover {
        pid: child.id(),
        reaped: std::thread::spawn(move || child.wait()),
    }
}

fn chat_log(fixture: &Fixture) -> String {
    fs::read_to_string(fixture.root.join("state/wsx/tasks/chats/demo/log.jsonl"))
        .unwrap_or_default()
}

/// How many event messages of the main chat tell that task `task`'s copy stays for its leftover.
fn told(fixture: &Fixture, task: &str) -> usize {
    let wanted = format!("pruned: kept task #{task}'s copy ");
    chat_log(fixture)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|e| {
            e["from"] == "events" && e["text"].as_str().is_some_and(|t| t.contains(&wanted))
        })
        .count()
}

/// The label of the repo service's session, `task-repo-<id>`.
fn service_label(fixture: &Fixture) -> String {
    fixture
        .json(&["session", "list", "--json"])
        .as_array()
        .expect("a session list")
        .iter()
        .filter_map(|session| session["display_name"].as_str())
        .find(|label| label.starts_with("task-repo-"))
        .expect("the repo service's session")
        .to_string()
}

/// Whether `done` came true before `limit` passed.
fn within(limit: Duration, done: impl Fn() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while !done() {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    true
}

/// The leftover process: this test binary, run from the closed task's folder.
#[test]
#[ignore = "run by the test above as the leftover process"]
fn sleeper() {
    std::thread::sleep(Duration::from_secs(120));
}
