//! Evidence that a workflow repeats: the same run of commands in several landed tasks of a
//! project, read from the tasks' own logs. Deterministic; no model. The retrospect routine
//! turns a candidate into a draft. ref: docs/skills.md "Evidence"

use crate::task::store::TaskDir;
use crate::task::{LogEvent, TaskState};
use std::collections::{BTreeMap, BTreeSet};

/// A command that only reads or glues others says nothing about the workflow.
const GLUE: [&str; 21] = [
    "cd", "echo", "cat", "head", "tail", "sed", "awk", "grep", "rg", "ls", "wc", "sort", "cut",
    "tr", "find", "pwd", "true", "test", "printf", "export", "sleep",
];
/// A run is 3 to this many distinct commands long.
const MIN_RUN: usize = 3;
const MAX_RUN: usize = 8;
/// Candidates kept, most sources first.
const MAX_CANDIDATES: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Candidate {
    /// The commands in order, as `program` or `program subcommand`.
    pub steps: Vec<String>,
    /// `task:<n>` of every task that ran them.
    pub sources: Vec<String>,
}

/// `program` or `program subcommand` of one simple command, none for glue. Only the program and
/// a plain word after it are kept, so no path or argument of a task reaches a candidate.
fn normalize(command: &str) -> Option<String> {
    let mut words = command
        .split_whitespace()
        .skip_while(|word| word.contains('=') && !word.contains('/'));
    let first = words.next()?;
    let program = match first.starts_with('/') {
        true => first.rsplit('/').next()?,
        false => first,
    };
    if program.is_empty()
        || program.starts_with(['-', '$', '(', '{'])
        || program.contains("..")
        || GLUE.contains(&program)
    {
        return None;
    }
    let sub = words
        .next()
        .filter(|w| w.bytes().next().is_some_and(|b| b.is_ascii_lowercase()))
        .filter(|w| {
            w.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        });
    Some(match sub {
        Some(sub) => format!("{program} {sub}"),
        None => program.to_string(),
    })
}

/// The normalized commands of one `Bash` line of a task log, in order.
fn commands(line: &str) -> Vec<String> {
    let Some(shell) = line.strip_prefix("Bash ") else {
        return Vec::new();
    };
    shell
        .split(['\n', ';', '|'])
        .flat_map(|part| part.split("&&"))
        .filter_map(|part| normalize(part.trim()))
        .collect()
}

/// The run of commands of one task: consecutive repeats count once.
fn run_of(dir: &TaskDir) -> Vec<String> {
    let mut run: Vec<String> = Vec::new();
    for entry in dir.read_log().unwrap_or_default() {
        if let LogEvent::Agent { text, said: false } = entry.event {
            for command in commands(&text) {
                if run.last() != Some(&command) {
                    run.push(command);
                }
            }
        }
    }
    run
}

/// Runs of 3 or more commands that at least `min_sources` landed tasks of `project_id` ran in
/// the same order, longest first. A command every task runs (the host's own: a commit, a
/// check) is left out when there are more tasks than `min_sources`, since it tells nothing.
pub fn find(project_id: &str, min_sources: usize) -> Vec<Candidate> {
    let min_sources = min_sources.max(2);
    let tasks: Vec<(u32, Vec<String>)> = crate::task::view::project_tasks(project_id)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|(dir, record)| {
            let record = record.ok().filter(|r| r.state == TaskState::Landed)?;
            Some((record.id, run_of(&dir)))
        })
        .collect();
    let everywhere: BTreeSet<&String> = match tasks.len() > min_sources {
        true => tasks[0]
            .1
            .iter()
            .filter(|c| tasks.iter().all(|(_, run)| run.contains(c)))
            .collect(),
        false => BTreeSet::new(),
    };
    let mut seen: BTreeMap<Vec<String>, BTreeSet<u32>> = BTreeMap::new();
    for (id, run) in &tasks {
        let run: Vec<String> = run
            .iter()
            .filter(|c| !everywhere.contains(c))
            .cloned()
            .collect();
        for len in MIN_RUN..=MAX_RUN.min(run.len()) {
            for window in run.windows(len) {
                let distinct: BTreeSet<&String> = window.iter().collect();
                if distinct.len() >= 2 {
                    seen.entry(window.to_vec()).or_default().insert(*id);
                }
            }
        }
    }
    let mut found: Vec<(Vec<String>, BTreeSet<u32>)> = seen
        .into_iter()
        .filter(|(_, ids)| ids.len() >= min_sources)
        .collect();
    found.sort_by(|a, b| {
        b.0.len()
            .cmp(&a.0.len())
            .then(b.1.len().cmp(&a.1.len()))
            .then(a.0.cmp(&b.0))
    });
    let mut kept: Vec<(Vec<String>, BTreeSet<u32>)> = Vec::new();
    for (steps, ids) in found {
        // ^ A shorter run inside a kept longer one that as many tasks ran adds nothing.
        let inside = kept.iter().any(|(long, long_ids)| {
            long_ids.len() >= ids.len() && long.windows(steps.len()).any(|w| w == steps)
        });
        if !inside {
            kept.push((steps, ids));
        }
    }
    kept.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(b.0.len().cmp(&a.0.len())));
    kept.truncate(MAX_CANDIDATES);
    kept.into_iter()
        .map(|(steps, ids)| Candidate {
            steps,
            sources: ids.into_iter().map(|id| format!("task:{id}")).collect(),
        })
        .collect()
}
