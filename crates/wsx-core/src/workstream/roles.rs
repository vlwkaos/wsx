//! The owner's model for each job of a workstream project (`[roles]` in config-v2.toml,
//! Settings > Models): each names a favorite (`[[agents]]` entry). The Front talks with the owner
//! and routes; the planner plans a batch from the code and the project's memory; the worker does
//! it; the advisor answers a worker that is stuck; the stand-in answers the owner while a
//! conversation's own model waits on its account. ref: docs/design/unified-workstreams.md "Roles"

use super::model::{default_level, AgentSpec};
use crate::agent;
use crate::config::global::{AgentEntry, GlobalConfig};

/// A job a role names a model for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Job {
    Front,
    Planner,
    Worker,
    Advisor,
    StandIn,
}

/// When `account` may be tried again: its usage limit or its failed sign-in on record, the
/// later of the two.
pub fn blocked_until(account: &str, now_ms: u64) -> Option<u64> {
    agent::limited_until(account, now_ms).max(agent::sign_in_failed_until(account, now_ms))
}

/// The favorite's agent, when it names a headless adapter and a model.
pub fn spec(entry: &AgentEntry) -> Option<AgentSpec> {
    let adapter = entry.adapter.clone()?;
    let model = entry.model.clone()?;
    matches!(adapter.as_str(), "claude" | "pi" | "opencode").then(|| AgentSpec {
        adapter,
        model,
        effort: entry.effort.clone().unwrap_or_default(),
        level: entry.level.unwrap_or_else(default_level),
    })
}

/// The owner's favorites that a host can run, in order, by name.
pub fn favorites(config: &GlobalConfig) -> Vec<(String, AgentSpec)> {
    config
        .agents
        .iter()
        .filter_map(|entry| spec(entry).map(|agent| (entry.name.clone(), agent)))
        .collect()
}

/// The model the owner set for `job`, read now (a change in Settings applies to the next turn).
pub fn of(job: Job) -> Option<AgentSpec> {
    let (config, _) = GlobalConfig::load().ok()?;
    of_in(&config, job)
}

pub fn of_in(config: &GlobalConfig, job: Job) -> Option<AgentSpec> {
    let roles = &config.roles;
    let name = match job {
        Job::Front => roles.front.as_ref(),
        Job::Planner => roles.planner.as_ref(),
        Job::Worker => roles.worker.as_ref(),
        Job::Advisor => roles.advisor.as_ref(),
        Job::StandIn => roles.stand_in.as_ref(),
    }?;
    config
        .agents
        .iter()
        .find(|entry| &entry.name == name)
        .and_then(spec)
}

/// Whether `agent`'s account waits on a limit or a failed sign-in now.
pub fn waits(agent: &AgentSpec, now_ms: u64) -> bool {
    blocked_until(&agent::account(&agent.adapter, &agent.model), now_ms).is_some()
}

/// The stand-in that answers for `waiting` now, if any: the stand-in role's model when it is
/// another model and waits on nothing. (A Front or an epic is never private.)
pub fn stand_in(waiting: &AgentSpec, now_ms: u64) -> Option<AgentSpec> {
    let (config, _) = GlobalConfig::load().ok()?;
    stand_in_in(&config, waiting, now_ms)
}

pub fn stand_in_in(config: &GlobalConfig, waiting: &AgentSpec, now_ms: u64) -> Option<AgentSpec> {
    of_in(config, Job::StandIn).filter(|agent| {
        let same = agent.adapter == waiting.adapter && agent.model == waiting.model;
        !same && !waits(agent, now_ms)
    })
}

/// A project's first state: its Front starts on the owner's Front role when one is set.
pub fn new_project(project_id: impl Into<String>, name: impl Into<String>) -> super::ProjectState {
    let mut state = super::ProjectState::new(project_id, name);
    if let Some(front) = of(Job::Front) {
        state.settings.default_agent = front;
    }
    state
}

/// The model a new work chat of this project starts on: the project's own choice (Work lanes),
/// else the owner's worker role, else the Front's.
pub fn worker_for(state: &super::ProjectState) -> AgentSpec {
    worker_or(state, &state.settings.default_agent)
}

/// `worker_for` with another last resort (an epic's own model for its work).
pub fn worker_or(state: &super::ProjectState, otherwise: &AgentSpec) -> AgentSpec {
    state
        .settings
        .worker_agent
        .clone()
        .or_else(|| of(Job::Worker))
        .unwrap_or_else(|| otherwise.clone())
}
