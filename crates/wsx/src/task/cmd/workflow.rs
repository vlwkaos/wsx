//! `wsx project workflow`: show a workflow's steps and change one (docs/tasks.md "Workflow").
//! A chat's command runs in its host, outside the boundary that keeps the owner's file from it.

use super::chat::lifecycle;
use crate::runtime_util::print_json;
use crate::task::args::WorkflowCmd;
use crate::task::claude::{config_root, missing_skills, shown_prompt, stored_prompt};
use crate::task::{acting_as_chat, project_entry};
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
            let missing = missing_skills(&steps, root_of(&main)?.as_deref());
            if json {
                return print_json(&json!({"file": file, "steps": steps, "missing": missing}));
            }
            println!("{}", file.display());
            for step in &steps {
                println!("\n{}:\n{}", step.name, shown_prompt(step));
            }
            for line in missing {
                println!("\nmissing: {line}");
            }
        }
        WorkflowCmd::Step {
            name,
            prompt,
            global,
            said,
        } => {
            let main = if global && !acting_as_chat() {
                main_of(global)?
            } else {
                Some(lifecycle("project workflow step", project, said.owner_said)?.1)
            };
            // ^ A chat's command runs outside its boundary, and `show` prints what was stored: a
            // path would read it a file it may not. Its own shell opens the file for `-`.
            if acting_as_chat() && prompt.names_file() {
                anyhow::bail!(
                    "a chat gives the prompt on standard input: `--prompt-file - < <file>`; nothing was written"
                );
            }
            let root = root_of(&main)?;
            let step = WorkflowStep {
                name,
                prompt: stored_prompt(&prompt.read(MAX_PROMPT_BYTES)?, root.as_deref()),
            };
            let missing = missing_skills(std::slice::from_ref(&step), root.as_deref());
            if let Some(line) = missing.first() {
                anyhow::bail!("{line}; nothing was written");
            }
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
