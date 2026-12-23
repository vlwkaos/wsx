//! Unified workstream model: one project Front, durable workstreams, queued items, batches,
//! proposals, messages and the small structured handoff a worker returns with every batch.
//!
//! A task is no longer a session or a working copy. A workstream owns the conversation and
//! worktree; a proposal is what one batch produced.

use crate::provider::{self, ContextLimits};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub type ObjectId = u64;

/// A conversation address inside one project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum Conversation {
    Front,
    Companion(ObjectId),
    Workstream(ObjectId),
}

/// Who wrote a message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Author {
    Owner,
    Lead,
    Worker {
        workstream: ObjectId,
    },
    Peer {
        label: String,
    },
    /// Content explicitly exported by the owner from a private workstream. Never a transcript.
    SharedPrivate {
        workstream: ObjectId,
    },
    System,
}

/// A thread is a view rooted at a message or proposal card; no hidden topic is stored on it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "snake_case")]
pub enum ThreadKey {
    Message(ObjectId),
    Proposal(ObjectId),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    Chat,
    WorkerReply,
    Peer,
    SharedOut,
    /// A quiet system line, folded into the activity row (progress).
    Notice,
    /// A system line the owner must see where it happened, never folded: wsx stopped a turn
    /// (a stop, a model switch) or a conversation waits on its account.
    Alert,
    /// The planner's plan for a batch (`roles` planner), in the work chat: shown, never pushed.
    Plan,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageState {
    Queued,
    Delivered,
    Answered,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: ObjectId,
    pub conversation: Conversation,
    pub author: Author,
    pub body: String,
    pub created_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread: Option<ThreadKey>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to: Option<ObjectId>,
    pub kind: MessageKind,
    pub state: MessageState,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub attachments: Vec<String>,
    /// The agent that wrote a Front, epic or chat reply (`adapter/model`), so a reply says
    /// which model answered across switches. None: an owner, peer or system message, or a
    /// reply written before this was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// Written by a stand-in while the conversation's own model waited on a usage limit or a
    /// sign-in (`coordinator_host::stand_in_turn`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stand_in: bool,
    /// The conversation a peer message came from (another chat, an epic, the Front), so both
    /// ends draw the exchange by that chat's current name and color.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Conversation>,
}

impl Message {
    /// A message with its place, author, kind and words, and nothing else: answered, in no
    /// thread, replying to none, without files, model, stand-in or origin. A writer sets what
    /// differs (`Message { state, ..Message::new(...) }`).
    pub fn new(
        id: ObjectId,
        conversation: Conversation,
        author: Author,
        kind: MessageKind,
        body: String,
        created_ms: u64,
    ) -> Self {
        Self {
            id,
            conversation,
            author,
            body,
            created_ms,
            thread: None,
            reply_to: None,
            kind,
            state: MessageState::Answered,
            attachments: vec![],
            by: None,
            stand_in: false,
            from: None,
        }
    }
}

/// Where a queued item currently lives. Backlog items own no process and no worktree.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ItemPlacement {
    Backlog {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        group: Option<String>,
    },
    Queued {
        workstream: ObjectId,
    },
    InBatch {
        workstream: ObjectId,
        batch: ObjectId,
    },
    Held {
        reason: String,
    },
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemSource {
    Owner,
    Peer,
    Lead,
    Event,
    Migrated,
}

/// A request or event waiting to be batched. Messages hold the words; an item references them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueItem {
    pub id: ObjectId,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub message_ids: Vec<ObjectId>,
    pub title: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub priority: i32,
    pub source: ItemSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<ObjectId>,
    /// Companion queue namespace: only that companion's prompt lists the item (Front lists
    /// unowned items). Scheduling itself stays project-global.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_companion: Option<ObjectId>,
    pub placement: ItemPlacement,
    pub created_ms: u64,
    pub updated_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Privacy {
    Public,
    Private,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkstreamState {
    /// Has work queued/ready for a lane but no running batch.
    Queued,
    /// One batch currently runs; only one workstream in the project may be Active.
    Active,
    /// Blocked on the owner before another batch.
    WaitingOwner,
    /// Recently active and kept warm for continuation until parked.
    Idle,
    /// No process or worktree lease; conversation and branch remain stored.
    Parked,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentSpec {
    pub adapter: String,
    pub model: String,
    #[serde(default)]
    pub effort: String,
    /// Capability level of the model/agent; lower levels never resume a higher conversation.
    #[serde(default = "default_level")]
    pub level: u8,
}

pub fn default_level() -> u8 {
    1
}

impl AgentSpec {
    pub fn provider_account(&self) -> String {
        provider::account(&self.adapter, &self.model)
    }
}

/// Structured state a worker returns with every batch. It is the source for a fresh handoff,
/// so renewal never needs another summarization model call.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Handoff {
    pub goal: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub decisions: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub left_open: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub next_steps: Vec<String>,
}

impl Handoff {
    /// Bounded text included in a fresh conversation. Keeps only what a worker needs to resume.
    pub fn render(&self) -> String {
        self.render_with_budget(12_000)
    }

    /// As `render`, with a hard total char budget: goal first, then decisions, open loops,
    /// next steps and files in that priority, each item clipped, newest categories first.
    /// The budget is what keeps a handoff from becoming a second transcript on renew/switch.
    pub fn render_with_budget(&self, budget_chars: usize) -> String {
        fn section(out: &mut String, budget_chars: usize, label: &str, values: &[String]) {
            if values.is_empty() || out.len() >= budget_chars {
                return;
            }
            out.push_str(&format!("{label}:\n"));
            for value in values.iter().take(16) {
                if out.len() >= budget_chars {
                    break;
                }
                let clipped: String = value.chars().take(300).collect();
                out.push_str(&format!("- {clipped}\n"));
            }
        }
        let mut out = String::new();
        if !self.goal.is_empty() {
            let goal: String = self.goal.chars().take(500).collect();
            out.push_str(&format!("Goal: {goal}\n"));
        }
        section(&mut out, budget_chars, "Decisions", &self.decisions);
        section(&mut out, budget_chars, "Left open", &self.left_open);
        section(&mut out, budget_chars, "Next steps", &self.next_steps);
        section(&mut out, budget_chars, "Changed files", &self.files);
        out
    }
}

/// A persisted wait on an account (usage limit, sign-in or daily budget). While `until_ms` is
/// ahead no turn starts for this conversation; the host retries automatically when it passes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextWait {
    pub until_ms: u64,
    #[serde(default)]
    pub reason: String,
    /// What the conversation waits for, so the page offers the way out that fits (another
    /// model for a limit, a sign-in for a failed one).
    #[serde(default)]
    pub kind: WaitKind,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaitKind {
    /// The account's usage limit; it resets at `until_ms`.
    #[default]
    Limit,
    /// The harness's sign-in failed; retried at `until_ms`, or at once after a new sign-in.
    SignIn,
    /// The account's daily budget in wsx is spent; it resets at midnight.
    Budget,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextState {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session_id: Option<String>,
    #[serde(default)]
    pub tokens: u64,
    #[serde(default)]
    pub last_active_ms: u64,
    /// Incremented each time the conversation is renewed from a handoff or transcript.
    #[serde(default)]
    pub generation: u32,
    /// The provider conversation's cumulative cost, passed back as `cost_base` on resume.
    #[serde(default)]
    pub session_cost_micro_usd: u64,
    /// Completed turns in this conversation generation.
    #[serde(default)]
    pub turns: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<ContextWait>,
    /// A model/harness switch deferred its session disposal: the next lead turn first
    /// checkpoints the OLD agent's session (bounded, warm) into `digest`, then clears it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub handover_from: Option<AgentSpec>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub handover_pending: bool,
    /// Rolling checkpoint digest of the conversation so far, written while the session was
    /// warm at the soft context threshold and fed (with a recent tail) to the next fresh
    /// conversation instead of a raw transcript slice. Empty until the first checkpoint.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub digest: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Batch {
    pub id: ObjectId,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub item_ids: Vec<ObjectId>,
    pub prompt: String,
    pub context_action: provider::ContextAction,
    pub context_generation: u32,
    pub started_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub finished_ms: Option<u64>,
    #[serde(default)]
    pub done: bool,
    /// A host started this batch and has not ended it (it ends at completion or at an account
    /// wait). Found set at a start, the batch was stopped midway (a restart, a model switch, a
    /// stop) and its worktree may hold part of the work.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub started: bool,
    /// The planner's plan for this batch (`roles` planner), kept so a batch that runs again
    /// does not plan again. None: not planned (no planner, or the Front marked it direct).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plan: Option<String>,
    /// The advisor's answers this batch used (at most `ADVICE_PER_BATCH`).
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub advice: u8,
}

/// How many questions a worker may ask the advisor in one batch.
pub const ADVICE_PER_BATCH: u8 = 3;

fn is_zero_u8(value: &u8) -> bool {
    *value == 0
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Workstream {
    pub id: ObjectId,
    pub title: String,
    #[serde(default)]
    pub goal: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    pub privacy: Privacy,
    pub state: WorkstreamState,
    pub agent: AgentSpec,
    /// The level of the conversation this workstream started on. A lower-level agent gets an
    /// isolated fork and a pending-review proposal instead of resuming it.
    #[serde(default = "default_level")]
    pub required_level: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worktree: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub batches: Vec<Batch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub proposals: Vec<ObjectId>,
    #[serde(default)]
    pub context: ContextState,
    #[serde(default)]
    pub handoff: Handoff,
    /// Parent workstream when this is an isolated fork made for a lower-level agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<ObjectId>,
    /// The companion (epic conversation) that spawned and owns this workstream; None: the
    /// project's daily Front queue. Ownership scopes queue visibility and affinity, never
    /// the shared project files or written memory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub owner_companion: Option<ObjectId>,
    pub created_ms: u64,
    pub updated_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalState {
    /// Complete, checks/evidence attached, ready for the owner's Land/PR action.
    Ready,
    /// Produced by an agent below the workstream's starting level; waits for review.
    PendingReview,
    Landed,
    /// Pushed and opened as a pull request; merging is on the remote.
    PrOpen,
    Failed,
    Closed,
}

impl ProposalState {
    pub fn is_open(self) -> bool {
        matches!(self, Self::Ready | Self::PendingReview)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LandingMode {
    Main,
    Pr,
    /// Ask completion UI to show both Main and PR when a remote exists.
    #[default]
    Choose,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckResult {
    pub command: String,
    pub exit: Option<i32>,
    #[serde(default)]
    pub timed_out: bool,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceKind {
    Image,
    Video,
    Log,
    Script,
    Command,
    Url,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Evidence {
    pub kind: EvidenceKind,
    pub path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub caption: String,
}

/// A knowledge record proposed by a worker. The host applies it only when the proposal is
/// accepted/landed; private or pending work does not activate it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct KnowledgeDelta {
    pub kind: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub verified_by: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Proposal {
    pub id: ObjectId,
    pub workstream: ObjectId,
    pub batch: ObjectId,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default)]
    pub commits: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<CheckResult>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub evidence: Vec<Evidence>,
    #[serde(default)]
    pub summary: String,
    pub state: ProposalState,
    #[serde(default = "default_level")]
    pub required_level: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewed_level: Option<u8>,
    #[serde(default)]
    pub landing_mode: LandingMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr_url: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub knowledge: Vec<KnowledgeDelta>,
    pub created_ms: u64,
    pub updated_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub closed_ms: Option<u64>,
    /// Set once the proposal closes; `prune` clears evidence after this time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_expires_ms: Option<u64>,
    #[serde(default)]
    pub evidence_pruned: bool,
    /// The commit a main landing fast-forwarded to, when this proposal landed on main.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub landed_commit: Option<String>,
    /// Skills whose SKILL.md the worker read during the batch (host-observed), for reuse
    /// counting and review proof.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills_read: Vec<String>,
    /// Skills the host picked for this batch (name/description scored against its words).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skills_picked: Vec<String>,
}

impl Proposal {
    pub fn can_land(&self) -> bool {
        matches!(self.state, ProposalState::Ready)
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LeadSettings {
    /// Only an explicitly owner-requested direct turn on a trusted project may write files.
    #[serde(default)]
    pub direct_write: bool,
    #[serde(default)]
    pub trusted: bool,
}

impl LeadSettings {
    /// One rule for whether the lead may edit/run commands rather than only route.
    pub fn may_direct_write(&self, owner_requested: bool, private_project: bool) -> bool {
        self.direct_write && self.trusted && owner_requested && !private_project
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoordinatorSettings {
    pub context_limits: ContextLimits,
    #[serde(default)]
    pub land_mode: LandingMode,
    #[serde(default)]
    pub auto_land: bool,
    /// Evidence for a closed proposal is cleared after this many ms.
    #[serde(default = "default_evidence_ttl_ms")]
    pub evidence_ttl_ms: u64,
    /// An idle workstream is parked (no process/worktree lease) after this many ms.
    #[serde(default = "default_idle_park_ms")]
    pub idle_park_ms: u64,
    #[serde(default = "default_agent")]
    pub default_agent: AgentSpec,
    #[serde(default)]
    pub lead: LeadSettings,
    /// The most work chats that run at once: the owner's cap under the host's load gate
    /// (`lanes::owner_gate`). Lowering it stops no running batch; the rest wait their turn.
    #[serde(default = "default_lanes")]
    pub lanes: usize,
    /// The model a new work chat starts with; `None`: the Front's (`default_agent`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worker_agent: Option<AgentSpec>,
}

/// Two work chats at once unless the owner asks for more (docs/design/unified-workstreams.md).
pub fn default_lanes() -> usize {
    2
}

/// The most lanes an owner may ask for.
pub const MAX_LANES: usize = 8;

pub fn default_evidence_ttl_ms() -> u64 {
    7 * 24 * 60 * 60 * 1000
}

pub fn default_idle_park_ms() -> u64 {
    15 * 60 * 1000
}

pub fn default_agent() -> AgentSpec {
    AgentSpec {
        adapter: "claude".into(),
        model: "opus".into(),
        effort: "high".into(),
        level: default_level(),
    }
}

impl Default for CoordinatorSettings {
    fn default() -> Self {
        Self {
            context_limits: ContextLimits::default(),
            land_mode: LandingMode::Choose,
            auto_land: true,
            evidence_ttl_ms: default_evidence_ttl_ms(),
            idle_park_ms: default_idle_park_ms(),
            default_agent: default_agent(),
            lead: LeadSettings::default(),
            lanes: default_lanes(),
            worker_agent: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MigrationInfo {
    pub from: String,
    pub at_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup: Option<PathBuf>,
    #[serde(default)]
    pub tasks: usize,
    #[serde(default)]
    pub chats: usize,
}

/// A synchronous companion conversation (an epic): its own lead context, goal and queue of
/// owned workstreams. It shares the project's files and written memory with Front and other
/// companions, but never a live transcript or a backlog queue.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Companion {
    pub id: ObjectId,
    pub title: String,
    #[serde(default)]
    pub goal: String,
    pub agent: AgentSpec,
    #[serde(default)]
    pub context: ContextState,
    /// The companion's own persistent notes (decisions, open loops), fed to fresh turns.
    #[serde(default)]
    pub notes: String,
    pub created_ms: u64,
    pub updated_ms: u64,
}

/// One project's whole persisted workstream state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectState {
    pub project_id: String,
    #[serde(default)]
    pub name: String,
    /// The Front lead's own provider conversation, context size and wait state.
    #[serde(default)]
    pub front_context: ContextState,
    /// Synchronous epic conversations beside Front. Empty in ones migrated before companions.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub companions: Vec<Companion>,
    #[serde(default)]
    pub messages: Vec<Message>,
    #[serde(default)]
    pub workstreams: Vec<Workstream>,
    #[serde(default)]
    pub items: Vec<QueueItem>,
    #[serde(default)]
    pub proposals: Vec<Proposal>,
    /// The first workstream with a running batch; `active_extra` holds any further lanes
    /// (bounded concurrency, see coordinator MAX_ACTIVE_LANES).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub active: Option<ObjectId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub active_extra: Vec<ObjectId>,
    /// Context-affinity focus: the workstream that last ran, used to prefer continuation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub focus: Option<ObjectId>,
    pub next_id: ObjectId,
    pub next_proposal_id: ObjectId,
    pub settings: CoordinatorSettings,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub migration: Option<MigrationInfo>,
}

impl ProjectState {
    pub fn new(project_id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            project_id: project_id.into(),
            name: name.into(),
            front_context: ContextState::default(),
            companions: Vec::new(),
            messages: Vec::new(),
            workstreams: Vec::new(),
            items: Vec::new(),
            proposals: Vec::new(),
            active: None,
            active_extra: Vec::new(),
            focus: None,
            next_id: 1,
            next_proposal_id: 1,
            settings: CoordinatorSettings::default(),
            migration: None,
        }
    }

    pub fn alloc_id(&mut self) -> ObjectId {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    pub fn alloc_proposal_id(&mut self) -> ObjectId {
        let id = self.next_proposal_id;
        self.next_proposal_id += 1;
        id
    }

    /// Every workstream currently holding a lane, primary first.
    pub fn active_ids(&self) -> Vec<ObjectId> {
        let mut ids: Vec<ObjectId> = self.active.into_iter().collect();
        for id in &self.active_extra {
            if !ids.contains(id) {
                ids.push(*id);
            }
        }
        ids
    }

    pub fn companion(&self, id: ObjectId) -> Option<&Companion> {
        self.companions.iter().find(|companion| companion.id == id)
    }

    pub fn companion_mut(&mut self, id: ObjectId) -> Option<&mut Companion> {
        self.companions
            .iter_mut()
            .find(|companion| companion.id == id)
    }

    pub fn workstream(&self, id: ObjectId) -> Option<&Workstream> {
        self.workstreams
            .iter()
            .find(|workstream| workstream.id == id)
    }

    pub fn workstream_mut(&mut self, id: ObjectId) -> Option<&mut Workstream> {
        self.workstreams
            .iter_mut()
            .find(|workstream| workstream.id == id)
    }

    pub fn item(&self, id: ObjectId) -> Option<&QueueItem> {
        self.items.iter().find(|item| item.id == id)
    }

    pub fn item_mut(&mut self, id: ObjectId) -> Option<&mut QueueItem> {
        self.items.iter_mut().find(|item| item.id == id)
    }

    pub fn proposal(&self, id: ObjectId) -> Option<&Proposal> {
        self.proposals.iter().find(|proposal| proposal.id == id)
    }

    pub fn proposal_mut(&mut self, id: ObjectId) -> Option<&mut Proposal> {
        self.proposals.iter_mut().find(|proposal| proposal.id == id)
    }

    /// The agent a conversation runs on now: the Front's, an epic's or a work chat's.
    pub fn agent_of(&self, conversation: Conversation) -> Option<&AgentSpec> {
        match conversation {
            Conversation::Front => Some(&self.settings.default_agent),
            Conversation::Companion(id) => self.companion(id).map(|c| &c.agent),
            Conversation::Workstream(id) => self.workstream(id).map(|ws| &ws.agent),
        }
    }

    /// A quiet system line in a conversation, folded into its activity row (progress).
    /// The same line again as the conversation's newest message (an agent that fails the same
    /// way at each retry) is not news: it is not added a second time.
    pub fn notice(&mut self, conversation: Conversation, body: String, now_ms: u64) -> ObjectId {
        if let Some(last) = self
            .messages
            .iter()
            .rev()
            .find(|message| message.conversation == conversation)
            .filter(|last| last.kind == MessageKind::Notice && last.body == body)
        {
            return last.id;
        }
        self.system_line(conversation, body, MessageKind::Notice, now_ms)
    }

    /// A system line the owner sees where it happened (`MessageKind::Alert`): a turn wsx
    /// stopped, and why.
    pub fn alert(&mut self, conversation: Conversation, body: String, now_ms: u64) -> ObjectId {
        self.system_line(conversation, body, MessageKind::Alert, now_ms)
    }

    fn system_line(
        &mut self,
        conversation: Conversation,
        body: String,
        kind: MessageKind,
        now_ms: u64,
    ) -> ObjectId {
        let id = self.alloc_id();
        self.messages.push(Message::new(
            id,
            conversation,
            Author::System,
            kind,
            body,
            now_ms,
        ));
        id
    }

    pub fn message(&self, id: ObjectId) -> Option<&Message> {
        self.messages.iter().find(|message| message.id == id)
    }

    /// The words of the messages a queue item references, bounded for a batch prompt.
    pub fn item_text(&self, item: &QueueItem) -> String {
        let mut out = String::new();
        for id in &item.message_ids {
            if let Some(message) = self.message(*id) {
                if !out.is_empty() {
                    out.push_str("\n\n");
                }
                if let Some(parent_id) = message.reply_to {
                    if let Some(parent) = self.message(parent_id) {
                        let quoted: String = parent.body.chars().take(500).collect();
                        out.push_str(&format!("> quoted message {parent_id}: {quoted}\n"));
                    }
                }
                out.push_str(&message.body);
            }
        }
        if out.is_empty() {
            out.push_str(&item.title);
        }
        out
    }

    /// Derived threads in one conversation: roots are message ids or proposal ids named by their
    /// rows; nothing extra is stored for a thread.
    pub fn threads(&self, conversation: Conversation) -> Vec<ThreadView> {
        let mut views: Vec<ThreadView> = Vec::new();
        for message in self
            .messages
            .iter()
            .filter(|m| m.conversation == conversation)
        {
            if let Some(key) = message.thread {
                match views.iter_mut().find(|view| view.key == key) {
                    Some(view) => view.message_ids.push(message.id),
                    None => views.push(ThreadView {
                        key,
                        message_ids: vec![message.id],
                    }),
                }
            }
        }
        views
    }

    /// Data lifecycle: close-time evidence and stale old messages have one automatic bound.
    pub fn prune(&mut self, now_ms: u64) {
        for proposal in &mut self.proposals {
            if !proposal.evidence_pruned
                && proposal
                    .evidence_expires_ms
                    .is_some_and(|expires| now_ms >= expires)
            {
                proposal.evidence.clear();
                proposal.evidence_pruned = true;
            }
            // ^ Expired evidence takes the checks' output with it, all but its end: the command
            // and exit stay. Kept whole, landed proposals' check logs were most of a project's
            // store, which every page poll reads.
            if proposal.evidence_pruned {
                for check in &mut proposal.checks {
                    check.output = output_tail(&check.output, CHECK_OUTPUT_KEPT);
                }
            }
        }
        const MAX_MESSAGES: usize = 2_000;
        if self.messages.len() > MAX_MESSAGES {
            let referenced: std::collections::HashSet<ObjectId> = self
                .items
                .iter()
                .filter(|item| {
                    matches!(
                        item.placement,
                        ItemPlacement::Backlog { .. }
                            | ItemPlacement::Queued { .. }
                            | ItemPlacement::InBatch { .. }
                            | ItemPlacement::Held { .. }
                    )
                })
                .flat_map(|item| item.message_ids.iter().copied())
                .collect();
            let excess = self.messages.len() - MAX_MESSAGES;
            let mut drop = 0;
            self.messages.retain(|message| {
                if drop < excess && !referenced.contains(&message.id) {
                    drop += 1;
                    false
                } else {
                    true
                }
            });
        }
    }
}

/// How much of a check's output stays after its proposal's evidence expired, in chars.
const CHECK_OUTPUT_KEPT: usize = 1_000;

/// The last `keep` chars of `output`, unchanged when it is no longer.
fn output_tail(output: &str, keep: usize) -> String {
    let count = output.chars().count();
    if count <= keep {
        return output.to_string();
    }
    output.chars().skip(count - keep).collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreadView {
    pub key: ThreadKey,
    pub message_ids: Vec<ObjectId>,
}
