//! `wsx project push`, `sync`, `deploy`, `release` and `deployed` (docs/tasks.md).

use crate::project::args::{DeployArgs, PushArgs};
use crate::project::{checks, hosting, project_entry};
use crate::runtime_util::print_json;
use anyhow::{bail, Context, Result};
use serde_json::json;
use std::os::unix::io::AsRawFd;
use std::path::Path;
use std::time::{Duration, Instant};
use wsx_core::config::project::load_task_config;
use wsx_core::git::ssh_agent;
use wsx_core::ops;
use wsx_core::project_ops::{self, default_ref, short_commit};
use wsx_core::project_ops::{DeployKind, DeployRecord};
use wsx_core::runtime;

/// ^ A deploy or release longer than this is killed with its process group and recorded as
/// failed, so a hung command frees `deploy.lock`. wsx's own release takes about 30 minutes.
pub(crate) const DEPLOY_TIMEOUT: Duration = Duration::from_secs(2 * 3600);

/// Readers see the run (`project_ops::running_deploy`) while this lives. A record that cannot
/// be written only hides the run, so it does not stop the deploy.
struct ShownAsRunning<'a>(&'a str);

impl<'a> ShownAsRunning<'a> {
    fn new(project_id: &'a str, kind: DeployKind, commit: &str) -> Self {
        if let Err(error) = project_ops::begin_deploy(project_id, kind, commit) {
            eprintln!("this run does not show as running: {error:#}");
        }
        Self(project_id)
    }
}

impl Drop for ShownAsRunning<'_> {
    fn drop(&mut self) {
        // ^ Nothing to do when it stays: its process is gone then, so no reader shows it.
        let _ = project_ops::end_deploy(self.0);
    }
}

/// The remote a push goes to.
pub(crate) const PUSH_REMOTE: &str = "origin";

/// Push the default branch tip, or `commit`, to origin's default branch, then move the local
/// default branch there. A fast-forward of both, unless `force`: then it may rewrite them, with
/// `--force-with-lease` on origin's tip seen when it was asked (`lease`). ref: docs/tasks.md "Push"
pub(crate) fn push(args: PushArgs, project: Option<&str>, json: bool) -> Result<()> {
    let PushArgs {
        commit,
        force,
        lease,
    } = args;
    let (commit, lease) = (commit.as_deref(), lease.as_deref());
    let (project_name, main) = project_entry(project)?;
    let project_id = wsx_core::workspace::project_id(&project_name, &main);
    let default = default_ref(&main);
    let branch = default.trim_start_matches("refs/heads/").to_string();
    let refuse = |error: anyhow::Error| anyhow::anyhow!("{error:#}; nothing was pushed");
    let _one_at_a_time = project_ops::lock_pushes(&project_id).map_err(refuse)?;
    let local = project_ops::resolve_commit(&main, &default).map_err(refuse)?;
    let target = project_ops::resolve_commit(&main, commit.unwrap_or(&local)).map_err(refuse)?;
    let remote = project_ops::remote_tip(&main, PUSH_REMOTE, &branch).map_err(refuse)?;
    let contains = |ancestor: &str, commit: &str| {
        project_ops::is_ancestor(&main, ancestor, commit).unwrap_or(false)
    };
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
        project_ops::check_move(&main, &branch, &target, "push").map_err(refuse)?;
    }
    let lease = force.then(|| remote.clone().unwrap_or_default());
    project_ops::push(&main, PUSH_REMOTE, &branch, &target, lease.as_deref()).map_err(refuse)?;
    if local_moves {
        project_ops::move_branch(&main, &branch, &local, &target, rewrite).map_err(|error| {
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
    if json {
        return print_json(&json!({
            "pushed": true,
            "remote": PUSH_REMOTE,
            "branch": branch,
            "commit": target,
            "remote_was": remote,
            "local_was": local,
            "forced": force,
            "message": message,
        }));
    }
    println!("{message}");
    Ok(())
}

/// Whether the last successful deploy or release of `kind` ran `commit`.
fn last_deployed(project_id: &str, kind: DeployKind, commit: &str) -> Result<bool> {
    Ok(project_ops::read_deploys(project_id)?
        .into_iter()
        .rev()
        .find(|record| record.kind == kind && record.exit == Some(0))
        .is_some_and(|record| record.commit == commit))
}

/// `wsx project sync`: the default branch follows origin with no approval and no `--force`.
/// ref: docs/tasks.md "Sync"
pub(crate) fn sync(project: Option<&str>, json: bool) -> Result<()> {
    let (project_name, main) = project_entry(project)?;
    let project_id = wsx_core::workspace::project_id(&project_name, &main);
    let refuse = |error: anyhow::Error| anyhow::anyhow!("{error:#}; nothing was moved");
    if project_ops::read(&main, &["remote", "get-url", PUSH_REMOTE]).is_err() {
        bail!("the project has no remote {PUSH_REMOTE}; nothing was moved");
    }
    let branch = default_ref(&main)
        .trim_start_matches("refs/heads/")
        .to_string();
    let _one_at_a_time = project_ops::lock_pushes(&project_id).map_err(refuse)?;
    let target = project_ops::fetch_tip(&main, PUSH_REMOTE, &branch).map_err(refuse)?;
    let synced = project_ops::sync(&main, &branch, &target).map_err(refuse)?;
    let message = synced.words(&branch, PUSH_REMOTE);
    if json {
        let (from, to) = match &synced {
            project_ops::Synced::Moved { from, to } => (Some(from), Some(to)),
            project_ops::Synced::Current => (None, None),
        };
        return print_json(
            &json!({ "moved": from.is_some(), "from": from, "to": to, "message": message }),
        );
    }
    println!("{message}");
    Ok(())
}

/// Run the project's deploy or release command in a temporary copy of one commit.
/// `if_new`: skip a commit that is already deployed, so the deploys that follow quick lands
/// run once for the newest one (docs/tasks.md "Deploy and release").
/// One by hand checks, takes the lock and answers at once: a detached `wsx project deploy`
/// holding the lock (`run_locked`) runs and records it, so no caller's time limit cuts a long release.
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
    } = args;
    let commit = commit.as_deref();
    let run_locked = run.run_locked;
    let by_hand = !if_new && run_locked.is_none();
    let name = project_ops::kind_name(kind);
    let (project_name, main) = project_entry(project)?;
    let answer = |value: serde_json::Value| -> Result<()> {
        if json {
            return print_json(&value);
        }
        println!("{}", value["message"].as_str().unwrap_or_default());
        Ok(())
    };
    let skip =
        |message: String| answer(json!({ "kind": kind, "skipped": true, "message": message }));
    if let Some(secs) = quiet.filter(|secs| *secs > 0) {
        let tip = project_ops::resolve_commit(&main, &default_ref(&main))?;
        std::thread::sleep(Duration::from_secs(secs));
        if project_ops::resolve_commit(&main, &default_ref(&main))? != tip {
            return skip(format!(
                "the default branch moved during the {secs} s quiet window; the land after {tip:.12} deploys"
            ));
        }
    }
    let settings =
        load_task_config(&main).map_err(|error| anyhow::anyhow!("{error}; nothing was run"))?;
    let command = match kind {
        DeployKind::Deploy => settings.deploy_command.clone(),
        DeployKind::Release => settings.release_command.clone(),
    };
    let command = command.with_context(|| {
        format!("tasks.{name}.command is not set in wsx.config.yml; nothing was run")
    })?;
    let project_id = wsx_core::workspace::project_id(&project_name, &main);
    let mut waited = false;
    let running = match run_locked {
        Some(fd) => project_ops::adopt_deploy_lock(&project_id, fd)?,
        None if by_hand => match project_ops::try_lock_deploys(&project_id)? {
            Some(lock) => lock,
            None => bail!("a deploy or release of {project_name} runs; its result arrives in `wsx project deployed`. Nothing was run"),
        },
        None => {
            waited = true;
            project_ops::lock_deploys(&project_id)?
        }
    };
    let revision = match commit {
        Some(commit) => commit.to_string(),
        None => default_ref(&main),
    };
    if if_new {
        let tip = project_ops::resolve_commit(&main, &revision)?;
        if last_deployed(&project_id, kind, &tip)? {
            let message = format!("{name} of {tip:.12}: already deployed");
            return answer(
                json!({ "kind": kind, "commit": tip, "skipped": true, "message": message }),
            );
        }
    }
    if by_hand {
        let commit = project_ops::resolve_commit(&main, &revision)?;
        let log = project_ops::follow_up_log(&project_id)?;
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
            "{name} of {commit:.12} started{}; its output goes to {}, its result to `wsx project deployed`",
            if waited { " after waiting for the deploy or release that ran" } else { "" },
            project_ops::follow_up_log_path(&project_id)?.display(),
        );
        return answer(
            json!({ "kind": kind, "commit": commit, "started": true, "message": message }),
        );
    }
    let path =
        project_ops::working_copy_path_named(&main, &format!("{name}-{}", std::process::id()))?;
    let commit = project_ops::create_detached(&main, &revision, &path)
        .map_err(|error| error.context(format!("nothing was run or recorded for this {name}")))?;
    let shown = ShownAsRunning::new(&project_id, kind, &commit);
    let started = Instant::now();
    // ^ The output's tail is kept like a check's: a failed deploy records it for the ledger.
    let (agent, no_key) = ssh_agent();
    let mut env = checks::kept_env();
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
    let removed = project_ops::remove_run(
        &main,
        &path,
        !ran.as_ref().is_ok_and(|output| output.status.success()),
    );
    let (status, mut output) = match &ran {
        Ok(output) => (Some(output.status), checks::output_text(output)),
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
    if let Ok(Some(kept)) = &removed {
        output = format!(
            "{output}\nwhat the run left in {} is kept at {}",
            path.join(project_ops::SCRATCH_DIR).display(),
            kept.display()
        );
    }
    if !output.is_empty() {
        if json {
            eprintln!("{output}");
        } else {
            println!("{output}");
        }
    }
    let exit = status.and_then(|status| status.code());
    let succeeded = status.is_some_and(|status| status.success());
    let before = project_ops::read_deploys(&project_id)?;
    let since = project_ops::previous_success(&before, kind).map(str::to_string);
    let live = match succeeded {
        true => project_ops::made_live(&project_id, &main, &before, kind, &commit),
        false => None,
    };
    let record = DeployRecord {
        kind,
        commit: commit.clone(),
        live,
        exit,
        unix_ms: wsx_core::workspace::now_unix_ms(),
        duration_ms,
        output: (!succeeded).then(|| output.clone()),
        since,
    };
    project_ops::append_deploy(&project_id, &record)?;
    drop(shown);
    removed.with_context(|| {
        format!(
            "the {name} was recorded, but its copy {} remains",
            path.display()
        )
    })?;
    let Some(status) = status else {
        bail!("tasks.{name}.command: {output}; recorded with no exit code");
    };
    let message = format!(
        "{name} of {commit:.12}: exit {}",
        exit.map_or("none".into(), |code| code.to_string())
    );
    let mut value = serde_json::to_value(&record)?;
    value["message"] = json!(message);
    answer(value)?;
    if !status.success() {
        bail!("tasks.{name}.command failed ({status}); the failure is recorded and nothing else changed");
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
    let output = file_tail(&dir.join("stdout.log"), checks::CHECK_OUTPUT_BYTES);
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
    let mut out = project_ops::deploy_status(&project_name, &main, &settings)?;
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
        let entry = &out[project_ops::kind_name(kind)];
        match entry["commit"].as_str() {
            Some(commit) => println!(
                "{:<8} {:.12}  {} commit(s) behind {default}",
                project_ops::kind_name(kind),
                commit,
                entry["behind"]
            ),
            None => println!("{:<8} none", project_ops::kind_name(kind)),
        }
    }
    Ok(())
}
