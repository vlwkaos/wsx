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
use std::process::Command;
use wsx_core::agent::{LimitSource, TurnUsage};
use wsx_core::memory::start::{self as memory_start, Start};
use wsx_core::usage::Role;
use wsx_core::workstream::{ContextWait, Conversation, WaitKind};

/// The OpenCode Zen/Go credential from the owner's `opencode` CLI login. The CLI stores an OAuth
/// device credential in its own database; `opencode auth export opencode` is the official way to
/// read it, and its access token is accepted by Pi's `opencode-go`/`opencode` provider as
/// `OPENCODE_API_KEY`. The value stays in memory for one agent launch and is never logged.
fn parse_opencode_export(bytes: &[u8]) -> Option<String> {
    let value: serde_json::Value = serde_json::from_slice(bytes).ok()?;
    let rows: Vec<&serde_json::Value> = match value {
        serde_json::Value::Array(ref items) => items.iter().collect(),
        serde_json::Value::Object(_) => vec![&value],
        _ => return None,
    };
    for row in rows {
        let Some(id) = row.get("integrationID").and_then(serde_json::Value::as_str) else {
            continue;
        };
        if id != "opencode" && id != "opencode-go" {
            continue;
        }
        if row
            .get("active")
            .and_then(serde_json::Value::as_bool)
            .is_some_and(|active| !active)
        {
            continue;
        }
        if let Some(access) = row
            .pointer("/value/access")
            .and_then(serde_json::Value::as_str)
            .filter(|access| !access.trim().is_empty())
        {
            return Some(access.to_string());
        }
    }
    None
}

fn opencode_key_from(bin: &Path) -> Option<String> {
    let output = Command::new(bin)
        // ^ A private server avoids colliding with an already-running OpenCode service when
        // XDG state points at a scratch/test location; the export still reads the same login.
        .args(["--standalone", "auth", "export", "opencode"])
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| parse_opencode_export(&output.stdout))
        .flatten()
}

pub(crate) fn opencode_bin() -> Option<PathBuf> {
    wsx_core::provider::opencode_bin()
}

/// `OPENCODE_API_KEY` from the process environment when present, else from the owner's
/// `opencode` CLI login (`opencode auth export opencode`). The OpenCode adapter also uses this
/// token as `OPENCODE_API_KEY` in its isolated per-launch database. None lets Pi report its own
/// clear missing-key error.
pub(crate) fn opencode_key() -> Option<String> {
    if let Ok(key) = std::env::var("OPENCODE_API_KEY") {
        let key = key.trim().to_string();
        if !key.is_empty() {
            return Some(key);
        }
    }
    opencode_key_from(&opencode_bin()?)
}

/// A wait that is already on record for the agent's account, checked before a turn starts.
pub(crate) fn preflight_wait(adapter: &str, model: &str, now: u64) -> Option<ContextWait> {
    let account = agent::account(adapter, model);
    let until_ms = agent::blocked_until(&account, now)?;
    let sign_in = agent::sign_in_failed_until(&account, now) == Some(until_ms);
    Some(ContextWait {
        until_ms,
        reason: match sign_in {
            true => format!("{account}: sign-in failed; retries automatically"),
            false => format!("{account}: usage limit; resumes automatically"),
        },
        kind: match sign_in {
            true => WaitKind::SignIn,
            false => WaitKind::Limit,
        },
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
        return Some(ContextWait {
            until_ms,
            reason,
            kind: WaitKind::Limit,
        });
    }
    if outcome.is_error && agent::auth_failed(&outcome.text) {
        let account = agent::account(adapter, model);
        let (until_ms, _) = agent::record_sign_in_failed(adapter, model, now);
        return Some(ContextWait {
            until_ms,
            reason: format!("{account}: sign-in failed; retries automatically"),
            kind: WaitKind::SignIn,
        });
    }
    None
}

/// Record a turn's cost: a line in its project's usage ledger (`wsx_core::usage`, the web's
/// Usage screen) and its spend on its account. Past the daily budget the returned wait holds the
/// next turn until the budget resets (midnight); the account file was already marked limited.
pub(crate) fn spend_wait(
    (project_id, conversation): (&str, Conversation),
    adapter: &str,
    model: &str,
    usage: &TurnUsage,
    now: u64,
) -> Option<ContextWait> {
    // ^ Every turn, also one that cost nothing (a local model) or reported no tokens.
    let (role, workstream, companion) = match conversation {
        Conversation::Front => (Role::Lead, None, None),
        Conversation::Companion(id) => (Role::Lead, None, Some(id)),
        Conversation::Workstream(id) => (Role::Worker, Some(id), None),
    };
    let turn = wsx_core::usage::Turn {
        at_ms: now,
        role,
        workstream,
        companion,
        adapter: adapter.to_string(),
        // ^ The model the adapter reports (`claude-opus-5-5` for `opus`); the subscription
        // comes from the configured `provider/model`, which Pi's report drops.
        model: if usage.model.is_empty() {
            model.to_string()
        } else {
            usage.model.clone()
        },
        subscription: wsx_core::provider::subscription(adapter, model),
        cost_micro_usd: usage.cost_micro_usd,
        input_tokens: usage.input_tokens,
        cache_read_tokens: usage.cache_read_tokens,
        cache_creation_tokens: usage.cache_creation_tokens,
        output_tokens: usage.output_tokens,
    };
    if let Err(error) =
        wsx_core::usage::Ledger::project(project_id).and_then(|ledger| ledger.record(&turn, now))
    {
        eprintln!("wsx: cannot record the turn's usage: {error:#}");
    }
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
        kind: WaitKind::Budget,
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

/// Copy a turn's attachments out of the web media store into the boundary-readable skills
/// tree (`<home>/skills-plugin/skills/attachments/`), preferring each entry's compact copy,
/// and return the prompt section naming them. Expired/missing hashes are named as such
/// instead of vanishing. The media index is read best-effort; a missing index falls back
/// to the `<hash>.<ext>` file name search.
pub(crate) fn stage_attachments(hashes: &[String], home: &Path) -> String {
    if hashes.is_empty() {
        return String::new();
    }
    let state = wsx_core::folders::state_dir();
    let mut media_dirs: Vec<PathBuf> = vec![state.join("media")];
    if let Ok(web) = fs::read_dir(state.join("web")) {
        for entry in web.flatten() {
            media_dirs.push(entry.path().join("media"));
        }
    }
    let dest = home
        .join("skills-plugin")
        .join("skills")
        .join("attachments");
    let mut lines = Vec::new();
    for hash in hashes {
        let mut found: Option<(PathBuf, String, String)> = None;
        for dir in &media_dirs {
            let Ok(index_text) = fs::read_to_string(dir.join("index.json")) else {
                continue;
            };
            let Ok(index) = serde_json::from_str::<serde_json::Value>(&index_text) else {
                continue;
            };
            let Some(entries) = index.as_array() else {
                continue;
            };
            let Some(entry) = entries
                .iter()
                .find(|e| e.get("hash").and_then(serde_json::Value::as_str) == Some(hash.as_str()))
            else {
                continue;
            };
            let name = entry
                .get("name")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("attachment")
                .to_string();
            let mime = entry
                .get("mime")
                .and_then(serde_json::Value::as_str)
                .unwrap_or("")
                .to_string();
            let compact_file = entry
                .pointer("/compact/files/0")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string);
            let source_name = compact_file.unwrap_or_else(|| {
                let ext = entry
                    .get("ext")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("bin");
                format!("{hash}.{ext}")
            });
            let source = dir.join(&source_name);
            if source.is_file() {
                let safe: String = name
                    .chars()
                    .map(|c| {
                        if c.is_alphanumeric() || "._-".contains(c) {
                            c
                        } else {
                            '_'
                        }
                    })
                    .collect();
                found = Some((source, format!("{hash}-{safe}"), format!("{name} ({mime})")));
                break;
            }
        }
        match found {
            Some((source, dest_name, label)) => {
                let _ = fs::create_dir_all(&dest);
                let target = dest.join(&dest_name);
                if fs::copy(&source, &target).is_ok() {
                    lines.push(format!("- attachment `{}` ({label})", target.display()));
                } else {
                    lines.push(format!("- attachment {hash} ({label}) could not be staged"));
                }
            }
            None => lines.push(format!("- attachment {hash} (expired or missing)")),
        }
    }
    format!(
        "Attachments for this turn (read them if relevant):\n{}\n",
        lines.join("\n")
    )
}

/// Prepare the owner's and project's skills in a host-owned folder readable by the agent's
/// boundary, and return the instruction sentence naming that folder. Empty when no skill exists.
pub(crate) fn prepare_skills(
    project_id: &str,
    project_name: &str,
    project_path: &Path,
    home: &Path,
) -> Result<String> {
    // ^ The `skills-plugin/` layout is the one `claude::skill_read` recognizes, so a read of a
    // SKILL.md is observed (uses counting, review proof) instead of passing unseen.
    let root = home.join("skills-plugin");
    let _ = fs::remove_dir_all(&root);
    let owner_dir = root.join("skills");
    let project_dir = root.join("project-skills");
    for dir in [&owner_dir, &project_dir] {
        fs::create_dir_all(dir)?;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    let mut owner_names = BTreeSet::new();
    let owner = claude::config_root(project_path)
        .ok()
        .and_then(|root| claude::owner_skills(root.as_deref()))
        .or_else(|| claude::owner_skills(None));
    if let Some(owner) = owner {
        copy_skill_dirs(&owner, &owner_dir, &mut owner_names);
    }
    let mut project_names = BTreeSet::new();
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
            copy_skill_dirs(&store.current_dir(), &project_dir, &mut project_names);
        }
    }
    let mut note = String::new();
    if !owner_names.is_empty() {
        note.push_str(&format!(
            "Skills are available at `{}`: read `<name>/SKILL.md` when one fits. Skills: {}. ",
            owner_dir.display(),
            owner_names.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    if !project_names.is_empty() {
        note.push_str(&format!(
            "This project's own skills are at `{}`: read `<name>/SKILL.md` when one fits. Project skills: {}. ",
            project_dir.display(),
            project_names.into_iter().collect::<Vec<_>>().join(", ")
        ));
    }
    Ok(note)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_owner_opencode_login_with_a_standalone_export() {
        use std::os::unix::fs::PermissionsExt;
        let path = std::env::temp_dir().join(format!(
            "wsx-opencode-export-{}-{}.sh",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let script = r#"#!/bin/sh
[ "$1" = "--standalone" ] && [ "$2" = "auth" ] && [ "$3" = "export" ] && [ "$4" = "opencode" ] || exit 1
printf '%s' '[{"integrationID":"opencode","active":true,"value":{"type":"oauth","access":"live-token"}}]'
"#;
        std::fs::write(&path, script).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(opencode_key_from(&path).as_deref(), Some("live-token"));
        let _ = std::fs::remove_file(path);
    }

    #[test]
    fn parses_the_active_opencode_oauth_subscription_token() {
        let export = serde_json::json!([
            {"integrationID": "claude-agent", "active": true, "value": {"type": "api-key"}},
            {"integrationID": "opencode", "active": true,
             "value": {"type": "oauth", "access": "subscription-access-token", "refresh": "r"}},
        ]);
        assert_eq!(
            parse_opencode_export(export.to_string().as_bytes()).as_deref(),
            Some("subscription-access-token")
        );
        let inactive = serde_json::json!([
            {"integrationID": "opencode", "active": false, "value": {"access": "old"}},
        ]);
        assert_eq!(parse_opencode_export(inactive.to_string().as_bytes()), None);
    }
}
