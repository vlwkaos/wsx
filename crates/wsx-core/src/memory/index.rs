//! The built-in memory search index over the unified workstream store. It reads each project's
//! Front and workstream messages plus proposals from `workstreams/projects/<id>.json`; no legacy
//! task or chat folder is consulted.

use super::manage::clip_to;
use crate::workspace;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

const MAX_TEXT_BYTES: usize = 4096;
const MAX_HISTORY_BYTES: usize = 1024;
const BM25_K1: f64 = 1.2;
const BM25_B: f64 = 0.75;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Message,
    Reply,
    Task,
    Result,
    History,
    Decision,
    Memo,
    Mark,
}

impl Kind {
    pub const ALL: [Kind; 7] = [
        Self::Message,
        Self::Reply,
        Self::Task,
        Self::Result,
        Self::History,
        Self::Decision,
        Self::Memo,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Message => "message",
            Self::Reply => "reply",
            Self::Task => "task",
            Self::Result => "result",
            Self::History => "history",
            Self::Decision => "decision",
            Self::Memo => "memo",
            Self::Mark => "mark",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Doc {
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub chat: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<u32>,
    pub at: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub by: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub text: String,
    #[serde(default, skip_serializing_if = "workspace::is_zero")]
    pub end: u64,
}

/// A project to search: its registered name and its unified store id.
#[derive(Debug, Clone)]
pub struct Target {
    pub name: String,
    pub project_id: String,
}

/// The distinct lowercase words of a query.
pub fn terms(words: &str) -> Result<Vec<String>> {
    let words = words.to_lowercase();
    let mut terms: Vec<String> = Vec::new();
    each_token(&words, |token| {
        if !terms.iter().any(|t| t == token) {
            terms.push(token.to_string())
        }
    });
    if terms.is_empty() {
        bail!("search needs some words");
    }
    Ok(terms)
}

/// The distinct lowercase words of a text, cut as the query is.
pub fn tokens(text: &str) -> HashSet<String> {
    let mut tokens = HashSet::new();
    let text = text.to_lowercase();
    each_token(&text, |token| {
        tokens.insert(token.to_string());
    });
    tokens
}

pub struct Ranked {
    pub scored: Vec<(f64, usize)>,
    pub bound: f64,
}

pub fn rank<'a>(texts: impl Iterator<Item = &'a str>, terms: &[String]) -> Ranked {
    let index: HashMap<&str, usize> = terms
        .iter()
        .enumerate()
        .map(|(i, t)| (t.as_str(), i))
        .collect();
    let mut seen: Vec<(usize, usize, Vec<u32>)> = Vec::new();
    let mut df = vec![0u32; terms.len()];
    let mut total = 0usize;
    let mut texts_seen = 0usize;
    for (at, text) in texts.enumerate() {
        texts_seen += 1;
        let lower = text.to_lowercase();
        let mut counts = vec![0u32; terms.len()];
        let mut length = 0usize;
        each_token(&lower, |token| {
            length += 1;
            if let Some(&term) = index.get(token) {
                counts[term] += 1;
            }
        });
        total += length;
        if counts.iter().any(|count| *count > 0) {
            for (term, count) in counts.iter().enumerate() {
                df[term] += u32::from(*count > 0);
            }
            seen.push((at, length, counts));
        }
    }
    let count = texts_seen as f64;
    let average = (total as f64 / count.max(1.0)).max(1.0);
    let idf = |df: u32| (1.0 + (count - f64::from(df) + 0.5) / (f64::from(df) + 0.5)).ln();
    let scored = seen
        .iter()
        .map(|(at, length, counts)| {
            let score = counts
                .iter()
                .enumerate()
                .filter(|(_, tf)| **tf > 0)
                .map(|(term, tf)| {
                    let tf = f64::from(*tf);
                    idf(df[term]) * tf * (BM25_K1 + 1.0)
                        / (tf + BM25_K1 * (1.0 - BM25_B + BM25_B * *length as f64 / average))
                })
                .sum();
            (score, *at)
        })
        .collect();
    let bound = df.iter().map(|df| idf(*df) * (BM25_K1 + 1.0)).sum();
    Ranked { scored, bound }
}

/// The unified project JSON that holds a doc.
pub(super) fn source_path(project_id: &str, _doc: &Doc) -> String {
    workspace::workstreams_root()
        .join("projects")
        .join(format!("{project_id}.json"))
        .display()
        .to_string()
}

/// Where proposal `task` is now, for a hit that names it.
pub(super) fn outcome(target: &Target, task: u32) -> Option<String> {
    let state = workspace::load_workstream(&target.project_id).ok()??;
    let proposal = state.proposal(task as u64)?;
    serde_json::to_value(proposal.state)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
}

fn each_token<'a>(text: &'a str, mut f: impl FnMut(&'a str)) {
    let mut word: Option<usize> = None;
    let mut run: Option<(usize, usize, usize)> = None;
    let close_run =
        |run: &mut Option<(usize, usize, usize)>, end: usize, f: &mut dyn FnMut(&'a str)| {
            if let Some((start, 1, _)) = run.take() {
                f(&text[start..end]);
            }
        };
    for (at, c) in text.char_indices() {
        if is_cjk(c) {
            if let Some(start) = word.take() {
                f(&text[start..at]);
            }
            run = Some(match run {
                None => (at, 1, at),
                Some((start, chars, last)) => {
                    f(&text[last..at + c.len_utf8()]);
                    (start, chars + 1, at)
                }
            });
        } else if c.is_alphanumeric() {
            close_run(&mut run, at, &mut f);
            word.get_or_insert(at);
        } else {
            close_run(&mut run, at, &mut f);
            if let Some(start) = word.take() {
                f(&text[start..at]);
            }
        }
    }
    close_run(&mut run, text.len(), &mut f);
    if let Some(start) = word {
        f(&text[start..]);
    }
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x1100..=0x11FF | 0x3040..=0x30FF | 0x3130..=0x318F | 0x3400..=0x4DBF
        | 0x4E00..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF)
}

/// Drop the derived digest; the unified store makes search read current state directly.
pub(crate) fn drop_digest(_project_id: &str) -> Result<()> {
    Ok(())
}

/// Read the searchable docs of a project from the unified workstream store.
pub(super) fn gather(target: &Target, _reindex: bool, _records_apart: bool) -> Result<Vec<Doc>> {
    let Some(state) = workspace::load_workstream(&target.project_id)
        .with_context(|| format!("cannot read workstream state for {}", target.project_id))?
    else {
        return Ok(Vec::new());
    };
    let mut docs = Vec::new();
    for message in &state.messages {
        let text = clip(&message.body, MAX_TEXT_BYTES);
        if text.trim().is_empty() {
            continue;
        }
        let kind = match message.author {
            crate::workstream::Author::Lead => Kind::Reply,
            _ => Kind::Message,
        };
        let by = match &message.author {
            crate::workstream::Author::Owner => "owner".to_string(),
            crate::workstream::Author::Lead => "lead".to_string(),
            crate::workstream::Author::Worker { workstream } => format!("worker#{workstream}"),
            crate::workstream::Author::Peer { label } => label.clone(),
            crate::workstream::Author::SharedPrivate { workstream } => {
                format!("shared#{workstream}")
            }
            crate::workstream::Author::System => "wsx".to_string(),
        };
        docs.push(Doc {
            kind,
            chat: String::new(),
            id: Some(message.id),
            task: None,
            at: message.created_ms,
            by,
            text,
            end: 0,
        });
    }
    for proposal in &state.proposals {
        let title = clip(&proposal.title, MAX_TEXT_BYTES);
        if !title.trim().is_empty() {
            docs.push(Doc {
                kind: Kind::Task,
                chat: String::new(),
                id: None,
                task: Some(proposal.id as u32),
                at: proposal.created_ms,
                by: "proposal".into(),
                text: title,
                end: 0,
            });
        }
        let summary = clip_to(&proposal.summary, MAX_TEXT_BYTES);
        if !summary.trim().is_empty() {
            docs.push(Doc {
                kind: Kind::Result,
                chat: String::new(),
                id: None,
                task: Some(proposal.id as u32),
                at: proposal.updated_ms,
                by: "proposal".into(),
                text: clip(&summary, MAX_HISTORY_BYTES),
                end: 0,
            });
        }
    }
    let _ = Path::new(".");
    Ok(docs)
}

fn clip(text: &str, max: usize) -> String {
    clip_to(text, max)
}
