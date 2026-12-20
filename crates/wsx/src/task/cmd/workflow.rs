//! `wsx project workflow`: show a workflow's steps and change one (docs/tasks.md "Workflow").
//! A chat's command runs in its host, outside the boundary that keeps the owner's file from it.

use crate::runtime_util::print_json;
use crate::task::args::WorkflowCmd;
use crate::task::claude::{config_root, shown_prompt, stored_prompt};
use crate::task::project_entry;
use anyhow::Result;
use serde_json::json;
use std::path::PathBuf;
use wsx_core::config::workflow::{set_workflow_prompt, workflow_steps, MAX_PROMPT_BYTES};
use wsx_core::model::workspace::WorkflowStep;

pub(crate) fn workflow(action: WorkflowCmd, project: Option<&str>, json: bool) -> Result<()> {
    // ^ The owner's steps need no project; one still says whose skills folder to look in.
    let main_of = |global: bool| -> Result<Option<PathBuf>> {
        let entry = project_entry(project);
        Ok(if global { entry.ok() } else { Some(entry?) }.map(|(_, main)| main))
    };
    let root_of = |main: &Option<PathBuf>| main.as_deref().map_or(Ok(None), config_root);
    match action {
        WorkflowCmd::Show { global } => {
            let main = main_of(global)?;
            let (file, steps) =
                workflow_steps(main.as_deref().filter(|_| !global)).map_err(anyhow::Error::msg)?;
            if json {
                return print_json(&json!({"file": file, "steps": steps}));
            }
            println!("{}", file.display());
            for step in &steps {
                println!("\n{}:\n{}", step.name, shown_prompt(step));
            }
        }
        WorkflowCmd::Step {
            name,
            prompt,
            global,
            said: _,
        } => {
            let main = if global {
                main_of(global)?
            } else {
                Some(project_entry(project)?.1)
            };
            let root = root_of(&main)?;
            let step = WorkflowStep {
                name,
                prompt: stored_prompt(&prompt.read(MAX_PROMPT_BYTES)?, root.as_deref()),
            };
            let repo = main.as_deref().filter(|_| !global);
            let file =
                set_workflow_prompt(repo, &step.name, &step.prompt).map_err(anyhow::Error::msg)?;
            if json {
                return print_json(&json!({"file": file, "step": step}));
            }
            println!("changed step {} of {}", step.name, file.display());
            if repo.is_some() {
                println!("it is not committed: `wsx project commit` commits it");
            }
        }
    }
    Ok(())
}
