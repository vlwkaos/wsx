use super::*;

#[derive(Clone, Default, ValueEnum)]
pub enum Format {
    #[default]
    Normal,
    Compact,
}

/// `--json`, `--format` and `--group` of the commands that print the workspace.
#[derive(clap::Args)]
pub struct ListOutput {
    #[arg(long)]
    pub(super) json: bool,
    #[arg(short = 'f', long, value_enum, default_value = "normal")]
    pub(super) format: Format,
    #[arg(short = 'g', long = "group", value_parser = parse_group_key)]
    pub(super) group: Option<GroupKey>,
}

#[derive(Parser)]
#[command(
    name = "wsx",
    version,
    about = "Project-first worktree and terminal manager"
)]
pub struct Args {
    #[command(subcommand)]
    pub command: Option<Command>,
    /// Portrait/mobile mode: full-width tree, no preview panel
    #[arg(long)]
    pub mobile: bool,
    // ^ docs/daemon-live-upgrade.md: set by an older TUI that re-executed into this binary.
    #[arg(long, hide = true, value_name = "VERSION")]
    pub followed_from: Option<String>,
    #[arg(long, hide = true, requires = "followed_from", value_name = "PANE_ID")]
    pub follow_pane: Option<u64>,
}

/// Whether the command is a screen, not a CLI answer: no command (the workspace) or a bare
/// `wsx chat` (chat mode). An agent runs neither (`task::broker`).
pub fn opens_screen(command: Option<&Command>) -> bool {
    matches!(
        command,
        None | Some(Command::Chat {
            subcommand: None,
            ..
        })
    )
}

#[derive(Subcommand)]
pub enum Command {
    /// Print workspace state
    Status {
        #[command(flatten)]
        output: ListOutput,
    },
    /// Worktree operations
    Worktree {
        #[command(subcommand)]
        subcommand: WorktreeCmd,
    },
    /// Session operations
    Session {
        #[command(subcommand)]
        subcommand: SessionCmd,
    },
    /// Group operations
    Group {
        #[command(subcommand)]
        subcommand: GroupCmd,
    },
    /// Report normalized state from a trusted agent adapter
    Agent {
        #[command(subcommand)]
        subcommand: AgentCmd,
    },
    /// Inspect or reload trusted executable plugins
    Plugin {
        #[command(subcommand)]
        subcommand: PluginCmd,
    },
    /// Control the wsx terminal daemon without starting it
    Daemon {
        #[command(subcommand)]
        subcommand: DaemonCmd,
    },
    /// Manage machine-local scheduled routines
    Routine {
        #[command(subcommand)]
        subcommand: RoutineCmd,
    },
    /// Secrets as env for project commands: names and lists; a value goes in and never comes out (docs/secrets.md)
    Secret {
        #[command(subcommand)]
        subcommand: SecretCmd,
    },
    /// Open the web client of the site that serves now; host, pair and list sites (docs/web-client.md)
    Web {
        #[command(subcommand)]
        subcommand: Option<WebCmd>,
    },
    /// Check this device's local-model fallback step by step and say what to do for each missing part (docs/local-model.md)
    LocalModel {
        #[arg(long)]
        json: bool,
    },
    /// The project's own skills: procedures the lead wrote down after a workflow repeated (docs/skills.md)
    Skill {
        #[command(subcommand)]
        subcommand: SkillCmd,
        /// A project's task ID; the project of the current folder if none
        #[arg(long, global = true)]
        scope: Option<String>,
        #[arg(long, global = true)]
        json: bool,
    },
    /// Stored knowledge: records of rules, facts and episodes (docs/memory.md)
    Memory {
        #[command(subcommand)]
        subcommand: MemoryCmd,
        /// A project's task ID, `default` or another name; the project of the current folder if none
        #[arg(long, global = true)]
        scope: Vec<String>,
        #[arg(long, global = true)]
        json: bool,
    },
    /// Chat mode: Home (the open chats of every project), a chat. With a subcommand: say, read, search, approve (docs/tasks.md "Chats")
    Chat {
        #[command(flatten)]
        common: crate::task::Common,
        #[command(subcommand)]
        subcommand: Option<crate::task::ChatGroup>,
    },
    /// Unified workstreams: one Front, durable workstreams, grouped batches and proposals
    Workstream {
        #[command(flatten)]
        common: crate::task::Common,
        #[command(subcommand)]
        subcommand: WorkstreamCmd,
    },
    /// Headless worker tasks: one task's life from new to land or close (docs/tasks.md)
    Task {
        #[command(flatten)]
        common: crate::task::Common,
        #[command(subcommand)]
        subcommand: crate::task::TaskCmd,
    },
    /// A project's code side: push, sync, commit, deploy, release, checks, routines (docs/tasks.md)
    Project {
        #[command(flatten)]
        common: crate::task::Common,
        #[command(subcommand)]
        subcommand: crate::task::ProjectGroup,
    },
}

/// `wsx secret`: no command prints a value (docs/secrets.md "CLI").
/// `wsx workstream`: the unified project Front/workstream/batch/proposal commands.
#[derive(Subcommand)]
pub enum WorkstreamCmd {
    /// Read-only preflight of the cutover migration (writes nothing)
    Plan,
    /// Quiesce old hidden orchestration sessions and run the one-shot store migration
    Cutover {
        #[arg(long)]
        apply: bool,
    },
    /// Show the project's Front, workstreams, queue, proposals and active lane
    Status,
    /// Add an owner message to Front, or queue it directly for one workstream
    Say {
        text: String,
        #[arg(long)]
        workstream: Option<u64>,
        #[arg(long = "file")]
        files: Vec<String>,
        #[arg(long = "tag")]
        tags: Vec<String>,
    },
    /// Dispatch the next context-affinity batch on the single lane; prints its prompt
    Dispatch,
    /// Dispatch (or take a running batch) and run one real worker turn in its worktree
    Run {
        #[arg(long)]
        batch: Option<u64>,
    },
    /// Process pending Front owner messages with one Lead agent turn
    Lead,
    /// Record a worker result for a running batch and open its proposal
    Complete {
        batch: u64,
        #[arg(long, default_value = "")]
        summary: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long = "file")]
        files: Vec<String>,
        #[arg(long, default_value_t = 0)]
        tokens: u64,
        #[arg(long)]
        session: Option<String>,
        #[arg(long)]
        failed: Option<String>,
    },
    /// Land a ready proposal on main, or record its opened PR URL
    Land {
        proposal: u64,
        #[arg(long, conflicts_with = "pr")]
        main: bool,
        #[arg(long, value_name = "URL")]
        pr: Option<String>,
    },
    /// Accept or reject a pending-review proposal at a reviewer level
    Review {
        proposal: u64,
        #[arg(long)]
        level: u8,
        #[arg(long, conflicts_with = "reject")]
        accept: bool,
        #[arg(long, conflicts_with = "accept")]
        reject: bool,
    },
}

#[derive(Subcommand)]
pub enum SecretCmd {
    /// The names of each list, never a value; --log: the audit
    List {
        #[arg(short, long)]
        project: Option<String>,
        #[arg(long, conflicts_with = "project")]
        global: bool,
        #[arg(long)]
        json: bool,
        #[arg(long)]
        log: bool,
    },
    /// Set NAME from stdin (or a prompt that does not echo); without NAME, NAME=value lines from stdin
    Set {
        name: Option<String>,
        #[command(flatten)]
        list: SecretList,
    },
    /// Remove NAME from a list
    Remove {
        name: String,
        #[command(flatten)]
        list: SecretList,
    },
    /// Whether the owner's new sessions of a project get its values (off by default)
    Sessions {
        state: OnOff,
        #[arg(short, long)]
        project: String,
    },
}

/// A list is always named, so a token never lands in Global by default.
#[derive(clap::Args)]
#[group(required = true, multiple = false)]
pub struct SecretList {
    #[arg(short, long)]
    pub project: Option<String>,
    #[arg(long)]
    pub global: bool,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum OnOff {
    On,
    Off,
}

#[derive(Subcommand)]
pub enum WebCmd {
    /// Open the web client of a site that serves now in the browser (the default); asks which when several serve
    Open {
        #[command(flatten)]
        site: WebSite,
        /// Add a one-time pairing code to the link, so this browser pairs with one tap
        #[arg(long)]
        pair: bool,
        /// Print the link without opening a browser
        #[arg(long)]
        print: bool,
    },
    /// Serve one site on its loopback port until interrupted
    Serve {
        #[command(flatten)]
        site: WebSite,
    },
    /// Print a one-time code that pairs one device with the site
    Pair {
        #[command(flatten)]
        site: WebSite,
        /// A code for a paired device's passkey instead (Settings > Secrets > Set up passkey)
        #[arg(long)]
        passkey: bool,
    },
    /// List paired devices, or revoke one
    Devices {
        #[command(flatten)]
        site: WebSite,
        /// Device ID to revoke
        #[arg(long)]
        revoke: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Print a new Web Push key pair for a site file
    Vapid,
}

/// Which site a `wsx web` command is for (docs/web-client.md "Site file").
#[derive(clap::Args)]
pub struct WebSite {
    /// Owner-only site file, or a site name in ~/.config/wsx/web/; omit it when that folder has one site
    #[arg(value_name = "SITE")]
    pub(super) name: Option<String>,
    /// Same as SITE
    #[arg(long = "site", value_name = "SITE", conflicts_with = "name")]
    pub(super) flag: Option<String>,
}

impl WebSite {
    pub(super) fn named(&self) -> Option<&str> {
        self.flag.as_deref().or(self.name.as_deref())
    }
}

impl Command {
    /// True when the caller asked for JSON, so stderr must stay free of notices.
    pub fn json_output(&self) -> bool {
        match self {
            Command::Status { output, .. } => output.json,
            Command::Worktree { subcommand } => matches!(
                subcommand,
                WorktreeCmd::Create { json: true, .. }
                    | WorktreeCmd::List {
                        output: ListOutput { json: true, .. },
                        ..
                    }
            ),
            Command::Session { subcommand } => matches!(
                subcommand,
                SessionCmd::Create { json: true, .. }
                    | SessionCmd::Delete { json: true, .. }
                    | SessionCmd::Restart { json: true, .. }
                    | SessionCmd::List {
                        output: ListOutput { json: true, .. },
                        ..
                    }
            ),
            Command::Agent { subcommand } => matches!(
                subcommand,
                AgentCmd::Request { json: true, .. }
                    | AgentCmd::Start(AgentStartArgs { json: true, .. })
                    | AgentCmd::Inspect { json: true, .. }
                    | AgentCmd::Wait { json: true, .. }
                    | AgentCmd::Continue { json: true, .. }
                    | AgentCmd::Cancel { json: true, .. }
                    | AgentCmd::Exchanges { json: true, .. }
            ),
            Command::Plugin { subcommand } => {
                matches!(subcommand, PluginCmd::List { json: true })
            }
            Command::Daemon { subcommand } => matches!(
                subcommand,
                DaemonCmd::Status { json: true }
                    | DaemonCmd::Stop { json: true, .. }
                    | DaemonCmd::Restart { json: true, .. }
                    | DaemonCmd::CloseExited { json: true }
                    | DaemonCmd::Adopt { json: true }
            ),
            Command::Routine { subcommand } => subcommand.json(),
            Command::Chat { common, subcommand } => {
                common.json || subcommand.as_ref().is_some_and(|sub| sub.prints_json())
            }
            Command::Task { common, .. } | Command::Workstream { common, .. } => common.json,
            Command::Project { common, subcommand } => common.json || subcommand.prints_json(),
            Command::Memory { json, .. } | Command::LocalModel { json } => *json,
            _ => false,
        }
    }
}

#[derive(Clone, Copy, ValueEnum)]
pub enum AgentStateArg {
    Unknown,
    Idle,
    Working,
    Blocked,
    Done,
    Error,
}

impl From<AgentStateArg> for runtime::AgentState {
    fn from(value: AgentStateArg) -> Self {
        match value {
            AgentStateArg::Unknown => Self::Unknown,
            AgentStateArg::Idle => Self::Idle,
            AgentStateArg::Working => Self::Working,
            AgentStateArg::Blocked => Self::Blocked,
            AgentStateArg::Done => Self::Done,
            AgentStateArg::Error => Self::Error,
        }
    }
}

#[derive(Subcommand)]
pub enum AgentCmd {
    /// Discover exact agent targets with bounded provider-native persisted history
    Context {
        session: Option<String>,
        #[arg(long)]
        provider: Option<String>,
        #[arg(long, default_value_t = 8, value_parser = clap::value_parser!(u32).range(1..=32))]
        limit: u32,
        #[arg(long, default_value_t = 4, value_parser = clap::value_parser!(u32).range(1..=32))]
        messages: u32,
        #[arg(long, default_value_t = 4096, value_parser = clap::value_parser!(u32).range(1..=16384))]
        bytes: u32,
        /// Return candidate identities and readiness without reading native history
        #[arg(long)]
        metadata_only: bool,
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        scope: SessionScope,
    },
    /// Install an agent lifecycle integration
    Install {
        #[arg(value_parser = parse_integration_target)]
        integration: wsx_core::integration::IntegrationTarget,
    },
    /// Mark the current managed pane's retained agent as detached
    Detach,
    /// Submit an authoritative provider report for one pane
    Report {
        pane: String,
        #[arg(long)]
        provider: String,
        #[arg(long, value_enum)]
        state: AgentStateArg,
        #[arg(long, conflicts_with_all = ["session_id", "session_path"])]
        conversation_id: Option<String>,
        #[arg(long, conflicts_with = "session_path")]
        session_id: Option<String>,
        #[arg(long)]
        session_path: Option<String>,
        #[arg(long, requires = "session_id")]
        transcript_path: Option<String>,
        #[arg(long, hide = true)]
        wake_token: Option<String>,
        #[arg(long)]
        prompt: bool,
        #[arg(long)]
        resume: bool,
        #[arg(long)]
        lifecycle: bool,
        /// Retain resume metadata but mark the agent process as no longer attached
        #[arg(long)]
        detached: bool,
        #[arg(long, hide = true)]
        presence_id: Option<String>,
        #[arg(long, hide = true)]
        escape_interrupts: bool,
        /// The hook reports which prompt each turn takes (see --received)
        #[arg(long, hide = true)]
        prompt_receipts: bool,
        /// The prompt this turn took: `<exchange>:<round>` of a wsx round, or `other`
        #[arg(long, hide = true, value_parser = parse_prompt_received)]
        received: Option<runtime::PromptReceived>,
        /// The agent compacts its conversation (on a Working report)
        #[arg(long, hide = true)]
        compacting: bool,
        /// The compaction ended: the agent returns to its state before it (`--state` is not used)
        #[arg(long, hide = true, conflicts_with = "compacting")]
        compacted: bool,
    },
    #[command(hide = true)]
    PresenceRenew {
        pane: String,
        #[arg(long)]
        presence_id: String,
    },
    #[command(hide = true)]
    WakeHeartbeat {
        pane: String,
        #[arg(long)]
        prompt_id: String,
    },
    /// Deliver a bounded provider-neutral request to an explicit agent session
    Request {
        session: String,
        #[command(flatten)]
        prompt: PromptSource,
        #[arg(long, default_value_t = 600)]
        timeout: u64,
        #[arg(long)]
        writer: bool,
        #[arg(long = "write-claim", requires = "writer")]
        write_claims: Vec<PathBuf>,
        /// Stash an idle Claude draft before delivery (never cancels a running agent)
        #[arg(long)]
        stash_draft: bool,
        /// Deliver once per key and pane: a repeat returns the existing exchange
        #[arg(long, value_name = "TEXT")]
        key: Option<String>,
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        scope: SessionScope,
    },
    /// Start an agent on a branch in one call: worktree, session, readiness and request
    Start(AgentStartArgs),
    /// Inspect one exchange and optionally include its bounded terminal frame
    Inspect {
        exchange: runtime::AgentExchangeId,
        #[arg(long)]
        frame: bool,
        #[arg(long)]
        json: bool,
    },
    /// Wait until one exchange, or with --any the first of several, is blocked or finished
    Wait {
        exchanges: Vec<runtime::AgentExchangeId>,
        /// Return the first of the named exchanges, or of the active ones in -p/-w, that
        /// reaches a wait boundary
        #[arg(long)]
        any: bool,
        #[arg(long, default_value_t = 60)]
        timeout: u64,
        #[arg(long)]
        frame: bool,
        /// Add the agent's final message of this round from its saved history
        #[arg(long)]
        result: bool,
        /// Largest result text in bytes
        #[arg(long, default_value_t = 16384, requires = "result",
              value_parser = clap::value_parser!(u32).range(1..=65536))]
        result_bytes: u32,
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        scope: SessionScope,
    },
    /// Deliver a follow-up round to a terminal exchange
    Continue {
        exchange: runtime::AgentExchangeId,
        #[command(flatten)]
        prompt: PromptSource,
        /// Stash an idle Claude draft before delivery
        #[arg(long)]
        stash_draft: bool,
        /// Deliver this round once per key: a repeat returns the exchange unchanged
        #[arg(long, value_name = "TEXT")]
        key: Option<String>,
        #[arg(long, default_value_t = 600)]
        timeout: u64,
        #[arg(long)]
        json: bool,
    },
    /// Request cancellation of one active exchange
    Cancel {
        exchange: runtime::AgentExchangeId,
        #[arg(long)]
        json: bool,
    },
    /// List retained exchanges, optionally scoped to one session or pane
    Exchanges {
        session: Option<String>,
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        scope: SessionScope,
    },
}

// ^ docs/agent-orchestration.md "Start a worker in one call".
#[derive(clap::Args)]
pub struct AgentStartArgs {
    /// Branch of the worktree; the worktree is created when it is missing
    pub(super) branch: String,
    #[command(flatten)]
    pub(super) prompt: PromptSource,
    #[arg(short, long)]
    pub(super) project: Option<String>,
    /// Start a new branch from this commit, tag, or branch instead of the default branch
    #[arg(long)]
    pub(super) from: Option<String>,
    /// Command that starts the agent in the new session
    /// (default: the project's worktree.defaultSession.command)
    #[arg(long, value_name = "COMMAND")]
    pub(super) agent: Option<String>,
    /// Session name; an existing session of this name in the worktree is used
    /// (default: the first word of the agent command)
    #[arg(long)]
    pub(super) name: Option<String>,
    #[arg(long, default_value_t = 600)]
    pub(super) timeout: u64,
    /// Seconds to wait until the agent can take a prompt
    #[arg(long, default_value_t = 60, value_parser = clap::value_parser!(u64).range(1..=3600))]
    pub(super) ready_timeout: u64,
    #[arg(long)]
    pub(super) writer: bool,
    #[arg(long = "write-claim", requires = "writer")]
    pub(super) write_claims: Vec<PathBuf>,
    /// Deliver once per key and pane: a repeat returns the existing exchange
    #[arg(long, value_name = "TEXT")]
    pub(super) key: Option<String>,
    /// Answer yes when the agent asks whether to trust the worktree folder. The agent
    /// saves that decision and then runs the folder's own settings and hooks
    #[arg(long)]
    pub(super) accept_folder_trust: bool,
    #[arg(long)]
    pub(super) json: bool,
}

#[derive(Subcommand)]
pub enum PluginCmd {
    /// List accepted plugin manifests
    List {
        #[arg(long)]
        json: bool,
    },
    /// Reload manifests from the owner-controlled plugin directory
    Reload,
}

#[derive(Subcommand)]
pub enum DaemonCmd {
    /// Report socket, protocol, epoch, revision, and resource counts; never starts wsxd
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Stop wsxd and end the programs running in its sessions; saved session commands restart on next launch
    Stop {
        /// Stop even when sessions are running
        #[arg(long)]
        force: bool,
        #[arg(long)]
        json: bool,
    },
    /// Replace wsxd with the installed build; sessions, shells and agents keep running
    Restart {
        /// Do nothing when wsxd is the installed build; fail with the reason when it cannot be replaced
        #[arg(long)]
        if_needed: bool,
        /// With --if-needed: when a wsxd from before the live-pane rule refuses for too many panes, close its exited sessions once and ask again
        #[arg(long, requires = "if_needed")]
        close_exited: bool,
        #[arg(long)]
        json: bool,
    },
    /// Close the sessions whose panes have all exited; a session with a live pane stays
    CloseExited {
        #[arg(long)]
        json: bool,
    },
    /// Clear the shared crash budget and explicitly recover wsxd
    Recover,
    /// Start wsxd, or move it into this launchd context when this one ranks higher (a boot job's over a dead one, the desktop login's over a boot job); sessions keep running
    Adopt {
        #[arg(long)]
        json: bool,
    },
}

/// A routine's trigger: exactly one of a cron or an event kind.
#[derive(clap::Args)]
#[group(required = true, multiple = false)]
pub struct TriggerArgs {
    /// Five-field cron in this machine's zone
    #[arg(long)]
    pub cron: Option<String>,
    /// Event kind, such as `task.landed` (docs/tasks.md "Routines")
    #[arg(long)]
    pub event: Option<String>,
}

#[derive(Subcommand)]
pub enum RoutineCmd {
    List {
        #[arg(short, long)]
        project: Option<String>,
        #[arg(long)]
        json: bool,
    },
    Show {
        name: String,
        #[arg(short, long)]
        project: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Add a routine: a trigger and an argv that wsxd runs with the project's secrets as env.
    ///
    /// A routine may use a secret only by its name, as an environment variable in its command
    /// (`$GITHUB_TOKEN`). Never read, print, store, encode or send a secret's value, and never
    /// write a routine whose purpose is to expose one.
    Add {
        name: String,
        #[command(flatten)]
        trigger: TriggerArgs,
        #[arg(long = "arg", required = true)]
        command: Vec<String>,
        #[arg(long, default_value = "")]
        prompt: String,
        /// Tell the owner nothing of a run: its output is an event for the lead only (docs/tasks.md "Routines")
        #[arg(long)]
        no_post: bool,
        /// Non-zero exit codes (comma list, 1 to 255) that mean the run found something: status
        /// `findings`, not `failed` (docs/tasks.md "Routines")
        #[arg(long, value_delimiter = ',', value_parser = clap::value_parser!(u8).range(1..))]
        findings_exit: Vec<u8>,
        /// The chat that hears a run's end, in any project (default: the project's main chat)
        #[arg(long, value_name = "CHAT")]
        to: Option<String>,
        #[arg(short, long)]
        project: Option<String>,
        #[arg(long)]
        revision: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// Replace a routine's fields; it runs with the project's secrets as env.
    ///
    /// A routine may use a secret only by its name, as an environment variable in its command
    /// (`$GITHUB_TOKEN`). Never read, print, store, encode or send a secret's value, and never
    /// write a routine whose purpose is to expose one.
    Edit {
        name: String,
        #[arg(long)]
        new_name: Option<String>,
        #[command(flatten)]
        trigger: TriggerArgs,
        #[arg(long = "arg", required = true)]
        command: Vec<String>,
        #[arg(long, default_value = "")]
        prompt: String,
        /// Tell the owner nothing of a run: its output is an event for the lead only (docs/tasks.md "Routines")
        #[arg(long)]
        no_post: bool,
        /// Non-zero exit codes (comma list, 1 to 255) that mean the run found something: status
        /// `findings`, not `failed` (docs/tasks.md "Routines")
        #[arg(long, value_delimiter = ',', value_parser = clap::value_parser!(u8).range(1..))]
        findings_exit: Vec<u8>,
        /// The chat that hears a run's end, in any project (default: the project's main chat)
        #[arg(long, value_name = "CHAT")]
        to: Option<String>,
        #[arg(short, long)]
        project: Option<String>,
        #[arg(long)]
        revision: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    Delete {
        name: String,
        #[arg(short, long)]
        project: Option<String>,
        #[arg(long)]
        revision: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// Enable cron scheduling for a routine
    Enable {
        name: String,
        #[arg(short, long)]
        project: Option<String>,
        #[arg(long)]
        revision: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    /// Disable cron scheduling without cancelling an active run
    Disable {
        name: String,
        #[arg(short, long)]
        project: Option<String>,
        #[arg(long)]
        revision: Option<u64>,
        #[arg(long)]
        json: bool,
    },
    Run {
        name: String,
        #[arg(short, long)]
        project: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Cancel an active routine run
    Cancel {
        name: String,
        #[arg(short, long)]
        project: Option<String>,
        #[arg(long)]
        json: bool,
    },
    Logs {
        name: String,
        #[arg(short, long)]
        project: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Fire a provider-neutral event for matching routines
    Fire {
        #[arg(long)]
        kind: String,
        #[arg(long)]
        event_id: String,
        #[arg(long, default_value = "null")]
        payload: String,
        #[arg(short, long)]
        project: Option<String>,
        #[arg(long)]
        json: bool,
    },
}

impl RoutineCmd {
    /// `wsx task -p <project> --json routine ...`: the group's own `-p` and `--json` win.
    pub fn inherit(&mut self, project: Option<&str>, json: bool) {
        let (own_project, own_json) = match self {
            Self::List { project, json }
            | Self::Show { project, json, .. }
            | Self::Add { project, json, .. }
            | Self::Edit { project, json, .. }
            | Self::Delete { project, json, .. }
            | Self::Enable { project, json, .. }
            | Self::Disable { project, json, .. }
            | Self::Run { project, json, .. }
            | Self::Cancel { project, json, .. }
            | Self::Logs { project, json, .. }
            | Self::Fire { project, json, .. } => (project, json),
        };
        if own_project.is_none() {
            *own_project = project.map(str::to_string);
        }
        *own_json |= json;
    }

    pub fn json(&self) -> bool {
        match self {
            Self::List { json, .. }
            | Self::Show { json, .. }
            | Self::Add { json, .. }
            | Self::Edit { json, .. }
            | Self::Delete { json, .. }
            | Self::Enable { json, .. }
            | Self::Disable { json, .. }
            | Self::Run { json, .. }
            | Self::Cancel { json, .. }
            | Self::Logs { json, .. }
            | Self::Fire { json, .. } => *json,
        }
    }
}

#[derive(Subcommand)]
pub enum GroupCmd {
    /// List groups
    Ls,
    /// Create a group
    Create { name: String },
    /// Rename a group
    Rename { old: String, new_name: String },
    /// Add a project to a group
    Add { group: String, project: String },
    /// Remove a project from a group
    Remove { group: String, project: String },
}

#[derive(Subcommand)]
pub enum WorktreeCmd {
    /// Create a worktree and its configured default session
    Create {
        branch: String,
        #[arg(short, long)]
        project: Option<String>,
        /// Start a new branch from this commit, tag, or branch instead of the default branch
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        json: bool,
    },
    /// Delete a clean worktree and its sessions (refuses uncommitted work; keeps an unmerged branch)
    Delete {
        branch: String,
        #[arg(short, long)]
        project: Option<String>,
    },
    /// List worktrees
    List {
        #[arg(short, long)]
        project: Option<String>,
        #[command(flatten)]
        output: ListOutput,
    },
}

/// Exactly one prompt source: the argument, `-` for standard input, or a file.
#[derive(clap::Args)]
pub struct PromptSource {
    /// Prompt text, or `-` to read the prompt from standard input
    pub(super) prompt: Option<String>,
    /// Read the prompt from this file
    #[arg(long, value_name = "PATH")]
    pub(super) prompt_file: Option<PathBuf>,
}

impl PromptSource {
    /// Whether `read` opens a file by its path (`-` is standard input).
    pub(crate) fn names_file(&self) -> bool {
        self.prompt_file
            .as_deref()
            .is_some_and(|path| path.as_os_str() != "-")
    }

    /// Read the prompt and refuse an empty or oversized one before any daemon call.
    /// ^ One trailing line end of a file or a pipe is not part of the prompt: wsxd adds Enter.
    pub(crate) fn read(self, limit: usize) -> Result<String> {
        use std::io::Read;
        let bounded = |reader: &mut dyn Read, source: &str| -> Result<String> {
            let mut bytes = Vec::new();
            // Two bytes past the limit prove an oversized prompt without reading all of it.
            reader
                .take(limit as u64 + 2)
                .read_to_end(&mut bytes)
                .with_context(|| format!("cannot read the prompt from {source}"))?;
            let mut text = String::from_utf8(bytes)
                .map_err(|_| anyhow::anyhow!("the prompt from {source} is not UTF-8 text"))?;
            if text.ends_with('\n') {
                text.pop();
                if text.ends_with('\r') {
                    text.pop();
                }
            }
            Ok(text)
        };
        let prompt = match (self.prompt, self.prompt_file) {
            (Some(_), Some(_)) => {
                bail!(
                    "give one prompt source: an argument, `-` for standard input, or --prompt-file"
                )
            }
            (None, None) => {
                bail!("a prompt is required: an argument, `-` for standard input, or --prompt-file <path>")
            }
            (Some(text), None) if text == "-" => {
                bounded(&mut std::io::stdin().lock(), "standard input")?
            }
            (Some(text), None) => text,
            (None, Some(path)) if path.as_os_str() == "-" => {
                bounded(&mut std::io::stdin().lock(), "standard input")?
            }
            (None, Some(path)) => {
                let mut file = std::fs::File::open(&path)
                    .with_context(|| format!("cannot open prompt file {}", path.display()))?;
                bounded(&mut file, &path.display().to_string())?
            }
        };
        if prompt.is_empty() {
            bail!("the prompt is empty");
        }
        if prompt.len() > limit {
            bail!("the prompt is larger than the limit of {limit} bytes");
        }
        Ok(prompt)
    }
}

#[derive(Default, clap::Args)]
pub struct SessionScope {
    /// Select or restrict a session target to one project
    #[arg(short, long)]
    pub(super) project: Option<String>,
    /// Select or restrict a session target to one worktree branch, alias, or path
    #[arg(short = 'w', long)]
    pub(super) worktree: Option<String>,
}

// ^ [[Direct Session Control]] Parsing and resolution live here; wsx-core ops and
// wsxd retain mutation, revision, and PTY authority.
#[derive(Subcommand)]
pub enum SessionCmd {
    /// Create a session in a known or inferred worktree
    Create {
        #[arg(long)]
        name: Option<String>,
        /// Text entered into the new shell after it starts
        #[arg(long)]
        command: Option<String>,
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        scope: SessionScope,
    },
    /// Report the managed pane that runs this command
    Current {
        #[arg(long)]
        json: bool,
    },
    /// Delete a session and all of its panes
    Delete {
        session: String,
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        scope: SessionScope,
    },
    /// Restart an exited session pane with its saved command
    Restart {
        session: String,
        #[arg(long)]
        json: bool,
        #[command(flatten)]
        scope: SessionScope,
    },
    /// Send literal text to a terminal pane
    SendText {
        session: String,
        text: String,
        #[arg(long)]
        no_enter: bool,
        #[command(flatten)]
        scope: SessionScope,
    },
    /// Submit a prompt to a session's primary pane
    Prompt {
        session: String,
        #[command(flatten)]
        prompt: PromptSource,
        #[command(flatten)]
        scope: SessionScope,
    },
    /// Read a bounded window from the pane's visible semantic frame
    Peek {
        session: String,
        /// Number of visible lines to return (default: full viewport)
        #[arg(short = 'n', long)]
        lines: Option<u32>,
        /// Trim trailing blank lines
        #[arg(long)]
        trim: bool,
        /// Strip ANSI/decorations and compact for agent consumption
        #[arg(short = 'a', long)]
        agent: bool,
        #[command(flatten)]
        scope: SessionScope,
    },
    /// Rename a session
    Rename {
        old: String,
        new_name: String,
        #[command(flatten)]
        scope: SessionScope,
    },
    /// List sessions
    List {
        #[arg(short, long)]
        project: Option<String>,
        #[command(flatten)]
        output: ListOutput,
    },
}

/// ref: docs/memory.md "Commands"
#[derive(Subcommand)]
pub enum MemoryCmd {
    /// Find records by their words
    Search {
        query: String,
        #[arg(long, default_value_t = 10)]
        limit: usize,
        #[arg(long)]
        include_inactive: bool,
        /// A record kind (rule, fact, episode) or a transcript kind (message, reply, task, result,
        /// history, decision, memo)
        #[arg(long)]
        kind: Option<wsx_core::memory::KindFilter>,
    },
    /// The best five records for a question (top 5 by score of a search's top 20)
    Recall { question: String },
    /// Store a record; a near duplicate returns the old one
    Add {
        #[arg(long)]
        kind: wsx_core::memory::Kind,
        #[arg(long)]
        slug: String,
        /// A file, or - for stdin
        #[arg(long)]
        text_file: String,
        #[arg(long)]
        source: String,
        #[arg(long)]
        title: Option<String>,
        #[arg(long)]
        verified_by: Option<String>,
        #[arg(long)]
        commit: Option<String>,
        /// One line about the record; searched with the text
        #[arg(long)]
        description: Option<String>,
        /// A comma list; searched with the text
        #[arg(long, value_delimiter = ',')]
        keywords: Vec<String>,
        /// A comma list of the paths or globs the record is about. A rule whose paths meet a
        /// task's --files is in that task's first prompt (`--paths '**'`: every task; a rule
        /// with no paths is in none); a fact is marked stale by them
        #[arg(long, value_delimiter = ',')]
        paths: Vec<String>,
        /// A rule's: the owner's words, which must stand in the message of --source msg:<id>
        #[arg(long)]
        words: Option<String>,
        /// Replace this rule or fact by the new record in the same call
        #[arg(long)]
        supersedes: Option<String>,
    },
    /// Change a record; the old text stays in the log
    Update {
        #[arg(long)]
        slug: String,
        #[arg(long)]
        text_file: Option<String>,
        #[arg(long)]
        source: String,
        #[arg(long)]
        verified_by: Option<String>,
        #[arg(long)]
        commit: Option<String>,
        #[arg(long)]
        description: Option<String>,
        /// A comma list; replaces the keywords
        #[arg(long, value_delimiter = ',')]
        keywords: Option<Vec<String>>,
        /// `failed` marks the record wrong; --lesson says why
        #[arg(long, value_parser = ["failed"])]
        status: Option<String>,
        #[arg(long)]
        lesson: Option<String>,
    },
    /// Store a finished task's memo as a record: a fact with the landed commit and the paths
    /// of its diff when the task landed, else an episode (what the host does when a task leaves)
    #[command(hide = true)]
    Capture {
        #[arg(long)]
        task: u32,
        #[arg(long)]
        memo: String,
        #[arg(long)]
        commit: Option<String>,
        /// A comma list: the files of the landed diff
        #[arg(long, value_delimiter = ',')]
        paths: Vec<String>,
    },
    /// Print the start block a worker with these files gets in its first prompt: the area briefs, then the rules
    #[command(hide = true)]
    Start {
        /// A comma list of the task's --files globs
        #[arg(long, value_delimiter = ',')]
        files: Vec<String>,
    },
    /// Replace the record OLD with the active record NEW
    Supersede {
        old: String,
        new: String,
        #[arg(long)]
        source: String,
    },
    /// One record
    Get { slug: String },
    /// Rebuild the index of the scope (the digest of its transcripts, and the backend's own)
    Reindex,
    /// Store folder, search backend and record counts
    Status,
    /// The scopes on this machine and their folders
    List,
}

impl MemoryCmd {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Search { .. } => "search",
            Self::Recall { .. } => "recall",
            Self::Add { .. } => "add",
            Self::Update { .. } => "update",
            Self::Capture { .. } => "capture",
            Self::Start { .. } => "start",
            Self::Supersede { .. } => "supersede",
            Self::Reindex => "reindex",
            Self::Get { .. } => "get",
            Self::Status => "status",
            Self::List => "list",
        }
    }

    /// What this command needs: the broker lets an agent run it only when its policy grants
    /// one (`wsx_core::task::policy`). A `rule` record is judged again in the store.
    pub fn needs(&self) -> &'static [wsx_core::task::policy::Capability] {
        use wsx_core::task::policy::Capability::{Recall, Remember};
        match self {
            Self::Search { .. }
            | Self::Recall { .. }
            | Self::Get { .. }
            | Self::Start { .. }
            | Self::Status
            | Self::List => &[Recall],
            Self::Add { .. }
            | Self::Update { .. }
            | Self::Capture { .. }
            | Self::Supersede { .. }
            | Self::Reindex => &[Remember],
        }
    }
}

/// ref: docs/skills.md "Lifecycle"
#[derive(Subcommand)]
pub enum SkillCmd {
    /// The project's skills with their state and uses
    List {
        /// draft, active, stale or retired
        #[arg(long)]
        state: Option<wsx_core::skill::State>,
    },
    /// One skill's record and its text (the current version, or `--version`)
    Get {
        name: String,
        #[arg(long)]
        version: Option<u32>,
    },
    /// Every recorded state of a skill, oldest first
    History { name: String },
    /// Runs of commands that several landed tasks of the project ran in the same order
    Evidence,
    /// Run the content check on a body without writing anything
    Check {
        /// A file, or `-` for standard input
        body_file: String,
    },
    /// Write a draft; it needs the repeats it comes from and passes the content check
    Propose {
        name: String,
        #[arg(long)]
        description: String,
        /// The procedure, a file or `-` for standard input
        #[arg(long)]
        body_file: String,
        /// A `wsx memory search` query the procedure needs; repeat for more
        #[arg(long = "memory")]
        memory: Vec<String>,
        /// `task:<n>` or `msg:<id>` of a repeat; repeat for more
        #[arg(long = "source", required = true)]
        sources: Vec<String>,
        #[arg(long)]
        reason: String,
    },
    /// A new version: a step that used the skill failed, or the owner corrected it
    Revise {
        name: String,
        #[arg(long)]
        body_file: String,
        #[arg(long)]
        description: Option<String>,
        #[arg(long = "memory")]
        memory: Option<Vec<String>>,
        #[arg(long = "source", required = true)]
        sources: Vec<String>,
        #[arg(long)]
        reason: String,
    },
    /// Put a draft in the index: `--by owner:<message id>` or `--by rule:<slug>`
    Activate {
        name: String,
        #[arg(long)]
        by: String,
    },
    /// Take a skill out of the index; its history stays
    Retire {
        name: String,
        #[arg(long)]
        reason: String,
        #[arg(long)]
        replaced_by: Option<String>,
    },
    /// Bring a retired skill back
    Restore {
        name: String,
        #[arg(long)]
        reason: String,
    },
    /// Mark idle skills stale, retire the stale, and rebuild the index
    Sweep,
}

impl SkillCmd {
    pub fn name(&self) -> &'static str {
        match self {
            Self::List { .. } => "list",
            Self::Get { .. } => "get",
            Self::History { .. } => "history",
            Self::Evidence => "evidence",
            Self::Check { .. } => "check",
            Self::Propose { .. } => "propose",
            Self::Revise { .. } => "revise",
            Self::Activate { .. } => "activate",
            Self::Retire { .. } => "retire",
            Self::Restore { .. } => "restore",
            Self::Sweep => "sweep",
        }
    }

    /// What this command needs: reads are `recall`, every write is `skill` (the lead's and a
    /// chat's; a worker has none).
    pub fn needs(&self) -> &'static [wsx_core::task::policy::Capability] {
        use wsx_core::task::policy::Capability::{Recall, Skill};
        match self {
            Self::List { .. }
            | Self::Get { .. }
            | Self::History { .. }
            | Self::Evidence
            | Self::Check { .. } => &[Recall],
            _ => &[Skill],
        }
    }
}
