//! `wsx project routine`: the project's routines (docs/tasks.md "Routines").

use crate::cli::RoutineCmd;
use anyhow::Result;

pub(crate) fn routine_command(action: RoutineCmd) -> Result<()> {
    crate::cli::cmd_routine(action)
}
