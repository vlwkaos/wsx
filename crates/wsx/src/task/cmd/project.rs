//! `wsx project add`: clone and register a project (docs/tasks.md "Approvals").

use crate::cli::load_config;
use crate::runtime_util::print_json;
use crate::task::args::ProjectCmd;
use crate::task::project_entry;
use anyhow::Result;
use serde_json::json;
use wsx_core::{ops, runtime};

pub(crate) fn project(action: ProjectCmd, project: Option<&str>, json: bool) -> Result<()> {
    let ProjectCmd::Add {
        path,
        clone,
        said: _,
    } = action;
    let mut config = load_config()?;
    // ^ A git URL alone is cloned beside the project this runs from (`ops::clone_place`).
    // ^ A folder never reads as a URL: `/a@b:c` would pass as scp-style `user@host:path`.
    let url_like = |text: &str| {
        !text.starts_with(['/', '~', '.']) && wsx_core::git::check_clone_url(text).is_ok()
    };
    let (path, clone) = match clone {
        None if url_like(path.trim()) => {
            // ^ A `-p` that names no project is refused, not dropped for the fallback root.
            let beside = match project {
                Some(_) => Some(project_entry(project)?.1),
                None => project_entry(None).ok().map(|(_, main)| main),
            };
            let url = path.trim().to_string();
            let place = ops::clone_place(&config, &url, beside.as_deref())?;
            (place.display().to_string(), Some(url))
        }
        clone => (path, clone),
    };
    let _folder = ops::check_add_project(&config, &path, clone.as_deref())?;
    let added = ops::add_project(&mut config, &path, clone.as_deref())?;
    // ^ The config is saved: a daemon that does not answer learns of the project from the
    // next client that synchronizes.
    let told = ops::discover_workspace(&config)
        .and_then(|found| ops::synchronize_discovery(&runtime::Client::local(), &found));
    let mut message = format!("project {} added at {}", added.name, added.path.display());
    if let Err(error) = told {
        message += &format!("; wsxd was not told: {error:#}");
    }
    if json {
        return print_json(&json!({
            "project": added.name,
            "path": added.path,
            "state": "added",
            "message": message,
        }));
    }
    println!("{message}");
    Ok(())
}
