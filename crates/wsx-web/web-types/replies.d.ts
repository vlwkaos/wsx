// Written by crates/wsx-web/tests/types.rs from the server's Rust types; run it with UPDATE_TYPES=1 to rewrite.
// Do not edit.

export type AgentExchangeAccess = "read_only" | "writer";
export type AgentExchangeEvidence = "intent_persisted" | "pty_delivery" | "pane_lifecycle";
export type AgentExchangeId = number;
export type AgentExchangeState = "submitted" | "delivered" | "accepted" | "delivery_failed" | "working_observed" | "blocked_observed" | "done_observed" | "error_observed" | "cancel_requested" | "cancelled" | "expired" | "interrupted" | "target_exited" | "target_replaced";
export type AgentState = "unknown" | "idle" | "working" | "blocked" | "done" | "error";
export type Attachment = { name: string, mime: string, size: number, image: boolean, 
/**
 * Relative to the site base: `media/<sha256>.<ext>`.
 */
url: string, hash: string, 
/**
 * A video's compact copy is still being made (`Media::prepare`).
 */
preparing?: boolean, 
/**
 * A file a message names: the path of `files/<path>`, or `task/<n>/<path>`, which the page matches.
 */
src?: string | null, 
/**
 * A video's poster, the image beside it with the same name: `media/<sha256>.jpg`.
 */
poster?: string | null, };
export type AuditAction = "set" | "replace" | "remove" | "show" | "copy" | "sessions" | "refused" | "passkey";
export type AuditLine = { unix_ms: number, action: AuditAction, list: string, name: string, by: string, };
export type BuildInfo = { version: string, commit: string | null, id: string, started_unix: number, };
export type Capability = "chat_send" | "chat_answer" | "agent_write" | "session_start" | "files_read" | "files_write" | "terminal_view" | "terminal_input" | "media_upload" | "media_download" | "push" | "task_view" | "task_act" | "secrets_read" | "secrets_write";
export type Card = { title: string, subtitle: string | null, value: string | null, note: string | null, 
/**
 * A path in the project's main checkout.
 */
image: string | null, 
/**
 * As a `Link::url`.
 */
url: string | null, level: Level | null, 
/**
 * Set only on the machine card, for a path (`image`, or a `url` that is no web address): the
 * project it is in. A document's own value is dropped.
 */
project?: string | null, };
export type Choices = { manager: boolean, agents: boolean, 
/**
 * The switches whose pushes make no sound and no vibration.
 */
silent: Array<Switch>, };
export type Command = { name: string, description: string, source: CommandSource, };
export type CommandSource = "builtin" | "project" | "user" | "plugin";
export type Commands = { provider: string, listed: boolean, commands: Array<Command>, truncated: boolean, skipped: number, runs: boolean, };
export type Counts = { total: number, on: number, failed: number, found: number, };
export type DaemonState = { available: boolean, upgrade_failed?: string | null, };
export type DeviceInfo = { id: string, name: string, };
export type Done = { ok: boolean, };
export type Empty = Record<symbol, never>;
export type Entry = { name: string, directory: boolean, };
export type ExchangeView = { id: AgentExchangeId, pane_id: PaneId, session_id: SessionId, round: number, state: AgentExchangeState, evidence: AgentExchangeEvidence, delivery: string, access: AgentExchangeAccess, active: boolean, failure: string | null, updated_unix_ms: number, };
export type FavoriteModel = { name: string, adapter: string, model: string, effort: string | null, tags: Array<string>, level: number | null, hint: string, signed_in: boolean | null, };
export type FileList = { path: string, entries: Array<Entry>, truncated: boolean, };
export type FileRead = { path: string, text: string, } | { path: string, binary: boolean, size: number, too_long: boolean, kind: Kind | null, };
export type FileSaved = { saved: boolean, };
export type Folder = { path: string, name: string, git: boolean, branch: string | null, worktrees: number, 
/**
 * The name of the project that already has this folder.
 */
added: string | null, };
export type Harness = { adapter: string, label: string, signed_in: boolean | null, sign_in: string, };
export type HarnessLoginReply = { state: string, code?: string, url?: string, error?: string, };
export type HistoryChanged = { session_id: number, };
export type Item = { "kind": "gauge", label: string, used: Num, total: Num, unit: string | null, level: Level | null, } | { "kind": "stat", label: string, value: string, note: string | null, level: Level | null, } | { "kind": "table", columns: Array<string>, rows: Array<Array<string>>, links?: Array<Link>, } | { "kind": "list", items: Array<string>, level: Level | null, links?: Array<Link>, } | { "kind": "cards", title: string | null, items: Array<Card>, };
export type Kind = "image" | "video" | "audio";
export type Level = "ok" | "warn" | "bad";
export type LimitState = { subscription: string, as_of_ms: number, status: string, windows: Array<LimitWindow>, };
export type LimitWindow = { 
/**
 * `five_hour`, `seven_day`, or another kind Claude names.
 */
kind: string, status: string, 
/**
 * 0 to 1, when Claude says.
 */
utilization: number | null, resets_ms: number, };
export type Link = { 
/**
 * A table's row; a list's entry.
 */
row: number, 
/**
 * A table's column; 0 in a list.
 */
col: number, 
/**
 * Checked: an `https://` or `http://` URL, or a project-relative `.html`/`.htm` path.
 */
url: string, 
/**
 * Set only on the machine card, for a project-relative path: the project it is in.
 */
project?: string | null, };
export type ListView = { 
/**
 * `global` or a project id.
 */
list: string, 
/**
 * The project's name and folder; none for Global.
 */
project: string | null, path: string | null, 
/**
 * A project's switch; none for Global.
 */
sessions: boolean | null, names: Array<NameView>, };
export type ModelSuggestion = { name: string, label: string, adapter: string, model: string, hint: string, signed_in: boolean | null, };
export type ModelsReply = { favorites: Array<FavoriteModel>, 
/**
 * The presets the owner has not made favorites.
 */
suggestions: Array<ModelSuggestion>, harnesses: Array<Harness>, 
/**
 * The favorite each job runs on (`[roles]`); null: the job's default.
 */
roles: RolesReply, };
export type NameView = { name: string, 
/**
 * A project's name that Global has too.
 */
overrides: boolean, };
export type Num = number;
export type PageToken = { token: string, };
export type PairCode = { code: string, expires_in_seconds: number, url: string, };
export type PairState = { paired: boolean, };
export type PaneId = number;
export type Panel = "chat" | "files" | "terminal";
export type PanelDoc = { title: string | null, sections: Array<Section>, 
/**
 * The worst `warn` or `bad` level of the items; set only by `machine_view`, for the card's title.
 */
level?: Level | null, };
export type PanelInfo = { name: string, refresh: number, 
/**
 * ^ Absent from a wsxd before revision 45: then `Project`.
 */
scope: PanelScope, };
export type PanelList = { panels: Array<PanelInfo>, notice: string | null, };
export type PanelRun = { status: PanelStatus, 
/**
 * Plain text without ANSI codes, at most `MAX_OUTPUT_BYTES`; `truncated` when its start
 * was cut.
 */
output: string, truncated: boolean, exit: number | null, finished_unix_ms: number, 
/**
 * With `format: json` and a good document: the typed view; `output` stays the raw text.
 */
doc: PanelDoc | null, 
/**
 * What the parse skipped or why `doc` is empty; one line each.
 */
notice: string | null, };
export type PanelScope = "project" | "machine";
export type PanelStatus = "pending" | "ok" | "failed" | "timed_out" | "not_started";
export type PanelView = { name: string, refresh: number, 
/**
 * `Pending` until a run has finished.
 */
run: PanelRun, 
/**
 * Milliseconds since the run finished, by wsxd's clock; 0 while `Pending`.
 */
age_ms: number, running: boolean, };
export type ProjectAdded = { added: string, };
export type ProjectCost = { name: string, cost_micro_usd: number, };
export type ProjectId = number;
export type ProjectRef = { id: ProjectId, name: string, };
export type ProjectRemoved = { removed: number, halted: number, };
export type ProjectView = { id: ProjectId, name: string, worktrees: Array<WorktreeView>, };
export type PushView = { public_key: string, choices: Choices, muted: Array<number>, };
export type Question = { stamp: string, options: Array<QuestionOption>, 
/**
 * A multi-select dialog: its options are boxes a number toggles, and `submit` sends them.
 */
submit: boolean, screen: Array<string>, request: QuestionRequest | null, };
export type QuestionOption = { key: string, label: string, 
/**
 * A multi-select option's box, checked or not; absent on a plain choice.
 */
checked?: boolean, };
export type QuestionRequest = { name: string, title: string, };
export type Queue = { queue: Array<QueuedView>, };
export type QueuedView = { id: number, text: string, quote: string | null, attachments: Array<Attachment>, at_unix_ms: number, failed: string | null, delivered_unix_ms: number | null, resent: boolean, };
export type Reminder = { hours: number, };
export type RolesReply = { front: string | null, planner: string | null, worker: string | null, advisor: string | null, stand_in: string | null, };
export type Saved = { name: string, action: AuditAction, };
export type SecretChallenge = { challenge: string, credential_id: string, rp_id: string, };
export type SecretProject = { id: string, name: string, };
export type SecretSaved = { list: string, saved: Array<Saved>, unix_ms: number, };
export type SecretValue = { name: string, value: string, };
export type SecretsList = { lists: Array<ListView>, projects: Array<SecretProject>, recent: Array<AuditLine>, passkey: boolean, write: boolean, hide_after: number, };
export type Section = { title: string | null, items: Array<Item>, };
export type Sent = { sent: boolean, };
export type ServerEvent = { "event": "workspace", "data": Workspace } | { "event": "history", "data": HistoryChanged } | { "event": "exchange", "data": ExchangeView } | { "event": "daemon", "data": DaemonState } | { "event": "ping", "data": Empty } | { "event": "resync", "data": Empty } | { "event": "revoked", "data": Empty };
export type SessionAgent = { provider: string, state: AgentState, attached: boolean, prompt: boolean, };
export type SessionId = number;
export type SessionInfo = { site: SiteInfo, device: DeviceInfo, build: BuildInfo, upgrade_failed: string | null, };
export type SessionRemoved = { removed: number, };
export type SessionView = { id: SessionId, label: string, project: ProjectRef, worktree: WorktreeId, branch: string, pane_id: PaneId, exited: boolean, task_session: boolean, state_since_unix_ms: number | null, agent: SessionAgent | null, 
/**
 * Set by a timeline: whether the session has had a conversation.
 */
conversation?: boolean | null, };
export type SiteInfo = { id: string, name: string, panels: Array<Panel>, capabilities: Array<Capability>, max_file_bytes: number, terminal: TerminalInfo, manage_projects: boolean, };
export type SkillOption = { name: string, description: string, project: boolean, };
export type Started = { session_id: number, };
export type Submitted = { queued: QueuedView, exchange: ExchangeView | null, } | { ok: boolean, };
export type SubscriptionTab = { id: string, label: string, };
export type Suggestion = { path: string, name: string, git: boolean, added: string | null, };
export type Suggestions = { rows: Array<Suggestion>, more: number, scanning: boolean, folder: Folder | null, };
export type Switch = "manager" | "agents";
export type TerminalInfo = { ligatures: boolean, };
export type Timeline = { session: SessionView, status: string, truncated: boolean, model: string | null, 
/**
 * The context of the newest reply that reports it, in tokens, and the model's window.
 */
context_tokens: number | null, context_window: number | null, items: Array<TimelineItem>, from: string | null, exchange: ExchangeView | null, queue: Array<QueuedView>, working: Working | null, question: Question | null, screen: Array<string> | null, };
export type TimelineItem = { id: string, kind: TimelineKind, at_unix_ms: number | null, text: string | null, attachments: Array<Attachment>, tool: ToolCall | null, quote: string | null, };
export type TimelineKind = "user" | "assistant" | "tool" | "thinking" | "summary" | "notice";
export type ToolCall = { name: string, 
/**
 * One line built from the call's input, never the input itself.
 */
title: string, status: ToolStatus, };
export type ToolStatus = "running" | "ok" | "error";
export type UsageDay = { day_ms: number, cost: Array<number>, tokens: Array<number>, };
export type UsageModel = { adapter: string, model: string, subscription: string, lead: UsageSum, workers: UsageSum, };
export type UsageReport = { 
/**
 * The period's length in days, as clamped.
 */
days: number, total: UsageSum, lead: UsageSum, workers: UsageSum, series: Array<UsageSeries>, 
/**
 * Newest first, one per day of the period, a day with no turn included.
 */
daily: Array<UsageDay>, 
/**
 * The dearest first, then the most tokens.
 */
models: Array<UsageModel>, 
/**
 * The dearest first; a project that spent nothing has no row.
 */
projects: Array<ProjectCost>, 
/**
 * Every subscription of the period, whatever the filter's, by name.
 */
subscriptions: Array<SubscriptionTab>, 
/**
 * The limit records of the filter's subscriptions.
 */
limits: Array<LimitState>, };
export type UsageSeries = { key: string, label: string, };
export type UsageSum = { cost_micro_usd: number, input_tokens: number, cache_read_tokens: number, cache_creation_tokens: number, output_tokens: number, turns: number, };
export type Working = { since_unix_ms: number | null, activity: string, };
export type Workspace = { projects: Array<ProjectView>, sessions: Array<WorkspaceSession>, build: string, };
export type WorkspaceSession = { 
/**
 * What a working agent does now.
 */
activity: string | null, id: SessionId, label: string, project: ProjectRef, worktree: WorktreeId, branch: string, pane_id: PaneId, exited: boolean, task_session: boolean, state_since_unix_ms: number | null, agent: SessionAgent | null, 
/**
 * Set by a timeline: whether the session has had a conversation.
 */
conversation?: boolean | null, };
export type WorkstreamActionReply = { project: number, project_id: string, state: unknown, message: number | null, item: number | null, proposal: number | null, workstream: number | null, warning: string | null, };
export type WorkstreamLastMessage = { author: unknown, body: string, created_ms: number, };
export type WorkstreamProjectSummary = { 
/**
 * Whether this project has an opened Front (a persisted unified state), as opposed to
 * only being registered. Home lists only these.
 */
front: boolean, project: number, name: string, project_id: string, workstreams: number, active: number | null, active_title: string | null, queue: number, 
/**
 * Proposals that wait for an owner action (ready to land or pending review).
 */
proposals: number, 
/**
 * The owner stopped the project (`wsx project stop`): nothing runs until their next message.
 */
stopped: boolean, last_message: WorkstreamLastMessage | null, last_at_ms: number, };
export type WorkstreamProjectsReply = { projects: Array<WorkstreamProjectSummary>, };
export type WorkstreamRoutineRow = { name: string, enabled: boolean, trigger: string, running: boolean, next_run_epoch: number | null, agent: boolean, workstream: number | null, last_status: string | null, last_exit: number | null, last_finished_epoch: number | null, };
export type WorkstreamRoutinesReply = { routines: Array<WorkstreamRoutineRow>, counts: Counts, error: string | null, };
export type WorkstreamSkillsReply = { skills: Array<SkillOption>, };
export type WorkstreamStateReply = { project: number, name: string, project_id: string, 
/**
 * `null` when `unchanged`.
 */
state: unknown, 
/**
 * What this reply was made from: the page sends it back as `rev`, and while nothing changed
 * the answer is `unchanged` with no state, so a poll costs neither side a parse.
 */
rev: string, unchanged: boolean, };
export type WorktreeId = number;
export type WorktreeLoss = { branch: string, sessions: number, dirty: Array<string>, dirty_total: number, unmerged: number, lost: string, };
export type WorktreeRemoved = { removed: number, branch_deleted: boolean, };
export type WorktreeView = { id: WorktreeId, branch: string, main: boolean, };
