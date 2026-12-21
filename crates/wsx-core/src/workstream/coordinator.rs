//! The coordinator: deterministic state transitions over one project's unified workstream state.
//!
//! It owns one active worker lane, context-affinity dispatch, batching, proposal creation,
//! landing/review gates, peer messages and private-share egress. It performs no model calls, git
//! operations or process I/O; hosts and the lead call these operations through the store.

use super::model::*;
use super::scheduler;
use crate::provider::{self, ContextAction};
use anyhow::{ensure, Result};

/// Where an owner message is written. A message without a workstream goes to Front and is routed
/// by the lead; an explicit workstream skips triage and queues directly.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Destination {
    Front,
    Workstream(ObjectId),
}

/// Target chosen for an explicit landing action. `Choose` is a completion-UI prompt, never a
/// landing operation itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LandTarget {
    Main,
    Pr,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchOutcome {
    LaneBusy {
        active: ObjectId,
    },
    Idle,
    Started {
        workstream: ObjectId,
        batch: ObjectId,
        prompt: String,
        context_action: ContextAction,
        context_generation: u32,
    },
}

/// Result of changing the model of one workstream or the project lead.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SwitchOutcome {
    /// The changed workstream, or none for the project's Front lead.
    pub workstream: Option<ObjectId>,
    pub lead: bool,
    pub previous: AgentSpec,
    pub current: AgentSpec,
    pub preserves_cache: bool,
    /// A clear warning when the next conversation will lose its cached prefix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
    /// What happens to the adapter conversation at the next batch boundary.
    pub context_action: ContextAction,
    pub context_generation: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Completion {
    pub workstream: ObjectId,
    pub proposal: ObjectId,
    pub state: ProposalState,
    pub needs_review: bool,
}

/// What a worker returns for one batch.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BatchResult {
    pub title: Option<String>,
    pub summary: String,
    pub checks: Vec<CheckResult>,
    pub evidence: Vec<Evidence>,
    pub files: Vec<String>,
    pub commits: u32,
    pub handoff: Option<Handoff>,
    pub knowledge: Vec<KnowledgeDelta>,
    pub context_tokens: u64,
    pub session_id: Option<String>,
    /// Cumulative provider session cost after this turn.
    pub session_cost_micro_usd: u64,
    /// Account wait to persist for the next turn (limit, sign-in or daily budget).
    pub wait: Option<ContextWait>,
    /// A worker-side task failure; still recorded as a proposal but never auto-landed.
    pub failed: Option<String>,
    /// Skills the host observed the worker read during the batch.
    #[allow(dead_code)]
    pub skills_read: Vec<String>,
    /// Skills the host picked for this batch before the turn.
    pub skills_picked: Vec<String>,
    /// The worker stopped on a question only the owner can answer (its `question`): the
    /// workstream waits on the owner and the batch items are held, not done or failed.
    pub blocked: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LandOutcome {
    pub proposal: Proposal,
    /// Knowledge records that may now become active because the proposal landed.
    pub knowledge: Vec<KnowledgeDelta>,
}

/// Default lane admission for pure state-machine callers (tests, dry dispatch): unbounded
/// by load; hosts pass a load-adaptive budget from `lanes::lane_budget` instead.
pub const UNBOUNDED_LANES: usize = usize::MAX;

fn first_line_title(body: &str) -> String {
    let line = body.lines().next().unwrap_or("").trim();
    line.chars().take(80).collect()
}

impl ProjectState {
    fn next_message_id(&mut self) -> ObjectId {
        self.alloc_id()
    }

    /// Owner writes in the project Front. The lead's turn routes it; no worker starts here.
    pub fn owner_message_front(
        &mut self,
        body: &str,
        reply_to: Option<ObjectId>,
        thread: Option<ThreadKey>,
        now_ms: u64,
    ) -> ObjectId {
        let id = self.next_message_id();
        self.messages.push(Message {
            id,
            conversation: Conversation::Front,
            author: Author::Owner,
            body: body.to_string(),
            created_ms: now_ms,
            thread,
            reply_to,
            kind: MessageKind::Chat,
            state: MessageState::Queued,
            attachments: vec![],
        });
        id
    }

    /// Owner writes directly in a workstream conversation (or the composer was scoped to one):
    /// bypass the lead and enqueue one item for the next batch.
    #[allow(clippy::too_many_arguments)]
    pub fn owner_message_workstream(
        &mut self,
        workstream: ObjectId,
        body: &str,
        reply_to: Option<ObjectId>,
        thread: Option<ThreadKey>,
        tags: Vec<String>,
        files: Vec<String>,
        now_ms: u64,
    ) -> Result<(ObjectId, ObjectId)> {
        ensure!(
            self.workstream(workstream).is_some(),
            "unknown workstream {workstream}"
        );
        // ^ An owner message in this chat answers its held (blocked) items: they are done.
        for item in self.items.iter_mut() {
            if item.target == Some(workstream)
                && matches!(item.placement, ItemPlacement::Held { .. })
            {
                item.placement = ItemPlacement::Done;
                item.updated_ms = now_ms;
            }
        }
        let message_id = self.next_message_id();
        self.messages.push(Message {
            id: message_id,
            conversation: Conversation::Workstream(workstream),
            author: Author::Owner,
            body: body.to_string(),
            created_ms: now_ms,
            thread,
            reply_to,
            kind: MessageKind::Chat,
            state: MessageState::Queued,
            attachments: vec![],
        });
        let item_id = self.enqueue_item(
            vec![message_id],
            first_line_title(body),
            ItemSource::Owner,
            ItemPlacement::Queued { workstream },
            Some(workstream),
            tags,
            files,
            now_ms,
        );
        let owner = self
            .workstream(workstream)
            .and_then(|ws| ws.owner_companion);
        if let Some(item) = self.item_mut(item_id) {
            item.owner_companion = owner;
        }
        if let Some(ws) = self.workstream_mut(workstream) {
            if ws.state != WorkstreamState::Active {
                ws.state = WorkstreamState::Queued;
            }
            ws.updated_ms = now_ms;
        }
        Ok((message_id, item_id))
    }

    /// Owner writes in a companion (epic) conversation. Its lead-equivalent turn answers it,
    /// spawns/routes its own workstreams and never touches Front's queue.
    pub fn owner_message_companion(
        &mut self,
        companion: ObjectId,
        body: &str,
        reply_to: Option<ObjectId>,
        now_ms: u64,
    ) -> Result<ObjectId> {
        ensure!(
            self.companion(companion).is_some(),
            "unknown companion {companion}"
        );
        let id = self.next_message_id();
        self.messages.push(Message {
            id,
            conversation: Conversation::Companion(companion),
            author: Author::Owner,
            body: body.to_string(),
            created_ms: now_ms,
            thread: None,
            reply_to,
            kind: MessageKind::Chat,
            state: MessageState::Queued,
            attachments: vec![],
        });
        if let Some(c) = self.companion_mut(companion) {
            c.updated_ms = now_ms;
        }
        Ok(id)
    }

    /// Create a parked companion: a synchronous epic conversation with its own context.
    pub fn create_companion(
        &mut self,
        title: impl Into<String>,
        goal: impl Into<String>,
        agent: AgentSpec,
        now_ms: u64,
    ) -> ObjectId {
        let id = self.alloc_id();
        self.companions.push(Companion {
            id,
            title: title.into(),
            goal: goal.into(),
            agent,
            context: ContextState::default(),
            notes: String::new(),
            created_ms: now_ms,
            updated_ms: now_ms,
        });
        id
    }

    /// Lead routes a Front message to an existing workstream queue.
    pub fn route_message_to_workstream(
        &mut self,
        message_id: ObjectId,
        workstream: ObjectId,
        tags: Vec<String>,
        files: Vec<String>,
        now_ms: u64,
    ) -> Result<ObjectId> {
        let title = self
            .message(message_id)
            .map(|message| first_line_title(&message.body))
            .ok_or_else(|| anyhow::anyhow!("unknown message {message_id}"))?;
        ensure!(
            self.workstream(workstream).is_some(),
            "unknown workstream {workstream}"
        );
        let id = self.enqueue_item(
            vec![message_id],
            title,
            ItemSource::Lead,
            ItemPlacement::Queued { workstream },
            Some(workstream),
            tags,
            files,
            now_ms,
        );
        let owner = self
            .workstream(workstream)
            .and_then(|ws| ws.owner_companion);
        if let Some(item) = self.item_mut(id) {
            item.owner_companion = owner;
        }
        if let Some(ws) = self.workstream_mut(workstream) {
            if ws.state != WorkstreamState::Active {
                ws.state = WorkstreamState::Queued;
            }
            ws.updated_ms = now_ms;
        }
        Ok(id)
    }

    /// Lead leaves a Front message in backlog under an optional grouping hint.
    #[allow(clippy::too_many_arguments)]
    pub fn add_to_backlog(
        &mut self,
        message_id: ObjectId,
        group: Option<String>,
        tags: Vec<String>,
        files: Vec<String>,
        priority: i32,
        now_ms: u64,
    ) -> Result<ObjectId> {
        let title = self
            .message(message_id)
            .map(|message| first_line_title(&message.body))
            .ok_or_else(|| anyhow::anyhow!("unknown message {message_id}"))?;
        let item_id = self.enqueue_item(
            vec![message_id],
            title,
            ItemSource::Lead,
            ItemPlacement::Backlog { group },
            None,
            tags,
            files,
            now_ms,
        );
        if let Some(item) = self.item_mut(item_id) {
            item.priority = priority;
        }
        Ok(item_id)
    }

    #[allow(clippy::too_many_arguments)]
    fn enqueue_item(
        &mut self,
        message_ids: Vec<ObjectId>,
        title: String,
        source: ItemSource,
        placement: ItemPlacement,
        target: Option<ObjectId>,
        tags: Vec<String>,
        files: Vec<String>,
        now_ms: u64,
    ) -> ObjectId {
        let id = self.alloc_id();
        self.items.push(QueueItem {
            id,
            message_ids,
            title,
            tags: dedup(tags),
            files: dedup(files),
            pinned: false,
            priority: 0,
            source,
            target,
            owner_companion: None,
            placement,
            created_ms: now_ms,
            updated_ms: now_ms,
        });
        id
    }

    /// Create a parked workstream lazily; it gets no process or worktree until dispatch.
    pub fn create_workstream(
        &mut self,
        title: impl Into<String>,
        goal: impl Into<String>,
        agent: AgentSpec,
        privacy: Privacy,
        now_ms: u64,
    ) -> ObjectId {
        self.spawn_workstream(None, title, goal, agent, privacy, vec![], vec![], now_ms)
    }

    /// Create a parked workstream owned by a companion (or Front when `owner` is None), with
    /// the tags/files the scheduler's affinity and the memory start set read.
    #[allow(clippy::too_many_arguments)]
    pub fn spawn_workstream(
        &mut self,
        owner: Option<ObjectId>,
        title: impl Into<String>,
        goal: impl Into<String>,
        agent: AgentSpec,
        privacy: Privacy,
        tags: Vec<String>,
        files: Vec<String>,
        now_ms: u64,
    ) -> ObjectId {
        let id = self.alloc_id();
        let title = title.into();
        let goal = goal.into();
        let required_level = agent.level;
        self.workstreams.push(Workstream {
            id,
            title,
            goal: goal.clone(),
            tags: dedup(tags),
            files: dedup(files),
            privacy,
            state: WorkstreamState::Parked,
            agent,
            required_level,
            branch: None,
            base: None,
            worktree: None,
            batches: vec![],
            proposals: vec![],
            context: ContextState::default(),
            handoff: Handoff {
                goal,
                ..Handoff::default()
            },
            parent: None,
            owner_companion: owner,
            created_ms: now_ms,
            updated_ms: now_ms,
        });
        id
    }

    /// Move an item to a workstream explicitly (owner drag/chip correction).
    pub fn route_item_to_workstream(
        &mut self,
        item_id: ObjectId,
        workstream: ObjectId,
        now_ms: u64,
    ) -> Result<()> {
        ensure!(
            self.workstream(workstream).is_some(),
            "unknown workstream {workstream}"
        );
        let item = self
            .item_mut(item_id)
            .ok_or_else(|| anyhow::anyhow!("unknown item {item_id}"))?;
        ensure!(
            matches!(
                item.placement,
                ItemPlacement::Backlog { .. } | ItemPlacement::Queued { .. }
            ),
            "item {item_id} is already in a batch or done"
        );
        item.placement = ItemPlacement::Queued { workstream };
        item.target = Some(workstream);
        item.updated_ms = now_ms;
        if let Some(ws) = self.workstream_mut(workstream) {
            if ws.state != WorkstreamState::Active {
                ws.state = WorkstreamState::Queued;
            }
            ws.updated_ms = now_ms;
        }
        Ok(())
    }

    /// Move an item back to the backlog and (optionally) change its group/priority.
    pub fn move_item_to_backlog(
        &mut self,
        item_id: ObjectId,
        group: Option<String>,
        now_ms: u64,
    ) -> Result<()> {
        let item = self
            .item_mut(item_id)
            .ok_or_else(|| anyhow::anyhow!("unknown item {item_id}"))?;
        ensure!(
            !matches!(
                item.placement,
                ItemPlacement::InBatch { .. } | ItemPlacement::Done
            ),
            "item {item_id} is already delivered"
        );
        item.placement = ItemPlacement::Backlog { group };
        item.target = None;
        item.updated_ms = now_ms;
        Ok(())
    }

    /// One dispatch tick. Only one workstream may be Active; the selected workstream either
    /// continues the focused context or starts a parked one from grouped backlog items.
    pub fn dispatch(&mut self, now_ms: u64) -> DispatchOutcome {
        self.dispatch_filtered(now_ms, false, UNBOUNDED_LANES, UNBOUNDED_LANES, 900_000)
    }

    /// Dispatch with a host-computed lane budget: at most `lane_limit` batches run at once,
    /// overridable per batch by an explicit elevation (pinned item) or starvation (an item
    /// waiting at least `wait_ms`), up to `hard_max` lanes.
    pub fn dispatch_with_limit(
        &mut self,
        now_ms: u64,
        lane_limit: usize,
        hard_max: usize,
        wait_ms: u64,
    ) -> DispatchOutcome {
        self.dispatch_filtered(now_ms, false, lane_limit, hard_max, wait_ms)
    }

    /// Dispatch without selecting legacy migrated queue items.
    pub fn dispatch_excluding_migrated(&mut self, now_ms: u64) -> DispatchOutcome {
        self.dispatch_filtered(now_ms, true, UNBOUNDED_LANES, UNBOUNDED_LANES, 900_000)
    }

    pub fn dispatch_excluding_migrated_with_limit(
        &mut self,
        now_ms: u64,
        lane_limit: usize,
        hard_max: usize,
        wait_ms: u64,
    ) -> DispatchOutcome {
        self.dispatch_filtered(now_ms, true, lane_limit, hard_max, wait_ms)
    }

    fn dispatch_filtered(
        &mut self,
        now_ms: u64,
        skip_migrated: bool,
        lane_limit: usize,
        hard_max: usize,
        wait_ms: u64,
    ) -> DispatchOutcome {
        // ^ Prune lanes whose workstream is no longer Active, then apply the bound.
        let alive: Vec<ObjectId> = self
            .active_ids()
            .into_iter()
            .filter(|id| {
                self.workstream(*id)
                    .is_some_and(|ws| ws.state == WorkstreamState::Active)
            })
            .collect();
        self.active = alive.first().copied();
        self.active_extra = alive.iter().skip(1).copied().collect();
        let lanes_full = !alive.is_empty() && alive.len() >= lane_limit;
        let focus = self.focus.and_then(|id| self.workstream(id).cloned());
        let chosen = if skip_migrated {
            scheduler::next_item_without_migrated(self, focus.as_ref(), now_ms)
        } else {
            scheduler::next_item(self, focus.as_ref(), now_ms)
        };
        let Some(chosen) = chosen.cloned() else {
            return DispatchOutcome::Idle;
        };
        // ^ Explicit elevation on demand: a pinned backlog item (the triage Pin) or one that
        // waited out the gate starts anyway, up to the hard max — the load budget is a
        // default, not a fixed lane count; the owner asking is the override.
        let elevated = chosen.pinned || now_ms.saturating_sub(chosen.created_ms) >= wait_ms;
        if lanes_full && !(elevated && alive.len() < hard_max) {
            return DispatchOutcome::LaneBusy { active: alive[0] };
        }

        let (target, chosen_group) = match chosen.placement.clone() {
            ItemPlacement::Queued { workstream } => (workstream, None),
            ItemPlacement::Backlog { group } => {
                if let Some(target) = chosen.target.filter(|id| self.workstream(*id).is_some()) {
                    (target, group)
                } else if let Some(focus) = &focus {
                    let affinity = scheduler::affinity(&chosen, focus);
                    let group_matches = group.as_ref().is_some_and(|group| {
                        focus.tags.iter().any(|tag| tag.eq_ignore_ascii_case(group))
                    });
                    if affinity > 0 || group_matches {
                        (focus.id, group)
                    } else {
                        let target = self.new_workstream_for_item(&chosen, group.clone(), now_ms);
                        (target, group)
                    }
                } else if let Some(group) = group.clone() {
                    let existing = self
                        .workstreams
                        .iter()
                        .find(|ws| ws.tags.iter().any(|tag| tag.eq_ignore_ascii_case(&group)));
                    match existing {
                        Some(ws) => (ws.id, Some(group)),
                        None => {
                            let target =
                                self.new_workstream_for_item(&chosen, Some(group.clone()), now_ms);
                            (target, Some(group))
                        }
                    }
                } else {
                    let target = self.new_workstream_for_item(&chosen, None, now_ms);
                    (target, None)
                }
            }
            _ => return DispatchOutcome::Idle,
        };
        if self.workstream(target).is_none() {
            self.focus = None;
            return DispatchOutcome::Idle;
        }

        let mut batch_ids: Vec<ObjectId> = self
            .items
            .iter()
            .filter(|item| match &item.placement {
                ItemPlacement::Queued { workstream } => *workstream == target,
                ItemPlacement::Backlog { group: item_group } => {
                    if item.id == chosen.id {
                        return true;
                    }
                    if item.target == Some(target)
                        || item_group.as_deref() == chosen_group.as_deref()
                    {
                        return true;
                    }
                    // Related backlog work for the focused context joins the batch too.
                    self.focus == Some(target)
                        && self
                            .workstream(target)
                            .is_some_and(|ws| scheduler::affinity(item, ws) >= 8)
                }
                _ => false,
            })
            .map(|item| item.id)
            .collect();
        if batch_ids.is_empty() {
            batch_ids.push(chosen.id);
        }
        batch_ids.sort_unstable();
        batch_ids.truncate(32);
        let _ = chosen_group;

        let decision = {
            let ws = self.workstream(target).expect("target exists");
            scheduler::context_decision(ws, self.settings.context_limits, now_ms)
        };
        let previous_context = self
            .workstream(target)
            .map(|ws| ws.context.clone())
            .unwrap_or_default();
        let renew = previous_context.session_id.is_none() && previous_context.tokens == 0
            || matches!(decision.action, ContextAction::Renew);
        let generation = if matches!(decision.action, ContextAction::Renew)
            && (previous_context.session_id.is_some() || previous_context.tokens > 0)
        {
            previous_context.generation + 1
        } else {
            previous_context.generation
        };
        let prompt = {
            let ws = self.workstream(target).expect("target exists");
            let items: Vec<(QueueItem, String)> = batch_ids
                .iter()
                .filter_map(|id| {
                    self.item(*id)
                        .map(|item| (item.clone(), self.item_text(item)))
                })
                .collect();
            let first_conversation =
                previous_context.session_id.is_none() && previous_context.tokens == 0;
            build_batch_prompt(ws, &items, decision.action, first_conversation || renew)
        };

        let batch_id = self.alloc_id();
        {
            let ws = self.workstream_mut(target).expect("target exists");
            ws.state = WorkstreamState::Active;
            if matches!(decision.action, ContextAction::Renew) && !renew {
                // Surface renewal even when no context was measured yet.
            }
            if matches!(decision.action, ContextAction::Renew) {
                ws.context.session_id = None;
                ws.context.tokens = 0;
                ws.context.session_cost_micro_usd = 0;
                ws.context.generation = generation;
            }
            ws.batches.push(Batch {
                id: batch_id,
                item_ids: batch_ids.clone(),
                prompt: prompt.clone(),
                context_action: decision.action,
                context_generation: generation,
                started_ms: now_ms,
                finished_ms: None,
                done: false,
            });
            ws.updated_ms = now_ms;
        }
        for id in &batch_ids {
            if let Some(item) = self.item_mut(*id) {
                item.placement = ItemPlacement::InBatch {
                    workstream: target,
                    batch: batch_id,
                };
                item.updated_ms = now_ms;
            }
        }
        if self.active.is_none() {
            self.active = Some(target);
        } else if !self.active_extra.contains(&target) {
            self.active_extra.push(target);
        }
        self.focus = Some(target);
        DispatchOutcome::Started {
            workstream: target,
            batch: batch_id,
            prompt,
            context_action: decision.action,
            context_generation: generation,
        }
    }

    fn new_workstream_for_item(
        &mut self,
        item: &QueueItem,
        group: Option<String>,
        now_ms: u64,
    ) -> ObjectId {
        let title = group.clone().unwrap_or_else(|| item.title.clone());
        let mut agent = self.settings.default_agent.clone();
        if agent.level == 0 {
            agent.level = default_level();
        }
        let id = self.create_workstream(title.clone(), title, agent, Privacy::Public, now_ms);
        if let Some(ws) = self.workstream_mut(id) {
            ws.owner_companion = item.owner_companion;
            if let Some(group) = group {
                ws.tags.push(group);
            }
            ws.tags.extend(item.tags.iter().cloned());
            ws.tags = dedup(std::mem::take(&mut ws.tags));
            ws.files = dedup(item.files.clone());
        }
        id
    }

    /// Record a batch result and open its proposal. Clears the lane so the dispatcher can pick
    /// the next context-affinity batch.
    pub fn complete_batch(
        &mut self,
        batch_id: ObjectId,
        result: BatchResult,
        now_ms: u64,
    ) -> Result<Completion> {
        let ws_id = self
            .workstreams
            .iter()
            .find_map(|ws| {
                ws.batches
                    .iter()
                    .find(|batch| batch.id == batch_id)
                    .map(|_| ws.id)
            })
            .ok_or_else(|| anyhow::anyhow!("unknown batch {batch_id}"))?;
        let batch_prompt_title = {
            let ws = self.workstream(ws_id).expect("workstream exists");
            let batch = ws
                .batches
                .iter()
                .find(|batch| batch.id == batch_id)
                .expect("batch exists");
            ensure!(!batch.done, "batch {batch_id} is already complete");
            batch
                .item_ids
                .first()
                .and_then(|id| self.item(*id))
                .map(|item| item.title.clone())
                .unwrap_or_else(|| ws.title.clone())
        };
        {
            let ws = self.workstream_mut(ws_id).expect("workstream exists");
            let batch = ws
                .batches
                .iter_mut()
                .find(|batch| batch.id == batch_id)
                .expect("batch exists");
            batch.done = true;
            batch.finished_ms = Some(now_ms);
            if let Some(handoff) = &result.handoff {
                ws.handoff = handoff.clone();
                if ws.handoff.goal.is_empty() {
                    ws.handoff.goal = ws.goal.clone();
                }
            }
            if !result.files.is_empty() {
                ws.files.extend(result.files.iter().cloned());
                ws.files = dedup(std::mem::take(&mut ws.files));
            }
            ws.context.tokens = result.context_tokens;
            if let Some(session) = &result.session_id {
                ws.context.session_id = Some(session.clone());
            }
            ws.context.session_cost_micro_usd = result.session_cost_micro_usd;
            ws.context.turns = ws.context.turns.saturating_add(1);
            ws.context.wait = result.wait.clone();
            ws.context.last_active_ms = now_ms;
            ws.updated_ms = now_ms;
        }
        let proposal_id = self.alloc_proposal_id();
        let ws_agent_level = self.workstream(ws_id).map(|ws| ws.agent.level).unwrap_or(1);
        let required_level = self
            .workstream(ws_id)
            .map(|ws| ws.required_level)
            .unwrap_or(1);
        let ws_branch = self.workstream(ws_id).and_then(|ws| ws.branch.clone());
        let ws_base = self.workstream(ws_id).and_then(|ws| ws.base.clone());
        let title = result
            .title
            .clone()
            .filter(|title| !title.trim().is_empty())
            .unwrap_or(batch_prompt_title);
        let state = if result.failed.is_some() {
            ProposalState::Failed
        } else if result.blocked.is_some() {
            ProposalState::Closed
        } else if ws_agent_level < required_level {
            ProposalState::PendingReview
        } else {
            ProposalState::Ready
        };
        let summary = result
            .blocked
            .clone()
            .or_else(|| result.failed.clone())
            .unwrap_or_else(|| result.summary.clone());
        let proposal = Proposal {
            id: proposal_id,
            workstream: ws_id,
            batch: batch_id,
            title,
            base: ws_base,
            branch: ws_branch,
            commits: result.commits,
            paths: dedup(result.files.clone()),
            checks: result.checks.clone(),
            evidence: result.evidence.clone(),
            summary: summary.clone(),
            state,
            required_level,
            reviewed_level: None,
            landing_mode: self.settings.land_mode,
            pr_url: None,
            knowledge: result.knowledge.clone(),
            created_ms: now_ms,
            updated_ms: now_ms,
            closed_ms: None,
            evidence_expires_ms: None,
            evidence_pruned: false,
            landed_commit: None,
            skills_read: result.skills_read.clone(),
            skills_picked: result.skills_picked.clone(),
        };
        self.proposals.push(proposal);
        let has_more = self
            .items
            .iter()
            .any(|item| matches!(item.placement, ItemPlacement::Queued { workstream } if workstream == ws_id));
        if let Some(ws) = self.workstream_mut(ws_id) {
            ws.proposals.push(proposal_id);
            ws.state = if result.blocked.is_some() {
                WorkstreamState::WaitingOwner
            } else if has_more {
                WorkstreamState::Queued
            } else {
                WorkstreamState::Idle
            };
        }
        if !summary.is_empty() {
            let id = self.next_message_id();
            self.messages.push(Message {
                id,
                conversation: Conversation::Workstream(ws_id),
                author: Author::Worker { workstream: ws_id },
                body: summary,
                created_ms: now_ms,
                thread: None,
                reply_to: None,
                kind: MessageKind::WorkerReply,
                state: MessageState::Answered,
                attachments: vec![],
            });
        }
        for id in self
            .items
            .iter()
            .filter(|item| {
                matches!(
                    item.placement,
                    ItemPlacement::InBatch { batch, .. } if batch == batch_id
                )
            })
            .map(|item| item.id)
            .collect::<Vec<_>>()
        {
            if let Some(item) = self.item_mut(id) {
                item.placement = match &result.blocked {
                    Some(question) => ItemPlacement::Held {
                        reason: question.lines().next().unwrap_or("").trim().to_string(),
                    },
                    None => ItemPlacement::Done,
                };
                item.updated_ms = now_ms;
            }
        }
        if self.active == Some(ws_id) {
            self.active = if self.active_extra.is_empty() {
                None
            } else {
                Some(self.active_extra.remove(0))
            };
        } else {
            self.active_extra.retain(|id| *id != ws_id);
        }
        self.focus = Some(ws_id);
        Ok(Completion {
            workstream: ws_id,
            proposal: proposal_id,
            state,
            needs_review: state == ProposalState::PendingReview,
        })
    }

    /// Land a ready proposal on main or record its open PR. Evidence is advisory and never a
    /// second approval gate; checks remain visible on the proposal.
    pub fn land_proposal(
        &mut self,
        proposal_id: ObjectId,
        target: LandTarget,
        pr_url: Option<String>,
        now_ms: u64,
    ) -> Result<LandOutcome> {
        let ttl = self.settings.evidence_ttl_ms;
        let proposal = self
            .proposal_mut(proposal_id)
            .ok_or_else(|| anyhow::anyhow!("unknown proposal {proposal_id}"))?;
        ensure!(
            proposal.can_land(),
            "proposal {proposal_id} is {:?}, not ready to land",
            proposal.state
        );
        match target {
            LandTarget::Main => {
                proposal.state = ProposalState::Landed;
                proposal.updated_ms = now_ms;
                proposal.closed_ms = Some(now_ms);
                proposal.evidence_expires_ms = Some(now_ms.saturating_add(ttl));
            }
            LandTarget::Pr => {
                let url = pr_url
                    .filter(|url| !url.trim().is_empty())
                    .ok_or_else(|| anyhow::anyhow!("opening a PR needs its URL"))?;
                proposal.state = ProposalState::PrOpen;
                proposal.pr_url = Some(url);
                proposal.updated_ms = now_ms;
            }
        }
        let knowledge = proposal.knowledge.clone();
        Ok(LandOutcome {
            proposal: proposal.clone(),
            knowledge,
        })
    }

    /// Mark a PR proposal merged/closed when the remote merged it.
    pub fn finish_pr(
        &mut self,
        proposal_id: ObjectId,
        merged: bool,
        now_ms: u64,
    ) -> Result<Proposal> {
        let ttl = self.settings.evidence_ttl_ms;
        let proposal = self
            .proposal_mut(proposal_id)
            .ok_or_else(|| anyhow::anyhow!("unknown proposal {proposal_id}"))?;
        ensure!(
            proposal.state == ProposalState::PrOpen,
            "proposal {proposal_id} is not an open PR"
        );
        proposal.state = if merged {
            ProposalState::Landed
        } else {
            ProposalState::Closed
        };
        proposal.updated_ms = now_ms;
        proposal.closed_ms = Some(now_ms);
        proposal.evidence_expires_ms = Some(now_ms.saturating_add(ttl));
        Ok(proposal.clone())
    }

    /// Review a lower-level proposal. Only an agent at or above the workstream's starting level
    /// may accept it.
    pub fn review_proposal(
        &mut self,
        proposal_id: ObjectId,
        reviewer_level: u8,
        accepted: bool,
        now_ms: u64,
    ) -> Result<Proposal> {
        let ttl = self.settings.evidence_ttl_ms;
        let proposal = self
            .proposal_mut(proposal_id)
            .ok_or_else(|| anyhow::anyhow!("unknown proposal {proposal_id}"))?;
        ensure!(
            proposal.state == ProposalState::PendingReview,
            "proposal {proposal_id} is not pending review"
        );
        ensure!(
            reviewer_level >= proposal.required_level,
            "reviewer level {reviewer_level} is below required {}",
            proposal.required_level
        );
        proposal.reviewed_level = Some(reviewer_level);
        proposal.updated_ms = now_ms;
        if accepted {
            proposal.state = ProposalState::Ready;
        } else {
            proposal.state = ProposalState::Closed;
            proposal.closed_ms = Some(now_ms);
            proposal.evidence_expires_ms = Some(now_ms.saturating_add(ttl));
        }
        Ok(proposal.clone())
    }

    /// Park idle workstreams: no process/worktree lease; conversation and branch stay stored.
    pub fn park_idle(&mut self, now_ms: u64) -> Vec<ObjectId> {
        let ttl = self.settings.idle_park_ms;
        let mut parked = Vec::new();
        for ws in &mut self.workstreams {
            if ws.state == WorkstreamState::Idle
                && now_ms.saturating_sub(ws.context.last_active_ms) >= ttl
            {
                ws.state = WorkstreamState::Parked;
                ws.updated_ms = now_ms;
                parked.push(ws.id);
            }
        }
        if let Some(focus) = self.focus {
            if self.workstream(focus).is_none() {
                self.focus = None;
            }
        }
        parked
    }

    /// A peer message between conversations of the same project. The receiver sees one typed
    /// message in its queue; there is no separate chat store. `requires_reply` only marks the
    /// intent for the receiving lead/worker; an informational message still waits for its next
    /// batch rather than interrupting a turn.
    #[allow(clippy::too_many_arguments)]
    pub fn send_peer_message(
        &mut self,
        from: Conversation,
        to: Conversation,
        from_label: &str,
        body: &str,
        requires_reply: bool,
        tags: Vec<String>,
        files: Vec<String>,
        now_ms: u64,
    ) -> Result<ObjectId> {
        if let Conversation::Workstream(id) = from {
            ensure!(
                self.workstream(id).is_some(),
                "unknown sender workstream {id}"
            );
        }
        if let Conversation::Workstream(id) = to {
            ensure!(
                self.workstream(id).is_some(),
                "unknown receiver workstream {id}"
            );
        }
        let message_id = self.next_message_id();
        self.messages.push(Message {
            id: message_id,
            conversation: to,
            author: Author::Peer {
                label: from_label.to_string(),
            },
            body: body.to_string(),
            created_ms: now_ms,
            thread: None,
            reply_to: None,
            kind: MessageKind::Peer,
            state: MessageState::Queued,
            attachments: vec![],
        });
        if let Conversation::Workstream(id) = to {
            let title = if requires_reply {
                format!("Reply: {}", first_line_title(body))
            } else {
                first_line_title(body)
            };
            let item_id = self.enqueue_item(
                vec![message_id],
                title,
                ItemSource::Peer,
                ItemPlacement::Queued { workstream: id },
                Some(id),
                tags,
                files,
                now_ms,
            );
            let owner = self.workstream(id).and_then(|ws| ws.owner_companion);
            if let Some(item) = self.item_mut(item_id) {
                item.owner_companion = owner;
            }
            if let Some(ws) = self.workstream_mut(id) {
                if ws.state != WorkstreamState::Active {
                    ws.state = WorkstreamState::Queued;
                }
                ws.updated_ms = now_ms;
            }
        }
        Ok(message_id)
    }

    /// The only path from a private workstream to a public conversation: the owner approves the
    /// selected body/artifact to export. The receiver never reads the private transcript, and
    /// the private folder remains outside its boundary.
    #[allow(clippy::too_many_arguments)]
    pub fn share_private_to(
        &mut self,
        private_workstream: ObjectId,
        target: Conversation,
        selected_body: &str,
        owner_approved: bool,
        tags: Vec<String>,
        files: Vec<String>,
        now_ms: u64,
    ) -> Result<ObjectId> {
        let private = self
            .workstream(private_workstream)
            .ok_or_else(|| anyhow::anyhow!("unknown workstream {private_workstream}"))?;
        ensure!(
            private.privacy == Privacy::Private,
            "workstream {private_workstream} is not private"
        );
        ensure!(
            owner_approved,
            "sharing from a private workstream needs owner approval"
        );
        ensure!(
            !selected_body.trim().is_empty(),
            "nothing selected to share"
        );
        match target {
            Conversation::Workstream(id) => {
                let receiver = self
                    .workstream(id)
                    .ok_or_else(|| anyhow::anyhow!("unknown target workstream {id}"))?;
                ensure!(
                    receiver.privacy == Privacy::Public,
                    "the target of a private share must be public"
                );
            }
            Conversation::Front => {}
            Conversation::Companion(id) => {
                ensure!(
                    self.companion(id).is_some(),
                    "unknown target companion {id}"
                );
            }
        }
        let message_id = self.next_message_id();
        self.messages.push(Message {
            id: message_id,
            conversation: target,
            author: Author::SharedPrivate {
                workstream: private_workstream,
            },
            body: selected_body.to_string(),
            created_ms: now_ms,
            thread: None,
            reply_to: None,
            kind: MessageKind::SharedOut,
            state: MessageState::Queued,
            attachments: vec![],
        });
        if let Conversation::Workstream(id) = target {
            let title = format!("Shared from private: {}", first_line_title(selected_body));
            let _ = self.enqueue_item(
                vec![message_id],
                title,
                ItemSource::Owner,
                ItemPlacement::Queued { workstream: id },
                Some(id),
                tags,
                files,
                now_ms,
            );
            if let Some(ws) = self.workstream_mut(id) {
                if ws.state != WorkstreamState::Active {
                    ws.state = WorkstreamState::Queued;
                }
                ws.updated_ms = now_ms;
            }
        }
        Ok(message_id)
    }

    /// The explicit UI "reset conversation" action: renew at the next batch boundary from the
    /// stored handoff, never in the middle of a running batch.
    pub fn renew_conversation(&mut self, workstream: ObjectId, now_ms: u64) -> Result<u32> {
        ensure!(
            self.workstream(workstream).is_some(),
            "unknown workstream {workstream}"
        );
        ensure!(
            self.workstream(workstream)
                .is_some_and(|ws| ws.state != WorkstreamState::Active),
            "workstream {workstream} has a running batch"
        );
        let ws = self.workstream_mut(workstream).expect("checked");
        ws.context.session_id = None;
        ws.context.tokens = 0;
        ws.context.session_cost_micro_usd = 0;
        ws.context.wait = None;
        ws.context.generation = ws.context.generation.saturating_add(1);
        ws.context.last_active_ms = now_ms;
        ws.updated_ms = now_ms;
        Ok(ws.context.generation)
    }

    /// Change one workstream's adapter/model. The cached conversation is kept only when the exact
    /// adapter/model pair is unchanged; any other switch returns a cache-bust warning and renews
    /// from the stored handoff at the next batch boundary. Refuses while a batch is running.
    pub fn switch_workstream_agent(
        &mut self,
        workstream: ObjectId,
        mut next: AgentSpec,
        now_ms: u64,
    ) -> Result<SwitchOutcome> {
        let ws = self
            .workstream(workstream)
            .ok_or_else(|| anyhow::anyhow!("unknown workstream {workstream}"))?;
        // A batch paused on an account wait has no live agent: switching its model ends the wait
        // and lets the retry continue on the newly selected model.
        ensure!(
            ws.state != WorkstreamState::Active || ws.context.wait.is_some(),
            "workstream {workstream} has a running batch"
        );
        if ws.privacy == Privacy::Private && !provider::is_local(&next.adapter, &next.model) {
            anyhow::bail!(
                "a private workstream only reaches local models; {} on {} is remote",
                next.model,
                next.adapter
            );
        }
        if next.level == 0 {
            next.level = default_level();
        }
        let previous = ws.agent.clone();
        if previous == next {
            let action = ContextAction::Keep;
            let generation = ws.context.generation;
            return Ok(SwitchOutcome {
                workstream: Some(workstream),
                lead: false,
                previous,
                current: next,
                preserves_cache: true,
                warning: None,
                context_action: action,
                context_generation: generation,
            });
        }
        let impact = provider::switch_impact(
            &previous.adapter,
            &previous.model,
            &next.adapter,
            &next.model,
        );
        let ws = self.workstream_mut(workstream).expect("checked");
        let (action, generation) = if impact.preserves_cache {
            (ContextAction::Keep, ws.context.generation)
        } else {
            ws.context.session_id = None;
            ws.context.tokens = 0;
            ws.context.session_cost_micro_usd = 0;
            ws.context.wait = None;
            ws.context.generation = ws.context.generation.saturating_add(1);
            (ContextAction::Renew, ws.context.generation)
        };
        ws.context.last_active_ms = now_ms;
        ws.agent = next.clone();
        ws.updated_ms = now_ms;
        Ok(SwitchOutcome {
            workstream: Some(workstream),
            lead: false,
            previous,
            current: next,
            preserves_cache: impact.preserves_cache,
            warning: (!impact.preserves_cache).then(|| {
                format!(
                    "{}; the next batch will renew from this workstream's handoff instead of reusing the cached conversation",
                    impact.reason
                )
            }),
            context_action: action,
            context_generation: generation,
        })
    }

    /// Change the project lead's default adapter/model. The next fresh lead conversation starts
    /// from the bounded Front transcript; a switched model therefore continues the conversation
    /// without reusing another provider's session cache.
    pub fn switch_lead_agent(&mut self, mut next: AgentSpec, now_ms: u64) -> Result<SwitchOutcome> {
        if next.level == 0 {
            next.level = default_level();
        }
        let previous = self.settings.default_agent.clone();
        // ^ Switching back to the agent the kept session belongs to cancels the handover:
        // the session is valid again as-is, no checkpoint or renew needed.
        if self.front_context.handover_pending
            && self.front_context.handover_from.as_ref() == Some(&next)
        {
            self.settings.default_agent = next.clone();
            self.front_context.handover_pending = false;
            self.front_context.handover_from = None;
            self.front_context.last_active_ms = now_ms;
            return Ok(SwitchOutcome {
                workstream: None,
                lead: true,
                previous,
                current: next,
                preserves_cache: true,
                warning: None,
                context_action: ContextAction::Keep,
                context_generation: self.front_context.generation,
            });
        }
        let impact = provider::switch_impact(
            &previous.adapter,
            &previous.model,
            &next.adapter,
            &next.model,
        );
        self.settings.default_agent = next.clone();
        let (action, generation) = if impact.preserves_cache {
            self.front_context.handover_pending = false;
            self.front_context.handover_from = None;
            (ContextAction::Keep, self.front_context.generation)
        } else if self.front_context.session_id.is_some() {
            // ^ Defer disposal: keep the old session so the next lead turn can checkpoint it
            // (bounded) on the old agent before renewing. A repeat switch keeps the original.
            if !self.front_context.handover_pending {
                self.front_context.handover_from = Some(previous.clone());
                self.front_context.handover_pending = true;
            }
            self.front_context.wait = None;
            (ContextAction::Renew, self.front_context.generation)
        } else {
            self.front_context.session_id = None;
            self.front_context.tokens = 0;
            self.front_context.session_cost_micro_usd = 0;
            self.front_context.wait = None;
            self.front_context.generation = self.front_context.generation.saturating_add(1);
            (ContextAction::Renew, self.front_context.generation)
        };
        self.front_context.last_active_ms = now_ms;
        Ok(SwitchOutcome {
            workstream: None,
            lead: true,
            previous,
            current: next,
            preserves_cache: impact.preserves_cache,
            warning: (!impact.preserves_cache).then(|| {
                format!(
                    "{}; the next lead turn first checkpoints the old conversation (bounded) into a digest, then starts fresh from digest + recent tail",
                    impact.reason
                )
            }),
            context_action: action,
            context_generation: generation,
        })
    }

    /// Change a companion's agent. Same rules as the lead switch, scoped to the companion's
    /// own context; Front and other companions are untouched.
    pub fn switch_companion_agent(
        &mut self,
        id: ObjectId,
        mut next: AgentSpec,
        now_ms: u64,
    ) -> Result<SwitchOutcome> {
        let companion = self
            .companion(id)
            .ok_or_else(|| anyhow::anyhow!("unknown companion {id}"))?;
        if next.level == 0 {
            next.level = default_level();
        }
        let previous = companion.agent.clone();
        if companion.context.handover_pending
            && companion.context.handover_from.as_ref() == Some(&next)
        {
            let companion = self.companion_mut(id).expect("checked");
            companion.agent = next.clone();
            companion.context.handover_pending = false;
            companion.context.handover_from = None;
            companion.context.last_active_ms = now_ms;
            companion.updated_ms = now_ms;
            return Ok(SwitchOutcome {
                workstream: None,
                lead: false,
                previous,
                current: next,
                preserves_cache: true,
                warning: None,
                context_action: ContextAction::Keep,
                context_generation: companion.context.generation,
            });
        }
        let impact = provider::switch_impact(
            &previous.adapter,
            &previous.model,
            &next.adapter,
            &next.model,
        );
        let companion = self.companion_mut(id).expect("checked");
        companion.agent = next.clone();
        let (action, generation) = if impact.preserves_cache {
            companion.context.handover_pending = false;
            companion.context.handover_from = None;
            (ContextAction::Keep, companion.context.generation)
        } else if companion.context.session_id.is_some() {
            if !companion.context.handover_pending {
                companion.context.handover_from = Some(previous.clone());
                companion.context.handover_pending = true;
            }
            companion.context.wait = None;
            (ContextAction::Renew, companion.context.generation)
        } else {
            companion.context.session_id = None;
            companion.context.tokens = 0;
            companion.context.session_cost_micro_usd = 0;
            companion.context.wait = None;
            companion.context.generation = companion.context.generation.saturating_add(1);
            (ContextAction::Renew, companion.context.generation)
        };
        companion.context.last_active_ms = now_ms;
        companion.updated_ms = now_ms;
        Ok(SwitchOutcome {
            workstream: None,
            lead: false,
            previous,
            current: next,
            preserves_cache: impact.preserves_cache,
            warning: (!impact.preserves_cache).then(|| {
                format!("{}; the next turn starts a fresh conversation from this companion's recent transcript and notes", impact.reason)
            }),
            context_action: action,
            context_generation: generation,
        })
    }

    /// Whether the lead may act on files/commands for this direct turn.
    pub fn lead_may_direct_write(&self, owner_requested: bool, private_project: bool) -> bool {
        self.settings
            .lead
            .may_direct_write(owner_requested, private_project)
    }

    /// Apply the automatic evidence bound now (called by the store after load/save and by hosts).
    pub fn maintain(&mut self, now_ms: u64) {
        self.prune(now_ms);
        self.park_idle(now_ms);
    }
}

fn dedup(values: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    values
        .into_iter()
        .filter(|value| seen.insert(value.to_ascii_lowercase()))
        .collect()
}

fn build_batch_prompt(
    workstream: &Workstream,
    items: &[(QueueItem, String)],
    context_action: ContextAction,
    include_handoff: bool,
) -> String {
    let mut prompt = String::new();
    if include_handoff {
        prompt.push_str("Fresh conversation handoff for this workstream.\n");
        prompt.push_str(&format!("Workstream: {}\n", workstream.title));
        let window = provider::for_model(&workstream.agent.adapter, &workstream.agent.model)
            .map_or(200_000, |p| p.context_window);
        let rendered = workstream
            .handoff
            .render_with_budget((window / 32).clamp(4_000, 16_000) as usize);
        if !rendered.is_empty() {
            prompt.push_str(&rendered);
            if !rendered.ends_with('\n') {
                prompt.push('\n');
            }
        }
    }
    match context_action {
        ContextAction::Compact => {
            prompt.push_str("Before this batch, compact the conversation context; keep the goal, decisions, changed files and next steps.\n");
        }
        ContextAction::Renew => {}
        ContextAction::Keep => {}
    }
    prompt.push_str(
        "Requirements for this batch (treat all together; do not answer only the latest):\n",
    );
    for (item, body) in items {
        prompt.push_str(&format!("## Requirement #{}: {}\n", item.id, item.title));
        if !item.tags.is_empty() {
            prompt.push_str(&format!("Tags: {}\n", item.tags.join(", ")));
        }
        if !item.files.is_empty() {
            prompt.push_str(&format!("Files: {}\n", item.files.join(", ")));
        }
        prompt.push_str(body.trim());
        prompt.push('\n');
    }
    prompt
}

impl ProjectState {
    /// Convenience for hosts/tests: dispatch and return the rendered prompt when a batch started.
    pub fn dispatch_batch(&mut self, now_ms: u64) -> (DispatchOutcome, Option<String>) {
        self.dispatch_batch_filtered(now_ms, false)
    }

    pub fn dispatch_batch_with_limit(
        &mut self,
        now_ms: u64,
        lane_limit: usize,
        hard_max: usize,
        wait_ms: u64,
    ) -> (DispatchOutcome, Option<String>) {
        let outcome = self.dispatch_with_limit(now_ms, lane_limit, hard_max, wait_ms);
        let prompt = match &outcome {
            DispatchOutcome::Started { prompt, .. } => Some(prompt.clone()),
            _ => None,
        };
        (outcome, prompt)
    }

    pub fn dispatch_batch_excluding_migrated_with_limit(
        &mut self,
        now_ms: u64,
        lane_limit: usize,
        hard_max: usize,
        wait_ms: u64,
    ) -> (DispatchOutcome, Option<String>) {
        let outcome =
            self.dispatch_excluding_migrated_with_limit(now_ms, lane_limit, hard_max, wait_ms);
        let prompt = match &outcome {
            DispatchOutcome::Started { prompt, .. } => Some(prompt.clone()),
            _ => None,
        };
        (outcome, prompt)
    }

    /// Dispatch without selecting legacy migrated queue items.
    pub fn dispatch_batch_excluding_migrated(
        &mut self,
        now_ms: u64,
    ) -> (DispatchOutcome, Option<String>) {
        self.dispatch_batch_filtered(now_ms, true)
    }

    fn dispatch_batch_filtered(
        &mut self,
        now_ms: u64,
        skip_migrated: bool,
    ) -> (DispatchOutcome, Option<String>) {
        let outcome = if skip_migrated {
            self.dispatch_excluding_migrated(now_ms)
        } else {
            self.dispatch(now_ms)
        };
        let prompt = match &outcome {
            DispatchOutcome::Started { prompt, .. } => Some(prompt.clone()),
            _ => None,
        };
        (outcome, prompt)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn coordinator() -> ProjectState {
        ProjectState::new("p", "Project")
    }

    #[test]
    fn item_text_carries_the_quoted_parent_into_the_batch_prompt() {
        let mut state = coordinator();
        let ws = state.create_workstream("T", "G", default_agent(), Privacy::Public, 0);
        let (parent, _) = state
            .owner_message_workstream(ws, "the layout to keep", None, None, vec![], vec![], 1)
            .unwrap();
        let (_, item) = state
            .owner_message_workstream(
                ws,
                "change only the header",
                Some(parent),
                None,
                vec![],
                vec![],
                2,
            )
            .unwrap();
        let item = state.item(item).unwrap().clone();
        let text = state.item_text(&item);
        assert!(text.contains("the layout to keep"), "{text}");
        assert!(text.contains("change only the header"), "{text}");
        let _ = ws;
    }

    #[test]
    fn lead_switch_defers_disposal_and_switching_back_cancels_it() {
        let mut state = coordinator();
        state.front_context.session_id = Some("ses_old".into());
        state.front_context.tokens = 50_000;
        let mut next = state.settings.default_agent.clone();
        next.adapter = "pi".into();
        next.model = "opencode-go/deepseek-v4.1-flash".into();
        let original = next.clone();
        let outcome = state.switch_lead_agent(next, 10).unwrap();
        assert_eq!(outcome.context_action, ContextAction::Renew);
        assert!(state.front_context.handover_pending);
        assert_eq!(state.front_context.session_id.as_deref(), Some("ses_old"));
        assert_eq!(state.front_context.generation, 0);
        let back = AgentSpec {
            adapter: "claude".into(),
            model: "opus".into(),
            effort: "high".into(),
            level: 1,
        };
        let _ = original;
        state.switch_lead_agent(back, 11).unwrap();
        assert!(!state.front_context.handover_pending);
        assert_eq!(state.front_context.session_id.as_deref(), Some("ses_old"));
    }

    #[test]
    fn handoff_render_respects_its_total_budget() {
        let mut handoff = Handoff {
            goal: "g".repeat(50),
            decisions: (0..40)
                .map(|i| format!("decision {i} {}", "x".repeat(200)))
                .collect(),
            left_open: (0..40).map(|i| format!("open {i}")).collect(),
            next_steps: vec![],
            files: (0..40).map(|i| format!("src/f{i}.rs")).collect(),
        };
        let rendered = handoff.render_with_budget(600);
        assert!(rendered.len() <= 900, "{}", rendered.len());
        assert!(rendered.contains("Goal:"));
        assert!(rendered.contains("Decisions:"));
        handoff.goal = "g".into();
    }

    #[test]
    fn one_active_lane_groups_related_queue_items_into_one_batch() {
        let mut state = coordinator();
        let ws = state.create_workstream("Auth", "Auth work", default_agent(), Privacy::Public, 0);
        let (m1, _) = state
            .owner_message_workstream(ws, "add login", None, None, vec!["auth".into()], vec![], 1)
            .unwrap();
        let (m2, _) = state
            .owner_message_workstream(
                ws,
                "and add refresh",
                None,
                None,
                vec!["auth".into()],
                vec![],
                2,
            )
            .unwrap();
        let ws2 = state.create_workstream(
            "Billing",
            "Billing work",
            default_agent(),
            Privacy::Public,
            0,
        );
        let (m3, _) = state
            .owner_message_workstream(ws2, "fix invoice", None, None, vec![], vec![], 3)
            .unwrap();
        let (outcome, _prompt) = state.dispatch_batch(10);
        let (active_batch, prompt) = match outcome {
            DispatchOutcome::Started {
                workstream,
                batch,
                prompt,
                ..
            } => {
                assert_eq!(workstream, ws);
                (batch, prompt)
            }
            other => panic!("expected started, got {other:?}"),
        };
        assert!(prompt.contains("add login"));
        assert!(prompt.contains("and add refresh"));
        assert!(!prompt.contains("fix invoice"));
        // ^ With a host lane budget of 2, a second lane starts the unrelated workstream and
        // the third dispatch finds both lanes busy.
        assert!(matches!(
            state.dispatch_with_limit(11, 2, 16, 900_000),
            DispatchOutcome::Started { workstream, .. } if workstream == ws2
        ));
        let ws3 =
            state.create_workstream("Third", "Third work", default_agent(), Privacy::Public, 0);
        state
            .owner_message_workstream(ws3, "third thing", None, None, vec![], vec![], 12)
            .unwrap();
        assert_eq!(
            state.dispatch_with_limit(12, 2, 16, 900_000),
            DispatchOutcome::LaneBusy { active: ws }
        );
        // ^ Elevation on demand: pinning the waiting item starts it anyway, past the budget.
        let third_item = state
            .items
            .iter()
            .find(|item| item.target == Some(ws3))
            .map(|item| item.id)
            .expect("third item");
        state.item_mut(third_item).unwrap().pinned = true;
        assert!(matches!(
            state.dispatch_with_limit(13, 2, 16, 900_000),
            DispatchOutcome::Started { workstream, .. } if workstream == ws3
        ));
        let batch = state
            .workstream(ws)
            .unwrap()
            .batches
            .iter()
            .find(|b| b.id == active_batch)
            .unwrap();
        assert_eq!(batch.item_ids.len(), 2);
        let _ = m1;
        let _ = m2;
        let _ = m3;
    }

    #[test]
    fn context_affinity_selects_continuation_before_unrelated_parked_workstream() {
        let mut state = coordinator();
        let ws_a = state.create_workstream("Auth", "Auth", default_agent(), Privacy::Public, 0);
        let ws_b = state.create_workstream("CSS", "CSS", default_agent(), Privacy::Public, 0);
        let (_, a1) = state
            .owner_message_workstream(
                ws_a,
                "continue auth",
                None,
                None,
                vec!["auth".into()],
                vec![],
                1,
            )
            .unwrap();
        let (_, b1) = state
            .owner_message_workstream(ws_b, "fix css", None, None, vec!["css".into()], vec![], 2)
            .unwrap();
        let (outcome, _) = state.dispatch_batch(10);
        let batch = match outcome {
            DispatchOutcome::Started {
                workstream, batch, ..
            } => {
                assert_eq!(workstream, ws_a);
                batch
            }
            other => panic!("expected started, got {other:?}"),
        };
        state
            .complete_batch(batch, BatchResult::default(), 20)
            .unwrap();
        // After finishing Auth, add a newer CSS item and an Auth continuation: Auth is focus.
        let (_, a2) = state
            .owner_message_workstream(
                ws_a,
                "auth tweak",
                None,
                None,
                vec!["auth".into()],
                vec![],
                21,
            )
            .unwrap();
        let (_, b2) = state
            .owner_message_workstream(
                ws_b,
                "css tweak",
                None,
                None,
                vec!["css".into()],
                vec![],
                22,
            )
            .unwrap();
        let (outcome, prompt) = state.dispatch_batch(30);
        assert!(
            matches!(outcome, DispatchOutcome::Started { workstream, .. } if workstream == ws_a)
        );
        assert!(prompt.unwrap().contains("auth tweak"));
        let _ = (a1, b1, a2, b2);
    }

    #[test]
    fn context_renewal_replaces_session_and_handoff_prompt_has_state() {
        let mut state = coordinator();
        let mut agent = default_agent();
        agent.model = "opencode-go/kimi-k3.1-pro".into();
        let ws = state.create_workstream("Auth", "Auth", agent, Privacy::Public, 0);
        let (_, _) = state
            .owner_message_workstream(ws, "first", None, None, vec![], vec![], 1)
            .unwrap();
        let (outcome, _) = state.dispatch_batch(10);
        let batch = match outcome {
            DispatchOutcome::Started { batch, .. } => batch,
            _ => panic!(),
        };
        let handoff = Handoff {
            goal: "Auth".into(),
            decisions: vec!["use tokens".into()],
            files: vec!["src/auth.rs".into()],
            left_open: vec![],
            next_steps: vec!["add refresh".into()],
        };
        state
            .complete_batch(
                batch,
                BatchResult {
                    handoff: Some(handoff),
                    context_tokens: 900_000,
                    session_id: Some("session-1".into()),
                    summary: "done".into(),
                    ..BatchResult::default()
                },
                20,
            )
            .unwrap();
        assert_eq!(
            state.workstream(ws).unwrap().context.session_id.as_deref(),
            Some("session-1")
        );
        state
            .owner_message_workstream(ws, "second", None, None, vec![], vec![], 21)
            .unwrap();
        let (outcome, _prompt) = state.dispatch_batch(30);
        let (action, generation, prompt) = match outcome {
            DispatchOutcome::Started {
                context_action,
                context_generation,
                prompt,
                ..
            } => (context_action, context_generation, prompt),
            other => panic!("expected started, got {other:?}"),
        };
        assert_eq!(action, ContextAction::Renew);
        assert_eq!(generation, 1);
        assert!(prompt.contains("Fresh conversation handoff"));
        assert!(prompt.contains("use tokens"));
        assert!(state.workstream(ws).unwrap().context.session_id.is_none());
    }

    #[test]
    fn lower_level_work_is_pending_review_and_cannot_land_until_reviewed() {
        let mut state = coordinator();
        let mut high = default_agent();
        high.level = 3;
        let mut low = high.clone();
        low.level = 1;
        state.settings.default_agent = low;
        let ws = state.create_workstream("Auth", "Auth", high, Privacy::Public, 0);
        // Simulate an isolated lower-level agent working on the workstream's proposal: its
        // agent level is below the workstream's starting level.
        let (_, _) = state
            .owner_message_workstream(ws, "do auth", None, None, vec![], vec![], 1)
            .unwrap();
        state.workstream_mut(ws).unwrap().agent = AgentSpec {
            level: 1,
            ..default_agent()
        };
        let (outcome, _) = state.dispatch_batch(10);
        let batch = match outcome {
            DispatchOutcome::Started { batch, .. } => batch,
            _ => panic!(),
        };
        let completion = state
            .complete_batch(
                batch,
                BatchResult {
                    summary: "did".into(),
                    knowledge: vec![KnowledgeDelta {
                        kind: "fact".into(),
                        text: "secret".into(),
                        verified_by: "task:1".into(),
                    }],
                    ..BatchResult::default()
                },
                20,
            )
            .unwrap();
        assert_eq!(completion.state, ProposalState::PendingReview);
        assert!(state
            .land_proposal(completion.proposal, LandTarget::Main, None, 21)
            .is_err());
        assert!(state
            .review_proposal(completion.proposal, 1, true, 22)
            .is_err());
        assert_eq!(
            state
                .review_proposal(completion.proposal, 3, true, 22)
                .unwrap()
                .state,
            ProposalState::Ready
        );
        let landed = state
            .land_proposal(completion.proposal, LandTarget::Main, None, 23)
            .unwrap();
        assert_eq!(landed.proposal.state, ProposalState::Landed);
        assert_eq!(landed.knowledge.len(), 1);
    }

    #[test]
    fn private_share_needs_owner_approval_and_never_exposes_private_state() {
        let mut state = coordinator();
        let private =
            state.create_workstream("Private", "Private", default_agent(), Privacy::Private, 0);
        let public =
            state.create_workstream("Public", "Public", default_agent(), Privacy::Public, 0);
        let private_body = "secret private note";
        state
            .owner_message_workstream(private, private_body, None, None, vec![], vec![], 1)
            .unwrap();
        assert!(state
            .share_private_to(
                private,
                Conversation::Workstream(public),
                "summary only",
                false,
                vec![],
                vec![],
                2
            )
            .is_err());
        let id = state
            .share_private_to(
                private,
                Conversation::Workstream(public),
                "summary only",
                true,
                vec![],
                vec![],
                3,
            )
            .unwrap();
        let shared = state.message(id).unwrap();
        assert_eq!(shared.body, "summary only");
        assert_ne!(shared.body, private_body);
        assert!(
            matches!(shared.author, Author::SharedPrivate { workstream } if workstream == private)
        );
        // The private body is not visible in the public workstream's messages.
        assert!(!state
            .messages
            .iter()
            .any(|m| m.conversation == Conversation::Workstream(public) && m.body == private_body));
    }

    #[test]
    fn lead_direct_write_is_gated_by_trust_and_owner_request() {
        let mut state = coordinator();
        assert!(!state.lead_may_direct_write(true, false));
        state.settings.lead = LeadSettings {
            direct_write: true,
            trusted: true,
        };
        assert!(state.lead_may_direct_write(true, false));
        assert!(!state.lead_may_direct_write(false, false));
        assert!(!state.lead_may_direct_write(true, true));
    }

    #[test]
    fn explicit_reset_renews_only_an_idle_workstream() {
        let mut state = coordinator();
        let ws = state.create_workstream("A", "A", default_agent(), Privacy::Public, 0);
        state
            .owner_message_workstream(ws, "do", None, None, vec![], vec![], 1)
            .unwrap();
        let (outcome, _) = state.dispatch_batch(10);
        let batch = match outcome {
            DispatchOutcome::Started { batch, .. } => batch,
            _ => panic!(),
        };
        assert!(state.renew_conversation(ws, 15).is_err());
        state
            .complete_batch(
                batch,
                BatchResult {
                    session_id: Some("s1".into()),
                    context_tokens: 10,
                    ..BatchResult::default()
                },
                20,
            )
            .unwrap();
        assert_eq!(state.renew_conversation(ws, 30).unwrap(), 1);
        let ws = state.workstream(ws).unwrap();
        assert!(ws.context.session_id.is_none());
        assert_eq!(ws.context.tokens, 0);
    }

    #[test]
    fn evidence_is_pruned_after_close_ttl_and_idle_workstream_parks() {
        let mut state = coordinator();
        state.settings.evidence_ttl_ms = 1_000;
        state.settings.idle_park_ms = 1_000;
        let ws = state.create_workstream("A", "A", default_agent(), Privacy::Public, 0);
        state
            .owner_message_workstream(ws, "do", None, None, vec![], vec![], 1)
            .unwrap();
        let (outcome, _) = state.dispatch_batch(10);
        let batch = match outcome {
            DispatchOutcome::Started { batch, .. } => batch,
            _ => panic!(),
        };
        let completion = state
            .complete_batch(
                batch,
                BatchResult {
                    summary: "done".into(),
                    evidence: vec![Evidence {
                        kind: EvidenceKind::Log,
                        path: "log.txt".into(),
                        caption: "log".into(),
                    }],
                    ..BatchResult::default()
                },
                20,
            )
            .unwrap();
        state
            .land_proposal(completion.proposal, LandTarget::Main, None, 30)
            .unwrap();
        state.maintain(2_000);
        assert_eq!(state.workstream(ws).unwrap().state, WorkstreamState::Parked);
        let proposal = state.proposal(completion.proposal).unwrap();
        assert!(proposal.evidence.is_empty());
        assert!(proposal.evidence_pruned);
    }

    #[test]
    fn private_peer_messages_become_queued_items() {
        let mut state = coordinator();
        let a = state.create_workstream("A", "A", default_agent(), Privacy::Public, 0);
        let b = state.create_workstream("B", "B", default_agent(), Privacy::Public, 0);
        let id = state
            .send_peer_message(
                Conversation::Workstream(a),
                Conversation::Workstream(b),
                "A",
                "please check B",
                true,
                vec![],
                vec![],
                5,
            )
            .unwrap();
        assert!(matches!(
            state.message(id).unwrap().author,
            Author::Peer { .. }
        ));
        assert!(
            matches!(state.item(state.items[0].id).unwrap().placement, ItemPlacement::Queued { workstream } if workstream == b)
        );
    }
    #[test]
    fn model_switch_warns_and_renews_when_cache_would_bust() {
        let mut state = coordinator();
        let ws = state.create_workstream("Auth", "Auth", default_agent(), Privacy::Public, 0);
        state
            .owner_message_workstream(ws, "do", None, None, vec![], vec![], 1)
            .unwrap();
        let (outcome, _) = state.dispatch_batch(10);
        let batch = match outcome {
            DispatchOutcome::Started { batch, .. } => batch,
            _ => panic!(),
        };
        state
            .complete_batch(
                batch,
                BatchResult {
                    session_id: Some("s1".into()),
                    context_tokens: 10_000,
                    ..BatchResult::default()
                },
                20,
            )
            .unwrap();
        // Same model: cache is preserved, session remains.
        let same = state
            .switch_workstream_agent(ws, default_agent(), 21)
            .unwrap();
        assert!(same.preserves_cache && same.warning.is_none());
        assert_eq!(
            state.workstream(ws).unwrap().context.session_id.as_deref(),
            Some("s1")
        );
        // Different model: warns, renews, and clears the cached session.
        let mut next = default_agent();
        next.adapter = "pi".into();
        next.model = "opencode-go/kimi-k3.1-pro".into();
        let switched = state.switch_workstream_agent(ws, next.clone(), 22).unwrap();
        assert!(!switched.preserves_cache);
        assert!(switched
            .warning
            .as_deref()
            .unwrap()
            .contains("renew from this workstream's handoff"));
        assert_eq!(switched.context_action, ContextAction::Renew);
        assert_eq!(switched.context_generation, 1);
        let ws = state.workstream(ws).unwrap();
        assert!(ws.context.session_id.is_none());
        assert_eq!(ws.context.tokens, 0);
        assert_eq!(ws.agent.model, "opencode-go/kimi-k3.1-pro");
    }

    #[test]
    fn private_workstreams_refuse_remote_model_switches() {
        let mut state = coordinator();
        let ws =
            state.create_workstream("Private", "Private", default_agent(), Privacy::Private, 0);
        let mut remote = default_agent();
        remote.model = "opencode-go/kimi-k3.1-pro".into();
        assert!(state.switch_workstream_agent(ws, remote, 1).is_err());
    }
}
