//! `wsx chat ledger`: the bounded project state a chat reads before it acts.
//! ref: docs/tasks.md "Ledger"

use super::project_entry;
use crate::runtime_util::print_json;
use anyhow::Result;

pub(super) fn ledger(project: Option<&str>) -> Result<()> {
    let (project_name, main) = project_entry(project)?;
    let ledger = wsx_core::task::ledger::build_with_census(&project_name, &main)?;
    print_json(&wsx_core::task::ledger::for_agent(ledger))
}
