//! Versioned store for unified workstream projects.
//!
//! `$state/workstreams/schema.json` holds the schema version; each project's state is one
//! atomically-replaced owner-only JSON file. There is no runtime reader for the old task/chat
//! store: the one-shot migrator in `migrate` converts it before the first open.

use super::migrate;
use super::model::ProjectState;
use anyhow::{bail, Context, Result};
use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

pub const SCHEMA_VERSION: u32 = 1;
pub const STORE_DIR: &str = "workstreams";
const LEGACY_DIR: &str = "tasks";
const SCHEMA_FILE: &str = "schema.json";
const PROJECTS_DIR: &str = "projects";

/// A held project write lock (`Store::lock`).
pub struct StateLock(#[allow(dead_code)] fs::File);

/// A held turn lease (`Store::try_lease`); its file goes when it is dropped, so the folder holds
/// only the turns that run.
pub struct Lease {
    #[allow(dead_code)]
    file: fs::File,
    path: PathBuf,
}

impl Drop for Lease {
    fn drop(&mut self) {
        // ^ Unlinked while still locked: a host that opened it meanwhile finds it held and
        // leaves; the next one makes a new file.
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Store {
    state_root: PathBuf,
}

impl Store {
    /// Open the store under an explicit state root (`state_dir` in production, a temp folder in
    /// tests). When the schema is missing, an existing legacy `tasks` folder is migrated first.
    pub fn at(state_root: impl Into<PathBuf>) -> Result<Self> {
        Self::cutover(state_root, migrate::now_ms()).map(|(store, _)| store)
    }

    /// The cutover entry point: ensure the current schema exists, running the locked, verified
    /// one-shot migration when a legacy store is present, and return its report.
    pub fn cutover(state_root: impl Into<PathBuf>, now_ms: u64) -> Result<(Self, migrate::Report)> {
        let state_root = state_root.into();
        let store = Self { state_root };
        let report = migrate::ensure(&store.store_root(), &store.legacy_root(), now_ms)?;
        Ok((store, report))
    }

    pub fn default_location() -> Result<Self> {
        Self::at(crate::folders::state_dir())
    }

    /// Read-only preflight of the one-shot cutover; never writes, locks or migrates.
    pub fn plan(state_root: impl Into<PathBuf>, now_ms: u64) -> Result<migrate::Plan> {
        let state_root = state_root.into();
        let store = Self { state_root };
        migrate::plan(&store.store_root(), &store.legacy_root(), now_ms)
    }

    /// Open an already-migrated store. Unlike `at`, this refuses a missing schema and never
    /// reads a legacy folder; use it before the cutover has been committed.
    pub fn open_existing(state_root: impl Into<PathBuf>) -> Result<Self> {
        let state_root = state_root.into();
        let store = Self { state_root };
        migrate::verify_current(&store.store_root())?;
        Ok(store)
    }

    pub fn state_root(&self) -> &Path {
        &self.state_root
    }

    pub fn store_root(&self) -> PathBuf {
        self.state_root.join(STORE_DIR)
    }

    pub fn legacy_root(&self) -> PathBuf {
        self.state_root.join(LEGACY_DIR)
    }

    fn projects_root(&self) -> PathBuf {
        self.store_root().join(PROJECTS_DIR)
    }

    pub fn project_path(&self, project_id: &str) -> Result<PathBuf> {
        ensure_safe_project_id(project_id)?;
        Ok(self.projects_root().join(format!("{project_id}.json")))
    }

    pub fn load(&self, project_id: &str) -> Result<Option<ProjectState>> {
        let path = self.project_path(project_id)?;
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(error).with_context(|| format!("cannot read {}", path.display()))
            }
        };
        let state: ProjectState = serde_json::from_slice(&bytes)
            .with_context(|| format!("cannot parse {}", path.display()))?;
        if state.project_id != project_id {
            bail!("{} names another project", path.display());
        }
        Ok(Some(state))
    }

    /// The project's write lock: every load that ends in a save holds it from the load to the
    /// save, so the web server, the Front's host and each work chat's host (separate processes
    /// that run at once) never write back a state another one changed meanwhile. Held only
    /// around short edits, never across an agent turn. Released when dropped.
    pub fn lock(&self, project_id: &str) -> Result<StateLock> {
        ensure_safe_project_id(project_id)?;
        let projects = self.projects_root();
        ensure_private_dir(&projects)?;
        let path = projects.join(format!(".{project_id}.lock"));
        let file = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .mode(0o600)
            .custom_flags(libc::O_NOFOLLOW)
            .open(&path)
            .with_context(|| format!("cannot open {}", path.display()))?;
        crate::fs_util::flock(std::os::fd::AsRawFd::as_raw_fd(&file), false)
            .with_context(|| format!("cannot lock {}", path.display()))?;
        Ok(StateLock(file))
    }

    /// A turn's lease: `name` (`front`, `epic-3`, `batch-12`) is held by one host process for
    /// the whole turn, so a second host for the same conversation or batch (a runner restarted
    /// while its children run, a CLI `run` beside the web's) sees it taken and does nothing.
    /// None: another process holds it. The file holds the holder's pid (`lease_holders`) and
    /// goes when the lease is dropped.
    pub fn try_lease(&self, project_id: &str, name: &str) -> Result<Option<Lease>> {
        let path = self.lease_path(project_id, name)?;
        let Some(mut file) = crate::fs_util::try_lock_file(&path)
            .with_context(|| format!("cannot lock {}", path.display()))?
        else {
            return Ok(None);
        };
        let _ = file.set_len(0);
        let _ = write!(file, "{}", std::process::id());
        Ok(Some(Lease { file, path }))
    }

    /// Whether another process holds the lease `name` now.
    pub fn lease_held(&self, project_id: &str, name: &str) -> bool {
        match self.lease_path(project_id, name) {
            Ok(path) if path.exists() => {
                matches!(crate::fs_util::try_lock_file(&path), Ok(None))
            }
            _ => false,
        }
    }

    /// The pids of the processes that hold one of the project's leases now: the hosts of its
    /// running turns, whoever started them.
    pub fn lease_holders(&self, project_id: &str) -> Vec<libc::pid_t> {
        let Ok(folder) = self.lease_path(project_id, "x").map(|p| p.with_file_name("")) else {
            return Vec::new();
        };
        let Ok(entries) = fs::read_dir(&folder) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| {
                let path = entry.path();
                if !matches!(crate::fs_util::try_lock_file(&path), Ok(None)) {
                    return None;
                }
                fs::read_to_string(&path).ok()?.trim().parse().ok()
            })
            .collect()
    }

    fn lease_path(&self, project_id: &str, name: &str) -> Result<PathBuf> {
        ensure_safe_project_id(project_id)?;
        let folder = self.store_root().join("leases").join(project_id);
        ensure_private_dir(&folder)?;
        Ok(folder.join(format!("{name}.lease")))
    }

    /// Load, change and save one existing project under its lock (`lock`).
    pub fn update<R>(
        &self,
        project_id: &str,
        now_ms: u64,
        change: impl FnOnce(&mut ProjectState) -> Result<R>,
    ) -> Result<R> {
        let _lock = self.lock(project_id)?;
        let mut state = self
            .load(project_id)?
            .with_context(|| format!("no workstream state for {project_id}"))?;
        let out = change(&mut state)?;
        self.save(&mut state, now_ms)?;
        Ok(out)
    }

    /// Save one project after applying its bounded retention cleanup.
    pub fn save(&self, state: &mut ProjectState, now_ms: u64) -> Result<()> {
        ensure_safe_project_id(&state.project_id)?;
        state.maintain(now_ms);
        let projects = self.projects_root();
        ensure_private_dir(&projects)?;
        let path = self.project_path(&state.project_id)?;
        let bytes = serde_json::to_vec_pretty(state).context("cannot serialize project state")?;
        write_private_atomic(&path, &bytes)
    }

    pub fn list_projects(&self) -> Result<Vec<String>> {
        let root = self.projects_root();
        let mut ids = Vec::new();
        for entry in
            fs::read_dir(&root).with_context(|| format!("cannot read {}", root.display()))?
        {
            let entry = entry?;
            let path = entry.path();
            if path.extension().and_then(|ext| ext.to_str()) == Some("json") {
                if let Some(stem) = path.file_stem().and_then(|stem| stem.to_str()) {
                    ids.push(stem.to_string());
                }
            }
        }
        ids.sort();
        Ok(ids)
    }
}

pub(super) fn schema_path(store_root: &Path) -> PathBuf {
    store_root.join(SCHEMA_FILE)
}

pub(super) fn projects_dir(store_root: &Path) -> PathBuf {
    store_root.join(PROJECTS_DIR)
}

pub(super) fn ensure_safe_project_id(project_id: &str) -> Result<()> {
    let valid = !project_id.is_empty()
        && project_id.len() <= 128
        && !project_id.starts_with('.')
        && project_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
    if !valid {
        bail!("invalid project id {project_id:?}");
    }
    Ok(())
}

pub(super) fn ensure_private_dir(path: &Path) -> Result<()> {
    fs::create_dir_all(path).with_context(|| format!("cannot create {}", path.display()))?;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    Ok(())
}

pub(super) fn write_private_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| anyhow::anyhow!("{} has no parent", path.display()))?;
    ensure_private_dir(parent)?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("state");
    // ^ Process and a per-process count: two threads of one server saving at once must not
    // share a temporary file.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let tmp = parent.join(format!(
        ".{file_name}.tmp-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true).mode(0o600);
    let mut out = options
        .open(&tmp)
        .with_context(|| format!("cannot create {}", tmp.display()))?;
    let result = (|| -> Result<()> {
        out.write_all(bytes)?;
        out.sync_all()?;
        drop(out);
        fs::rename(&tmp, path).with_context(|| format!("cannot replace {}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

use std::os::unix::fs::OpenOptionsExt;
