//! wsxd's `state.json` as a saved row (`wsx_core::saved`). The daemon's state stays strict: a
//! session or pane it cannot read is not dropped (the backup is read, a bad primary is kept as
//! `.corrupt.<ms>`), and it is written by `state_store`, which rotates the backup.
//! ref: docs/saved-formats.md, docs/daemon-state-store.md

use super::load_state_with_status;
use serde_json::{json, Value};
use wsx_core::every_variant;
use wsx_core::runtime::{
    AgentExchangeAccess, AgentExchangeEvidence, AgentExchangeState, AgentSessionRefKind,
    AgentState, SplitAxis,
};
use wsx_core::saved::{spread, variants, Saved, PRIVATE};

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
                      "focused_pane": 6, "panes": [4, 6], "revision": 5, "ends_with_program": false,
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

/// The state again for each value of a choice it holds once: an agent's state, how its session is
/// named, an exchange's state, evidence and access, how a session splits.
fn state_more() -> Vec<Vec<u8>> {
    let states = variants(every_variant!(
        AgentState: Unknown, Idle, Working, Blocked, Done, Error
    ));
    let exchanges = variants(every_variant!(
        AgentExchangeState: Submitted, Delivered, Accepted, DeliveryFailed, WorkingObserved,
        BlockedObserved, DoneObserved, ErrorObserved, CancelRequested, Cancelled, Expired,
        Interrupted, TargetExited, TargetReplaced
    ));
    spread(
        &state(),
        &[
            ("/panes/0/agent/state", states),
            (
                "/panes/0/agent/session_ref/kind",
                variants(every_variant!(AgentSessionRefKind: Id, Path)),
            ),
            ("/agent_exchanges/0/state", exchanges),
            (
                "/agent_exchanges/0/evidence",
                variants(every_variant!(
                    AgentExchangeEvidence: IntentPersisted, PtyDelivery, PaneLifecycle
                )),
            ),
            (
                "/agent_exchanges/0/access",
                variants(every_variant!(AgentExchangeAccess: ReadOnly, Writer)),
            ),
            // ^ A read-only exchange claims no path, so the claims follow the access.
            (
                "/agent_exchanges/0/write_claims",
                vec![json!([]), json!(["/saved/src"])],
            ),
            // ^ A session wsx launched for its own program: a cold load drops it.
            ("/sessions/0/ends_with_program", vec![json!(true)]),
            (
                "/sessions/0/layout/axis",
                variants(every_variant!(SplitAxis: Horizontal, Vertical)),
            ),
        ],
    )
    .iter()
    .map(|value| serde_json::to_vec_pretty(value).expect("a state serializes"))
    .collect()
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
    more: state_more,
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
        for more in state_more() {
            let mut value: Value = serde_json::from_slice(&more).unwrap();
            // ^ An empty list of claims is not written back.
            if let Some(claims) = value.pointer_mut("/agent_exchanges/0") {
                if claims["write_claims"] == json!([]) {
                    claims.as_object_mut().unwrap().remove("write_claims");
                }
            }
            let persisted: Persisted = serde_json::from_value(value.clone()).unwrap();
            validate_persisted(&persisted).unwrap();
            assert_eq!(serde_json::to_value(&persisted).unwrap(), value);
        }
    }
}
