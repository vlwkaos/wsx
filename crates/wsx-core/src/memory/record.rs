//! One record and the fold of the log. ref: docs/memory.md "Record"

use super::index::tokens;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::str::FromStr;

pub(super) const EXCERPT_CHARS: usize = 240;
/// Word sets (cut as a query is) this close make a duplicate.
const DUPLICATE_JACCARD: f64 = 0.9;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Rule,
    Fact,
    #[default]
    Episode,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Self::Rule, Self::Fact, Self::Episode];

    pub fn as_str(self) -> &'static str {
        ["rule", "fact", "episode"][self as usize]
    }
}

impl FromStr for Kind {
    type Err = String;
    fn from_str(value: &str) -> Result<Self, String> {
        let found = Self::ALL.into_iter().find(|kind| kind.as_str() == value);
        found.ok_or_else(|| format!("kind {value:?}: use rule, fact or episode"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Active,
    /// Only the answer of `supersede`; the sweep deletes an old log's.
    Superseded,
    Failed,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        ["active", "superseded", "failed"][self as usize]
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Record {
    pub slug: String,
    pub kind: Kind,
    pub status: Status,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub source: String,
    pub updated: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub verified_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lesson: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keywords: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    /// A rule's date; unlike `updated` it stays when the rule changes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub words: Option<String>,
    /// Another writer's fields, kept on every rewrite.
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

/// A log line is the whole record after one op, so the last line of a slug is its state.
#[derive(Serialize, Deserialize)]
pub(super) struct Line {
    pub op: String,
    #[serde(flatten)]
    pub record: Record,
}

/// The current records, and the count of lines that did not parse.
pub(super) fn fold(bytes: &[u8]) -> (BTreeMap<String, Record>, usize) {
    let (mut records, mut skipped) = (BTreeMap::new(), 0);
    for line in bytes.split(|b| *b == b'\n').filter(|l| !l.is_empty()) {
        match serde_json::from_slice::<Line>(line) {
            Ok(line) => {
                records.insert(line.record.slug.clone(), line.record);
            }
            Err(_) => skipped += 1,
        }
    }
    (records, skipped)
}

pub(super) fn squeeze(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn sha(text: &str) -> String {
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn duplicate<'a>(
    records: &'a BTreeMap<String, Record>,
    kind: Kind,
    text: &str,
) -> Option<&'a Record> {
    let normal = |t: &str| squeeze(&t.to_lowercase());
    let (wanted, words) = (normal(text), tokens(text));
    records
        .values()
        .filter(|r| r.status == Status::Active && r.kind == kind)
        .find(|r| {
            let old = tokens(&r.text);
            let union = old.union(&words).count();
            let shared = old.intersection(&words).count();
            normal(&r.text) == wanted
                || union > 0 && shared as f64 / union as f64 >= DUPLICATE_JACCARD
        })
}
