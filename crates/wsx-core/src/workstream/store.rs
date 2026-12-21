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
    let tmp = parent.join(format!(".{file_name}.tmp-{}", std::process::id()));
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
