//! Shared lead/worker host support: account waits, usage accounting, memory start context and the
//! per-launch skills folder. Keeping this beside the adapters means both kinds of turn use the
//! same provider limits, budget, knowledge and skills contracts.

use super::agent;
use super::claude;
use super::workstream_host::TurnOutcome;
use anyhow::Result;
use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use wsx_core::agent::{LimitSource, TurnUsage};
use wsx_core::memory::start::{self as memory_start, Start};
use wsx_core::workstream::ContextWait;

/// A wait that is already on record for the agent's account, checked before a turn starts.
pub(crate) fn preflight_wait(adapter: &str, model: &str, now: u64) -> Option<ContextWait> {
    let account = agent::account(adapter, model);
    let until_ms = agent::blocked_until(&account, now)?;
    Some(ContextWait {
        until_ms,
        reason: format!("{account}: usage limit or sign-in wait; resumes automatically"),
    })
}

/// The account wait a turn ended in, if any. Usage limits and failed sign-ins are recorded on the
/// account and returned so the caller can persist a retry time instead of failing the work. A
/// missing API key is a configuration error: show it to the owner now rather than waiting six
/// hours.
pub(crate) fn turn_wait(
    adapter: &str,
    model: &str,
    outcome: &TurnOutcome,
    now: u64,
) -> Option<ContextWait> {
    if let Some(limit) = &outcome.limit {
        if outcome.text.to_ascii_lowercase().contains("no api key") {
            return None;
        }
        let account = agent::account(adapter, model);
        let now_secs = now / 1000;
        let until_ms = limit
            .resets_at
            .filter(|secs| *secs > now_secs)
            .map(|secs| secs.saturating_mul(1000))
            .unwrap_or_else(|| now.saturating_add(5 * 60_000));
        let window = limit.window.as_deref().unwrap_or("");
        let _ = wsx_core::agent::mark_limited(
            &account,
            until_ms,
            now,
            true,
            Some(LimitSource { window, model }),
        );
        let reason = match window.is_empty() {
            true => format!("{account}: usage limit; resumes automatically"),
            false => format!(
                "{account}: {} limit; resumes automatically",
                window.replace('_', " ")
            ),
        };
        return Some(ContextWait { until_ms, reason });
    }
    if outcome.is_error && agent::auth_failed(&outcome.text) {
        let account = agent::account(adapter, model);
        let (until_ms, _) = agent::record_sign_in_failed(adapter, model, now);
        return Some(ContextWait {
            until_ms,
            reason: format!("{account}: sign-in failed; retries automatically"),
        });
    }
    None
}

/// Record a turn's cost on its account. Past the daily budget the returned wait holds the next
/// turn until the budget resets (midnight); the account file was already marked limited.
pub(crate) fn spend_wait(
    adapter: &str,
    model: &str,
    usage: &TurnUsage,
    now: u64,
) -> Option<ContextWait> {
    if usage.cost_micro_usd == 0 {
        return None;
    }
    let account = agent::account(adapter, model);
    let warning = agent::note_spend(adapter, model, usage.cost_micro_usd, now);
    let limit = wsx_core::agent::account_limit(&account, now)?;
    (limit.until_ms > now).then(|| ContextWait {
        until_ms: limit.until_ms,
        reason: warning
            .unwrap_or_else(|| format!("{account}: daily budget reached; resumes automatically")),
    })
}

/// The memory start block for a fresh conversation: project rules and (for a worker) area briefs
/// that meet the workstream's files, bounded by `memory::start::BUDGET_BYTES`.
pub(crate) fn memory_context(
    project_id: &str,
    project_name: &str,
    project_path: &Path,
    files: &[String],
    with_areas: bool,
) -> Option<String> {
    if files.is_empty() {
        return None;
    }
    let store = wsx_core::memory::Store::project(project_id, project_name, project_path).ok()?;
    let areas = if with_areas {
        wsx_core::config::project::load_project_config(project_path).memory_areas
    } else {
        Vec::new()
    };
    let block = memory_start::block(
        &store.without_rules(),
        &Start {
            files,
            areas: &areas,
        },
        memory_start::BUDGET_BYTES,
    );
    (!block.trim().is_empty()).then(|| format!("Memory start set from wsx:\n{block}"))
}

pub(crate) fn runtime_home(project_id: &str, leaf: &str) -> PathBuf {
    wsx_core::workspace::project_runtime_root()
        .join(project_id)
        .join(leaf)
}

fn valid_skill_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.'))
        && !name.starts_with('.')
}

fn copy_skill_dirs(source: &Path, dest: &Path, names: &mut BTreeSet<String>) {
    let Ok(entries) = fs::read_dir(source) else {
        return;
    };
    for entry in entries.flatten().take(200) {
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !valid_skill_name(&name) {
            continue;
        }
        let file = entry.path().join("SKILL.md");
        let Ok(meta) = fs::symlink_metadata(&file) else {
            continue;
        };
        // ^ Skills are copied by content, bounded, so a link in a skills folder cannot expose a
        // file outside the allowed skills directory.
        if !meta.is_file() || meta.len() > 64 * 1024 {
            continue;
        }
        let Ok(bytes) = fs::read(&file) else {
            continue;
        };
        let target = dest.join(&name);
        if fs::create_dir_all(&target).is_err()
            || fs::write(target.join("SKILL.md"), bytes).is_err()
        {
            continue;
        }
        let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o700));
        names.insert(name);
    }
}

/// Prepare the owner's and project's skills in a host-owned folder readable by the agent's
/// boundary, and return the instruction sentence naming that folder. Empty when no skill exists.
pub(crate) fn prepare_skills(
    project_id: &str,
    project_name: &str,
    project_path: &Path,
    home: &Path,
) -> Result<String> {
    let skills_dir = home.join("skills");
    let _ = fs::remove_dir_all(&skills_dir);
    fs::create_dir_all(&skills_dir)?;
    let _ = fs::set_permissions(&skills_dir, fs::Permissions::from_mode(0o700));
    let mut names = BTreeSet::new();
    let owner = claude::config_root(project_path)
        .ok()
        .and_then(|root| claude::owner_skills(root.as_deref()))
        .or_else(|| claude::owner_skills(None));
    if let Some(owner) = owner {
        copy_skill_dirs(&owner, &skills_dir, &mut names);
    }
    let settings = crate::cli::load_config()
        .map(|config| config.skills)
        .unwrap_or_default();
    if let Ok(store) = wsx_core::skill::SkillStore::open(
        project_id,
        project_name,
        project_path,
        settings,
        super::owner_skill_names(),
    ) {
        if store.serve().is_ok() {
            copy_skill_dirs(&store.current_dir(), &skills_dir, &mut names);
        }
    }
    if names.is_empty() {
        return Ok(String::new());
    }
    let names: Vec<String> = names.into_iter().collect();
    Ok(format!(
        "Skills are available at `{}`: read `<name>/SKILL.md` when one fits. Skills: {}. ",
        skills_dir.display(),
        names.join(", ")
    ))
}
