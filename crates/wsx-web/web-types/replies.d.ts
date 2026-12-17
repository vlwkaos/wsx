// Written by crates/wsx-web/tests/types.rs from the server's Rust types; run it with UPDATE_TYPES=1 to rewrite.
// Do not edit.

export type About = { 
/**
 * The thread's key.
 */
thread: string, 
/**
 * The first line of its root, of a message's or a reply's thread the log holds
 * (`fill_quotes`), or its task's title (`title_cards`).
 */
words?: string | null, };
export type ActAnswer = { ok: boolean, state?: TaskState | null, message?: string | null, };
export type Actor = string;
export type AfterKind = "needs" | "files" | "check";
export type Agent = { adapter: string, model: string, effort: string, };
export type AgentExchangeAccess = "read_only" | "writer";
export type AgentExchangeEvidence = "intent_persisted" | "pty_delivery" | "pane_lifecycle";
export type AgentExchangeId = number;
export type AgentExchangeState = "submitted" | "delivered" | "accepted" | "delivery_failed" | "working_observed" | "blocked_observed" | "done_observed" | "error_observed" | "cancel_requested" | "cancelled" | "expired" | "interrupted" | "target_exited" | "target_replaced";
export type AgentState = "unknown" | "idle" | "working" | "blocked" | "done" | "error";
export type AllReport = { total: Usage, agents: Array<string>, projects: Array<ProjectCost>, limits: Array<LimitState>, today: Window, week: Window, days: Array<DayReport>, };
export type ApprovalAction = "land" | "deploy" | "release" | "discard" | "push" | "project" | "run";
export type ApprovalItem = { kind: string, approval: string, action: string, label: string, task: number | null, revision: number | null, commit: string | null, path: string | null, url: string | null, why: string | null, title: string | null, unix_ms: number, };
export type ApprovalRow = { label?: string | null, } & ({ "kind": "request", id: string, action: ApprovalAction, task?: number | null, revision?: number | null, commit?: string | null, 
/**
 * A forced push: origin's tip the request saw, which the push leases (empty: origin
 * had no such branch).
 */
lease?: string | null, 
/**
 * A push: the landed tasks whose commits it brings to origin, and how many commits
 * it brings (docs/tasks.md "Push").
 */
tasks?: Array<number>, commits?: number | null, 
/**
 * A project add: the folder to register, and the git URL to clone into it.
 */
path?: string | null, url?: string | null, 
/**
 * The owner approved it in the chat (`said`, a message of the turn that asked) and it
 * runs once task `after` has landed: no Yes/No card. ref: docs/tasks.md "Approvals"
 */
after?: number | null, said?: number | null, 
/**
 * The chat whose agent asked; none for the first chat or the owner. Its view shows
 * the request and its host hears the decision (`chats::owner`).
 */
chat?: string | null, 
/**
 * A `Run` request's command.
 */
run?: RunSpec | null, unix_ms: number, } | { "kind": "ran", id: string, exit?: number | null, tail: string, unix_ms: number, } | { "kind": "decision", id: string, approved: boolean, note?: string | null, 
/**
 * The owner message of the lead's turn that approved it: the owner asked for
 * the action in the chat, so no button was needed. ref: docs/tasks.md "Approvals"
 */
owner_said?: number | null, unix_ms: number, state: DecisionState, outcome: string, });
export type Ask = { 
/**
 * The open chat that owns it (`chats::owner`).
 */
chat: string, kind: AskKind, task: number | null, 
/**
 * The key of the thread it is answered in: `task-<n>`, else the thread of the message that
 * asks (`reply-<id>`).
 */
thread: string, 
/**
 * Its row: "#598: pick 4 layout choices", an approval's action, a question's line, a look's
 * words.
 */
line: string, 
/**
 * The task's title; empty without one.
 */
title: string, 
/**
 * Of a task that waits to land (`status::ReadyAsk`): what to check first, and what lands.
 */
check?: string, lands?: string, 
/**
 * It changed nothing: its button is Close, not Land.
 */
close?: boolean, 
/**
 * Its deliverable is a pull request: its button is Merged, which ends the task.
 */
merge?: boolean, since_unix_ms: number, 
/**
 * The ask whole, in markdown; empty for a look.
 */
text: string, 
/**
 * The choices the ask ends with, each a button that sends its words.
 */
options: Array<string>, 
/**
 * wsx's own buttons of its kind (`AskKind::buttons`).
 */
buttons: Array<Press>, 
/**
 * The id of the reply that asks it: it is then the ask, and an answer quotes it.
 */
ask?: number | null, 
/**
 * The approval's id.
 */
id?: string | null, };
export type AskKind = "question" | "fix" | "stopped" | "approval" | "land" | "look";
export type Asked = { approval: string, label: string, task?: number | null, 
/**
 * The line in the buttons' place: what came of it, or what it waits for; none while the
 * owner decides.
 */
done?: string | null, failed?: boolean, 
/**
 * When it came to its outcome, else when it was asked.
 */
unix_ms: number, };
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
export type Band = "moving" | "waiting";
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
export type Change = { 
/**
 * `added`, `changed` or `deleted`.
 */
kind: string, path: string, added: number, removed: number, 
/**
 * The file's hunks against the project (`shown`), cut at `PATCH_BYTES`.
 */
patch: string, };
export type Changes = { files: Array<Change>, 
/**
 * A digest of the changed files: Apply refuses when they are no longer the ones shown.
 */
seal: string, };
export type ChatAgentEntry = { name: string, adapter: string, model: string, local: boolean, };
export type ChatAgents = { agents: Array<ChatAgentEntry>, };
export type ChatChanges = Changes | { error: string, };
export type ChatClosed = { ok: boolean, chat: string, state: string, };
export type ChatContact = { news: News | null, asks: number, feed: Array<Event>, first: ForYou | null, busy: boolean, name: string, state: string, goal: string, last_unix_ms: number, listed: boolean, folder: string | null, main: boolean, private?: boolean, unapplied?: number | null, agent?: string | null, adapter?: string | null, model?: string | null, counts?: ChatCounts | null, 
/**
 * The chat's newest message as its row says it and opens it (`chats_home::row_message`).
 */
message?: RowMessage | null, shown: string, projects: Array<string>, title?: string | null, lead: string, };
export type ChatCopy = { changes: ChatChanges | null, };
export type ChatCounts = { running: number, 
/**
 * The Tasks tray: every open task, also one that waits, and the approved actions that run
 * when a task lands.
 */
open: number, 
/**
 * The For you rows (`rows`), one per thread that asks.
 */
turns: number, 
/**
 * Of `turns`, those that wait for the owner.
 */
needs: number, 
/**
 * Of `turns`, the questions.
 */
asks: number, 
/**
 * The Threads pill's count; set by the web's overview only.
 */
threads?: number | null, };
export type ChatDismissed = { ok: boolean, chat: string, listed: boolean, };
export type ChatFiled = { ok: boolean, chat: string, folder: string | null, };
export type ChatHost = { running: boolean, busy: boolean, activity: string | null, };
export type ChatMade = { ok: boolean, chat: string, };
export type ChatPage = { manager: Manager, rows: Array<RowView>, marks: Array<RowView>, threads: Array<RowView>, asked: Array<Asked>, states: { [key in string]: MessageState }, reading: Array<string | null>, replying: Replying | null, skipped: number, paused_until: string | null, 
/**
 * The one line over the composer while the lead is limited (`chat::limit_line`).
 */
limit_line: string | null, asks: Array<number>, };
export type ChatRenamed = { ok: boolean, chat: string, title: string, lead: string, };
export type CheckResult = { command: string, exit: number | null, timed_out: boolean, 
/**
 * The start of stdout, then of stderr, bounded.
 */
output: string, 
/**
 * How long the check ran, in ms (docs/tasks.md "Checks, revisions and report").
 */
ms: number, 
/**
 * How long its run waited for the check slot before it, in ms.
 */
queued_ms: number, 
/**
 * The result came from an earlier run on the same tree; `ms` is that run's.
 */
stored?: boolean, };
export type Choices = { manager: boolean, agents: boolean, 
/**
 * The switches whose pushes make no sound and no vibration.
 */
silent: Array<Switch>, };
export type Command = { name: string, description: string, source: CommandSource, };
export type CommandSource = "builtin" | "project" | "user" | "plugin";
export type Commands = { provider: string, listed: boolean, commands: Array<Command>, truncated: boolean, skipped: number, runs: boolean, };
export type CopyActed = { ok: boolean, chat: string, files: number, };
export type Counts = { total: number, on: number, failed: number, found: number, };
export type DaemonState = { available: boolean, upgrade_failed?: string | null, };
export type DayReport = { day_ms: number, parts: { [key in string]: number }, usage: Usage, };
export type Decided = { ok: boolean, decided?: boolean | null, running?: boolean | null, started?: boolean | null, message?: string | null, };
export type Decision = { choice: string, reason: string, };
export type DecisionRow = { approval: string, approved: boolean, note: string | null, state: DecisionState, outcome: string, unix_ms: number, owner_said: number | null, action: string | null, task: number | null, session: string | null, ran: boolean, };
export type DecisionState = "done" | "running" | "failed" | "not_run" | "dropped";
export type Deploy = { configured: boolean, deployed?: boolean | null, behind?: number | null, };
export type DeployCommit = { id: string, subject: string, };
export type DeployEnd = { release: boolean, ok: boolean, commit: string, since?: string | null, live: Array<number>, 
/**
 * The deploy record's `unix_ms`; 0 in a note from before it was stored.
 */
at: number, };
export type DeployKind = "deploy" | "release";
export type DeployView = { commits: Array<DeployCommit>, 
/**
 * More commits than `commits` lists.
 */
more: boolean, output: string | null, };
export type DeviceInfo = { id: string, name: string, };
export type Done = { ok: boolean, };
export type Dropped = { 
/**
 * `refs/wsx/dropped/<task>/<unix ms>`: a commit with all of it.
 */
reference: string, commits: number, 
/**
 * How many files differ from the default branch's history; `files` names the first ones.
 */
files_total: number, files: Array<string>, 
/**
 * How long the ref is kept (`tasks.prune.droppedDays` at the close); 0 keeps it.
 */
kept_secs: number, };
export type Empty = Record<symbol, never>;
export type Entry = { name: string, directory: boolean, };
export type Event = { 
/**
 * The thread's key; none for the main chat.
 */
thread?: string | null, 
/**
 * The thread's first words, a task's `#n title`, else "main".
 */
title: string, who: string, line: string, unix_ms: number, unread?: boolean, };
export type Evidence = { check: string, 
/**
 * The command that was run, or the capture's path.
 */
proof: string, };
export type ExchangeView = { id: AgentExchangeId, pane_id: PaneId, session_id: SessionId, round: number, state: AgentExchangeState, evidence: AgentExchangeEvidence, delivery: string, access: AgentExchangeAccess, active: boolean, failure: string | null, updated_unix_ms: number, };
export type FileList = { path: string, entries: Array<Entry>, truncated: boolean, };
export type FileRead = { path: string, text: string, } | { path: string, binary: boolean, };
export type FileSaved = { saved: boolean, };
export type Flow = { held: string | null, after: FlowAfter | null, parent: number | null, into: string | null, step: FlowStep | null, place: Place | null, waits_on: WaitsOn | null, phrase: string, };
export type FlowAfter = { task: number, because: string, };
export type FlowStep = { name: string, at: number, of: number, };
export type Folder = { path: string, name: string, git: boolean, branch: string | null, worktrees: number, 
/**
 * The name of the project that already has this folder.
 */
added: string | null, };
export type ForYou = { label: string, approval?: string | null, action?: string | null, revision?: number | null, commit?: string | null, path?: string | null, url?: string | null, why?: string | null, unix_ms?: number | null, 
/**
 * The open chat that owns it (`chats::owner`).
 */
chat: string, kind: AskKind, task: number | null, 
/**
 * The key of the thread it is answered in: `task-<n>`, else the thread of the message that
 * asks (`reply-<id>`).
 */
thread: string, 
/**
 * Its row: "#598: pick 4 layout choices", an approval's action, a question's line, a look's
 * words.
 */
line: string, 
/**
 * The task's title; empty without one.
 */
title: string, 
/**
 * Of a task that waits to land (`status::ReadyAsk`): what to check first, and what lands.
 */
check?: string, lands?: string, 
/**
 * It changed nothing: its button is Close, not Land.
 */
close?: boolean, 
/**
 * Its deliverable is a pull request: its button is Merged, which ends the task.
 */
merge?: boolean, since_unix_ms: number, 
/**
 * The ask whole, in markdown; empty for a look.
 */
text: string, 
/**
 * The choices the ask ends with, each a button that sends its words.
 */
options: Array<string>, 
/**
 * wsx's own buttons of its kind (`AskKind::buttons`).
 */
buttons: Array<Press>, 
/**
 * The id of the reply that asks it: it is then the ask, and an answer quotes it.
 */
ask?: number | null, 
/**
 * The approval's id.
 */
id?: string | null, };
export type HistoryChanged = { session_id: number, };
export type Holder = "owner" | "lead" | "review" | "task" | "host" | "check" | "queue" | "limit" | "disk";
export type Item = { "kind": "gauge", label: string, used: Num, total: Num, unit: string | null, level: Level | null, } | { "kind": "stat", label: string, value: string, note: string | null, level: Level | null, } | { "kind": "table", columns: Array<string>, rows: Array<Array<string>>, links?: Array<Link>, } | { "kind": "list", items: Array<string>, level: Level | null, links?: Array<Link>, } | { "kind": "cards", title: string | null, items: Array<Card>, };
export type Kind = "image" | "video";
export type Last = { 
/**
 * None for a line of wsx (`Landed #1`), which no one says.
 */
who?: string | null, line: string, unix_ms: number, };
export type Level = "ok" | "warn" | "bad";
export type LimitState = { agent: string, as_of_ms: number | null, status: string, windows: Array<LimitWindow>, };
export type LimitWindow = { kind: string, status: string, 
/**
 * 0 to 1, when known.
 */
utilization: number | null, resets_ms: number, start_ms: number | null, };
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
export type LogEntry = { unix_ms: number, } & ({ "kind": "created", base: string, branch: string, } | { "kind": "message", mode: MessageKind, text: string, } | { "kind": "agent", text: string, 
/**
 * The worker's own words, not a tool call or a line of wsx.
 * ref: docs/web-client-tasks.md "Task thread"
 */
said?: boolean, } | { "kind": "blocked", denials: Array<string>, } | { "kind": "orphan", reason: string, } | { "kind": "result", status: string, summary: string, usage?: TurnUsage | null, 
/**
 * Tool calls the agent refused during the turn; the worker may have continued without them.
 */
denials?: Array<string>, 
/**
 * The workflow step the turn ran in, and what started it (docs/tasks.md "Usage").
 */
step?: string | null, trigger?: TurnTrigger | null, 
/**
 * The turn came through a deploy re-exec: `trigger` is still its real cause.
 */
reexec?: boolean, } | { "kind": "checks", results: Array<CheckResult>, } | { "kind": "lock_cleared", path: string, age_s: number, } | { "kind": "review", revision: number, round: number, verdict: ReviewVerdict, findings?: Array<string>, agent: string, 
/**
 * The reviewer's spend, counted in the task's usage as part `review`.
 */
usage?: TurnUsage | null, } | { "kind": "check_retry", revision: number, attempt: number, commands: Array<string>, } | { "kind": "revision", revision: number, commit: string, base: string, paths_total: number, } | { "kind": "stopped", reason: string, } | { "kind": "closed", discarded: boolean, 
/**
 * What the close dropped; none when the default branch had all of it.
 */
dropped?: Dropped | null, } | { "kind": "processes_stopped", by: string, processes: Array<Stopped>, } | { "kind": "copy_held", by: string, processes: Array<Stopped>, } | { "kind": "build_removed", folders: Array<string>, } | { "kind": "conflict", onto: string, paths: Array<string>, } | { "kind": "land_stopped", reason: string, } | { "kind": "move_refused", reason: string, } | { "kind": "landed", commit: string, } | { "kind": "delivered", artifacts: Array<string>, } | { "kind": "undelivered", reason: string, } | { "kind": "pr_opened", url: string, branch: string, commit: string, } | { "kind": "disk_wait", free_mb: number, min_gb: number, } | { "kind": "rotated", tokens: number, 
/**
 * Set when an idle gap, not the size, rotated it: the prompt cache was gone.
 */
reason?: string | null, } | { "kind": "ping", usage?: TurnUsage | null, } | { "kind": "limit_wait", until_ms: number, } | { "kind": "check_queued", reason: string, } | { "kind": "check_run", results: Array<CheckResult>, } | { "kind": "hand", by: Actor, dropped?: number, } | { "kind": "handback", by: Actor, commits: number, } | { "kind": "child_landed", child: number, commits: number, } | { "kind": "moved", chat: string, by: Actor, } | { "kind": "hold", reason: string | null, by: Actor, } | { "kind": "after", task: number | null, text: string, because?: AfterKind | null, by: Actor, } | { "kind": "after_ended", task: number, landed: boolean, });
export type Look = { 
/**
 * The words; a `![](<file name>)` line names a picture and puts it there (`pictures::parts`).
 */
say: string, 
/**
 * The path of each image or short MP4 video under `.work/look/` in the working copy, kept
 * with the task; never committed.
 */
pictures: Array<string>, };
export type Manager = { shown: string, name: string, projects?: Array<string> | null, id?: string | null, private?: boolean, agent?: Agent | null, };
export type ManagerChanged = { project: number, chat?: string | null, };
export type MediaPage = { items: Array<MediaRow>, next: string | null, };
export type MediaRow = { url?: string | null, poster_url?: string | null, mime?: string | null, size?: number | null, 
/**
 * `m<message>.<n>` for the n-th file or picture of a message.
 */
id: string, source: Source, kind: Kind, 
/**
 * When the message was written.
 */
unix_ms: number, task: number | null, 
/**
 * Who posted it: `owner`, `manager`, a chat or a peer project; `task` for a look.
 */
who: string, 
/**
 * The look's words, the file's path or the upload's name.
 */
text: string, path: string | null, 
/**
 * The file is gone: a picture the budget removed, or a file no longer in the checkout. A
 * look's and an upload's are decided by the reader.
 */
gone: boolean, };
export type MentionChat = { id: string, name: string, goal: string, project: string, };
export type Mentions = { chats: Array<MentionChat>, };
export type MessageKind = "prompt" | "steer" | "add";
export type MessageState = "waiting" | "read" | "held" | "answered";
export type NameView = { name: string, 
/**
 * A project's name that Global has too.
 */
overrides: boolean, };
export type News = { unix_ms: number, text: string, thread: string | null, };
export type Num = number;
export type Opens = "ask" | "top" | "end";
export type Overlap = { id: number, count: number, complete: boolean, 
/**
 * The meeting is by declared files, not by changed paths.
 */
declared?: boolean, paths?: Array<string> | null, };
export type Overview = { project: number, for_you: Array<ForYou>, approvals: Array<ApprovalItem>, working: number, counts: ChatCounts, feed: Array<Event>, tasks: Array<TaskRow>, decisions: Array<DecisionRow>, last_reply: string | null, news: News | null, main_chat: string | null, default_agent: Agent | null, last_unix_ms: number | null, 
/**
 * The rows of Home, one per open chat: the main chat's overview only.
 */
chats?: Array<ChatContact> | null, busy: boolean, routines: Counts, deploying: RunningNow | null, };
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
export type Part = { "kind": "text", text: string, } | { "kind": "picture", name: string, };
export type Place = { 
/**
 * The head of the chain, or of the parent's group, this task sits in.
 */
root: number, 
/**
 * The card the list draws it in: its chain's root, but one card for every task that waits
 * alone in the check queue (`Holder::Queue`), so their rows sit together under one holder.
 */
card: number, 
/**
 * The task it nests under: the task it waits for (`after`), else its parent.
 */
under: number | null, depth: number, 
/**
 * The open tasks that wait for it, through any number of `after` links.
 */
holds: number, 
/**
 * The band of the group's head.
 */
band: Band, 
/**
 * A child's number among its parent's children that did not close: `{at, of}`.
 */
sibling: Sibling | null, };
export type Press = "deny" | "approve" | "dismiss" | "land" | "close" | "merged";
export type Progress = { steps: Array<string>, step: number, stuck: string | null, last_unix_ms: number, now: ProgressNow | null, running: Array<string> | null, };
export type ProgressNow = { line: string, said: boolean, };
export type ProjectAdded = { added: string, };
export type ProjectCost = { name: string, cost_micro_usd: number, };
export type ProjectId = number;
export type ProjectRef = { id: ProjectId, name: string, };
export type ProjectRemoved = { removed: number, halted: number, };
export type ProjectView = { id: ProjectId, name: string, worktrees: Array<WorktreeView>, };
export type PullRequest = { url: string, 
/**
 * The commit of the remote's default branch the branch was moved onto: an ancestor of the
 * branch's head, so `base..head` is the pull request's own work.
 */
base: string, };
export type PushView = { public_key: string, choices: Choices, muted: Array<number>, };
export type Question = { stamp: string, options: Array<QuestionOption>, screen: Array<string>, request: QuestionRequest | null, };
export type QuestionOption = { key: string, label: string, };
export type QuestionRequest = { name: string, title: string, };
export type Queue = { queue: Array<QueuedView>, };
export type QueuedView = { id: number, text: string, quote: string | null, attachments: Array<Attachment>, at_unix_ms: number, failed: string | null, delivered_unix_ms: number | null, resent: boolean, };
export type Reminder = { hours: number, };
export type Replying = { thread: string, 
/**
 * A task's `#n`, else its root's first words.
 */
title: string, 
/**
 * The other threads the turn reads.
 */
more: number, 
/**
 * The lead does not read them: its usage limit holds the messages there.
 */
held: boolean, };
export type ReviewVerdict = "land" | "changes" | "none";
export type RoutineLast = { status: RunStatus, exit: number | null, unix_ms: number, duration_ms: number | null, finished_unix_ms?: number | null, 
/**
 * The id of the events message that told of the run's end.
 */
message?: number | null, };
export type RoutineRow = { name: string, enabled: boolean, post: boolean, trigger: string, next_run_unix_ms: number | null, running: boolean, last: RoutineLast | null, findings_exit?: Array<number>, command?: Array<string> | null, };
export type Routines = { routines: Array<RoutineRow>, counts?: Counts | null, error?: string | null, };
export type Row = Steps | LogEntry;
export type RowKind = "message" | "line" | "note" | "talk" | "need" | "ask";
export type RowMessage = { 
/**
 * Its first words, headed by who wrote it when that is not the lead (`You: `, a chat's
 * name), and by `in thread: <root> · ` when it is in a thread (`thread::preview`).
 */
text: string, 
/**
 * The key of its thread: what the row opens; none when it is in the main chat.
 */
thread?: string | null, };
export type RowView = { attachments?: Array<Attachment> | null, kind: RowKind, 
/**
 * Stable while rows come and go: `<entry kind>-<id>`, `-<n>` for an event line.
 */
key: string, id?: number | null, unix_ms: number, author?: Speaker | null, 
/**
 * The author's shown name: "You", the lead's, a peer's.
 */
name?: string | null, 
/**
 * "Recap", "Reply", "To <name>", "Reply to <name>".
 */
tag?: string | null, 
/**
 * The line of what the message quotes, drawn from the referent (`fill_quotes`).
 */
quoted?: string | null, text: string, 
/**
 * The line a quote of this message draws (`first_line`); of a task's root line, the task's
 * name `#<n> <title>`, which the lists draw as the thread's title (`thread::name_tasks`).
 */
quote?: string | null, 
/**
 * The id of the entry the message quotes: a tap goes to it at any age.
 */
quoted_id?: number | null, 
/**
 * The thread of the quoted entry, where a tap opens it; none for the main chat.
 */
quoted_thread?: string | null, 
/**
 * A pointer (`ChatEvent::Reply::see`): no words, and its quote line says where the answer is.
 */
pointer?: boolean, 
/**
 * The thread these words are about and are not in (`ChatEvent::Reply::about`): the card
 * under them opens it.
 */
about?: About | null, 
/**
 * What the row asks the owner (`thread::mark_asks`): of a task's root, its thread's row; of
 * a row in a thread, that ask.
 */
turn?: Ask | null, 
/**
 * On the row of a task that waits for the owner (`thread::mark_asks`): what lands and its
 * title, under the `text` that says what to do and the `note` that says what to check.
 */
need?: string | null, 
/**
 * On a `need` row: what to check.
 */
note?: string | null, 
/**
 * An event line's leading task.
 */
task?: number | null, 
/**
 * A look's pictures: the names of the task's kept pictures (`pictures::save`), drawn inline.
 */
pictures?: Array<string>, 
/**
 * A look's words and pictures in the order they are read (`Short::parts`); empty for a look
 * stored before parts, drawn as `text` then `pictures`.
 */
parts?: Array<Part>, 
/**
 * A `Talk` row's messages, oldest first; its `text` is empty.
 */
said?: Array<Said>, 
/**
 * A thread's tasks (`TaskRecord::topic`), the owner's turn first, then working, then the
 * rest newest first (`thread::topics`).
 */
tasks?: Array<TaskChip>, 
/**
 * A task's root whose thread (`TaskRecord::topic`) is among the rows: the Threads list shows it
 * as a chip of that thread, not as a row.
 */
in_topic?: boolean, 
/**
 * A reply that asks the owner, with no owner message after it.
 */
asks?: boolean, 
/**
 * A reply wsx posted with no agent turn.
 */
post?: boolean, 
/**
 * A post's level (`wsx task post --level warn|bad`): the chats show its word and color.
 */
level?: ThreadLevel | null, 
/**
 * The approvals this reply carries, decided ones too: each goes to the reply of the turn that asked, else the newest reply before it (`carrier`; a post carries none).
 */
approvals?: Array<string>, 
/**
 * A stand-in agent wrote this reply: its name.
 */
provisional?: string | null, 
/**
 * On a stand-in's reply the lead has answered since: the id of the lead's reply. The chats
 * fold it to one line under that answer.
 */
superseded_by?: number | null, 
/**
 * The lead stopped.
 */
danger?: boolean, 
/**
 * An owner message the held lead has not taken into a turn (`waiting_ids`): the chats
 * show it as waiting, after the other rows.
 */
queued?: boolean, 
/**
 * The key of the row this one is a reply in (`thread::place`): the thread shows it, the
 * main chat does not, except an open ask (docs/design/task-threads.md "Threads").
 */
thread?: string | null, 
/**
 * On a thread's root: where the thread stands (`thread::set_states`); the main chat shows it
 * in the root's bar.
 */
thread_state?: ThreadState | null, 
/**
 * On a thread's root: a lead reply the owner has not read (`thread::mark_unread`).
 */
unread?: boolean, 
/**
 * On a thread's root: where it is in its life (`thread::set_life`).
 */
life?: ThreadLife | null, 
/**
 * On a thread's root: where the thread opens (`thread::Opens`, set by `thread::set_life`).
 */
opens?: Opens | null, 
/**
 * On a task's thread: the task's word, shown as the thread's state.
 */
word?: Word | null, 
/**
 * A task's root made only so its thread is listed and opens: the main chat leaves it out.
 */
listed_only?: boolean, 
/**
 * On a deploy's end note: what a tap opens (`DeployEnd`).
 */
deploy?: DeployEnd | null, 
/**
 * Of a thread's root: what happened last in it (`thread::set_life`).
 */
last?: Last | null, };
export type RunSpec = { argv: Array<string>, cwd: string, 
/**
 * Why the agent asks, shown with the command.
 */
why?: string, };
export type RunStatus = "running" | "succeeded" | "findings" | "failed" | "spawn_failed" | "cancelled" | "interrupted";
export type RunningNow = { kind: DeployKind, commit: string, since_unix_ms: number, };
export type Said = { 
/**
 * Who wrote it: the other chat's agent's name, or the chat's own lead's.
 */
name: string, 
/**
 * The other chat's key (`Party::key`) when it wrote it; none for the chat's own lead, so
 * a client reads a bare `#n` as the right project's task.
 */
peer?: string | null, 
/**
 * When it was written: a message's way is its `peer` (set: the chat wrote, none: the lead).
 */
unix_ms: number, text: string, };
export type Saved = { name: string, action: AuditAction, };
export type SayAnswer = { ok: boolean, id: number | null, message: string, };
export type SecretChallenge = { challenge: string, credential_id: string, rp_id: string, };
export type SecretProject = { id: string, name: string, };
export type SecretSaved = { list: string, saved: Array<Saved>, unix_ms: number, };
export type SecretValue = { name: string, value: string, };
export type SecretsList = { lists: Array<ListView>, projects: Array<SecretProject>, recent: Array<AuditLine>, passkey: boolean, write: boolean, hide_after: number, };
export type Section = { title: string | null, items: Array<Item>, };
export type Sent = { sent: boolean, };
export type ServerEvent = { "event": "workspace", "data": Workspace } | { "event": "history", "data": HistoryChanged } | { "event": "exchange", "data": ExchangeView } | { "event": "daemon", "data": DaemonState } | { "event": "tasks", "data": Overview } | { "event": "task", "data": TaskChanged } | { "event": "manager", "data": ManagerChanged } | { "event": "ping", "data": Empty } | { "event": "resync", "data": Empty } | { "event": "revoked", "data": Empty };
export type SessionAgent = { provider: string, state: AgentState, attached: boolean, prompt: boolean, };
export type SessionId = number;
export type SessionInfo = { site: SiteInfo, device: DeviceInfo, build: BuildInfo, upgrade_failed: string | null, };
export type SessionRemoved = { removed: number, };
export type SessionView = { id: SessionId, label: string, project: ProjectRef, worktree: WorktreeId, branch: string, pane_id: PaneId, exited: boolean, task_session: boolean, state_since_unix_ms: number | null, agent: SessionAgent | null, 
/**
 * Set by a timeline: whether the session has had a conversation.
 */
conversation?: boolean | null, };
export type Sibling = { at: number, of: number, };
export type SiteInfo = { id: string, name: string, panels: Array<Panel>, capabilities: Array<Capability>, max_file_bytes: number, terminal: TerminalInfo, manage_projects: boolean, };
export type Skills = { skills: Array<Command>, truncated: boolean, };
export type Source = "capture" | "file" | "upload";
export type Speaker = string;
export type Started = { session_id: number, };
export type Status = { 
/**
 * Which row of the table in docs/tasks.md "Status" matched: "check_slot", "review",
 * "owner". A client picks its tone or icon by it, never by the words.
 */
kind: string, 
/**
 * "Waiting for the check slot", "Ready: check 2 things, then Land".
 */
label: string, 
/**
 * The label, how long, the facts and what comes next: "Waiting for the scenario test
 * slot for 4 min: #233 runs its scenario tests now, 2 more tasks ahead. Its scenario
 * tests start when the slot is free."
 */
sentence: string, 
/**
 * When the wait the sentence counts began: a page that shows the sentence reads it again
 * as minutes pass.
 */
since_unix_ms?: number | null, 
/**
 * What an open task that waits for another task (`wsx task after`) adds to its row, in few
 * words (`kind_words`): "its checks fail".
 */
wait?: string | null, 
/**
 * The open tasks that wait for this one (`Facts::waiters`); the sentence names them too.
 */
waited_by?: Array<Waiter>, 
/**
 * Who the open task waits on now (`waits_on`); none for a landed or closed one.
 */
waits_on?: WaitsOn | null, };
export type StatusView = { rest: string, ask: string | null, 
/**
 * Which row of the table in docs/tasks.md "Status" matched: "check_slot", "review",
 * "owner". A client picks its tone or icon by it, never by the words.
 */
kind: string, 
/**
 * "Waiting for the check slot", "Ready: check 2 things, then Land".
 */
label: string, 
/**
 * The label, how long, the facts and what comes next: "Waiting for the scenario test
 * slot for 4 min: #233 runs its scenario tests now, 2 more tasks ahead. Its scenario
 * tests start when the slot is free."
 */
sentence: string, 
/**
 * When the wait the sentence counts began: a page that shows the sentence reads it again
 * as minutes pass.
 */
since_unix_ms?: number | null, 
/**
 * What an open task that waits for another task (`wsx task after`) adds to its row, in few
 * words (`kind_words`): "its checks fail".
 */
wait?: string | null, 
/**
 * The open tasks that wait for this one (`Facts::waiters`); the sentence names them too.
 */
waited_by?: Array<Waiter>, 
/**
 * Who the open task waits on now (`waits_on`); none for a landed or closed one.
 */
waits_on?: WaitsOn | null, };
export type Steps = { kind: string, count: number, last: string, unix_ms: number, };
export type Stopped = { pid: number, path: string, };
export type Submitted = { queued: QueuedView, exchange: ExchangeView | null, } | { ok: boolean, };
export type Suggestion = { path: string, name: string, git: boolean, added: string | null, };
export type Suggestions = { rows: Array<Suggestion>, more: number, scanning: boolean, folder: Folder | null, };
export type Switch = "manager" | "agents";
export type Talk = { from: string, text: string, unix_ms: number, };
export type TaskChanged = { project: number, task: number, };
export type TaskChip = { id: number, title: string, word: Word, };
export type TaskDetail = { project: number, created_unix_ms: number, default_branch: string, result: WorkerResult | null, denials: Array<string>, waiting: Waiting | null, checks: Array<CheckResult>, report: string | null, talk: Array<Talk>, timeline: TaskTimeline, usage: Usage, overlaps: Array<Overlap>, progress: Progress | null, agent: Agent, stage: Word, 
/**
 * Where the task's thread opens by the task's own state, for a thread whose root row is not
 * among the rows read (`thread::Opens`).
 */
opens: Opens, word: string, conflict: boolean, land_blocked_by?: Array<string> | null, deploy: Deploy | null, flow: Flow, status: StatusView, hold: string | null, landed_commit: string | null, approvals: Array<ApprovalRow>, actions: Array<string>, id: number, state: TaskState, title: string | null, branch: string, revision: number, parent: number | null, updated_unix_ms: number, };
export type TaskRow = { id: number, title: string, state: TaskState, stage: Word, word: string, tone: string | null, revision: number, updated_unix_ms: number, waiting: Waiting | null, status: Status, flow: Flow, agent: Agent | null, };
export type TaskState = "working" | "waiting" | "checking" | "ready" | "failed" | "landed" | "closed";
export type TaskTimeline = { entries: Array<Row>, skipped: number, };
export type TerminalInfo = { ligatures: boolean, };
export type ThreadLevel = "warn" | "bad";
export type ThreadLife = "active" | "quiet" | "past";
export type ThreadState = "your_turn" | "lead_working" | "held" | "done";
export type Timeline = { session: SessionView, status: string, truncated: boolean, model: string | null, items: Array<TimelineItem>, from: string | null, exchange: ExchangeView | null, queue: Array<QueuedView>, working: Working | null, question: Question | null, screen: Array<string> | null, };
export type TimelineItem = { id: string, kind: TimelineKind, at_unix_ms: number | null, text: string | null, attachments: Array<Attachment>, tool: ToolCall | null, quote: string | null, };
export type TimelineKind = "user" | "assistant" | "tool" | "thinking" | "summary" | "notice";
export type ToolCall = { name: string, 
/**
 * One line built from the call's input, never the input itself.
 */
title: string, status: ToolStatus, };
export type ToolStatus = "running" | "ok" | "error";
export type TurnTrigger = "step" | "message" | "check_retry" | "verify" | "review_skill" | "check_run" | "conflict" | "result_retry" | "limit" | "rotation" | "disk" | "restart" | "ping" | "review";
export type TurnUsage = { duration_ms: number, 
/**
 * Token counts summed over every model call of the turn.
 */
input_tokens: number, output_tokens: number, cache_read_tokens: number, cache_creation_tokens: number, 
/**
 * This turn's cost: the difference of `session_cost_micro_usd` from the previous turn.
 */
cost_micro_usd: number, 
/**
 * Claude's `total_cost_usd`: the process's running total, plus the session's earlier
 * spend when the process resumed it (Claude Code 2.1.277 and later).
 * ref: https://code.claude.com/docs/en/agent-sdk/cost-tracking
 */
session_cost_micro_usd: number, 
/**
 * The context of the turn's last model call (input, cache read and cache write tokens).
 */
context_tokens: number, 
/**
 * The model of the turn's last model call.
 */
model?: string, 
/**
 * The adapter that ran the turn (`claude`, `pi`); empty on a line from before it.
 */
adapter?: string, 
/**
 * Main-conversation model calls in the turn (distinct `assistant` message ids).
 */
calls?: number, };
export type Usage = { cost_micro_usd: number, input_tokens: number, cache_read_tokens: number, cache_creation_tokens: number, output_tokens: number, turns: number, 
/**
 * Of `turns`, the keep-warm pings (docs/tasks.md "Context rotation").
 */
pings: number, };
export type WaitOn = "owner" | "disk" | "plan" | "hand" | "load" | "check_slot" | "limit" | "check_run" | "land_stopped";
export type Waiter = { task: number, because: AfterKind, };
export type Waiting = { on: WaitOn, 
/**
 * What it waits for, in plain words.
 */
reason: string, 
/**
 * When a wait on `limit` resumes, in unix ms.
 */
until_ms?: number | null, };
export type WaitsOn = { kind: Holder, task?: number | null, since_unix_ms: number, };
export type Window = { workers: Usage, manager: Usage, };
export type Word = "your_turn" | "in_progress" | "stopped" | "live" | "closed";
export type WorkerResult = { status: string, summary: string, decisions: Array<Decision>, 
/**
 * What the whole task now does for the owner, in the owner's words: one to four lines, the
 * first at most 70 characters (the chat row's line). Every step writes it again for the whole
 * task, so the last step's is the task's. Missing reads as empty.
 * ref: docs/design/task-asks/README.md "Summary report of a landed task"
 */
changed: Array<string>, 
/**
 * What the worker proved, each with the command or capture that shows it.
 */
evidence: Array<Evidence>, 
/**
 * How something looks, said to the owner as a plain message in the task's thread
 * (`Look`); empty when there is nothing to show. ref: docs/tasks.md "Looks"
 */
look: Look, left_open: Array<string>, 
/**
 * The absolute paths of deliverables outside the repository: a done result with these and
 * no change to the repository ends the task. ref: docs/tasks.md "Artifacts"
 */
artifacts: Array<string>, notes: string, 
/**
 * The one question only the owner can answer; empty for none. A done result with a question
 * is a blocked one: the task waits on the owner with this as its row.
 * ref: docs/tasks.md "Ready"
 */
question: string, 
/**
 * The pull request on the remote that is this task's deliverable, when the worker pushed
 * its branch to one; both empty for none. ref: docs/tasks.md "Ready"
 */
pull_request: PullRequest, 
/**
 * Durable project knowledge a later task needs; empty when there is none. The lead
 * folds it into its notes on rotation. ref: docs/tasks.md "Memo"
 */
memo: string, };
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
export type WorktreeId = number;
export type WorktreeLoss = { branch: string, sessions: number, dirty: Array<string>, dirty_total: number, unmerged: number, lost: string, };
export type WorktreeRemoved = { removed: number, branch_deleted: boolean, };
export type WorktreeView = { id: WorktreeId, branch: string, main: boolean, };
