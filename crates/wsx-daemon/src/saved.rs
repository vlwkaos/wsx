//! wsxd's `state.json` as a saved row (`wsx_core::saved`). The daemon's state stays strict: a
//! session or pane it cannot read is not dropped (the backup is read, a bad primary is kept as
//! `.corrupt.<ms>`), and it is written by `state_store`, which rotates the backup.
//! ref: docs/saved-formats.md, docs/daemon-state-store.md

use super::load_state_with_status;
use serde_json::{json, Value};
use wsx_core::saved::{Saved, PRIVATE};

const FILE: &str = "state.json";

fn state() -> Value {
    let agent = json!({
        "id": 8, "provider": "claude", "state": "working", "state_since_unix_ms": 1_700_000_000_000u64,
        "attached": true, "presence_id": "presence-1", "conversation_id": "conversation-1",
        "session_ref": {"kind": "path", "value": "/saved/session.jsonl",
                        "transcript_path": "/saved/session.jsonl",
                        "launch": {"cwd": "/saved", "environment": {"KEY": "value"}}},
        "capabilities": {"prompt": true, "resume": true, "lifecycle": true,
                         "escape_interrupts": true, "prompt_receipts": true},
        "source": "hook", "compacting": true,
    });
    json!({
        "next_id": 20,
        "projects": [{"id": 1, "path": "/saved", "name": "saved", "revision": 3,
                      "last_agent_active_unix_ms": 1_700_000_000_000u64,
                      "last_terminal_active_unix_ms": 1_700_000_000_001u64}],
        "worktrees": [{"id": 2, "project_id": 1, "path": "/saved", "branch": "main", "revision": 2}],
        "sessions": [{"id": 3, "worktree_id": 2, "label": "agent", "primary_pane": 4,
                      "focused_pane": 6, "panes": [4, 6], "revision": 5,
                      "layout": {"kind": "split", "axis": "vertical", "ratio_millis": 600,
                                 "first": {"kind": "leaf", "pane_id": 4},
                                 "second": {"kind": "leaf", "pane_id": 6}}}],
        "panes": [
            {"id": 4, "terminal_id": 5, "session_id": 3, "label": "claude", "agent": agent,
             "exited": false, "revision": 4,
             "recovery": {"command": ["claude", "--resume"], "initial_input": "hello",
                          "rows": 40, "cols": 120},
             "recovery_quarantined": true},
            {"id": 6, "terminal_id": 7, "session_id": 3, "label": "shell", "agent": null,
             "exited": true, "revision": 1},
        ],
        "agent_exchanges": [{
            "id": 9, "pane_id": 4, "session_id": 3, "worktree_id": 2, "project_id": 1,
            "agent_id": 8, "provider": "claude", "runtime_generation": "generation-1",
            "round": 2, "access": "writer", "write_claims": ["/saved/src"],
            "state": "done_observed", "evidence": "pane_lifecycle",
            "created_unix_ms": 1_700_000_000_000u64, "updated_unix_ms": 1_700_000_001_000u64,
            "deadline_unix_ms": 1_700_000_900_000u64, "delivery_revision": 6,
            "failure": "none", "key": "key-1", "continue_key": "key-2", "command": true,
            "revision": 7,
        }],
    })
}

pub static STATE: Saved = Saved {
    owner: "daemon",
    file: FILE,
    sample: || serde_json::to_vec_pretty(&state()).expect("a state serializes"),
    open: |path| {
        load_state_with_status(&path.join(FILE))
            .map(drop)
            .map_err(wsx_core::saved::Error::from)
    },
    write: PRIVATE,
};

/// The rows of wsxd's folder.
pub static ROWS: [&Saved; 1] = [&STATE];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{validate_persisted, Persisted};

    #[test]
    fn the_sample_is_valid_and_writes_back_as_it_is() {
        let persisted: Persisted = serde_json::from_value(state()).unwrap();
        validate_persisted(&persisted).unwrap();
        assert_eq!(serde_json::to_value(&persisted).unwrap(), state());
    }
}
