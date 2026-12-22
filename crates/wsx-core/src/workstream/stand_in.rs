//! The stand-in: while a Front's or an epic's model waits on its account (a usage limit, a
//! failed sign-in, a spent budget), the first of the owner's favorites tagged `fallback`
//! (`[[agents]]` in config-v2.toml, Settings > Models) that is not the waiting model and
//! waits on nothing answers the owner meanwhile, in a fresh call with the conversation's
//! digest and recent tail. The conversation's own session is not touched; its next turn reads
//! what the stand-in said. ref: docs/design/unified-workstreams.md "Changes while a turn runs"

use super::model::AgentSpec;
use crate::agent;
use crate::config::global::GlobalConfig;

/// The tag that makes a favorite a stand-in.
pub const FALLBACK_TAG: &str = "fallback";

/// When `account` may be tried again: its usage limit or its failed sign-in on record, the
/// later of the two.
pub fn blocked_until(account: &str, now_ms: u64) -> Option<u64> {
    agent::limited_until(account, now_ms).max(agent::sign_in_failed_until(account, now_ms))
}

/// The favorite that answers for `waiting` now, if any (`local_only`: a private conversation's,
/// which only a model on this Mac may read).
pub fn choice(waiting: &AgentSpec, now_ms: u64, local_only: bool) -> Option<AgentSpec> {
    let (config, _) = GlobalConfig::load().ok()?;
    config.agents.into_iter().find_map(|entry| {
        if !entry.tags.iter().any(|tag| tag == FALLBACK_TAG) {
            return None;
        }
        let adapter = entry.adapter?;
        let model = entry.model?;
        if !matches!(adapter.as_str(), "claude" | "pi" | "opencode")
            || (adapter == waiting.adapter && model == waiting.model)
            || (local_only && !crate::provider::is_local(&adapter, &model))
            || blocked_until(&agent::account(&adapter, &model), now_ms).is_some()
        {
            return None;
        }
        Some(AgentSpec {
            adapter,
            model,
            effort: entry.effort.unwrap_or_default(),
            level: entry.level.unwrap_or_else(super::model::default_level),
        })
    })
}
