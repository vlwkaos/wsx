//! Which model runs a turn of a task: the one rule every reader asks (the host's launch, turn
//! record, limits and spend, and the shown agent). ref: docs/tasks.md "Workflow"

use super::TaskRecord;
use crate::model::workspace::TaskConfig;

/// The model a turn of `record` runs on. The plan turn (a task with no steps, or the step named
/// `plan`) runs on the model the task was asked for (`record.model`). A later turn runs on
/// `tasks.agent.model` when that model is one of `tasks.agent.planOnlyModels`; the setting
/// belongs to its adapter, so another adapter's task keeps its own model.
pub fn turn_model<'a>(record: &'a TaskRecord, settings: &'a TaskConfig) -> &'a str {
    let plan_turn = record
        .steps
        .get(record.step as usize)
        .is_none_or(|step| step.name == "plan");
    let moves = !plan_turn
        && record.adapter == settings.adapter
        && settings
            .plan_only_models
            .iter()
            .any(|name| is_model(&record.model, name));
    match moves {
        true => &settings.model,
        false => &record.model,
    }
}

/// Whether `model` is `name`, as an alias (`fable`) or an id (`claude-fable-5-2`, `fable-5`),
/// whatever the case.
pub fn is_model(model: &str, name: &str) -> bool {
    let model = model.to_ascii_lowercase();
    let model = model.strip_prefix("claude-").unwrap_or(&model);
    let name = name.to_ascii_lowercase();
    model
        .strip_prefix(&name)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
}
