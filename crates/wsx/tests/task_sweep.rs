//! The repo service's sweep of stale worktrees tells each thing it did when it did it, not when
//! the whole sweep ends, and a replaced wsx binary does not restart the service in the middle of
//! it. Here a later step of the sweep is held by git. ref: docs/tasks.md "Stale worktrees"
mod common;

use common::Fixture;
use serde_json::Value;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    process::{Command, Stdio},
    time::{Duration, Instant, SystemTime},
};

/// Held worktrees: the sweep gives each one's `git status` 10 s, so it stays held this many
/// times as long.
const HELD: usize = 4;

#[test]
fn a_held_sweep_has_told_its_stop_and_a_replaced_binary_waits_for_it() {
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
    // `pid` is gone, then waits. The sweep stops processes before it looks at worktrees, so the
    // sweep that stopped it is the first to be held.
    let root = fixture.root.display().to_string();
    let hook = fixture.root.join("hold");
    fs::write(
        &hook,
        format!(
            "#!/bin/sh\ncase \"$PWD\" in */held*) ;; *) exit 1 ;; esac\n\
             while [ -f '{root}/pid' ] && [ ! -e '{root}/release' ] && \
             ! kill -0 \"$(cat '{root}/pid')\" 2>/dev/null; do sleep 0.2; done\nexit 1\n"
        ),
    )
    .expect("write the hook");
    fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).expect("chmod the hook");
    for n in 0..HELD {
        let path = fixture.root.join(format!("held{n}"));
        let name = format!("held{n}");
        fixture.git(&["worktree", "add", "-q", "-b", &name, path.to_str().unwrap()]);
        // ^ Dirty: the sweep flags it and keeps it.
        fs::write(path.join("mine"), "mine\n").expect("dirty the worktree");
    }
    fixture.git(&["config", "core.fsmonitor", hook.to_str().unwrap()]);

    // ^ What outlived the closed task: a program that runs from its copy's folder.
    fs::create_dir_all(&copy).expect("the copy's folder");
    let left = std::path::Path::new(&copy).join("left-behind");
    fs::copy(std::env::current_exe().expect("this test"), &left).expect("copy a program");
    let mut child = Command::new(&left)
        .args(["sleeper", "--exact", "--ignored"])
        .stdout(Stdio::null())
        .spawn()
        .expect("start the leftover");
    fs::write(fixture.root.join("pid"), child.id().to_string()).expect("name the process");
    // ^ Reaped as it ends: an unreaped child still answers `kill -0`.
    let reaped = std::thread::spawn(move || child.wait());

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

    let wanted = format!("pruned: stopped 1 process that outlived task #{task} ");
    let log = fixture.root.join("state/wsx/tasks/chats/demo/log.jsonl");
    let told = || {
        fs::read_to_string(&log)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .any(|e| {
                e["from"] == "events" && e["text"].as_str().is_some_and(|t| t.contains(&wanted))
            })
    };
    // ^ Well under the `HELD` x 10 s the sweep is held for. A failed assert leaves no hook
    // behind: it ends once the fixture's folder is gone.
    let heard = within(Duration::from_secs(25), told);
    assert!(
        reaped.is_finished(),
        "the sweep did not stop the leftover process"
    );
    assert!(
        heard,
        "the chat heard nothing of the stop while the sweep was held: {}",
        fs::read_to_string(&log).unwrap_or_default()
    );

    let sessions = fixture.json(&["session", "list", "--json"]);
    let service = sessions
        .as_array()
        .expect("a session list")
        .iter()
        .filter_map(|session| session["display_name"].as_str())
        .find(|label| label.starts_with("task-repo-"))
        .expect("the repo service's session");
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
