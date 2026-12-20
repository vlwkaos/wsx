//! The clap types of `wsx project` and `wsx workstream` that share a project command group.
//! ref: docs/tasks.md

use crate::cli::{PromptSource, RoutineCmd};
use clap::Subcommand;
use std::path::PathBuf;

/// `--owner-said <id>` on an action that needs the owner's approval (docs/tasks.md "Approvals").
#[derive(clap::Args)]
pub struct OwnerSaid {
    /// The lead: the owner's message of this turn that asked for it (its id), which
    /// approves it without a new request
    #[arg(long, value_name = "MESSAGE")]
    pub(super) owner_said: Option<u64>,
}

/// `--owner-said <id>` and `--after <n>` on `land`, `deploy`, `release` and
/// `push`: the owner's go of this turn for an action that can run only once #n has landed.
#[derive(clap::Args)]
pub struct OwnerSaidAfter {
    #[command(flatten)]
    pub(super) said: OwnerSaid,
    /// The lead: record the approved action to run when this task lands, not now
    #[arg(long, value_name = "TASK", requires = "owner_said")]
    pub(super) after: Option<u32>,
}

/// The detached run that a `deploy` or `release` by hand starts: it holds `deploy.lock` as
/// this descriptor, and its checks ran before it started (docs/tasks.md "Deploy and release").
#[derive(clap::Args)]
pub struct RunLocked {
    #[arg(long, hide = true, value_name = "FD")]
    pub(super) run_locked: Option<i32>,
    /// Run from an approval (now or after a land): wait for a running deploy or release
    #[arg(long, hide = true)]
    pub(super) approved: bool,
}

#[derive(clap::Args)]
pub struct Common {
    /// The project (default: the current folder's, or the only one)
    #[arg(short, long, global = true)]
    pub project: Option<String>,
    /// Print the answer as JSON
    #[arg(long, global = true)]
    pub json: bool,
}

#[derive(clap::Args)]
pub struct DeployArgs {
    /// Commit, tag or branch to deploy; default: the default branch tip
    #[arg(long, value_name = "REF")]
    pub(crate) commit: Option<String>,
    /// Only when the default branch tip is not deployed yet, after a running deploy ends
    #[arg(long, conflicts_with = "commit")]
    pub(crate) if_new: bool,
    /// After a land: wait until the default branch has stayed unchanged this many seconds, else
    /// leave the deploy to the land that moved it
    #[arg(long, hide = true, value_name = "SECS", requires = "if_new")]
    pub(crate) quiet: Option<u64>,
    #[command(flatten)]
    pub(crate) run: RunLocked,
    #[command(flatten)]
    pub(crate) said: OwnerSaidAfter,
}

#[derive(clap::Args)]
pub struct ReleaseArgs {
    /// Commit, tag or branch to release; default: the default branch tip
    #[arg(long, value_name = "REF")]
    pub(crate) commit: Option<String>,
    #[command(flatten)]
    pub(crate) run: RunLocked,
    #[command(flatten)]
    pub(crate) said: OwnerSaidAfter,
}

#[derive(clap::Args)]
pub struct PushArgs {
    /// Commit, tag or branch to push; default: the default branch tip
    #[arg(long, value_name = "REF")]
    pub(crate) commit: Option<String>,
    /// Rewrite origin's default branch (a squash): --force-with-lease on the tip seen now
    #[arg(long)]
    pub(crate) force: bool,
    /// The origin tip an approved request saw; the push refuses when origin moved since
    #[arg(long, hide = true, requires = "force", value_name = "COMMIT")]
    pub(crate) lease: Option<String>,
    #[command(flatten)]
    pub(crate) said: OwnerSaidAfter,
}

/// `wsx project`: the project's code side, its default branch, deploys, workflow and routines (docs/tasks.md).
#[derive(Subcommand)]
#[allow(clippy::large_enum_variant)]
pub enum ProjectGroup {
    #[command(flatten)]
    Manage(ProjectCmd),
    /// Push the default branch, or one commit, to origin's default branch and move the local one there (the lead asks the owner first)
    Push(PushArgs),
    /// Fetch origin and move the local default branch to its tip when no work is lost (a branch that is behind, or whose commits origin has already after a rebase or squash merge); else refuse and name the commits or files
    Sync,
    /// Commit files of the main checkout on the default branch once its light checks pass on
    /// that commit (the lead: with the owner's message)
    Commit {
        /// Paths in the main checkout, as they are on disk
        #[arg(required = true, num_args = 1..)]
        files: Vec<String>,
        #[arg(short, long)]
        message: String,
        #[command(flatten)]
        said: OwnerSaid,
    },
    /// Run tasks.deploy.command in a temporary copy of one default-branch commit and record it
    Deploy(DeployArgs),
    /// Run tasks.release.command the same way and record it
    Release(ReleaseArgs),
    /// Show the last deployed and released commits and how far each is behind
    Deployed,
    /// Stop all work of the project at once: every chat's running turn and every open task. No
    /// chat takes a turn and no agent opens, adds to or lands a task until the owner's next
    /// message in one of its chats, or --off (docs/tasks.md "Stop all")
    Stop {
        /// End the stop now
        #[arg(long)]
        off: bool,
    },
    /// Ask the owner to run one command outside the boundary, in a session pane the owner can
    /// watch and type into (sudo); its exit and last lines come back (docs/tasks.md "Approved runs")
    Run {
        /// The folder it runs in (default: where this command runs)
        #[arg(long, value_name = "DIR")]
        cwd: Option<PathBuf>,
        /// Why: shown to the owner with the command
        #[arg(long, value_name = "TEXT")]
        why: Option<String>,
        /// The command and its arguments, run as given (no shell): `wsx project run -- killall X`
        #[arg(required = true, last = true, value_name = "COMMAND")]
        argv: Vec<String>,
    },
    /// The worker's turns (tasks.workflow.steps): show them or change one (docs/tasks.md "Workflow")
    Workflow {
        #[command(subcommand)]
        action: WorkflowCmd,
    },
    /// The project's scheduled routines: `wsx routine`; a routine names a secret, never its value (docs/tasks.md "Routines")
    Routine {
        #[command(subcommand)]
        action: RoutineCmd,
        /// The lead: the owner's message of this turn that asked to add, edit or delete it
        #[arg(long, value_name = "MESSAGE", global = true)]
        owner_said: Option<u64>,
    },
}

#[derive(Subcommand)]
pub enum WorkflowCmd {
    /// Print the steps the project runs, the file that names them and any owner skill they lack
    Show {
        /// The owner's steps, which every project without its own runs
        #[arg(long)]
        global: bool,
    },
    /// Replace the prompt of one step (the owner; a chat on the owner's message of its turn)
    Step {
        name: String,
        #[command(flatten)]
        prompt: PromptSource,
        /// In the owner's file (~/.config/wsx/wsx.config.yml), not the project's wsx.config.yml
        #[arg(long)]
        global: bool,
        #[command(flatten)]
        said: OwnerSaid,
    },
}

#[derive(Subcommand)]
pub enum ProjectCmd {
    /// Register a folder inside the home folder as a project; with --clone, git clones it first.
    /// A git URL alone clones into <root>/<repo>: the folder of the current project, else the one
    /// that holds the most projects, else ~/ws
    Add {
        /// A folder inside the home folder, or an ssh or https git URL
        path: String,
        /// The ssh or https git URL to clone into a folder that does not exist yet
        #[arg(long, value_name = "URL")]
        clone: Option<String>,
        #[command(flatten)]
        said: OwnerSaid,
    },
}

impl ProjectGroup {
    pub fn prints_json(&self) -> bool {
        matches!(self, Self::Routine { action, .. } if action.json())
    }
}
