//! A skill's metadata: one line of `skills.jsonl` is the whole record after an op, so the
//! history of a skill is its lines and its current state is the last one.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Draft,
    Active,
    Stale,
    Retired,
}

impl std::str::FromStr for State {
    type Err = String;

    fn from_str(text: &str) -> Result<Self, String> {
        [Self::Draft, Self::Active, Self::Stale, Self::Retired]
            .into_iter()
            .find(|state| state.as_str() == text)
            .ok_or_else(|| format!("{text:?}: draft, active, stale or retired"))
    }
}

impl State {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Active => "active",
            Self::Stale => "stale",
            Self::Retired => "retired",
        }
    }

    /// Whether agents get the skill: it is in the index.
    pub fn served(self) -> bool {
        matches!(self, Self::Active | Self::Stale)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Skill {
    pub name: String,
    pub state: State,
    pub version: u32,
    pub description: String,
    /// The `wsx memory search` queries the body names: the knowledge it needs stays in memory.
    #[serde(default)]
    pub memory: Vec<String>,
    /// `task:<n>` and `msg:<id>` that show why: the repeats at a draft, the failure or the
    /// correction at a revision.
    #[serde(default)]
    pub sources: Vec<String>,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replaced_by: Option<String>,
    /// `owner:<id>` or `rule:<slug>`, of the activation that is in force.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activated_by: Option<String>,
    /// SHA-256 of the current version's text: what is served must still be what was checked.
    pub digest: String,
    pub updated: u64,
    /// When the skill entered its state.
    pub since: u64,
}

#[derive(Serialize, Deserialize)]
pub(super) struct Line {
    pub op: String,
    #[serde(flatten)]
    pub skill: Skill,
}

pub(super) struct Folded {
    pub skills: BTreeMap<String, Skill>,
    /// Every line, oldest first.
    pub lines: Vec<Skill>,
    pub skipped: usize,
}

pub(super) fn fold(bytes: &[u8]) -> Folded {
    let mut folded = Folded {
        skills: BTreeMap::new(),
        lines: Vec::new(),
        skipped: 0,
    };
    for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        match serde_json::from_slice::<Line>(line) {
            Ok(line) => {
                folded
                    .skills
                    .insert(line.skill.name.clone(), line.skill.clone());
                folded.lines.push(line.skill);
            }
            Err(_) => folded.skipped += 1,
        }
    }
    folded
}
