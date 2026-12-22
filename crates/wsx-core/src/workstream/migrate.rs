//! One-shot automatic migration from the legacy `tasks/` and `tasks/chats/` store to the unified
//! versioned workstream store. This module is the only reader of the legacy on-disk shapes; the
//! runtime opens only the new store, and an unmigrated store is converted before serving starts.

use super::model::*;
use super::store::{
    ensure_private_dir, ensure_safe_project_id, projects_dir, schema_path, write_private_atomic,
    SCHEMA_VERSION,
};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Serialize, Deserialize)]
struct SchemaFile {
    version: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub migrated: bool,
    pub backup: Option<PathBuf>,
    pub projects: usize,
    pub tasks: usize,
    pub chats: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectPlan {
    pub project_id: String,
    pub workstreams: usize,
    pub open_items: usize,
    pub proposals: usize,
    pub pending_review: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SchemaState {
    Missing,
    Current,
    Newer,
}

/// Read-only preflight for the one-shot cutover. It reads the legacy store the same way the
/// migrator will, but writes nothing, creates no schema and leaves every host free to keep
/// running during the dry run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Plan {
    pub schema: SchemaState,
    pub schema_version: u32,
    pub legacy_exists: bool,
    pub tasks: usize,
    pub chats: usize,
    pub projects: Vec<ProjectPlan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Receipt {
    schema_version: u32,
    migrated_at_ms: u64,
    from: String,
    projects: usize,
    tasks: usize,
    chats: usize,
    backup: PathBuf,
    verified: bool,
}

/// Advisory lock held across the read/archive/commit sequence so two processes cannot migrate
/// the same state root at once. The lock file is tiny and stays beside the store.
struct MigrationLock {
    _file: fs::File,
}

impl MigrationLock {
    fn acquire(parent: &Path) -> Result<Self> {
        ensure_private_dir(parent)?;
        let path = parent.join(".workstreams.migrate.lock");
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(&path)
            .with_context(|| format!("cannot open migration lock {}", path.display()))?;
        let fd = file.as_raw_fd();
        loop {
            let rc = unsafe { libc::flock(fd, libc::LOCK_EX) };
            if rc == 0 {
                break;
            }
            let error = std::io::Error::last_os_error();
            if error.kind() == std::io::ErrorKind::Interrupted {
                continue;
            }
            return Err(error).with_context(|| format!("cannot lock {}", path.display()));
        }
        Ok(Self { _file: file })
    }
}

/// A hidden old-mode orchestration session that must be closed before the legacy store is
/// archived. It covers old task/chat/repo hosts by their reserved labels or normalized provider,
/// never ordinary owner terminals, shells or interactive agent sessions.
pub fn legacy_orchestration_session(label: &str, provider: Option<&str>) -> bool {
    if matches!(provider, Some("task" | "manager")) {
        return true;
    }
    let rest = match label.strip_prefix("task-") {
        Some(rest) => rest,
        None => return false,
    };
    if rest.starts_with("repo-") || rest == "manager" {
        return true;
    }
    let number = rest.strip_suffix("-hand").unwrap_or(rest);
    number.parse::<u32>().is_ok()
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// Require an already-migrated current store without ever touching a legacy folder. Used by
/// commands that must not silently trigger a live cutover while the old runtime may still run.
pub fn verify_current(store_root: &Path) -> Result<u32> {
    match check_schema(&schema_path(store_root))? {
        Some(version) => Ok(version),
        None => bail!(
            "workstream store {} is not migrated; run the upgrade cutover first",
            store_root.display()
        ),
    }
}

fn check_schema(schema: &Path) -> Result<Option<u32>> {
    if !schema.exists() {
        return Ok(None);
    }
    let bytes = fs::read(schema).with_context(|| format!("cannot read {}", schema.display()))?;
    let parsed: SchemaFile = serde_json::from_slice(&bytes)
        .with_context(|| format!("cannot parse {}", schema.display()))?;
    if parsed.version > SCHEMA_VERSION {
        bail!(
            "workstream store schema {} is newer than this wsx supports ({SCHEMA_VERSION})",
            parsed.version
        );
    }
    if parsed.version != SCHEMA_VERSION {
        bail!(
            "workstream store schema {} is not current ({SCHEMA_VERSION})",
            parsed.version
        );
    }
    Ok(Some(parsed.version))
}

/// Preflight a cutover without touching disk. Returns the current-schema state, or when the
/// schema is missing and a legacy store exists, counts the workstreams/proposals the migration
/// will produce. Safe to run while the old runtime is still serving.
pub fn plan(store_root: &Path, legacy_root: &Path, now: u64) -> Result<Plan> {
    let schema = schema_path(store_root);
    if let Some(version) = check_schema(&schema)? {
        return Ok(Plan {
            schema: SchemaState::Current,
            schema_version: version,
            legacy_exists: legacy_root.exists(),
            tasks: 0,
            chats: 0,
            projects: Vec::new(),
        });
    }
    if !legacy_root.exists() {
        return Ok(Plan {
            schema: SchemaState::Missing,
            schema_version: 0,
            legacy_exists: false,
            tasks: 0,
            chats: 0,
            projects: Vec::new(),
        });
    }
    let dummy = legacy_root.with_file_name("migration-dry-run");
    let (states, tasks, chats) = read_legacy(legacy_root, &dummy, now)?;
    let projects = states
        .values()
        .map(|state| ProjectPlan {
            project_id: state.project_id.clone(),
            workstreams: state.workstreams.len(),
            open_items: state.items.len(),
            proposals: state.proposals.len(),
            pending_review: state
                .proposals
                .iter()
                .filter(|proposal| proposal.state == ProposalState::PendingReview)
                .count(),
        })
        .collect();
    Ok(Plan {
        schema: SchemaState::Missing,
        schema_version: SCHEMA_VERSION,
        legacy_exists: true,
        tasks,
        chats,
        projects,
    })
}

/// Ensure `store_root` exists with the current schema. If `legacy_root` exists and the schema is
/// absent, migrate it atomically under an exclusive lock, verify the staged state by reading it
/// back, write a receipt, archive the legacy folder under a sibling `tasks.migrated-*` path and
/// commit the new store. A failure before commit leaves the legacy store untouched.
pub fn ensure(store_root: &Path, legacy_root: &Path, now: u64) -> Result<Report> {
    let schema = schema_path(store_root);
    if check_schema(&schema)?.is_some() {
        return Ok(Report {
            migrated: false,
            backup: None,
            projects: 0,
            tasks: 0,
            chats: 0,
        });
    }

    let parent = store_root
        .parent()
        .ok_or_else(|| anyhow::anyhow!("{} has no parent", store_root.display()))?;
    ensure_private_dir(parent)?;
    let _lock = MigrationLock::acquire(parent)?;
    // Another process may have migrated while this one waited for the lock.
    if check_schema(&schema)?.is_some() {
        return Ok(Report {
            migrated: false,
            backup: None,
            projects: 0,
            tasks: 0,
            chats: 0,
        });
    }

    if !legacy_root.exists() {
        create_store(store_root)?;
        return Ok(Report {
            migrated: false,
            backup: None,
            projects: 0,
            tasks: 0,
            chats: 0,
        });
    }

    if store_root.exists() {
        bail!("{} exists without a schema file", store_root.display());
    }
    let suffix = format!("{}-{}", std::process::id(), now);
    let staging = parent.join(format!(".workstreams.migrating-{suffix}"));
    let _ = fs::remove_dir_all(&staging);
    ensure_private_dir(&staging)?;
    ensure_private_dir(&projects_dir(&staging))?;

    let backup = unique_path(legacy_root, &format!("tasks.migrated-{now}"))?;
    let (states, tasks, chats) = match read_legacy(legacy_root, &backup, now) {
        Ok(value) => value,
        Err(error) => {
            let _ = fs::remove_dir_all(&staging);
            return Err(error);
        }
    };
    let projects = states.len();
    let result = (|| -> Result<()> {
        write_schema(&staging)?;
        copy_legacy_sidecars(legacy_root, &staging)?;
        for state in states.values() {
            let path = projects_dir(&staging).join(format!("{}.json", state.project_id));
            let bytes = serde_json::to_vec_pretty(state)?;
            write_private_atomic(&path, &bytes)?;
        }
        // Verify the staged store is readable before archiving the old one.
        for state in states.values() {
            let path = projects_dir(&staging).join(format!("{}.json", state.project_id));
            let bytes = fs::read(&path)?;
            let parsed: ProjectState = serde_json::from_slice(&bytes)
                .with_context(|| format!("staged state {} did not parse back", path.display()))?;
            if parsed != *state {
                bail!("staged state {} changed on read-back", path.display());
            }
        }
        let receipt = Receipt {
            schema_version: SCHEMA_VERSION,
            migrated_at_ms: now,
            from: "tasks".into(),
            projects,
            tasks,
            chats,
            backup: backup.clone(),
            verified: true,
        };
        write_private_atomic(
            &staging.join("migration.json"),
            &serde_json::to_vec_pretty(&receipt)?,
        )?;
        fs::rename(legacy_root, &backup).with_context(|| {
            format!(
                "cannot archive legacy store {} to {}",
                legacy_root.display(),
                backup.display()
            )
        })?;
        if let Err(error) = fs::rename(&staging, store_root) {
            let _ = fs::rename(&backup, legacy_root);
            let _ = fs::remove_dir_all(&staging);
            return Err(error)
                .with_context(|| format!("cannot commit migrated store {}", store_root.display()));
        }
        Ok(())
    })();
    if let Err(error) = result {
        let _ = fs::remove_dir_all(&staging);
        return Err(error);
    }
    Ok(Report {
        migrated: true,
        backup: Some(backup),
        projects,
        tasks,
        chats,
    })
}

/// Copy the non-task sidecars the surviving project tools still need into the staged unified
/// store: project memory and skill records under `data/`, and direct runtime records (deploy
/// history, approvals, stopped marker, follow-up logs) under `runtime/`. Locks and task-number
/// folders are intentionally left in the backup; the migrator never writes them forward.
fn copy_legacy_sidecars(legacy_root: &Path, staging: &Path) -> Result<()> {
    for entry in fs::read_dir(legacy_root)
        .with_context(|| format!("cannot read legacy store {}", legacy_root.display()))?
    {
        let entry = entry?;
        let project_dir = entry.path();
        if !project_dir.is_dir() {
            continue;
        }
        let Some(name) = project_dir.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if name == "chats"
            || name == "agents"
            || name == "copies"
            || name.ends_with("-slot")
            || ensure_safe_project_id(name).is_err()
        {
            continue;
        }
        for kind in ["memory", "skills"] {
            let source = project_dir.join(kind);
            if source.is_dir() {
                copy_tree(&source, &staging.join("data").join(name).join(kind))?;
            }
        }
        let runtime = staging.join("runtime").join(name);
        for item in fs::read_dir(&project_dir)
            .with_context(|| format!("cannot read {}", project_dir.display()))?
        {
            let item = item?;
            let path = item.path();
            if !item.file_type()?.is_file() {
                continue;
            }
            let Some(file) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if file.ends_with(".lock") || file.starts_with('.') {
                continue;
            }
            ensure_private_dir(&runtime)?;
            let target = runtime.join(file);
            fs::copy(&path, &target).with_context(|| format!("cannot copy {}", path.display()))?;
            let _ = fs::set_permissions(&target, fs::Permissions::from_mode(0o600));
        }
    }
    Ok(())
}

fn copy_tree(source: &Path, target: &Path) -> Result<()> {
    ensure_private_dir(target)?;
    for entry in
        fs::read_dir(source).with_context(|| format!("cannot read {}", source.display()))?
    {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        let to = target.join(&name);
        if entry.file_type()?.is_dir() {
            copy_tree(&path, &to)?;
        } else if entry.file_type()?.is_file() {
            fs::copy(&path, &to).with_context(|| format!("cannot copy {}", path.display()))?;
            let _ = fs::set_permissions(&to, fs::Permissions::from_mode(0o600));
        }
    }
    Ok(())
}

fn write_schema(root: &Path) -> Result<()> {
    ensure_private_dir(root)?;
    let bytes = serde_json::to_vec_pretty(&SchemaFile {
        version: SCHEMA_VERSION,
    })?;
    write_private_atomic(&schema_path(root), &bytes)
}

fn create_store(root: &Path) -> Result<()> {
    ensure_private_dir(root)?;
    ensure_private_dir(&projects_dir(root))?;
    write_schema(root)
}

fn unique_path(path: &Path, sibling_name: &str) -> Result<PathBuf> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("{} has no parent", path.display()))?;
    let mut candidate = parent.join(sibling_name);
    let mut n = 1;
    while candidate.exists() {
        candidate = parent.join(format!("{sibling_name}-{n}"));
        n += 1;
    }
    Ok(candidate)
}

fn read_legacy(
    legacy_root: &Path,
    backup: &Path,
    now: u64,
) -> Result<(BTreeMap<String, ProjectState>, usize, usize)> {
    let mut states: BTreeMap<String, ProjectState> = BTreeMap::new();
    let mut task_count = 0usize;
    let mut chat_count = 0usize;

    for project_entry in fs::read_dir(legacy_root)
        .with_context(|| format!("cannot read legacy store {}", legacy_root.display()))?
    {
        let project_entry = project_entry?;
        let project_dir = project_entry.path();
        if !project_dir.is_dir() {
            continue;
        }
        let Some(dir_name) = project_dir.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if dir_name == "chats" {
            continue;
        }
        ensure_safe_project_id(dir_name)?;
        let mut task_dirs = Vec::new();
        for entry in fs::read_dir(&project_dir)
            .with_context(|| format!("cannot read {}", project_dir.display()))?
        {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() && path.join("task.json").is_file() {
                task_dirs.push(path);
            }
        }
        task_dirs.sort();
        for task_dir in task_dirs {
            let state = states
                .entry(dir_name.to_string())
                .or_insert_with(|| ProjectState::new(dir_name.to_string(), dir_name.to_string()));
            migrate_task(state, dir_name, &task_dir, now)?;
            task_count += 1;
        }
    }

    let chats_root = legacy_root.join("chats");
    if chats_root.is_dir() {
        let mut chat_dirs = Vec::new();
        for entry in fs::read_dir(&chats_root)
            .with_context(|| format!("cannot read {}", chats_root.display()))?
        {
            let entry = entry?;
            let path = entry.path();
            if path.is_dir() && path.join("chat.json").is_file() {
                chat_dirs.push(path);
            }
        }
        chat_dirs.sort();
        for chat_dir in chat_dirs {
            if migrate_chat(&mut states, &chat_dir, now)? {
                chat_count += 1;
            }
        }
    }

    for state in states.values_mut() {
        state.migration = Some(MigrationInfo {
            from: "tasks".into(),
            at_ms: now,
            backup: Some(backup.to_path_buf()),
            tasks: task_count,
            chats: chat_count,
        });
    }
    Ok((states, task_count, chat_count))
}

fn read_json(path: &Path) -> Option<serde_json::Value> {
    let metadata = fs::metadata(path).ok()?;
    if metadata.len() > 16 * 1024 * 1024 {
        return None;
    }
    let bytes = fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn string_field(value: &serde_json::Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

fn string_array(value: Option<&serde_json::Value>) -> Vec<String> {
    value
        .and_then(serde_json::Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(serde_json::Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn legacy_task_prompt(task_dir: &Path) -> Option<String> {
    let bytes = fs::read(task_dir.join("log.jsonl")).ok()?;
    let start = bytes.len().saturating_sub(2 * 1024 * 1024);
    let text = String::from_utf8_lossy(&bytes[start..]);
    let mut prompts = Vec::new();
    for line in text.lines() {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        if value.get("kind").and_then(serde_json::Value::as_str) == Some("message") {
            if let Some(body) = value.get("text").and_then(serde_json::Value::as_str) {
                if !body.trim().is_empty() {
                    prompts.push(body.trim().to_string());
                }
            }
        }
    }
    if prompts.is_empty() {
        None
    } else {
        Some(prompts.join("\n\n"))
    }
}

fn legacy_result(task_dir: &Path) -> Option<serde_json::Value> {
    read_json(&task_dir.join("result.json"))
}

fn migrate_task(
    state: &mut ProjectState,
    project_id: &str,
    task_dir: &Path,
    now: u64,
) -> Result<()> {
    let Some(task) = read_json(&task_dir.join("task.json")) else {
        return Ok(());
    };
    let old_id = task
        .get("id")
        .and_then(serde_json::Value::as_u64)
        .or_else(|| {
            task_dir
                .file_name()
                .and_then(|n| n.to_str())?
                .parse::<u64>()
                .ok()
        })
        .unwrap_or(0);
    if old_id == 0 {
        return Ok(());
    }
    let title = string_field(&task, "title").unwrap_or_else(|| format!("Task #{old_id}"));
    let adapter = string_field(&task, "adapter").unwrap_or_else(|| "claude".into());
    let model = string_field(&task, "model").unwrap_or_else(|| "opus".into());
    let effort = string_field(&task, "effort").unwrap_or_default();
    let agent = AgentSpec {
        adapter,
        model,
        effort,
        level: default_level(),
    };
    let old_state = string_field(&task, "state").unwrap_or_else(|| "failed".into());
    let created = task
        .get("created_unix_ms")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(now);
    let updated = task
        .get("updated_unix_ms")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(created);
    let branch = string_field(&task, "branch");
    let base = string_field(&task, "base");
    let worktree = string_field(&task, "working_copy").map(PathBuf::from);
    let files = string_array(task.get("files"));
    let result = legacy_result(task_dir);
    let summary = result
        .as_ref()
        .and_then(|result| result.pointer("/result/summary"))
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_string();
    let checks = result
        .as_ref()
        .and_then(|result| result.get("checks"))
        .and_then(serde_json::Value::as_array)
        .map(|checks| {
            checks
                .iter()
                .filter_map(|check| {
                    Some(CheckResult {
                        command: string_field(check, "command")?,
                        exit: check
                            .get("exit")
                            .and_then(serde_json::Value::as_i64)
                            .map(|n| n as i32),
                        timed_out: check
                            .get("timed_out")
                            .and_then(serde_json::Value::as_bool)
                            .unwrap_or(false),
                        output: string_field(check, "output").unwrap_or_default(),
                        ms: check
                            .get("ms")
                            .and_then(serde_json::Value::as_u64)
                            .unwrap_or(0),
                    })
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let memo = result
        .as_ref()
        .and_then(|result| result.pointer("/result/memo"))
        .and_then(serde_json::Value::as_str)
        .filter(|memo| !memo.trim().is_empty())
        .map(|memo| KnowledgeDelta {
            kind: "fact".into(),
            text: memo.to_string(),
            verified_by: format!("task:{project_id}#{old_id}"),
        });
    let waiting_on = task
        .pointer("/waiting/on")
        .and_then(serde_json::Value::as_str)
        .map(str::to_string);

    let ws_id = state.alloc_id();
    let proposal_states = matches!(old_state.as_str(), "ready" | "landed" | "closed" | "failed");
    let ws_state = if old_state == "waiting" && waiting_on.as_deref() == Some("owner") {
        WorkstreamState::WaitingOwner
    } else if proposal_states {
        WorkstreamState::Parked
    } else {
        WorkstreamState::Queued
    };
    state.workstreams.push(Workstream {
        id: ws_id,
        title: title.clone(),
        goal: title.clone(),
        tags: vec![format!("task-{old_id}")],
        files: files.clone(),
        privacy: Privacy::Public,
        state: ws_state,
        agent,
        required_level: default_level(),
        branch: branch.clone(),
        base: base.clone(),
        worktree,
        batches: vec![],
        proposals: vec![],
        context: ContextState::default(),
        handoff: Handoff {
            goal: title.clone(),
            files: files.clone(),
            decisions: if summary.is_empty() {
                vec![]
            } else {
                vec![summary.clone()]
            },
            ..Handoff::default()
        },
        parent: None,
        owner_companion: None,
        created_ms: created,
        updated_ms: updated,
    });
    state.next_proposal_id = state.next_proposal_id.max(old_id + 1);

    if proposal_states {
        let state_kind = match old_state.as_str() {
            "ready" => ProposalState::Ready,
            "landed" => ProposalState::Landed,
            "closed" => ProposalState::Closed,
            _ => ProposalState::Failed,
        };
        let closed = matches!(state_kind, ProposalState::Landed | ProposalState::Closed);
        let proposal = Proposal {
            id: old_id,
            workstream: ws_id,
            batch: 0,
            title: title.clone(),
            base,
            branch,
            commits: 0,
            paths: result.as_ref().map(|_| files.clone()).unwrap_or_default(),
            checks,
            evidence: vec![],
            summary,
            state: state_kind,
            required_level: default_level(),
            reviewed_level: None,
            landing_mode: LandingMode::Choose,
            pr_url: None,
            knowledge: memo.into_iter().collect(),
            created_ms: created,
            updated_ms: updated,
            closed_ms: closed.then_some(updated),
            evidence_expires_ms: closed
                .then_some(updated.saturating_add(state.settings.evidence_ttl_ms)),
            evidence_pruned: false,
            landed_commit: None,
            skills_read: vec![],
            skills_picked: vec![],
        };
        state.proposals.push(proposal);
        state
            .workstreams
            .last_mut()
            .expect("just pushed")
            .proposals
            .push(old_id);
    } else {
        let message_id = state.alloc_id();
        const MAX_OPEN_TASKS: usize = 256;
        if state
            .items
            .iter()
            .filter(|item| matches!(item.placement, ItemPlacement::Queued { .. }))
            .count()
            < MAX_OPEN_TASKS
        {
            let body = legacy_task_prompt(task_dir).unwrap_or_else(|| title.clone());
            state.messages.push(Message {
                id: message_id,
                conversation: Conversation::Workstream(ws_id),
                author: Author::Owner,
                body,
                created_ms: created,
                thread: None,
                reply_to: None,
                kind: MessageKind::Chat,
                state: MessageState::Queued,
                attachments: vec![],
                by: None,
                stand_in: false,
                from: None,
            });
            let item_id = state.alloc_id();
            if ws_state == WorkstreamState::WaitingOwner {
                state.workstreams.last_mut().expect("just pushed").state =
                    WorkstreamState::WaitingOwner;
            } else {
                state.items.push(QueueItem {
                    id: item_id,
                    message_ids: vec![message_id],
                    title: title.clone(),
                    tags: vec![format!("task-{old_id}")],
                    files,
                    pinned: false,
                    priority: 0,
                    source: ItemSource::Migrated,
                    target: Some(ws_id),
                    owner_companion: None,
                    placement: ItemPlacement::Queued { workstream: ws_id },
                    created_ms: created,
                    updated_ms: created,
                });
            }
        }
    }
    let _ = project_id;
    Ok(())
}

fn migrate_chat(
    states: &mut BTreeMap<String, ProjectState>,
    chat_dir: &Path,
    now: u64,
) -> Result<bool> {
    let Some(chat) = read_json(&chat_dir.join("chat.json")) else {
        return Ok(false);
    };
    let Some(project_id) = chat
        .get("repos")
        .and_then(serde_json::Value::as_array)
        .and_then(|repos| repos.first())
        .and_then(serde_json::Value::as_str)
        .map(str::to_string)
    else {
        return Ok(false);
    };
    if ensure_safe_project_id(&project_id).is_err() {
        return Ok(false);
    }
    let state = states
        .entry(project_id.clone())
        .or_insert_with(|| ProjectState::new(project_id.clone(), project_id.clone()));
    let chat_name = chat_dir
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("chat");
    let title = string_field(&chat, "title").unwrap_or_else(|| chat_name.to_string());
    let notice_id = state.alloc_id();
    state.messages.push(Message {
        id: notice_id,
        conversation: Conversation::Front,
        author: Author::System,
        body: format!("Migrated chat {chat_name} ({title})"),
        created_ms: now,
        thread: None,
        reply_to: None,
        kind: MessageKind::Notice,
        state: MessageState::Answered,
        attachments: vec![],
        by: None,
        stand_in: false,
        from: None,
    });
    let Ok(bytes) = fs::read(chat_dir.join("log.jsonl")) else {
        return Ok(true);
    };
    let start = bytes.len().saturating_sub(4 * 1024 * 1024);
    let text = String::from_utf8_lossy(&bytes[start..]);
    let mut imported = 0usize;
    for line in text.lines().take(2_000) {
        let Ok(entry) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        let kind = entry
            .get("kind")
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let body = entry
            .get("text")
            .and_then(serde_json::Value::as_str)
            .or_else(|| {
                entry
                    .pointer("/short/text")
                    .and_then(serde_json::Value::as_str)
            })
            .unwrap_or("");
        if body.trim().is_empty() {
            continue;
        }
        let author = match kind {
            "reply" => Author::Lead,
            "message" => {
                let from = entry
                    .get("from")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or("owner");
                if from == "owner" {
                    Author::Owner
                } else {
                    Author::Peer {
                        label: from.to_string(),
                    }
                }
            }
            _ => continue,
        };
        let at = entry
            .get("unix_ms")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(now);
        let id = state.alloc_id();
        state.messages.push(Message {
            id,
            conversation: Conversation::Front,
            author,
            body: body.to_string(),
            created_ms: at,
            thread: None,
            reply_to: None,
            kind: MessageKind::Chat,
            state: MessageState::Answered,
            attachments: vec![],
            by: None,
            stand_in: false,
            from: None,
        });
        imported += 1;
        if imported >= 500 {
            break;
        }
    }
    Ok(true)
}
