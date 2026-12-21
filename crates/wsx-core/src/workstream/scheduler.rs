//! Deterministic scheduling for the unified workstream model.
//!
//! One active worker lane. Waiting items are chosen by a context-affinity priority queue, not
//! blindly FIFO: an owner's pin/priority and matching the focused workstream's topic/files/context
//! come first; age supplies a bounded starvation boost.

use super::model::{ItemPlacement, ItemSource, ProjectState, QueueItem, Workstream};
use crate::provider::{self, Compaction, ContextAction, ContextDecision, ContextLimits};
use std::collections::HashSet;

fn words(text: &str) -> HashSet<String> {
    text.split(|c: char| !c.is_alphanumeric() && c != '_')
        .map(str::to_ascii_lowercase)
        .filter(|word| word.len() >= 3)
        .collect()
}

fn overlap(a: &HashSet<String>, b: &HashSet<String>) -> i64 {
    a.intersection(b).count().min(12) as i64
}

/// How much an item's topic/files fit a workstream's current context.
pub fn affinity(item: &QueueItem, workstream: &Workstream) -> i64 {
    let workstream_tags: HashSet<String> = workstream
        .tags
        .iter()
        .map(|tag| tag.to_ascii_lowercase())
        .collect();
    let item_tags: HashSet<String> = item
        .tags
        .iter()
        .map(|tag| tag.to_ascii_lowercase())
        .collect();
    let mut score = overlap(&item_tags, &workstream_tags) * 8;

    let files: HashSet<String> = item.files.iter().cloned().collect();
    let workstream_files: HashSet<String> = workstream.files.iter().cloned().collect();
    score += overlap(&files, &workstream_files) * 10;

    let context_words: HashSet<String> = words(&workstream.title)
        .into_iter()
        .chain(words(&workstream.goal))
        .chain(workstream.tags.iter().flat_map(|tag| words(tag)))
        .chain(workstream.files.iter().flat_map(|file| words(file)))
        .chain(workstream.handoff.files.iter().flat_map(|file| words(file)))
        .collect();
    let item_words: HashSet<String> = words(&item.title)
        .into_iter()
        .chain(item.tags.iter().flat_map(|tag| words(tag)))
        .chain(item.files.iter().flat_map(|file| words(file)))
        .collect();
    score += overlap(&item_words, &context_words) * 2;
    score
}

/// Priority score of one eligible item. `focus` is the workstream whose cache context is warm.
pub fn score(item: &QueueItem, focus: Option<&Workstream>, now_ms: u64) -> i64 {
    let mut score = i64::from(item.priority) * 1_000;
    if item.pinned {
        score += 1_000_000;
    }
    if let Some(workstream) = focus {
        if matches!(
            item.placement,
            ItemPlacement::Queued { workstream: id } if id == workstream.id
        ) || item.target == Some(workstream.id)
        {
            score += 10_000;
        }
        score += affinity(item, workstream) * 100;
    }
    // Bounded starvation boost: at most one hour of waiting counts as one priority step.
    let waited_minutes = now_ms.saturating_sub(item.created_ms) / 60_000;
    score += i64::try_from(waited_minutes).unwrap_or(0).min(60) * 50;
    score
}

/// The next eligible item for the single lane. Held and done items are never chosen.
pub fn next_item<'a>(
    state: &'a ProjectState,
    focus: Option<&Workstream>,
    now_ms: u64,
) -> Option<&'a QueueItem> {
    next_item_with(state, focus, now_ms, false)
}

/// Like `next_item`, ignoring legacy migrated queue items so automatic hosts do not replay old
/// tasks while handling fresh work.
pub fn next_item_without_migrated<'a>(
    state: &'a ProjectState,
    focus: Option<&Workstream>,
    now_ms: u64,
) -> Option<&'a QueueItem> {
    next_item_with(state, focus, now_ms, true)
}

fn next_item_with<'a>(
    state: &'a ProjectState,
    focus: Option<&Workstream>,
    now_ms: u64,
    skip_migrated: bool,
) -> Option<&'a QueueItem> {
    state
        .items
        .iter()
        .filter(|item| {
            matches!(
                item.placement,
                ItemPlacement::Backlog { .. } | ItemPlacement::Queued { .. }
            ) && !(skip_migrated && matches!(item.source, ItemSource::Migrated))
        })
        .max_by(|a, b| {
            score(a, focus, now_ms)
                .cmp(&score(b, focus, now_ms))
                .then_with(|| b.created_ms.cmp(&a.created_ms))
                .then_with(|| b.id.cmp(&a.id))
        })
}

/// Context decision for the next batch on a workstream with `idle_ms` since its last turn.
pub fn context_decision(
    workstream: &Workstream,
    limits: ContextLimits,
    now_ms: u64,
) -> ContextDecision {
    let provider = provider::for_model(&workstream.agent.adapter, &workstream.agent.model);
    let idle = now_ms.saturating_sub(workstream.context.last_active_ms);
    provider::context_decision(provider, workstream.context.tokens, idle, limits)
}

/// Whether a fresh conversation must be built from the handoff (hard renewal, provider without
/// native compaction, or an expired cache with substantial context).
pub fn needs_renewal(decision: ContextDecision) -> bool {
    decision.action == ContextAction::Renew
}

/// Native compaction is preferred for a live conversation when the provider supports it.
pub fn needs_compaction(decision: ContextDecision) -> bool {
    decision.action == ContextAction::Compact && decision.compaction == Compaction::Native
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::ContextLimits;
    use crate::workstream::model::*;

    fn item(id: u64, title: &str, tags: &[&str], placement: ItemPlacement) -> QueueItem {
        QueueItem {
            id,
            message_ids: vec![],
            title: title.into(),
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
            files: vec![],
            pinned: false,
            priority: 0,
            source: ItemSource::Owner,
            target: None,
            owner_companion: None,
            placement,
            created_ms: 0,
            updated_ms: 0,
        }
    }

    fn workstream(id: u64, title: &str, tags: &[&str]) -> Workstream {
        Workstream {
            id,
            title: title.into(),
            goal: title.into(),
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
            files: vec![],
            privacy: Privacy::Public,
            state: WorkstreamState::Idle,
            agent: default_agent(),
            required_level: 1,
            branch: None,
            base: None,
            worktree: None,
            batches: vec![],
            proposals: vec![],
            context: ContextState::default(),
            handoff: Handoff::default(),
            parent: None,
            owner_companion: None,
            created_ms: 0,
            updated_ms: 0,
        }
    }

    #[test]
    fn context_affinity_beats_newer_unrelated_item() {
        let focus = workstream(1, "Auth login", &["auth"]);
        let mut state = ProjectState::new("p", "project");
        state.items = vec![
            item(
                1,
                "Continue auth token refresh",
                &["auth"],
                ItemPlacement::Backlog { group: None },
            ),
            item(
                2,
                "Fix unrelated CSS spacing",
                &["css"],
                ItemPlacement::Backlog { group: None },
            ),
        ];
        state.items[0].created_ms = 0;
        state.items[1].created_ms = 10 * 60_000;
        let chosen = next_item(&state, Some(&focus), 10 * 60_000).unwrap();
        assert_eq!(chosen.id, 1);
    }

    #[test]
    fn pinned_beats_affinity_and_age_boost_is_bounded() {
        let focus = workstream(1, "Auth login", &["auth"]);
        let mut fresh = item(
            1,
            "Continue auth",
            &["auth"],
            ItemPlacement::Backlog { group: None },
        );
        fresh.created_ms = 5_000;
        let mut old = item(
            2,
            "Old CSS",
            &["css"],
            ItemPlacement::Backlog { group: None },
        );
        old.created_ms = 0;
        assert!(score(&fresh, Some(&focus), 5_000) > score(&old, Some(&focus), 5_000));
        let pinned = QueueItem {
            pinned: true,
            ..item(3, "CSS", &["css"], ItemPlacement::Backlog { group: None })
        };
        assert!(score(&pinned, Some(&focus), 5_000) > score(&fresh, Some(&focus), 5_000));
        let ancient = score(&old, Some(&focus), 10 * 24 * 3_600_000);
        assert!(ancient <= score(&old, Some(&focus), 5_000) + 60 * 50);
    }

    #[test]
    fn context_renewal_follows_provider_policy() {
        let mut ws = workstream(1, "Auth", &[]);
        ws.context.tokens = 600_000;
        let decision = context_decision(&ws, ContextLimits::default(), 0);
        assert!(needs_compaction(decision));
        ws.context.tokens = 900_000;
        let decision = context_decision(&ws, ContextLimits::default(), 0);
        assert!(needs_renewal(decision));
    }
}
