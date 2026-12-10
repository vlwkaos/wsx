//! `wsx project push`, `sync`, `deploy`, `release` and `deployed` (docs/tasks.md).

use super::approve::{after_landing, ask_covering, request_of};
use crate::runtime_util::print_json;
use crate::task::args::{DeployArgs, PushArgs};
use crate::task::{acting_as_chat, actor, project_entry};
use crate::task::{asks_owner, outward_said};
use crate::task::{host, hosting};
use anyhow::{bail, Context, Result};
use serde_json::json;
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::time::{Duration, Instant};
use wsx_core::config::project::load_task_config;
use wsx_core::git::ssh_agent;
use wsx_core::ops;
use wsx_core::runtime;
use wsx_core::task::chat_host::{ApprovalAction, ApprovalLine};
use wsx_core::task::checks::{self};
use wsx_core::task::ledger::{default_ref, deploy_status, kind_name, made_live};
use wsx_core::task::owner::{self};
use wsx_core::task::view::short_commit;
use wsx_core::task::{
    copy, now_unix_ms,
    store::{self, TaskDir},
    DeployKind, DeployRecord, RunningDeploy,
};

/// ^ A deploy or release longer than this is killed with its process group and recorded as
/// failed, so a hung command frees `deploy.lock`. wsx's own release takes about 30 minutes.
pub(crate) const DEPLOY_TIMEOUT: Duration = Duration::from_secs(2 * 3600);

/// Readers see the run (`ledger::running_deploy`) while this lives. A record that cannot be
/// written only hides the run, so it does not stop the deploy.
struct ShownAsRunning<'a>(&'a str);

impl<'a> ShownAsRunning<'a> {
    fn new(project_id: &'a str, running: &RunningDeploy) -> Self {
        if let Err(error) = store::begin_deploy(project_id, running) {
            eprintln!("this run does not show as running: {error:#}");
        }
        Self(project_id)
    }
}

impl Drop for ShownAsRunning<'_> {
    fn drop(&mut self) {
        // ^ Nothing to do when it stays: its process is gone then, so no reader shows it.
        let _ = store::end_deploy(self.0);
    }
}

/// The remote a push goes to.
pub(crate) const PUSH_REMOTE: &str = "origin";

/// Push the default branch tip, or `commit`, to origin's default branch, then move the local
/// default branch there. A fast-forward of both, unless `force`: then it may rewrite them, with
/// `--force-with-lease` on origin's tip seen when it was asked (`lease`). The lead always
/// asks the owner (or names the owner's message); its broker runs this in the chat host,
/// outside the boundary, so the owner's ssh setup applies. ref: docs/tasks.md "Push"
pub(crate) fn push(args: PushArgs, project: Option<&str>, json: bool) -> Result<()> {
    let PushArgs {
        commit,
        force,
        lease,
        said,
    } = args;
    let (commit, lease) = (commit.as_deref(), lease.as_deref());
    let (owner_said, after) = outward_said(&said)?;
    let (project_name, main) = project_entry(project)?;
    let project_id = store::project_id(&project_name, &main);
    let default = default_ref(&main);
    let branch = default.trim_start_matches("refs/heads/").to_string();
    let refuse = |error: anyhow::Error| anyhow::anyhow!("{error:#}; nothing was pushed");
    // ^ One approved push of a project at a time, and origin's tip is read under the lock: two
    // approved pushes ran together once and the older won the ref. A request waits for nothing.
    let asks = acting_as_chat() && (owner_said.is_none() || after.is_some());
    let _one_at_a_time = if asks {
        None
    } else {
        Some(store::lock_pushes(&project_id).map_err(refuse)?)
    };
    let local = copy::resolve_commit(&main, &default).map_err(refuse)?;
    let target = copy::resolve_commit(&main, commit.unwrap_or(&local)).map_err(refuse)?;
    let remote = copy::remote_tip(&main, PUSH_REMOTE, &branch).map_err(refuse)?;
    let contains =
        |ancestor: &str, commit: &str| copy::is_ancestor(&main, ancestor, commit).unwrap_or(false);
    // ^ A request leases what it saw; when origin moved since, the owner approved another state.
    if let Some(seen) = lease.filter(|seen| *seen != remote.as_deref().unwrap_or_default()) {
        bail!(
            "{PUSH_REMOTE} {branch} moved from {} to {} since the push was asked; ask again. Nothing was pushed",
            if seen.is_empty() { "none" } else { short_commit(seen) },
            remote.as_deref().map_or("none", short_commit)
        );
    }
    let remote_ff = remote.as_deref().is_none_or(|tip| contains(tip, &target));
    if let Some(tip) = remote
        .as_deref()
        .filter(|tip| !force && *tip != target && contains(&target, tip))
    {
        bail!(
            "{} is already on {PUSH_REMOTE} {branch}, which is at {}. Nothing was pushed",
            short_commit(&target),
            short_commit(tip)
        );
    }
    if !force && !remote_ff {
        bail!(
            "{} is not a fast-forward of {PUSH_REMOTE} {branch} ({}); a rewrite needs --force. Nothing was pushed",
            short_commit(&target),
            remote.as_deref().map_or("", short_commit)
        );
    }
    // ^ Local main moves to the pushed commit unless it has it already (lands since the ask).
    let local_moves = !contains(&target, &local);
    let local_ff = contains(&local, &target);
    let rewrite = local_moves && !local_ff;
    if rewrite && !force {
        bail!(
            "local {branch} ({}) is not an ancestor of {}; a rewrite needs --force. Nothing was pushed",
            short_commit(&local),
            short_commit(&target)
        );
    }
    if local_moves {
        copy::check_move(&main, &branch, &target, "push").map_err(refuse)?;
    }
    // ^ A lease that is not origin's tip was refused above, so the push leases what it saw now.
    let lease = force.then(|| remote.clone().unwrap_or_default());
    if acting_as_chat() {
        // ^ The request says what it carries: the landed tasks and the commits origin lacks.
        // ^ A push that waits for a land names no commit unless the lead did: the default
        // branch tip is read when it runs.
        let mut request = request_of(
            ApprovalAction::Push,
            None,
            if after.is_some() {
                commit
            } else {
                Some(&target)
            },
            lease.as_deref(),
        );
        request = after_landing(request, after);
        if let (ApprovalLine::Request { tasks, commits, .. }, Ok((found, count))) = (
            &mut request,
            owner::carried(&project_id, &main, remote.as_deref(), &target),
        ) {
            *tasks = found;
            *commits = Some(count);
        }
        if ask_covering(&main, &project_id, request, owner_said, json)? {
            return Ok(());
        }
    }
    // ^ A rewrite leaves open tasks on commits the new branch lacks: name them.
    let mut old_base = Vec::new();
    if rewrite {
        for id in store::task_numbers(&project_id)? {
            let Ok(record) = TaskDir::open(&project_id, id).and_then(|dir| dir.read_record())
            else {
                continue;
            };
            if !record.state.is_open() || record.default_branch != branch {
                continue;
            }
            // ^ Where its branch leaves `branch` now; the stored base of an older record may lag.
            let fork = copy::fork_point(&main, &record.branch, &branch)
                .unwrap_or_else(|_| record.base.clone());
            if !contains(&fork, &target) {
                old_base.push(id);
            }
        }
    }
    copy::push(&main, PUSH_REMOTE, &branch, &target, lease.as_deref()).map_err(refuse)?;
    if local_moves {
        copy::move_branch(&main, &branch, &local, &target, rewrite).map_err(|error| {
            anyhow::anyhow!(
                "pushed {} to {PUSH_REMOTE} {branch}, but local {branch} stayed at {}: {error:#}",
                short_commit(&target),
                short_commit(&local)
            )
        })?;
    }
    let mut message = format!(
        "pushed {branch} to {PUSH_REMOTE}: {}",
        short_commit(&target)
    );
    if let Some(was) = remote.as_deref().filter(|was| !contains(was, &target)) {
        message += &format!(" (forced over {})", short_commit(was));
    }
    if rewrite {
        message += &format!("; local {branch} was {}", short_commit(&local));
    }
    if !old_base.is_empty() {
        let tasks: Vec<String> = old_base.iter().map(|id| format!("#{id}")).collect();
        message += &format!("; open tasks on the old {branch}: {}", tasks.join(", "));
    }
    if json {
        return print_json(&json!({
            "pushed": true,
            "remote": PUSH_REMOTE,
            "branch": branch,
            "commit": target,
            "remote_was": remote,
            "local_was": local,
            "forced": force,
            "old_base_tasks": old_base,
            "message": message,
        }));
    }
    println!("{message}");
    Ok(())
}

/// `wsx task touched-scenarios`: the scenarios the default branch's change since `since` touches,
/// as `name<TAB>command` lines, read in the current folder (the deploy's copy of one commit).
/// No `since`, or one git does not know (a first deploy, a rewritten history), lists every
/// scenario with paths. ref: docs/tasks.md "Deploy and release"
pub(crate) fn touched_scenarios(since: Option<&str>) -> Result<()> {
    let here = std::env::current_dir().context("cannot read the current folder")?;
    // ^ The deployed commit's own scenario list, as its deploy command is its own.
    let config = load_task_config(&here).map_err(|error| anyhow::anyhow!(error))?;
    let touched = copy::touched_since(&here, since, "HEAD", &config)?;
    for (name, scenario) in &config.scenarios {
        if !touched.get(name).copied().unwrap_or(false) {
            continue;
        }
        // ^ One line per scenario: a tab or newline in the command would split it.
        if scenario.command.contains(['\t', '\n']) {
            bail!("tasks.scenarios.{name} has a tab or a newline; it cannot be listed");
        }
        println!("{name}\t{}", scenario.command);
    }
    Ok(())
}

/// Whether the last successful deploy or release of `kind` ran `commit`.
fn last_deployed(project_id: &str, kind: DeployKind, commit: &str) -> Result<bool> {
    Ok(store::read_deploys(project_id)?
        .into_iter()
        .rev()
        .find(|record| record.kind == kind && record.exit == Some(0))
        .is_some_and(|record| record.commit == commit))
}

/// Start the detached `deploy --if-new --quiet`, which waits for a quiet default branch, when
/// the project deploys by itself and the last deploy did not run the default branch tip.
/// `deploys.jsonl` and the branch say it is due, so a land, a chat host that starts and a
/// waiter that died (a reboot, a replaced host) all start it the same way: a deploy is late by
/// one quiet window at most, and a second waiter finds the first one's deploy done.
/// ref: docs/tasks.md "Deploy and release"
pub(crate) fn spawn_quiet_deploy(project: &str, project_id: &str, main: &Path) -> Result<()> {
    let settings = match load_task_config(main) {
        Ok(settings) if settings.deploy_auto && settings.deploy_command.is_some() => settings,
        _ => return Ok(()),
    };
    let tip = copy::resolve_commit(main, &default_ref(main))?;
    if last_deployed(project_id, DeployKind::Deploy, &tip)? {
        return Ok(());
    }
    let quiet = settings.deploy_quiet_secs.to_string();
    let args = [
        "project", "deploy", "-p", project, "--if-new", "--quiet", &quiet, "--json",
    ];
    hosting::spawn_wsx(&args, store::follow_up_log(project_id)?, None)
}

/// `wsx project sync`: the default branch follows origin when the owner asks, with no approval and
/// no `--force`, since it moves only when no commit or file is lost. ref: docs/tasks.md "Sync"
pub(crate) fn sync(project: Option<&str>, json: bool) -> Result<()> {
    let (project_name, main) = project_entry(project)?;
    let project_id = store::project_id(&project_name, &main);
    let refuse = |error: anyhow::Error| anyhow::anyhow!("{error:#}; nothing was moved");
    if copy::read(&main, &["remote", "get-url", PUSH_REMOTE]).is_err() {
        bail!("the project has no remote {PUSH_REMOTE}; nothing was moved");
    }
    let branch = default_ref(&main)
        .trim_start_matches("refs/heads/")
        .to_string();
    // ^ Under the push lock, so no approved push runs between the read and the move.
    let _one_at_a_time = store::lock_pushes(&project_id).map_err(refuse)?;
    let target = copy::fetch_tip(&main, PUSH_REMOTE, &branch).map_err(refuse)?;
    let synced = copy::sync(&main, &branch, &target).map_err(refuse)?;
    let message = synced.words(&branch, PUSH_REMOTE);
    if json {
        let (from, to) = match &synced {
            copy::Synced::Moved { from, to } => (Some(from), Some(to)),
            copy::Synced::Current => (None, None),
        };
        return print_json(
            &json!({ "moved": from.is_some(), "from": from, "to": to, "message": message }),
        );
    }
    println!("{message}");
    Ok(())
}

/// Run the project's deploy or release command in a temporary copy of one commit.
/// ^ Never from a task's working copy: what runs is always a default-branch commit.
/// `if_new`: skip a commit that is already deployed, so the deploys that follow quick lands
/// run once for the newest one (docs/tasks.md "Deploy and release").
/// One by hand checks, takes the lock and answers at once: a detached `wsx task` holding the
/// lock (`run_locked`) runs and records it, so no caller's time limit (the lead's broker)
/// cuts a long release.
pub(crate) fn deploy(
    kind: DeployKind,
    args: DeployArgs,
    project: Option<&str>,
    json: bool,
) -> Result<()> {
    let DeployArgs {
        commit,
        if_new,
        quiet,
        run,
        said,
    } = args;
    let commit = commit.as_deref();
    let run_locked = run.run_locked;
    let (owner_said, after) = outward_said(&said)?;
    // ^ The run of an approved `release --after`: the owner's message asked for it, so open To
    // check items stay on it. The lead cannot pass the flag.
    let waived = run.checks_waived && kind == DeployKind::Release && !acting_as_chat();
    let by_hand = !if_new && run_locked.is_none();
    // ^ The run of an approved request (the owner's go, now or after a land) waits for the
    // lock instead of refusing: a refused approval is spent. The lead cannot pass the flag.
    let approved = run.approved && !acting_as_chat();
    let name = kind_name(kind);
    let (project_name, main) = project_entry(project)?;
    // ^ Each answer is JSON with `--json`, else its message.
    let answer = |value: serde_json::Value| -> Result<()> {
        if json {
            return print_json(&value);
        }
        println!("{}", value["message"].as_str().unwrap_or_default());
        Ok(())
    };
    let skip =
        |message: String| answer(json!({ "kind": kind, "skipped": true, "message": message }));
    // ^ The deploy after a land waits without the lock, and before any check, so a deploy by
    // hand runs at once and what is open to check is read when the deploy starts. A land that
    // moved the default branch meanwhile started its own deploy.
    if let Some(secs) = quiet.filter(|secs| *secs > 0) {
        let tip = copy::resolve_commit(&main, &default_ref(&main))?;
        std::thread::sleep(Duration::from_secs(secs));
        if copy::resolve_commit(&main, &default_ref(&main))? != tip {
            return skip(format!(
                "the default branch moved during the {secs} s quiet window; the land after {tip:.12} deploys"
            ));
        }
    }
    let settings =
        load_task_config(&main).map_err(|error| anyhow::anyhow!("{error}; nothing was run"))?;
    let (command, public, approve, action) = match kind {
        DeployKind::Deploy => (
            settings.deploy_command.clone(),
            settings.deploy_public,
            settings.deploy_approve,
            ApprovalAction::Deploy,
        ),
        DeployKind::Release => (
            settings.release_command.clone(),
            true,
            settings.release_approve,
            ApprovalAction::Release,
        ),
    };
    let command = command.with_context(|| {
        format!("tasks.{name}.command is not set in wsx.config.yml; nothing was run")
    })?;
    let project_id = store::project_id(&project_name, &main);
    // ^ Only public output waits for what the owner has to check, and a release the owner's
    // message asked for runs: some items can be checked only on the released build.
    // ref: docs/tasks.md "Deploy and release"
    let open = checks::open_items(&project_id)?;
    let to_check = open.len();
    if public && to_check > 0 && (run_locked.is_none() || if_new) && !waived {
        match (kind, owner_said) {
            (DeployKind::Release, Some(said)) => owner::check_owner_said(&project_id, actor().chat(), said)?,
            _ => bail!(
                "{to_check} item(s) to check are open; the owner checks them first (`wsx project check`). Nothing was run"
            ),
        }
    }
    if run_locked.is_none()
        && (after.is_some() || asks_owner(approve))
        && ask_covering(
            &main,
            &project_id,
            after_landing(request_of(action, None, commit, None), after),
            owner_said,
            json,
        )?
    {
        return Ok(());
    }
    // ^ One deploy or release at a time per project: one by hand refuses while another runs,
    // and one that a land or an approval started waits here.
    let mut waited = false;
    let running = match run_locked {
        Some(fd) => store::adopt_deploy_lock(&project_id, fd)?,
        None if by_hand => match store::try_lock_deploys(&project_id)? {
            Some(lock) => lock,
            None if approved => {
                waited = true;
                store::lock_deploys(&project_id)?
            }
            None => bail!("a deploy or release of {project_name} runs; its result arrives in `wsx project deployed`. Nothing was run"),
        },
        None => store::lock_deploys(&project_id)?,
    };
    let revision = match commit {
        Some(commit) => commit.to_string(),
        None => default_ref(&main),
    };
    if if_new {
        let tip = copy::resolve_commit(&main, &revision)?;
        if last_deployed(&project_id, kind, &tip)? {
            let message = format!("{name} of {tip:.12}: already deployed");
            return answer(
                json!({ "kind": kind, "commit": tip, "skipped": true, "message": message }),
            );
        }
    }
    let check_suffix = match kind {
        _ if to_check == 0 => String::new(),
        DeployKind::Deploy => format!("; {to_check} to check on the deployed site"),
        DeployKind::Release => format!(
            "; still to check on the release: {}",
            open.iter()
                .map(|item| item.id.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    if by_hand {
        let commit = copy::resolve_commit(&main, &revision)?;
        let log = store::follow_up_log(&project_id)?;
        let fd = running.as_raw_fd().to_string();
        let args = [
            "project",
            name,
            "-p",
            &project_name,
            "--commit",
            &commit,
            "--run-locked",
            &fd,
            "--json",
        ];
        hosting::spawn_wsx(&args, log, Some(&running))?;
        let message = format!(
            "{name} of {commit:.12} started{}; its output goes to {}, its result to `wsx project deployed`{}",
            if waited { " after waiting for the deploy or release that ran" } else { "" },
            store::follow_up_log_path(&project_id)?.display(),
            check_suffix
        );
        return answer(
            json!({ "kind": kind, "commit": commit, "started": true, "message": message }),
        );
    }
    let path = copy::working_copy_path_named(&main, &format!("{name}-{}", std::process::id()))?;
    let commit = copy::create_detached(&main, &revision, &path)
        .map_err(|error| error.context(format!("nothing was run or recorded for this {name}")))?;
    let running = RunningDeploy {
        kind,
        commit: commit.clone(),
        pid: std::process::id(),
        since_unix_ms: now_unix_ms(),
    };
    let _shown = ShownAsRunning::new(&project_id, &running);
    let started = Instant::now();
    // ^ The output's tail is kept like a check's: a failed deploy records it for the ledger.
    // ^ Like wsx's own push, the command's git and ssh reach the login session's agent when
    // this host's environment has none that answers. ref: docs/tasks.md "Push"
    let (agent, no_key) = ssh_agent();
    let mut env = host::kept_env();
    env.push(("WSX_DEPLOY_COMMIT".into(), commit.clone()));
    if let Some(socket) = agent {
        env.push((
            "SSH_AUTH_SOCK".into(),
            socket.to_string_lossy().into_owned(),
        ));
    }
    let ran = run_in_wsxd(&main, &command, &path, env);
    let duration_ms = started.elapsed().as_millis() as u64;
    ops::cargo_clean(&path);
    let removed = copy::remove_run(
        &main,
        &path,
        !ran.as_ref().is_ok_and(|output| output.status.success()),
    );
    let (status, mut output) = match &ran {
        Ok(output) => (Some(output.status), host::output_text(output)),
        Err(error) if error.kind() == std::io::ErrorKind::TimedOut => (
            None,
            format!("timed out after {} s", DEPLOY_TIMEOUT.as_secs()),
        ),
        Err(error) => (None, format!("cannot run tasks.{name}.command: {error}")),
    };
    if status.is_some_and(|status| !status.success())
        && output.contains("Permission denied (publickey")
    {
        output = format!("{output}\n{no_key}");
    }
    // ^ Last, so the output's kept tail names it: paths the command printed are gone with the copy.
    if let Ok(Some(kept)) = &removed {
        output = format!(
            "{output}\nwhat the run left in {} is kept at {}",
            path.join(copy::SCRATCH_DIR).display(),
            kept.display()
        );
    }
    // ^ JSON callers parse stdout, so the command's output goes to stderr then.
    if !output.is_empty() {
        if json {
            eprintln!("{output}");
        } else {
            println!("{output}");
        }
    }
    let exit = status.and_then(|status| status.code());
    let succeeded = status.is_some_and(|status| status.success());
    let live = match succeeded {
        true => {
            let before = store::read_deploys(&project_id)?;
            made_live(&project_id, &main, &before, kind, &commit)
        }
        false => None,
    };
    let record = DeployRecord {
        kind,
        commit: commit.clone(),
        live,
        exit,
        unix_ms: now_unix_ms(),
        duration_ms,
        output: (!succeeded).then(|| output.clone()),
    };
    store::append_deploy(&project_id, &record)?;
    removed.with_context(|| {
        format!(
            "the {name} was recorded, but its copy {} remains",
            path.display()
        )
    })?;
    let Some(status) = status else {
        bail!("tasks.{name}.command: {output}; recorded with no exit code");
    };
    let mut message = format!(
        "{name} of {commit:.12}: exit {}",
        exit.map_or("none".into(), |code| code.to_string())
    );
    if status.success() {
        message.push_str(&check_suffix);
    }
    let mut value = serde_json::to_value(&record)?;
    value["message"] = json!(message);
    answer(value)?;
    if !status.success() {
        bail!("tasks.{name}.command failed ({status}); the failure is recorded and nothing else changed");
    }
    // ^ A deploy that installed wsx reaches a host only before its next turn; one hung in a turn
    // under the older wsx is replaced now. ref: docs/tasks.md "Host"
    for error in wsx_core::task::replace::sweep() {
        eprintln!("cannot replace a hung host: {error}");
    }
    Ok(())
}

/// The deploy or release command, started by wsxd with the project's secrets in its
/// environment, through a supervisor that outlives wsxd: a deploy may restart it. The answer
/// is its exit and the end of its output, redacted by the supervisor (docs/secrets.md "Who
/// gets a value"). A timeout is `TimedOut`, as a run here was.
fn run_in_wsxd(
    main: &Path,
    command: &str,
    cwd: &Path,
    env: Vec<(String, String)>,
) -> std::io::Result<std::process::Output> {
    use std::os::unix::process::ExitStatusExt;
    use wsx_core::secret::{Action, Response};
    let client = runtime::Client::local();
    runtime::ensure_available(&client)?;
    let action = Action::Run {
        project: main.to_path_buf(),
        argv: vec!["/bin/sh".into(), "-c".into(), command.into()],
        cwd: cwd.to_path_buf(),
        env,
        timeout_ms: DEPLOY_TIMEOUT.as_millis() as u64,
    };
    let (dir, pid) =
        match wsx_core::secret::request(&client, action).map_err(std::io::Error::other)? {
            Response::Started { dir, pid } => (dir, pid),
            other => {
                return Err(std::io::Error::other(format!(
                    "unexpected wsxd answer: {other:?}"
                )))
            }
        };
    let result = run_result(&dir, pid);
    let output = file_tail(&dir.join("stdout.log"), host::CHECK_OUTPUT_BYTES);
    let _ = std::fs::remove_dir_all(&dir);
    let result = result?;
    if result.spawn_failed {
        return Err(std::io::Error::other(result.final_output));
    }
    if result.timed_out {
        return Err(std::io::ErrorKind::TimedOut.into());
    }
    Ok(std::process::Output {
        // ^ A command a signal ended has no code, as when it ran here (SIGKILL's wait status).
        status: std::process::ExitStatus::from_raw(result.exit_code.map_or(9, |code| code << 8)),
        stdout: output,
        stderr: Vec::new(),
    })
}

/// The run's `result.json` once its supervisor `pid` writes it; an error when the supervisor
/// ended without one, or ran well past the deploy's time.
fn run_result(dir: &Path, pid: u32) -> std::io::Result<wsx_core::routine::RunResult> {
    let deadline = Instant::now() + DEPLOY_TIMEOUT + Duration::from_secs(60);
    loop {
        if let Some(result) = wsx_core::routine::read_result(dir) {
            return Ok(result);
        }
        // ^ kill(pid, 0): EPERM is a process too; only ESRCH means it is gone.
        let alive = unsafe { libc::kill(pid as i32, 0) } == 0
            || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM);
        if !alive {
            return wsx_core::routine::read_result(dir).ok_or_else(|| {
                std::io::Error::other(format!(
                    "its supervisor (pid {pid}) ended without a result in {}",
                    dir.display()
                ))
            });
        }
        if Instant::now() >= deadline {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The last `keep` bytes of the file at `path`; none when it cannot be read.
fn file_tail(path: &Path, keep: usize) -> Vec<u8> {
    let bytes = std::fs::read(path).unwrap_or_default();
    bytes[bytes.len().saturating_sub(keep)..].to_vec()
}

/// The last successful deploy and release and how many default-branch commits each lacks.
pub(crate) fn deployed(project: Option<&str>, json: bool) -> Result<()> {
    let (project_name, main) = project_entry(project)?;
    let settings = load_task_config(&main).map_err(|error| anyhow::anyhow!(error))?;
    let mut out = deploy_status(&project_name, &main, &settings)?;
    let default = out["default_branch"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    out["project"] = json!(project_name);
    if json {
        return print_json(&out);
    }
    if let Some(commit) = out["running"]["commit"].as_str() {
        println!(
            "running  {commit:.12}  a {} now",
            out["running"]["kind"].as_str().unwrap_or_default()
        );
    }
    for kind in [DeployKind::Deploy, DeployKind::Release] {
        let entry = &out[kind_name(kind)];
        match entry["commit"].as_str() {
            Some(commit) => println!(
                "{:<8} {:.12}  {} commit(s) behind {default}",
                kind_name(kind),
                commit,
                entry["behind"]
            ),
            None => println!("{:<8} none", kind_name(kind)),
        }
    }
    Ok(())
}
