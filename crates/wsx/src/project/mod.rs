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
mod opencode;
mod pi;
#[cfg(test)]
mod stream_tests;
mod turn_support;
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

use wsx_core::project_ops::{self, DeployKind};

/// The names of the owner's own skills: a project skill never takes one.
/// `wsx workstream agent-guard`: the outside guard each agent's host starts (`agent::guard`).
pub(crate) fn agent_guard(host: i32, leader: i32, tree: &str) -> anyhow::Result<()> {
    agent::guard(host, leader, tree)
}

pub(crate) fn owner_skill_names() -> Vec<String> {
    claude::owner_skills(None)
        .map(|skills| claude::skill_names(&skills))
        .unwrap_or_default()
}

pub fn run(command: ProjectGroup, common: Common) -> Result<()> {
    let Common { project, json } = common;
    let project = project.as_deref();
    match command {
        ProjectGroup::Commit { files, message } => commit(&files, &message, project, json),
        ProjectGroup::Deploy(args) => deploy(DeployKind::Deploy, args, project, json),
        ProjectGroup::Release(ReleaseArgs { commit, run }) => deploy(
            DeployKind::Release,
            DeployArgs {
                commit,
                if_new: false,
                quiet: None,
                run,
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
        ProjectGroup::Routine { mut action } => {
            action.inherit(project, json);
            routine_command(action)
        }
    }
}

/// Stop every open work item of the project, or with `--off` release the stop.
fn stop_all(project: Option<&str>, off: bool, json: bool) -> Result<()> {
    let (name, main) = project_entry(project)?;
    let project_id = wsx_core::workspace::project_id(&name, &main);
    project_ops::set_project_stopped(&project_id, !off)?;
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
