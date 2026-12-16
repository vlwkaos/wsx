//! A turn is admitted on the free disk the copy's next build needs, not on `tasks.minFreeGb`
//! alone: a copy with no build yet waits for what a built copy of the project holds, a copy that
//! has built starts at the same free space (docs/tasks.md "Free disk"). Real host binary, fake
//! Claude, the free space a file the test writes (`WSX_TEST_FREE_MB_FILE`).

#![cfg(target_os = "macos")]

mod common;

use common::Fixture;
use serde_json::Value;
use std::fs;
use std::path::Path;

const GIB: u64 = 1024;

fn free_mb(fixture: &Fixture, mb: u64) {
    fs::write(fixture.root.join("free-mb"), mb.to_string()).expect("write the free space");
}

/// A build of `mb` MiB in the copy: a sparse file written now, as a build of the copy would.
fn built(copy: &str, mb: u64) {
    let deps = Path::new(copy).join("target/debug/deps");
    fs::create_dir_all(&deps).expect("make deps");
    fs::File::create(deps.join("libdemo-1.rlib"))
        .and_then(|file| file.set_len(mb * 1024 * 1024))
        .expect("write the build");
}

fn results(fixture: &Fixture, task: &Value) -> usize {
    fixture
        .entries(task)
        .iter()
        .filter(|entry| entry["kind"] == "result")
        .count()
}

fn disk_waits(fixture: &Fixture, task: &Value) -> usize {
    fixture
        .entries(task)
        .iter()
        .filter(|entry| entry["kind"] == "disk_wait")
        .count()
}

// ref: docs/tasks.md "Free disk"
#[test]
fn a_turn_waits_for_the_build_its_copy_will_add_and_a_built_copy_does_not() {
    let fixture = Fixture::new();
    let config = fixture.root.join("project/wsx.config.yml");
    let text = fs::read_to_string(&config).expect("read the project config");
    fs::write(&config, text.replace("minFreeGb: 0", "minFreeGb: 3")).expect("write the config");
    fixture.git(&["commit", "-q", "-am", "disk"]);

    // ^ The first copy builds with plenty free: nothing is measured yet, so it adds nothing.
    free_mb(&fixture, 100 * GIB);
    let first = fixture.settled(&fixture.new_task("WORK a.txt"));
    assert_eq!(first["state"], "ready", "{}", first["result"]);
    let copy = first["record"]["working_copy"].as_str().expect("a copy");
    built(copy, 2 * GIB);

    // ^ 4 GB free is over the 3 GB minimum, under 3 + the 2 GB a built copy holds.
    free_mb(&fixture, 4 * GIB);
    let second = fixture.new_task("WORK b.txt");
    let waiting = fixture.wait_task(&second, "the second copy waits for disk", |task| {
        (task["record"]["waiting"]["on"] == "disk").then(|| task.clone())
    });
    let reason = waiting["record"]["waiting"]["reason"]
        .as_str()
        .expect("a reason");
    for part in [
        "4.0 GB free of the 5 GB a task needs",
        "3 GB minimum + 2.0 GB for its build",
        "a built copy holds 2.0 GB, this one 0.0 GB",
    ] {
        assert!(reason.contains(part), "{part:?} not in {reason:?}");
    }

    // ^ The copy that built keeps going at the same free space: it holds what a build takes.
    let added = fixture.wsx(&["task", "add", "1", "WORK c.txt"]);
    assert!(added.status.success(), "{added:?}");
    fixture.wait_task("1", "the built copy runs its next turn", |task| {
        (results(&fixture, task) == 2).then_some(())
    });
    let first = fixture.json(&["task", "show", "1", "--json"]);
    assert_eq!(disk_waits(&fixture, &first), 0, "{}", fixture.log(&first));
    let second_now = fixture.json(&["task", "show", &second, "--json"]);
    assert_eq!(second_now["record"]["waiting"]["on"], "disk");

    // ^ Space for 3 GB + the build lets the waiting copy run.
    free_mb(&fixture, 6 * GIB);
    let second = fixture.settled(&second);
    assert_eq!(second["state"], "ready", "{}", second["result"]);
    assert_eq!(disk_waits(&fixture, &second), 1);
}
