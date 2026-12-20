//! Project code-side commands and shared unified workstream hosts.
//! ref: docs/design/unified-workstreams.md

mod agent;
mod args;
mod boundary;
mod checks;
mod claude;
mod cmd;
pub(crate) mod coordinator_host;
mod egress;
pub(crate) mod floor;
mod hosting;
mod pi;
#[cfg(test)]
mod stream_tests;
pub(crate) mod workstream_host;

use crate::cli::load_config;
use anyhow::{bail, Context, Result};
pub use args::{Common, ProjectGroup};
use args::{DeployArgs, ReleaseArgs};
use cmd::commit::commit;
use cmd::deploy::{deploy, deployed, push, sync};
use cmd::project::project;
use cmd::routine::routine_command;
use std::path::PathBuf;

pub(crate) use wsx_core::task::owner::acting_as_chat;
use wsx_core::task::policy::Trust;
use wsx_core::task::{store, DeployKind};

/// The names of the owner's own skills: a project skill never takes one.
pub(crate) fn owner_skill_names() -> Vec<String> {
    claude::owner_skills(None)
        .map(|skills| claude::skill_names(&skills))
        .unwrap_or_default()
}

pub fn run(command: ProjectGroup, common: Common) -> Result<()> {
    let Common { project, json } = common;
    let project = project.as_deref();
    match command {
        ProjectGroup::Commit {
            files,
            message,
            said,
        } => commit(&files, &message, said.owner_said, project, json),
        ProjectGroup::Deploy(args) => deploy(DeployKind::Deploy, args, project, json),
        ProjectGroup::Release(ReleaseArgs { commit, run, said }) => deploy(
            DeployKind::Release,
            DeployArgs {
                commit,
                if_new: false,
                quiet: None,
                run,
                said,
            },
            project,
            json,
        ),
        ProjectGroup::Push(args) => push(args, project, json),
        ProjectGroup::Sync => sync(project, json),
        ProjectGroup::Deployed => deployed(project, json),
        ProjectGroup::Stop { off } => stop_all(project, off, json),
        ProjectGroup::Manage(action) => self::project(action, project, json),
        ProjectGroup::Workflow { action } => cmd::workflow::workflow(action, project, json),
        ProjectGroup::Run { cwd, why, argv } => cmd::run::ask(project, cwd, why, argv, json),
        ProjectGroup::Routine {
            mut action,
            owner_said,
        } => {
            action.inherit(project, json);
            routine_command(action, owner_said)
        }
    }
}

/// Stop every open work item of the project, or with `--off` release the stop.
fn stop_all(project: Option<&str>, off: bool, json: bool) -> Result<()> {
    let (name, main) = project_entry(project)?;
    let project_id = store::project_id(&name, &main);
    store::set_project_stopped(&project_id, !off)?;
    let message = if off {
        format!("the stop of {name} ended")
    } else {
        format!("{name} is stopped; nothing runs until the owner's next message")
    };
    if json {
        crate::runtime_util::print_json(&serde_json::json!({
            "project": name,
            "stopped": !off,
            "message": message,
        }))?;
    } else {
        println!("{message}");
    }
    Ok(())
}

/// The registered project by name, by the current folder, or the only one.
pub(crate) fn project_entry(name: Option<&str>) -> Result<(String, PathBuf)> {
    let config = load_config()?;
    let projects = &config.projects;
    if let Some(name) = name {
        return projects
            .iter()
            .find(|project| project.name == name)
            .map(|project| (project.name.clone(), project.path.clone()))
            .with_context(|| format!("project '{name}' is not registered"));
    }
    let cwd = std::env::current_dir().ok();
    if let Some(project) = cwd.as_deref().and_then(|cwd| {
        projects
            .iter()
            .filter(|project| cwd.starts_with(&project.path))
            .max_by_key(|project| project.path.as_os_str().len())
    }) {
        return Ok((project.name.clone(), project.path.clone()));
    }
    match projects.as_slice() {
        [project] => Ok((project.name.clone(), project.path.clone())),
        [] => bail!("no projects are registered"),
        _ => bail!(
            "several projects are registered; use -p with one of: {}",
            projects
                .iter()
                .map(|project| project.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn actor() -> wsx_core::task::Actor {
    wsx_core::task::Actor::from_env()
}

/// Whether the lead's agent must ask the owner for an outward command: its configured
/// `tasks.*.approve`, or always when the agent is untrusted (`WSX_TASK_TRUST`, set by its
/// broker). ref: docs/tasks.md "Permissions"
fn asks_owner(configured: bool) -> bool {
    acting_as_chat() && (configured || Trust::from_env() == Trust::Untrusted)
}

/// `--owner-said` and `--after` of an action the lead runs: the owner's message (trusted
/// agents only) and the task whose landing the approved action waits for. `--after` is the
/// lead's and needs the message. ref: docs/tasks.md "Approvals"
fn outward_said(said: &args::OwnerSaidAfter) -> Result<(Option<u64>, Option<u32>)> {
    let owner = owner_said(said.said.owner_said);
    if said.after.is_some() && !(acting_as_chat() && owner.is_some()) {
        bail!("--after is a chat's, with --owner-said from a trusted agent; nothing was recorded");
    }
    Ok((owner, said.after))
}

/// The owner's message that approves an action; an untrusted agent has none: a model's word
/// that the owner asked is no approval.
fn owner_said(said: Option<u64>) -> Option<u64> {
    said.filter(|_| Trust::from_env() == Trust::Trusted)
}
