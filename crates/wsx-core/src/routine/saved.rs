//! A project's routines file as a saved row (`crate::saved`). It stays strict: a routine that no
//! longer parses is not dropped, since that is a schedule lost without the owner knowing; the read
//! says which file is corrupt (`read_dropping`). ref: docs/saved-formats.md

use super::store;
use crate::saved::{Saved, PRIVATE};
use serde_json::{json, Value};

const FILE: &str = "project.json";

fn routines() -> Value {
    let run = |id: &str, status: &str, cause: Value| {
        json!({"id": id, "routine": "nightly", "started_epoch": 1_700_000_000i64,
               "finished_epoch": 1_700_000_060i64, "cause": cause, "status": status,
               "exit_code": 1, "pid": 4242, "process_start": "Mon Jan  1 00:00:00 2024",
               "final_output": "findings", "stdout_path": "/saved/out", "stderr_path": "/saved/err"})
    };
    json!({
        "project_path": "/saved", "revision": 4,
        "routines": [
            {"name": "nightly", "trigger": {"cron": "0 3 * * *"}, "command": ["make", "check"],
             "prompt": "look", "enabled": false, "post": false, "findings_exit": [1], "to": "other"},
            {"name": "on-land", "trigger": {"event": {"kind": "task.landed"}}, "command": [],
             "prompt": "tell", "enabled": true},
        ],
        "claims": {"nightly": 28_333_333i64},
        "runs": {"nightly": [
            run("run-1", "findings", json!({"cron": {"scheduled_epoch_minute": 28_333_333i64}})),
            run("run-2", "failed", json!({"event": {"kind": "task.landed", "event_id": "e-1"}})),
            run("run-3", "succeeded", json!("manual")),
        ]},
        "event_receipts": [{"kind": "task.landed", "event_id": "e-1"}],
    })
}

pub static ROUTINES: Saved = Saved {
    owner: "routine",
    file: FILE,
    sample: || serde_json::to_vec_pretty(&routines()).expect("routines serialize"),
    open: |path| {
        store::read(&path.join(FILE))?;
        Ok(())
    },
    write: PRIVATE,
};

/// The rows of the routine store.
pub static ROWS: [&Saved; 1] = [&ROUTINES];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routine::store::ProjectRoutines;

    #[test]
    fn the_sample_writes_back_as_it_is() {
        let parsed: ProjectRoutines = serde_json::from_value(routines()).unwrap();
        assert_eq!(serde_json::to_value(&parsed).unwrap(), routines());
    }
}
