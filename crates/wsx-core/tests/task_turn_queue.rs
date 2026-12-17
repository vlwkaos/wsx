//! A turn that waits is told by what holds it: behind another turn it reads as the turn queue, on
//! a Mac without room it reads as room on the Mac, with what is short. One owner of the wording
//! (`status::queue_words`). ref: docs/design/scheduler.md "Turns"

use serde_json::json;
use std::fs;
use wsx_core::task::status::{self, Facts};
use wsx_core::task::store::{TaskDir, RECORD_FILE};
use wsx_core::task::TaskRecord;

const PROJECT: &str = "demo-0a1b2c3d";

fn waiting_on_load(dir: &TaskDir, reason: &str) -> status::Status {
    let record: TaskRecord = serde_json::from_value(json!({
        "id": dir.id, "project": "demo", "project_id": PROJECT, "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": "wsx/t1",
        "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "m",
        "checks": [], "agent_session": null, "state": "waiting", "revision": 0,
        "created_by": "owner", "created_unix_ms": 1, "updated_unix_ms": 2,
        "waiting": { "on": "load", "reason": reason },
    }))
    .unwrap();
    fs::write(dir.file(RECORD_FILE), serde_json::to_vec(&record).unwrap()).unwrap();
    let facts = Facts {
        approvals: &[],
        stuck: None,
        deployed: None,
        waiters: &[],
    };
    status::status(dir, &record, &facts, 60_000)
}

#[test]
fn a_turn_behind_another_reads_as_the_queue_and_a_busy_mac_as_the_load() {
    let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("turn-queue-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    fs::create_dir_all(&state).unwrap();
    let state = state.canonicalize().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", &state) };
    let dir = TaskDir::allocate(PROJECT).unwrap();

    let queued = waiting_on_load(&dir, "queued for the turn slot; 2 more ahead");
    assert_eq!(queued.kind, "queue");
    assert!(
        queued.sentence.contains("2 tasks go first"),
        "{}",
        queued.sentence
    );
    assert!(!queued.sentence.contains("load"), "{}", queued.sentence);

    let busy = waiting_on_load(
        &dir,
        "queued for the turn slot; the Mac's 10 cores are busy (8.4 in use: wsx t551 6.1 cores (nextest 5.0)), a turn adds ~1.0, it starts under 8.0",
    );
    assert_eq!(busy.kind, "load");
    assert!(busy.sentence.contains("8.4 in use"), "{}", busy.sentence);
    // ^ Memory or the most turns at once is no CPU wait: the label says room, the note says what is short.
    for note in [
        "free memory 900 MB, a turn needs ~1024 MB",
        "16 turns run, at most 16",
    ] {
        let short = waiting_on_load(&dir, &format!("queued for the turn slot; {note}"));
        assert_eq!(short.kind, "load");
        assert!(!short.label.contains("CPU"), "{}", short.label);
        assert!(short.sentence.contains(note), "{}", short.sentence);
    }
    let _ = fs::remove_dir_all(&state);
}
