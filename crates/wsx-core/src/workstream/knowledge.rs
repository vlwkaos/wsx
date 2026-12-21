//! Apply a landed workstream proposal's knowledge deltas to the project's memory store. The
//! host calls this after the landed proposal state is saved, so `task:<proposal id>` verifies
//! the fact/rule. Pending, failed and open PR proposals are never applied.

use super::model::{Proposal, ProposalState};
use crate::memory::manage::{self, Added};
use crate::memory::{Kind, NewRecord, Store as MemoryStore};
use anyhow::Result;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AppliedKnowledge {
    pub slug: String,
    pub kind: String,
    pub text: String,
    pub written: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct KnowledgeApply {
    pub applied: Vec<AppliedKnowledge>,
    pub failed: Vec<String>,
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn clip_bytes(text: &str, limit: usize) -> String {
    if text.len() <= limit {
        return text.to_string();
    }
    let mut out = String::new();
    for ch in text.chars() {
        if out.len() + ch.len_utf8() > limit.saturating_sub(1) {
            break;
        }
        out.push(ch);
    }
    out.push('…');
    out
}

fn kind_of(raw: &str) -> Result<Kind> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "" | "fact" | "knowledge" => Ok(Kind::Fact),
        "rule" => Ok(Kind::Rule),
        "episode" => Ok(Kind::Episode),
        other => anyhow::bail!("unknown knowledge kind {other:?}"),
    }
}

/// Apply every knowledge delta of a landed proposal. Outside errors only mean the memory store
/// itself could not be opened; an individual invalid delta is reported in `failed` and never
/// blocks the rest.
pub fn apply_landed(
    project_id: &str,
    project_name: &str,
    project_root: &std::path::Path,
    proposal: &Proposal,
) -> Result<KnowledgeApply> {
    if proposal.state != ProposalState::Landed {
        return Ok(KnowledgeApply::default());
    }
    let store = MemoryStore::project(project_id, project_name, project_root)
        .map_err(|error| anyhow::anyhow!("cannot open project memory: {error}"))?;
    let source = format!("task:{}", proposal.id);
    let mut report = KnowledgeApply::default();
    for (index, delta) in proposal.knowledge.iter().enumerate() {
        let text = one_line(&delta.text);
        if text.is_empty() {
            continue;
        }
        let text = clip_bytes(&text, store.text_bytes());
        let kind = match kind_of(&delta.kind) {
            Ok(kind) => kind,
            Err(error) => {
                report.failed.push(format!("#{index}: {error:#}"));
                continue;
            }
        };
        let new = NewRecord {
            kind,
            slug: format!("ws-{}-{index}", proposal.id),
            text,
            title: None,
            source: source.clone(),
            verified_by: (kind != Kind::Episode).then(|| source.clone()),
            commit: None,
            description: Some(format!("Workstream proposal #{}", proposal.id)),
            keywords: Vec::new(),
            paths: if kind == Kind::Episode {
                Vec::new()
            } else {
                proposal.paths.clone()
            },
            words: None,
        };
        let added: Added = match manage::add(&store, new, None) {
            Ok(added) => added,
            Err(error) => {
                report.failed.push(format!("#{index}: {error}"));
                continue;
            }
        };
        report.applied.push(AppliedKnowledge {
            slug: added.record.slug,
            kind: kind.as_str().to_string(),
            text: added.record.text,
            written: added.written,
        });
    }
    Ok(report)
}
