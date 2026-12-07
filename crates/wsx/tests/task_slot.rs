//! `wsx task slot` beside a timing run that has the Mac (`wsx task slot --alone`).
//! ref: docs/design/scheduler.md

use std::fs::{self, File};
use std::io::{BufRead, BufReader};
use std::os::fd::AsRawFd;
use std::path::Path;
use std::process::{Child, Command, Stdio};

/// `wsx task slot true` on its own state folder, its lines piped.
fn slot_true(state: &Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_wsx"))
        .args(["task", "slot", "true"])
        .env("XDG_STATE_HOME", state)
        .env("WSX_SCENARIO_SLOTS", "1")
        .env_remove("WSX_SLOT_HELD")
        .env_remove("WSX_TASK_BROKER")
        .stdout(Stdio::piped())
        .spawn()
        .expect("run wsx task slot")
}

#[test]
fn no_run_starts_while_a_timing_run_has_the_mac() {
    let state =
        Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("alone-{}", std::process::id()));
    fs::create_dir_all(state.join("wsx/tasks")).expect("create the state folder");
    // ^ The test is the timing run: it holds the lock `--alone` takes.
    let timing = File::create(state.join("wsx/tasks/alone.lock")).expect("open the lock");
    // SAFETY: the descriptor is open for the life of `timing`.
    assert_eq!(unsafe { libc::flock(timing.as_raw_fd(), libc::LOCK_EX) }, 0);
    let mut run = slot_true(&state);
    let mut said = String::new();
    BufReader::new(run.stdout.take().expect("piped"))
        .read_line(&mut said)
        .expect("read the reason");
    assert_eq!(said, "queued: a timing run has the Mac to itself\n");
    assert!(run.try_wait().expect("look").is_none(), "it ran anyway");
    drop(timing);
    assert!(run.wait().expect("wait").success());
    // ^ Now the test is another waiter in the middle of its look: that refuses no run.
    let look = File::open(state.join("wsx/tasks/alone.lock")).expect("open the lock");
    // SAFETY: the descriptor is open for the life of `look`.
    assert_eq!(unsafe { libc::flock(look.as_raw_fd(), libc::LOCK_SH) }, 0);
    let mut run = slot_true(&state);
    said.clear();
    BufReader::new(run.stdout.take().expect("piped"))
        .read_line(&mut said)
        .expect("read the output");
    drop(look);
    assert!(run.wait().expect("wait").success());
    assert_eq!(said, "", "a look at the lock held the run back");
    fs::remove_dir_all(state).expect("remove the state folder");
}
