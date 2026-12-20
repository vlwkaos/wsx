//! `wsx project routine`: the project's routines (docs/tasks.md "Routines").

use crate::cli::RoutineCmd;
use crate::task::{acting_as_chat, actor, project_entry};
use anyhow::{Context, Result};
use wsx_core::task::owner;
use wsx_core::task::store;

/// `wsx project routine`: the project's routines. A role changes nothing of the project's own, and
/// the lead writes one only with the owner's word (docs/tasks.md "Chats", "Routines").
pub(crate) fn routine_command(action: RoutineCmd, owner_said: Option<u64>) -> Result<()> {
    use RoutineCmd::{Add, Delete, Edit};
    // ^ wsxd runs a routine outside the agent boundary: only the owner writes one.
    if let Add { project, .. } | Edit { project, .. } | Delete { project, .. } = &action {
        if acting_as_chat() {
            let said = crate::task::owner_said(owner_said).context(
                "the owner adds, edits and deletes routines: pass --owner-said <id> \
                 when the owner's message of this turn asks for it; nothing was run",
            )?;
            let (name, main) = project_entry(project.as_deref())?;
            owner::check_owner_said(&store::project_id(&name, &main), actor().chat(), said)?;
        }
    }
    crate::cli::cmd_routine(action)
}
