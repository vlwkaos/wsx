//! The end of what a task left is the cleanup pass's: a closer killed at any step of it, or a
//! pass that runs while wsxd is down, leaves leftovers that the next pass of the repo service
//! ends by itself, until the census counts none. A process that runs in the copy (as a check-run's
//! scenario driver did on #581 and #584) is never stopped: the copy stays until it ends.
//! ref: docs/tasks.md "Close"
mod common;

use common::Fixture;
use std::{
    fs,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

/// The leftover writer: a process that is not run from the copy (its executable is the
/// interpreter's) but runs in it, detached from the task's process group and with the task's
/// mark, and recreates a folder there every 20 ms.
const WRITER: &str = "import os, time
late = os.path.join(os.getcwd(), '.work', 'late')
while True:
    try:
        os.makedirs(late, exist_ok=True)
        open(os.path.join(late, 'x'), 'w').write('x')
    except OSError:
        pass
    time.sleep(0.02)
";

/// What one test made: the task, its copy and branch, the writer.
struct Closed {
    fixture: Fixture,
    copy: PathBuf,
    branch: String,
    project_id: String,
    /// `wsx task show`'s record: the task's `log` among it.
    task: serde_json::Value,
    writer: Child,
}

impl Closed {
    /// The writer ends, as a process of a task does by itself.
    fn end_writer(&mut self) {
        let _ = self.writer.kill();
        let _ = self.writer.wait();
    }
}

impl Drop for Closed {
    fn drop(&mut self) {
        let _ = self.writer.kill();
        let _ = self.writer.wait();
    }
}

/// A settled task whose copy holds a running writer.
fn task_with_writer() -> Closed {
    let fixture = Fixture::new();
    let task = fixture.new_task("NOOP");
    let settled = fixture.settled(&task);
    let record = settled["record"].clone();
    let text = |key: &str| record[key].as_str().expect(key).to_string();
    let (copy, branch, project_id) = (
        PathBuf::from(text("working_copy")),
        text("branch"),
        text("project_id"),
    );
    let writer = Command::new("python3")
        .args(["-c", WRITER])
        .current_dir(&copy)
        .process_group(0)
        .env("wsx_owner", format!("task:{project_id}:{task}"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start the writer");
    assert!(
        within(Duration::from_secs(10), || copy
            .join(".work/late/x")
            .exists()),
        "the writer did not start"
    );
    Closed {
        fixture,
        copy,
        branch,
        project_id,
        task: settled,
        writer,
    }
}

/// `wsx task close 1`, ended right after `point` (`WSX_TEST_END_EXIT_AFTER`), or whole.
fn close(closed: &Closed, point: Option<&str>) -> std::process::Output {
    let mut command = closed.fixture.command(Path::new(env!("CARGO_BIN_EXE_wsx")));
    command.args(["task", "close", "1", "--json"]);
    if let Some(point) = point {
        command.env("WSX_TEST_END_EXIT_AFTER", point);
    }
    command.output().expect("run wsx task close")
}

/// The census of the ledger: how many leftovers, and the ledger's words for them.
fn census(fixture: &Fixture) -> (u64, String) {
    let ledger = fixture.json(&["chat", "ledger", "-p", "demo", "--json"]);
    let leftovers = &ledger["leftovers"];
    (
        leftovers["total"].as_u64().expect("the census's total"),
        leftovers.to_string(),
    )
}

/// The repo service, as this test's child: its pass runs at its start and every second.
fn service(fixture: &Fixture, project_id: &str) -> Child {
    fixture
        .command(Path::new(env!("CARGO_BIN_EXE_wsx")))
        .args(["task", "repo-host", project_id])
        .env("WSX_TEST_PRUNE_SWEEP_SECS", "1")
        // ^ No event reaches the main chat, so no chat host starts beside the pass.
        .env("WSX_TEST_EVENT_QUIET_SECS", "600")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start the repo service")
}

/// Whether the branch exists in the fixture's repository.
fn branch_exists(fixture: &Fixture, branch: &str) -> bool {
    !fixture.git(&["branch", "--list", branch]).trim().is_empty()
}

/// After the passes of a repo service: no copy, no branch, and a census of 0.
fn ends_by_itself(closed: &mut Closed) {
    let mut service = service(&closed.fixture, &closed.project_id);
    let gone = within(Duration::from_secs(60), || {
        !closed.copy.exists() && !branch_exists(&closed.fixture, &closed.branch)
    });
    let _ = service.kill();
    let _ = service.wait();
    assert!(
        gone,
        "the pass left: copy {} {}, branch {} {}",
        closed.copy.display(),
        closed.copy.exists(),
        closed.branch,
        branch_exists(&closed.fixture, &closed.branch),
    );
    let (total, words) = census(&closed.fixture);
    assert_eq!(total, 0, "the census after the pass: {words}");
}

/// #581, kaos #14: a process runs in the task's copy while it closes. The close never stops it
/// and never removes the copy under it: the copy and the branch stay, the close says which
/// process holds them and the task's log records it once, however many passes find it. Once
/// it ends, the next pass removes the copy.
#[test]
fn a_copy_a_running_process_holds_stays_until_it_ends() {
    let mut closed = task_with_writer();
    let pid = closed.writer.id();
    let output = close(&closed, None);
    assert!(output.status.success(), "{output:?}");
    let json: serde_json::Value = serde_json::from_slice(&output.stdout).expect("close JSON");
    assert_eq!(json["working_copy_removed"], false, "{json}");
    assert_eq!(json["branch_deleted"], false, "{json}");
    assert_eq!(json["cleanup_pending"], serde_json::Value::Null, "{json}");
    let held = json["copy_held"].as_array().expect("copy_held");
    assert!(
        held.iter()
            .any(|one| one["pid"].as_u64() == Some(u64::from(pid))),
        "the close did not name the writer {pid}: {json}"
    );
    // ^ Passes of the repo service while the writer runs: they leave it all, and tell nothing
    // more.
    let mut service = service(&closed.fixture, &closed.project_id);
    std::thread::sleep(Duration::from_secs(4));
    let _ = service.kill();
    let _ = service.wait();
    assert!(
        matches!(closed.writer.try_wait(), Ok(None)),
        "the writer was stopped"
    );
    assert!(
        closed.copy.exists() && branch_exists(&closed.fixture, &closed.branch),
        "the copy or the branch went under the writer"
    );
    let records = closed
        .fixture
        .entries(&closed.task)
        .iter()
        .filter(|entry| entry["kind"] == "copy_held")
        .count();
    assert_eq!(records, 1, "{}", closed.fixture.log(&closed.task));
    closed.end_writer();
    ends_by_itself(&mut closed);
}

/// The closer is killed at each step of the end; the census names what is left, and the next
/// pass ends it.
#[test]
fn a_closer_killed_at_any_step_leaves_what_the_next_pass_ends() {
    // ^ After the sessions, after the stop, mid-remove (the folder is gone, git still knows the
    // copy), before the branch delete.
    for point in ["sessions", "processes", "files", "folder"] {
        let mut closed = task_with_writer();
        closed.end_writer();
        let output = close(&closed, Some(point));
        assert_eq!(output.status.code(), Some(86), "{point}: {output:?}");
        let (total, words) = census(&closed.fixture);
        assert!(total > 0, "{point}: the census names nothing: {words}");
        ends_by_itself(&mut closed);
    }
}

/// A pass while wsxd is down ends nothing (a session it restores would hold the copy) and says
/// so; the pass after wsxd is back ends it all.
#[test]
fn a_pass_without_wsxd_leaves_it_to_the_next() {
    let mut closed = task_with_writer();
    closed.end_writer();
    let output = close(&closed, Some("sessions"));
    assert_eq!(output.status.code(), Some(86), "{output:?}");
    let stopped = closed.fixture.wsx(&["daemon", "stop", "--force"]);
    assert!(stopped.status.success(), "{stopped:?}");
    let mut service = service(&closed.fixture, &closed.project_id);
    std::thread::sleep(Duration::from_secs(4));
    let _ = service.kill();
    let _ = service.wait();
    assert!(
        closed.copy.exists() && branch_exists(&closed.fixture, &closed.branch),
        "a pass without wsxd removed the copy"
    );
    // ^ Any command starts wsxd again.
    let listed = closed.fixture.wsx(&["session", "list", "--json"]);
    assert!(listed.status.success(), "{listed:?}");
    ends_by_itself(&mut closed);
}

/// A pass killed right after its first step while wsxd restarts: the pass after it ends the
/// rest, and the census counts none.
#[test]
fn a_pass_killed_mid_way_while_wsxd_restarts_is_finished_by_the_next() {
    let mut closed = task_with_writer();
    closed.end_writer();
    let output = close(&closed, Some("sessions"));
    assert_eq!(output.status.code(), Some(86), "{output:?}");
    let mut killed = closed
        .fixture
        .command(Path::new(env!("CARGO_BIN_EXE_wsx")))
        .args(["task", "repo-host", &closed.project_id])
        .env("WSX_TEST_PRUNE_SWEEP_SECS", "1")
        .env("WSX_TEST_EVENT_QUIET_SECS", "600")
        .env("WSX_TEST_END_EXIT_AFTER", "sessions")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start the repo service");
    let mut ended = None;
    let stopped = within(Duration::from_secs(30), || {
        ended = killed.try_wait().ok().flatten();
        ended.is_some()
    });
    if !stopped {
        let _ = killed.kill();
        let _ = killed.wait();
    }
    assert_eq!(
        ended.and_then(|status| status.code()),
        Some(86),
        "the pass did not reach its crash point"
    );
    let restarted = closed.fixture.wsx(&["daemon", "restart", "--json"]);
    assert!(restarted.status.success(), "{restarted:?}");
    assert!(
        closed.copy.exists() && branch_exists(&closed.fixture, &closed.branch),
        "the killed pass went past its first step"
    );
    ends_by_itself(&mut closed);
}

/// The owner's wsxd started by a process that carries a task's mark (a worker's own `wsx`
/// command, a check) is no task's: the task's end leaves it and its sessions running.
#[test]
fn a_wsxd_a_task_started_outlives_the_task() {
    let mut closed = task_with_writer();
    closed.end_writer();
    let stopped = closed.fixture.wsx(&["daemon", "stop", "--force"]);
    assert!(stopped.status.success(), "{stopped:?}");
    let started = closed
        .fixture
        .command(Path::new(env!("CARGO_BIN_EXE_wsx")))
        .args(["session", "list", "--json"])
        .env("wsx_owner", format!("task:{}:1", closed.project_id))
        .output()
        .expect("start wsxd from a marked process");
    assert!(started.status.success(), "{started:?}");
    let epoch = || {
        let status = closed.fixture.wsx(&["daemon", "status", "--json"]);
        status
            .status
            .success()
            .then(|| serde_json::from_slice::<serde_json::Value>(&status.stdout).ok())
            .flatten()
            .map(|status| status["epoch"].clone())
    };
    let before = epoch().expect("wsxd runs");
    let output = close(&closed, None);
    assert!(output.status.success(), "{output:?}");
    assert_eq!(epoch(), Some(before), "the task's end stopped wsxd");
    ends_by_itself(&mut closed);
}

/// wsx's naming with no live owner: a run copy whose run is gone, and a `<repo>-t<n>` copy and
/// `wsx/t<n>` branch of no task that hold no work, go with the pass. A worktree on a branch with
/// a run copy's name is someone's work, and a branch of no task with a commit of its own is
/// flagged: both stay.
#[test]
fn the_pass_ends_wsx_s_named_things_of_no_owner_and_keeps_work() {
    let fixture = Fixture::new();
    let worktree = |name: &str, branch: Option<&str>| {
        let path = fixture.root.join(name);
        let path_text = path.to_str().expect("UTF-8 path");
        match branch {
            Some(branch) => fixture.git(&["worktree", "add", "-q", "-b", branch, path_text]),
            None => fixture.git(&["worktree", "add", "-q", "--detach", path_text]),
        };
        path
    };
    // ^ A pid above macOS's 99998 is never alive.
    let run_copy = worktree("project-release-999999", None);
    fs::create_dir_all(run_copy.join(".work")).expect("the run's scratch");
    fs::write(run_copy.join(".work/diag"), "why\n").expect("write what the run left");
    let owned = worktree("project-deploy-999998", Some("owned-999998"));
    let nobodys = worktree("project-t77", Some("wsx/t77"));
    let work = worktree("work", Some("wsx/t78"));
    fs::write(work.join("mine"), "mine\n").expect("write the work");
    fixture.git(&["-C", work.to_str().unwrap(), "add", "mine"]);
    fixture.git(&["-C", work.to_str().unwrap(), "commit", "-q", "-m", "mine"]);
    fixture.git(&["worktree", "remove", work.to_str().unwrap()]);
    let project_id = wsx_core::task::store::project_id("demo", &fixture.root.join("project"));
    let mut service = service(&fixture, &project_id);
    let gone = within(Duration::from_secs(30), || {
        !run_copy.exists() && !nobodys.exists() && !branch_exists(&fixture, "wsx/t77")
    });
    let _ = service.kill();
    let _ = service.wait();
    let listed = fixture.git(&["worktree", "list"]);
    assert!(gone, "{listed}");
    let kept = fixture
        .root
        .join("project/.work/project-release-999999/diag");
    assert!(
        kept.is_file(),
        "the killed run's scratch went with its copy"
    );
    assert!(
        owned.is_dir() && listed.contains(owned.to_str().unwrap()),
        "{listed}"
    );
    assert!(
        branch_exists(&fixture, "wsx/t78"),
        "the branch with work went"
    );
    let (total, words) = census(&fixture);
    assert_eq!(total, 1, "only the branch with work is left: {words}");
}

/// What a check leaves running ends with the check: here a sleeper that keeps the check's
/// environment, whose executable is the interpreter's.
#[test]
fn a_check_leaves_nothing_running() {
    let fixture = Fixture::with_tasks_config(
        "  checks: [\"python3 -c 'import os, time; open(\\\"../left.pid\\\", \\\"w\\\").write(str(os.getpid())); time.sleep(600)' >/dev/null 2>&1 & until [ -s ../left.pid ]; do sleep 0.1; done\"]\n",
    );
    let task = fixture.new_task("NOOP");
    let record = fixture.settled(&task)["record"].clone();
    let copy = PathBuf::from(record["working_copy"].as_str().expect("a copy"));
    let pid_file = copy.parent().expect("a parent").join("left.pid");
    let pid: i32 = fs::read_to_string(&pid_file)
        .ok()
        .and_then(|pid| pid.trim().parse().ok())
        .expect("the check's sleeper wrote its pid");
    let alive = || unsafe { libc::kill(pid, 0) } == 0;
    let ended = within(Duration::from_secs(15), || !alive());
    if !ended {
        unsafe { libc::kill(pid, libc::SIGKILL) };
    }
    assert!(ended, "the check's sleeper {pid} outlived its check");
}

/// Whether `done` came true before `limit` passed.
fn within(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    while !done() {
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    true
}

// ref: docs/tasks.md "Close"
#[test]
fn a_chat_discards_a_ready_task_by_itself_and_what_it_dropped_can_be_restored() {
    let fixture = Fixture::new();
    let as_chat = |args: &[&str]| {
        fixture
            .command(Path::new(env!("CARGO_BIN_EXE_wsx")))
            .env("WSX_TASK_ACTOR", "chat:demo")
            .args(args)
            .output()
            .expect("run wsx as the chat")
    };
    let say = |text: &str| {
        let said = fixture.wsx(&["chat", "say", text]);
        assert!(said.status.success(), "{said:?}");
    };
    // ^ The repo's service and the lead start with a message: a first service tells no event of
    // what it finds ended.
    say("hello");
    let task = fixture.new_task("WORK a.txt");
    let record = fixture.settled(&task)["record"].clone();
    let copy = PathBuf::from(record["working_copy"].as_str().expect("the copy"));
    fs::write(copy.join("note.txt"), "never committed\n").expect("write in the copy");
    // ^ A discard kept long ago: the pass that sees this task end removes its ref.
    fixture.git(&["update-ref", "refs/wsx/dropped/9/1000", "HEAD"]);

    let plain = as_chat(&["task", "close", &task]);
    assert!(!plain.status.success(), "{plain:?}");
    let closed = as_chat(&["task", "close", &task, "--discard", "--json"]);
    assert!(closed.status.success(), "{closed:?}");
    let closed: serde_json::Value = serde_json::from_slice(&closed.stdout).expect("JSON");
    assert_eq!(closed["state"], "closed", "{closed}");
    let line = closed["dropped"].as_str().expect("what was dropped");
    assert!(
        line.starts_with("dropped 1 commit, 2 files (a.txt, note.txt); restore: git branch")
            && line.ends_with("(kept 14 days)"),
        "{line}"
    );
    assert!(!copy.exists());
    assert_eq!(fixture.git(&["branch", "--list", "wsx/t1"]), "");
    let ledger = fixture.json(&["chat", "ledger", "-p", "demo", "--json"]);
    assert!(
        ledger["approvals"].as_array().is_none_or(Vec::is_empty),
        "{ledger}"
    );

    let reference = line
        .split_whitespace()
        .find(|word| word.starts_with("refs/wsx/dropped/1/"))
        .expect("the kept ref");
    fixture.git(&["branch", "t1-restored", reference]);
    assert!(!fixture.git(&["show", "t1-restored:a.txt"]).is_empty());
    assert_eq!(
        fixture.git(&["show", "t1-restored:note.txt"]),
        "never committed"
    );
    // ^ The lead gets the close's event with a turn, in the same line. The service's pass
    // removes the old ref, this one stays.
    assert!(
        within(Duration::from_secs(30), || {
            say("what happened");
            std::thread::sleep(Duration::from_millis(500));
            fixture.traces().iter().any(|trace| {
                trace["message"]
                    .as_str()
                    .is_some_and(|text| text.contains("restore: git branch t1-restored"))
            }) && fixture
                .git(&["for-each-ref", "refs/wsx/dropped/9/"])
                .is_empty()
        }),
        "{:?}",
        fixture.traces()
    );
    assert!(!fixture.git(&["for-each-ref", reference]).is_empty());

    // ^ A task the owner works on by hand is theirs alone.
    let held = fixture.new_task("WORK b.txt");
    fixture.settled(&held);
    fixture.json(&["task", "hand", &held, "--json"]);
    let refused = as_chat(&["task", "close", &held, "--discard"]);
    assert!(
        !refused.status.success()
            && String::from_utf8_lossy(&refused.stderr).contains("only the owner closes it"),
        "{refused:?}"
    );
    let owned = fixture.wsx(&["task", "close", &held, "--discard"]);
    assert!(owned.status.success(), "{owned:?}");
}
