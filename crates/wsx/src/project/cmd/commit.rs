//! `wsx project commit`: commit files of the main checkout on the default branch once the
//! project's light checks pass on that commit. The lead's one way to write main besides a
//! land: its boundary denies the checkout (docs/tasks.md "Chat host", "Permissions").

use crate::project::checks::{light, run_check, run_mark};
use crate::project::project_entry;
use crate::runtime_util::print_json;
use anyhow::{bail, Result};
use serde_json::json;
use std::time::Duration;
use wsx_core::config::project::load_task_config;
use wsx_core::model::workspace::TaskConfig;
use wsx_core::ops;
use wsx_core::project_ops;
use wsx_core::project_ops::{default_ref, short_commit};
use wsx_core::workstream::CheckResult;

pub(crate) fn commit(
    files: &[String],
    message: &str,
    project: Option<&str>,
    json: bool,
) -> Result<()> {
    let (name, main) = project_entry(project)?;
    let project_id = wsx_core::workspace::project_id(&name, &main);
    let refuse = |error: anyhow::Error| anyhow::anyhow!("{error:#}; nothing was committed");
    let default = default_ref(&main);
    let branch = default.trim_start_matches("refs/heads/");
    let (commit, tip) = project_ops::commit_files(&main, branch, files, message).map_err(refuse)?;
    let settings = load_task_config(&main).map_err(|error| refuse(anyhow::anyhow!(error)))?;
    let commands: Vec<&String> = settings.checks.iter().filter(|c| light(c)).collect();
    let checks = if commands.is_empty() {
        Vec::new()
    } else {
        check(&main, &project_id, &commit, &commands, &settings).map_err(refuse)?
    };
    if let Some(failed) = checks.iter().find(|check| check.exit != Some(0)) {
        bail!(
            "`{}` failed on the commit ({}); nothing was committed:\n{}",
            failed.command,
            failed
                .exit
                .map_or("no exit code".into(), |code| format!("exit {code}")),
            failed.output.trim_end()
        );
    }
    project_ops::take_commit(&main, branch, &tip, &commit, files)?;
    if json {
        return print_json(&json!({
            "commit": commit,
            "branch": branch,
            "files": files,
            "checks": checks.iter().map(|check| &check.command).collect::<Vec<_>>(),
        }));
    }
    let ran = match checks.len() {
        0 => "no light check is configured".to_string(),
        _ => format!(
            "{} passed",
            checks
                .iter()
                .map(|check| format!("`{}`", check.command))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    };
    println!(
        "committed {} on {branch} as {}: {ran}",
        files.join(", "),
        short_commit(&commit)
    );
    Ok(())
}

/// Run `commands` on `commit` in a scratch copy beside the main checkout, which is removed
/// after; stops at the first that fails.
fn check(
    main: &std::path::Path,
    project_id: &str,
    commit: &str,
    commands: &[&String],
    settings: &TaskConfig,
) -> Result<Vec<CheckResult>> {
    let scratch =
        project_ops::working_copy_path_named(main, &format!("commit-{}", std::process::id()))?;
    let made = project_ops::create_detached(main, commit, &scratch);
    let ran = made.map(|_| run(&scratch, project_id, commands, settings));
    if scratch.exists() {
        ops::cargo_clean(&scratch);
        project_ops::remove(main, &scratch, None)?;
    }
    ran?
}

fn run(
    scratch: &std::path::Path,
    project_id: &str,
    commands: &[&String],
    settings: &TaskConfig,
) -> Result<Vec<CheckResult>> {
    let timeout = Duration::from_secs(settings.check_timeout_secs);
    let beside = project_ops::follow_up_log_path(project_id)?;
    let mut ran = Vec::new();
    for (index, command) in commands.iter().enumerate() {
        let log = beside.with_file_name(format!("commit-check-{}.log", index + 1));
        let mark = run_mark(&format!("commit:{project_id}"));
        // ^ The same env as a task's checks: `tasks.env` over the tree's profiles'.
        let env = wsx_core::profile::task_env(scratch, &settings.profiles, settings.env.clone());
        let check = run_check(scratch, command, &env, &mark, timeout, &log);
        let failed = check.exit != Some(0);
        ran.push(check);
        if failed {
            break;
        }
    }
    Ok(ran)
}
