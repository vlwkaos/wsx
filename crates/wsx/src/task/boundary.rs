#![allow(dead_code)]
//! The agent boundary: one macOS Seatbelt profile per role, applied by the task host and the
//! chat host to the whole agent process tree (Bash, file tools, MCP servers, hooks), so any
//! adapter runs in its own no-prompt mode inside it. A deny-list: reads and writes are open
//! except what other tasks, wsx and the owner's secrets own; network, loopback and PTYs stay
//! open. A signal reaches only a process of the same sandbox, so one worker's `pkill` cannot
//! end another agent, the lead, wsxd or the owner's processes; the trusted lead works as a
//! plain session does (main checkout, any signal). An untrusted agent (Pi with
//! any model, Claude on another endpoint) gets the strict profile of `wsx_core::task::policy`
//! instead: the same denials plus writes only in its own folders, the network only to the
//! loopback (its provider through the egress proxy of `egress.rs`; a private chat's agent: its model's port only) and no privilege tools.
//! ref: docs/tasks.md "Permissions"
// ^ Claude Code (https://code.claude.com/docs/en/sandboxing) and Codex
// (https://developers.openai.com/codex/security) confine commands the same way on macOS:
// `sandbox-exec -p <profile>` with a generated Seatbelt profile.

use super::egress::{Egress, Target};
use anyhow::{Context, Result};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use wsx_core::task::policy::{Policy, Role, RunnerFile, DENIED_EXEC};
use wsx_core::task::private_copy::COPY_DIR;
use wsx_core::task::{chats, local};
use wsx_core::task::{copy, store, TaskRecord};

const SANDBOX_EXEC: &str = "/usr/bin/sandbox-exec";
/// What every agent is told of a refusal it meets by habit: Seatbelt refuses a setuid exec.
pub const SETUID_NOTE: &str =
    "`ps` and `top` cannot run inside the boundary: use `pgrep -lf <pattern>` or `lsof -p <pid>`.";
/// Home folders that hold the owner's secrets: no agent reads or writes them.
const SECRETS: [&str; 3] = [".ssh", ".aws", ".gnupg"];
/// What a strict profile hides besides the secrets above.
const STRICT_SECRETS: [&str; 4] = [".config/gh", ".netrc", ".npmrc", ".claude"];
/// What a strict agent writes outside its folders: the null device, terminals and PTYs.
const DEV_WRITE: &str = r"^/dev/(null|zero|tty|ttys[0-9]+|ptmx|fd/[0-9]+)$";

/// What the lead does not run: git's remote helpers, `receive-pack` and ssh, which a push
/// execs (an https or ssh fetch too).
const MANAGER_DENIED_EXEC: &str = r"(/git-(remote-[a-z0-9]+|receive-pack)|^/usr/bin/ssh)$";

/// What one role may not touch. The last matching Seatbelt rule wins, so `own` (allowed)
/// comes after the state folder (denied).
pub struct Boundary {
    deny_read: Vec<PathBuf>,
    deny_write: Vec<PathBuf>,
    /// A file and its `.lock`, as git writes a ref.
    deny_write_prefix: Vec<PathBuf>,
    /// The main checkout, written by none but the owner and wsx: its files, its index and its
    /// HEAD. The main repository's git folder stays open but for `deny_write*` below, which
    /// is where a worker's own copy keeps its objects, branch and `worktrees/<copy>` folder.
    checkout: Option<PathBuf>,
    /// Other tasks' copies `<parent>/<repo>-t<n>`, also those created after the launch, and the
    /// seed of new copies `<parent>/<repo>-seed` with its half-made `-seed-new-*`: a worker's
    /// write there would reach every later copy. The strings are the parent and the repo name.
    deny_copies: Option<(PathBuf, String)>,
    /// `tasks.boundary.writable` of the owner config: the folders under `/Volumes` that open
    /// again after its denial. The other denials still win over them.
    writable: Vec<PathBuf>,
    own: Vec<PathBuf>,
    /// The owner's skills folder: read even inside a denied folder.
    skills: Option<PathBuf>,
    policy: Policy,
    /// The main repository's git folder: a strict worker commits there.
    common: PathBuf,
    /// The adapter's own state folder (sessions) and the credential file in it. A strict
    /// agent writes the folder and reads not the file.
    adapter_home: Option<(PathBuf, &'static str)>,
    /// The host's socket, the one Unix socket a strict agent may reach.
    broker: Vec<PathBuf>,
    /// The hosts and ports of the agent's own provider when it is not on this machine: the
    /// one place besides the loopback a strict agent reaches, through the egress proxy
    /// (Seatbelt cannot name a remote host).
    remote: Vec<(String, u16)>,
    /// The one `*_API_KEY` variable the agent's provider needs.
    provider_key: Option<&'static str>,
    /// A built-in Pi provider signs in with the adapter's credential file: it stays readable.
    credential_open: bool,
    /// The loopback port of the agent's model, when it runs on this Mac.
    model_port: Option<u16>,
    /// A private chat's agent (`private`): the loopback only at the model's port, writes only
    /// in its own folder.
    private: Option<PathBuf>,
    /// What `TMPDIR` is for this agent: the host's, or inside the private chat's folder.
    tmp: Option<PathBuf>,
}

/// A private chat's `TMPDIR`, inside its folder.
const PRIVATE_TMP: &str = "tmp";
/// Where a private chat's Pi keeps its conversations.
const PRIVATE_SESSIONS: &str = "sessions";

/// Where macOS mounts other volumes.
const VOLUMES: &str = "/Volumes";
/// The Mac's pasteboard server: no agent reads what the owner copied, a revealed secret
/// included (`pbpaste`), and none writes it (docs/secrets.md, owner choice 5).
const PASTEBOARD_DENY: &str = "(deny mach-lookup (global-name \"com.apple.pasteboard.1\"))\n";

/// How wsxd knows an agent's process, which it serves nothing: it starts commands outside this
/// boundary. By the process, not the socket's path, which a hard link would pass.
fn agent_mark_deny() -> String {
    let mark = wsx_core::runtime::AGENT_MARK.to_string_lossy();
    format!("(deny mach-lookup (global-name \"{mark}\"))\n")
}

impl Boundary {
    /// A worker: its own copy and task folder; never the default branch's ref: wsx lands, nor
    /// the main checkout's files, index or HEAD (a `git reset --hard` there once moved them
    /// while the ref held, 2026-11-16).
    /// A child's default branch is its parent's branch; the branch the parent lands on is
    /// denied too. ref: docs/tasks.md "Parent tasks"
    pub fn worker(record: &TaskRecord, own: &Path, policy: Policy) -> Result<Self> {
        let common = copy::git_common_dir(&record.project_path)?;
        let mut branches = vec![record.default_branch.clone()];
        if let Some(parent) = record.parent {
            let parent = store::TaskDir::open(&record.project_id, parent)?.read_record()?;
            branches.push(parent.default_branch);
        }
        let mut boundary = Self::new(&record.project_path, own, policy)?;
        boundary.deny_write_prefix = branches
            .iter()
            .map(|branch| format!("refs/heads/{branch}"))
            .flat_map(|branch| [common.join(&branch), common.join("logs").join(&branch)])
            .collect();
        // ^ The main checkout's own git folder holds its HEAD and index: the common folder for
        // the primary checkout, `worktrees/<name>` for a linked one.
        let git_dir = copy::read(&record.project_path, &["rev-parse", "--absolute-git-dir"])?;
        let git_dir = real(Path::new(&git_dir));
        boundary
            .deny_write_prefix
            .extend(["HEAD", "index"].map(|name| git_dir.join(name)));
        boundary.checkout = Some(real(&record.project_path));
        boundary.own.push(real(&record.working_copy));
        Ok(boundary)
    }

    /// A unified workstream worker: its own worktree, the project's base branch denied, and the
    /// project's git common folder open only for its own commits.
    pub(crate) fn workstream(
        project_path: &Path,
        working_copy: &Path,
        base_branch: &str,
        policy: Policy,
    ) -> Result<Self> {
        let common = copy::git_common_dir(project_path)?;
        let mut boundary = Self::new(project_path, working_copy, policy)?;
        boundary.deny_write_prefix = [
            common.join(format!("refs/heads/{base_branch}")),
            common.join(format!("logs/refs/heads/{base_branch}")),
        ]
        .into_iter()
        .collect();
        let git_dir = copy::read(project_path, &["rev-parse", "--absolute-git-dir"])?;
        let git_dir = real(Path::new(&git_dir));
        boundary
            .deny_write_prefix
            .extend(["HEAD", "index"].map(|name| git_dir.join(name)));
        boundary.checkout = Some(real(project_path));
        boundary.own.push(real(working_copy));
        Ok(boundary)
    }

    /// A review job: the worker's boundary, but the task's working copy is read-only; it
    /// writes only its own folder. ref: docs/tasks.md "Review"
    pub fn reviewer(record: &TaskRecord, own: &Path, policy: Policy) -> Result<Self> {
        let mut boundary = Self::worker(record, own, policy)?;
        let copy = real(&record.working_copy);
        boundary.own.retain(|path| *path != copy);
        // ^ Denied, not only left out of `own`: the default profile allows a write it does not
        // deny. The worker's boundary also opens the repository's git folder for its commits; a
        // reviewer makes none.
        let common = boundary.common.clone();
        boundary.deny_write.extend([copy, common]);
        Ok(boundary)
    }

    /// A chat: its folder. The lead (`Role::Lead`) also works in the
    /// main checkout and its git folder and signals any process, as a plain session does; any
    /// other chat never writes them, and its `wsx task` commands run in its host through the
    /// broker: `land` and `wsx project commit` write main. No chat pushes: `wsx project push`
    /// does. ref: docs/tasks.md "Permissions"
    pub fn manager(main: &Path, own: &Path, policy: Policy) -> Result<Self> {
        let mut boundary = Self::new(main, own, policy)?;
        if policy.role != Role::Lead {
            let common = boundary.common.clone();
            boundary.deny_write.extend([real(main), common]);
        }
        Ok(boundary)
    }

    fn new(main: &Path, own: &Path, policy: Policy) -> Result<Self> {
        if !cfg!(target_os = "macos") {
            anyhow::bail!(
                "a task agent runs only inside wsx's macOS Seatbelt boundary; this platform has none yet"
            );
        }
        let home = dirs::home_dir().context("no home folder")?;
        let common = copy::git_common_dir(main)?;
        let secrets: Vec<PathBuf> = SECRETS.iter().map(|name| real(&home.join(name))).collect();
        let mut deny_write = secrets.clone();
        // ^ Writes only: the agent's own sign-in reads the login keychain in its process.
        deny_write.push(real(&home.join("Library/Keychains")));
        deny_write.extend(config_dirs().iter().map(|dir| real(dir)));
        deny_write.push(real(&store::state_dir()));
        // ^ wsxd runs the routines written there outside this boundary (docs/tasks.md "Routines").
        deny_write.push(real(&wsx_core::routine::store::root()));
        // ^ The main repository's hooks run, and its config applies, in the owner's own git.
        deny_write.extend([real(&common.join("hooks")), real(&common.join("config"))]);
        let deny_copies = match (main.parent(), main.file_name()) {
            (Some(parent), Some(name)) => Some((real(parent), name.to_string_lossy().into_owned())),
            _ => None,
        };
        // ^ Another volume (an external disk, a network share) is the owner's, not the
        // project's: only the folders the owner lists open again (docs/tasks.md "Permissions").
        let writable = wsx_core::config::project::owner_writable()
            .map_err(|error| anyhow::anyhow!(error))?
            .iter()
            .map(|path| real(path))
            .collect();
        let mut deny_read = secrets;
        // ^ The folders of the private chats: no other agent reads their logs, notes or files
        // (docs/tasks.md "Private chats"). One made after this launch is open until the next.
        let own_real = real(own);
        deny_read.extend(
            chats::private_dirs()
                .iter()
                .map(|dir| real(dir))
                .filter(|dir| *dir != own_real),
        );
        if policy.strict() {
            // ^ What the strict profile adds to the secrets: the owner's other credentials
            // and wsx's own config.
            deny_read.extend(STRICT_SECRETS.iter().map(|name| real(&home.join(name))));
            deny_read.push(real(&home.join("Library/Keychains")));
            deny_read.extend(config_dirs().iter().map(|dir| real(dir)));
        }
        Ok(Self {
            deny_read,
            deny_write,
            deny_write_prefix: Vec::new(),
            checkout: None,
            deny_copies,
            writable,
            own: vec![real(own)],
            skills: None,
            policy,
            common: real(&common),
            adapter_home: None,
            broker: Vec::new(),
            remote: Vec::new(),
            provider_key: None,
            credential_open: false,
            model_port: None,
            private: None,
            tmp: std::env::var_os("TMPDIR")
                .filter(|tmp| !tmp.is_empty())
                .map(|tmp| real(Path::new(&tmp))),
        })
    }

    /// The adapter's state folder: `CLAUDE_CONFIG_DIR` or `~/.claude` for `claude`,
    /// `PI_CODING_AGENT_DIR` or `~/.pi/agent` for `pi`. `claude_dir`: the profile's folder.
    pub fn adapter(mut self, adapter: &str, claude_dir: Option<&Path>) -> Self {
        let home = dirs::home_dir().unwrap_or_default();
        let env = |name: &str| {
            std::env::var_os(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        self.adapter_home = match adapter {
            "claude" => Some((
                claude_dir
                    .map(Path::to_path_buf)
                    .or_else(|| env("CLAUDE_CONFIG_DIR"))
                    .unwrap_or_else(|| home.join(".claude")),
                ".credentials.json",
            )),
            "pi" => Some((local::pi_dir(), "auth.json")),
            _ => None,
        }
        .map(|(dir, credential)| (real(&dir), credential));
        self
    }

    pub fn policy(&self) -> Policy {
        self.policy
    }

    /// The `*_API_KEY` variable a strict agent keeps: its provider's, no other.
    pub fn provider_key(&self) -> Option<&'static str> {
        self.provider_key
    }

    /// The endpoint of the agent's provider, which a strict agent reaches besides the
    /// loopback: a Pi model `provider/id`'s `baseUrl` in the adapter's `models.json` or the
    /// built-in provider's own, else `ANTHROPIC_BASE_URL` for another adapter. A provider
    /// wsx cannot name reaches nothing. ref: docs/local-model.md
    pub fn reach(mut self, adapter: &str, model: &str, env: &[(String, OsString)]) -> Self {
        let provider = (adapter == "pi")
            .then(|| wsx_core::provider::for_model("pi", model))
            .flatten();
        let known_remote = provider.filter(|provider| !provider.local);
        let url = if adapter == "pi" {
            self.adapter_home
                .as_ref()
                .and_then(|(dir, _)| local::pi_url(dir, model))
                .or_else(|| provider.map(|provider| provider.base_url.to_string()))
        } else {
            env.iter()
                .find(|(name, _)| name == "ANTHROPIC_BASE_URL")
                .map(|(_, url)| url.to_string_lossy().into_owned())
        };
        self.model_port = url
            .as_deref()
            .and_then(local::endpoint)
            .filter(|found| found.loopback)
            .map(|found| found.port);
        self.remote = url.as_deref().and_then(remote_host).into_iter().collect();
        if !self.remote.is_empty() {
            let extra = known_remote
                .into_iter()
                .flat_map(|provider| provider.extra_hosts.iter());
            self.remote.extend(extra.filter_map(|url| remote_host(url)));
        }
        self.provider_key = known_remote.map(|provider| provider.key_env);
        self.credential_open = known_remote.is_some() && !self.remote.is_empty();
        self
    }

    /// The proxy a strict agent reaches its remote provider through, started for one agent
    /// process: none for a trusted agent or a provider on this machine.
    pub fn egress(&self) -> Result<Option<Egress>> {
        if !self.policy.strict() || self.remote.is_empty() {
            return Ok(None);
        }
        let targets = self
            .remote
            .iter()
            .map(|(host, port)| Target::new(host, *port));
        let egress = Egress::start(targets.collect()).context("cannot start the egress proxy")?;
        Ok(Some(egress))
    }

    /// The owner's skills folder of the account at `claude_dir` (`claude::owner_skills`) stays
    /// readable where a strict profile hides the folder that holds it, as `~/.claude`. That
    /// path only, never where a link at it leads: whoever writes the account's folder chooses
    /// the target, and a secret there would open again. ref: docs/tasks.md "Skills"
    pub fn skills(mut self, claude_dir: Option<&Path>) -> Self {
        self.skills = super::claude::owner_skills(claude_dir)
            .and_then(|folder| Some(real(folder.parent()?).join(folder.file_name()?)));
        self
    }

    /// A private chat's agent: it writes only inside the chat's own folder (`dir`, which it
    /// has as `own`), also its sessions and `TMPDIR`; no listed volume, no
    /// adapter folder. It reaches the loopback at its model's port only, and binds nothing. So
    /// nothing it makes is where another agent reads, and no service of this Mac that forwards
    /// outside answers it. ref: docs/tasks.md "Private chats"
    pub fn private(mut self, dir: &Path) -> Self {
        self.private = Some(real(dir));
        self.writable.clear();
        self.tmp = Some(real(dir).join(PRIVATE_TMP));
        self
    }

    /// A private agent's own folders: its `TMPDIR` (also where its Pi folder is made) and
    /// where its sessions are kept, in place of the owner's Pi folder.
    pub fn private_folders(&self) -> Option<(PathBuf, PathBuf)> {
        let dir = self.private.as_ref()?;
        Some((dir.join(PRIVATE_TMP), dir.join(PRIVATE_SESSIONS)))
    }

    /// The host's broker socket, reachable from a strict profile.
    pub fn broker(mut self, socket: &Path) -> Self {
        // ^ Both spellings: Seatbelt may match the path as given or as resolved.
        self.broker = vec![socket.to_path_buf(), real(socket)];
        self.broker.dedup();
        self
    }

    /// What the agent reads not: the folders, and the adapter's credential file when a strict
    /// agent does not sign in with it. The adapter's own folder stays readable but for that file.
    fn read_denials(&self) -> (Vec<&PathBuf>, Option<PathBuf>) {
        let folders = self
            .deny_read
            .iter()
            .filter(|path| {
                self.adapter_home
                    .as_ref()
                    .is_none_or(|(dir, _)| dir != *path)
            })
            .collect();
        let credential = self
            .adapter_home
            .as_ref()
            .filter(|_| self.policy.strict() && !self.credential_open)
            .map(|(dir, credential)| dir.join(credential));
        (folders, credential)
    }

    /// The lean runner's policy for this launch: it reads where the profile lets it, writes
    /// only in the role's own folders and `TMPDIR` (the git folder is left out: git runs through
    /// bash, which the profile gates), and holds the profile's read denials as secrets, the
    /// owner's skills folder left out.
    /// `minimal`: a call without tools. ref: docs/tasks.md "Pi adapter"
    pub fn runner_file(&self, minimal: bool) -> RunnerFile {
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let (folders, credential) = self.read_denials();
        let copies = self.private.is_none().then(|| {
            let copy = format!("{}/*/{COPY_DIR}", text(&real(&store::chats_root())));
            [format!("{copy}/**"), copy]
        });
        RunnerFile {
            tools: if minimal {
                Vec::new()
            } else {
                vec!["read", "bash", "edit", "write"]
            },
            read: vec!["/".into()],
            write: self
                .own
                .iter()
                .cloned()
                .chain(self.tmp.clone())
                .map(|path| text(&path))
                .collect(),
            secrets: folders
                .into_iter()
                .flat_map(|path| secret_globs(path, self.skills.as_deref()))
                .chain(copies.into_iter().flatten())
                .chain(credential.map(|path| text(&path)))
                .collect(),
        }
    }

    /// The Seatbelt profile: allow everything, then the denials, then the role's own paths.
    // ^ Each `sandbox-exec` is its own sandbox, so `same-sandbox` keeps an agent's signals to
    // its own tree (daemonised children included) though every worker shares this text.
    // Incident 2026-11-05: one worker's `pkill -f` ended three other workers.
    pub(super) fn profile(&self) -> String {
        let mut profile = String::from("(version 1)\n(allow default)\n");
        profile += PASTEBOARD_DENY;
        profile += &agent_mark_deny();
        if self.policy.role != Role::Lead {
            profile += "(deny signal)\n(allow signal (target same-sandbox))\n";
        }
        let strict = self.policy.strict();
        let mut rule = |verb: &str, filter: String| profile += &format!("({verb} {filter})\n");
        if strict {
            // ^ Writes only where the role works; the denials below still win over these.
            rule("deny file-write*", String::new());
            rule("allow file-write*", regex(DEV_WRITE));
            if let Some(tmp) = &self.tmp {
                rule("allow file-write*", subpath(tmp));
            }
            // ^ Only a worker commits; the lead's commits run in its host.
            if self.policy.role == Role::Worker {
                rule("allow file-write*", subpath(&self.common));
            }
            if let Some((dir, _)) = self
                .adapter_home
                .as_ref()
                .filter(|_| self.private.is_none())
            {
                rule("allow file-write*", subpath(dir));
            }
        }
        // ^ Before the role's own paths, so a project on another volume keeps its copy and git
        // folder; after the strict denial, so a listed folder opens for every role.
        rule("deny file-write*", subpath(Path::new(VOLUMES)));
        for path in &self.writable {
            rule("allow file-write*", subpath(path));
        }
        // ^ The main checkout is shut and its git folder opens again, for the worker's own copy.
        if let Some(checkout) = &self.checkout {
            rule("deny file-write*", subpath(checkout));
            rule("allow file-write*", subpath(&self.common));
        }
        let (folders, credential) = self.read_denials();
        for path in folders {
            rule("deny file-read*", subpath(path));
        }
        // ^ A private chat's copy of the project, also one made after this launch; its own
        // agent reads its own.
        let copies = real(&store::chats_root());
        rule(
            "deny file-read*",
            regex(&format!("^{}/[^/]+/{COPY_DIR}(/|$)", escape(&copies))),
        );
        if let Some(dir) = &self.private {
            rule("allow file-read*", subpath(&dir.join(COPY_DIR)));
        }
        if let Some(path) = &self.skills {
            rule("allow file-read*", subpath(path));
        }
        if let Some(path) = credential {
            rule(
                "deny file-read*",
                format!("(literal \"{}\")", path.display()),
            );
        }
        for path in &self.deny_write {
            rule("deny file-write*", subpath(path));
        }
        for path in &self.deny_write_prefix {
            rule(
                "deny file-write*",
                regex(&format!("^{}(\\.lock)?$", escape(path))),
            );
        }
        if let Some((parent, name)) = &self.deny_copies {
            let (parent, name) = (escape(parent), regex_escape(name));
            rule(
                "deny file-write*",
                regex(&format!("^{parent}/{name}-t[0-9]+(/|$)")),
            );
            rule(
                "deny file-write*",
                regex(&format!("^{parent}/{name}-seed(-new-[^/]*)?(/|$)")),
            );
        }
        for path in &self.own {
            rule("allow file-write*", subpath(path));
        }
        if self.policy.role.chat() {
            // ^ No push by hand: git reaches a remote through these programs, and the owner's
            // approved `wsx project push` runs in the host.
            rule("deny process-exec", regex(MANAGER_DENIED_EXEC));
        }
        if strict {
            rule("deny network*", String::new());
            // ^ `sandbox-exec` takes only `*` or `localhost` as the host of an address, so a
            // remote provider is reached through the egress proxy, which listens on the loopback.
            // A private chat's agent has no provider but the local model: its one port.
            if self.private.is_none() {
                rule(
                    "allow network-outbound",
                    "(remote ip \"localhost:*\")".into(),
                );
                rule("allow network-inbound", "(local ip \"localhost:*\")".into());
                rule("allow network-bind", "(local ip \"localhost:*\")".into());
            } else if let Some(port) = self.model_port {
                rule(
                    "allow network-outbound",
                    format!("(remote ip \"localhost:{port}\")"),
                );
            }
            for broker in &self.broker {
                rule("allow network-outbound", unix_socket(broker));
            }
            for program in DENIED_EXEC {
                rule("deny process-exec", format!("(literal \"{program}\")"));
            }
        }
        profile
    }

    /// `program` inside the boundary; the caller adds its arguments and environment.
    /// Fails with sandbox-exec's own words when it cannot apply the profile here, so the
    /// agent start fails with the reason instead of an agent that ends at once.
    pub fn command(&self, program: &str) -> Result<Command> {
        let profile = self.profile();
        let tried = Command::new(SANDBOX_EXEC)
            .arg("-p")
            .arg(&profile)
            .arg("/usr/bin/true")
            .output()
            .with_context(|| format!("cannot run {SANDBOX_EXEC}"))?;
        if !tried.status.success() {
            let said = String::from_utf8_lossy(&tried.stderr).trim().to_string();
            // ^ Seatbelt does not start inside another sandbox: sandbox_apply answers EPERM.
            let hint = if said.contains("Operation not permitted") {
                "; this host runs inside another sandbox, where wsx's boundary cannot start: \
                 start wsxd outside it"
            } else {
                ""
            };
            anyhow::bail!(
                "{SANDBOX_EXEC} cannot apply the boundary ({}: {said}){hint}",
                tried.status
            );
        }
        let mut command = Command::new(SANDBOX_EXEC);
        command.arg("-p").arg(profile).arg(program);
        Ok(command)
    }
}

/// A read denial as the lean runner's globs. The runner has no exception, so a folder that
/// holds `open` names every other entry on each level down to it.
fn secret_globs(folder: &Path, open: Option<&Path>) -> Vec<String> {
    let mut at = folder.to_string_lossy().into_owned();
    let Some(open) = open.and_then(|open| open.strip_prefix(folder).ok()) else {
        return vec![format!("{at}/**"), at];
    };
    let mut globs = vec![at.clone()];
    for name in open {
        let name = name.to_string_lossy();
        globs.extend([format!("{at}/!({name})"), format!("{at}/!({name})/**")]);
        at = format!("{at}/{name}");
    }
    globs
}

/// Where wsx keeps its configuration (`folders::all_config_dirs`).
fn config_dirs() -> Vec<PathBuf> {
    wsx_core::folders::all_config_dirs()
}

/// The path as Seatbelt matches it: symlinks resolved (`/var` is `/private/var` on macOS),
/// through its nearest existing parent when it does not exist yet.
fn real(path: &Path) -> PathBuf {
    if let Ok(real) = path.canonicalize() {
        return real;
    }
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => real(parent).join(name),
        _ => path.to_path_buf(),
    }
}

fn subpath(path: &Path) -> String {
    let text = path.display().to_string();
    format!(
        "(subpath \"{}\")",
        text.replace('\\', "\\\\").replace('"', "\\\"")
    )
}

fn unix_socket(path: &Path) -> String {
    let text = path.display().to_string();
    format!(
        "(remote unix-socket (path-literal \"{}\"))",
        text.replace('\\', "\\\\").replace('"', "\\\"")
    )
}

/// The host and port a base URL names, when the host is not this machine's loopback.
fn remote_host(url: &str) -> Option<(String, u16)> {
    local::endpoint(url)
        .filter(|found| !found.loopback)
        .map(|found| (found.host, found.port))
}

fn regex(pattern: &str) -> String {
    format!("(regex #\"{pattern}\")")
}

fn escape(path: &Path) -> String {
    regex_escape(&path.display().to_string())
}

fn regex_escape(text: &str) -> String {
    let mut escaped = String::new();
    for c in text.chars() {
        if "\\.^$|?*+()[]{}\"".contains(c) {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

#[cfg(all(test, target_os = "macos"))]
mod reach_tests {
    use super::*;
    use wsx_core::task::policy::{Policy, Role, Trust};

    fn reach(model: &str) -> Boundary {
        let main = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scratch = main.join(format!("target/reach-{}", std::process::id()));
        Boundary::manager(
            &main,
            &scratch,
            Policy::of(Trust::Untrusted, Role::Worker, None),
        )
        .expect("a boundary")
        .adapter("pi", None)
        .reach("pi", model, &[])
    }

    #[test]
    fn opencode_providers_reach_opencode_ai_with_their_key() {
        for model in ["opencode-go/kimi-k3.1-pro", "opencode/qwen3-coder"] {
            let boundary = reach(model);
            assert_eq!(boundary.provider_key(), Some("OPENCODE_API_KEY"), "{model}");
            assert!(boundary.credential_open, "{model}");
            assert_eq!(boundary.model_port, None, "{model}");
            assert!(
                boundary.remote.contains(&("opencode.ai".to_string(), 443)),
                "{model}: {:?}",
                boundary.remote
            );
        }
    }

    #[test]
    fn existing_pi_providers_keep_their_endpoints_and_keys() {
        let anthropic = reach("anthropic/claude-sonnet-4-6");
        assert_eq!(anthropic.provider_key(), Some("ANTHROPIC_API_KEY"));
        assert!(anthropic.credential_open);
        assert!(anthropic
            .remote
            .contains(&("api.anthropic.com".to_string(), 443)));
        assert!(anthropic
            .remote
            .contains(&("platform.claude.com".to_string(), 443)));

        let openai = reach("openai/gpt-5.4");
        assert_eq!(openai.provider_key(), Some("OPENAI_API_KEY"));
        assert!(openai.credential_open);
        assert!(openai.remote.contains(&("api.openai.com".to_string(), 443)));
    }

    #[test]
    fn an_unknown_pi_provider_reaches_nothing_and_keeps_no_key() {
        let boundary = reach("unknown/model");
        assert_eq!(boundary.provider_key(), None);
        assert!(!boundary.credential_open);
        assert_eq!(boundary.model_port, None);
        assert!(boundary.remote.is_empty());
    }
}

#[cfg(all(test, target_os = "macos"))]
mod pasteboard_tests {
    use super::*;
    use wsx_core::task::policy::Trust;

    /// docs/secrets.md, owner choice 5: every agent profile denies the pasteboard, so `pbpaste`
    /// fails under it. Seatbelt does not nest: inside a task's boundary this runs through
    /// `wsx task check-run`.
    #[test]
    fn no_agent_reaches_the_pasteboard() {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let scratch = repository.join(format!("target/pasteboard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&scratch);
        std::fs::create_dir_all(&scratch).expect("scratch folder");
        // ^ Also when an assert fails (inside a boundary the profile does not apply).
        struct Remove<'a>(&'a Path);
        impl Drop for Remove<'_> {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(self.0);
            }
        }
        let _removed = Remove(&scratch);
        for role in [Role::Lead, Role::Chat, Role::Worker, Role::Reviewer] {
            for trust in [Trust::Trusted, Trust::Untrusted] {
                let policy = wsx_core::task::policy::Policy::of(trust, role, None);
                let profile = Boundary::manager(&repository, &scratch, policy)
                    .expect("a boundary")
                    .profile();
                assert!(profile.contains(PASTEBOARD_DENY), "{role:?} {trust:?}");
                // ^ What wsxd refuses an agent by (wsx-daemon `tests/peer_sandbox.rs`).
                assert!(profile.contains(&agent_mark_deny()), "{role:?} {trust:?}");
            }
        }
        // ^ The trusted lead's profile, the least closed one, with the pasteboard denied.
        let profile = Boundary::manager(
            &repository,
            &scratch,
            wsx_core::task::policy::Policy::of(Trust::Trusted, Role::Lead, None),
        )
        .expect("a boundary")
        .profile();
        let applied = Command::new(SANDBOX_EXEC)
            .args(["-p", &profile, "/usr/bin/true"])
            .output()
            .expect("run sandbox-exec");
        assert!(
            applied.status.success(),
            "the profile does not apply here: {applied:?}"
        );
        let pbpaste = Command::new(SANDBOX_EXEC)
            .args(["-p", &profile, "/usr/bin/pbpaste"])
            .output()
            .expect("run pbpaste");
        assert!(
            !pbpaste.status.success(),
            "pbpaste read the pasteboard: {pbpaste:?}"
        );
    }

    /// A worker must not write the seed: every new copy and every reclaimer re-clone takes its
    /// build output. ref: docs/design/parallel-copies.md
    #[test]
    fn a_worker_cannot_write_the_seed_or_a_half_made_one() {
        let main = real(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."));
        let scratch = main.join("target/seed-deny");
        let policy = wsx_core::task::policy::Policy::of(Trust::Trusted, Role::Worker, None);
        let profile = Boundary::manager(&main, &scratch, policy)
            .expect("a boundary")
            .profile();
        let parent = escape(main.parent().unwrap());
        let name = regex_escape(&main.file_name().unwrap().to_string_lossy());
        for pattern in [
            format!("^{parent}/{name}-seed(-new-[^/]*)?(/|$)"),
            format!("^{parent}/{name}-t[0-9]+(/|$)"),
        ] {
            assert!(profile.contains(&pattern), "{pattern} in {profile}");
        }
    }
}
