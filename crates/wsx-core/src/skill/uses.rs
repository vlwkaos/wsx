//! How often a skill is picked, read and failed: one line per event in `uses.jsonl`, rolled up
//! when read. Counted from what the host sees, never guessed.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Use {
    /// Routing chose it for a step.
    Pick,
    /// An agent read its `SKILL.md`.
    Read,
    /// A task that read it failed or needed a revision.
    Failed,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Event {
    pub ms: u64,
    pub name: String,
    pub version: u32,
    pub kind: Use,
    pub task: u32,
    #[serde(default)]
    pub step: String,
}

/// What `uses.jsonl` says of one skill.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Usage {
    pub picks: u32,
    pub reads: u32,
    pub failed: u32,
    pub last_pick: u64,
    pub last_read: u64,
}

impl Usage {
    /// The latest pick or read: the skill was in use then.
    pub fn last_used(&self) -> u64 {
        self.last_pick.max(self.last_read)
    }
}

pub(super) fn rollup(bytes: &[u8]) -> BTreeMap<String, Usage> {
    let mut out: BTreeMap<String, Usage> = BTreeMap::new();
    for event in bytes
        .split(|b| *b == b'\n')
        .filter_map(|l| serde_json::from_slice::<Event>(l).ok())
    {
        let usage = out.entry(event.name).or_default();
        match event.kind {
            Use::Pick => {
                usage.picks += 1;
                usage.last_pick = usage.last_pick.max(event.ms);
            }
            Use::Read => {
                usage.reads += 1;
                usage.last_read = usage.last_read.max(event.ms);
            }
            Use::Failed => usage.failed += 1,
        }
    }
    out
}
