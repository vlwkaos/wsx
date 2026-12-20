//! `wsx project routine`: the project's routines (docs/tasks.md "Routines").

use crate::cli::RoutineCmd;
use anyhow::Result;

pub(crate) fn routine_command(action: RoutineCmd, _owner_said: Option<u64>) -> Result<()> {
    crate::cli::cmd_routine(action)
}
