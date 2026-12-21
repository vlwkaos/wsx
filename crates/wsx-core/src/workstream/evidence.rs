//! Durable evidence artifacts for workstream proposals. Worker evidence paths are relative to
//! the worktree; the host copies the files into the project's unified data folder so the web
//! client can still show diagrams, screenshots and logs after the worktree is gone.

use super::model::{Evidence, EvidenceKind};
use anyhow::{Context, Result};
use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

const MAX_ARTIFACT_BYTES: u64 = 25 * 1024 * 1024;

/// A clean relative path inside a worktree, or none for an absolute/escaping path.
pub fn relative_path(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return None;
    }
    let path = Path::new(trimmed);
    if path.is_absolute() {
        return None;
    }
    let mut clean = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            _ => return None,
        }
    }
    if clean.as_os_str().is_empty() {
        return None;
    }
    Some(clean.to_string_lossy().replace('\\', "/"))
}

fn safe_name(original: &str) -> String {
    let name = Path::new(original)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("evidence");
    let cleaned: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(120)
        .collect();
    if cleaned.trim_matches('.').is_empty() {
        "evidence".into()
    } else {
        cleaned
    }
}

/// Where evidence `index` of `proposal` is stored when its original path is `original`.
pub fn stored_path(
    project_id: &str,
    proposal: u64,
    index: usize,
    original: &str,
) -> Result<PathBuf> {
    let dir = crate::workspace::project_data_dir(project_id)?
        .join("evidence")
        .join(proposal.to_string());
    Ok(dir.join(format!("{index}-{}", safe_name(original))))
}

fn private_dir(path: &Path) -> Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true).mode(0o700);
    builder
        .create(path)
        .with_context(|| format!("cannot create {}", path.display()))?;
    let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o700));
    Ok(())
}

fn copy_artifact(
    project_id: &str,
    proposal: u64,
    index: usize,
    original: &str,
    source: &Path,
) -> Result<Option<PathBuf>> {
    let metadata = match fs::metadata(source) {
        Ok(metadata) if metadata.is_file() => metadata,
        _ => return Ok(None),
    };
    if metadata.len() > MAX_ARTIFACT_BYTES {
        return Ok(None);
    }
    let target = stored_path(project_id, proposal, index, original)?;
    if let Some(parent) = target.parent() {
        private_dir(parent)?;
    }
    let bytes = fs::read(source).with_context(|| format!("cannot read {}", source.display()))?;
    let temp = target.with_extension(format!(
        "{}.tmp",
        target
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or("")
    ));
    fs::write(&temp, &bytes).with_context(|| format!("cannot write {}", temp.display()))?;
    let _ = fs::set_permissions(&temp, fs::Permissions::from_mode(0o600));
    fs::rename(&temp, &target).with_context(|| format!("cannot store {}", target.display()))?;
    Ok(Some(target))
}

/// Copy every file-backed evidence item out of the worktree and into the project's data folder.
/// URL and command evidence keep no file; a missing file is left as metadata only.
pub fn store_all(
    project_id: &str,
    proposal: u64,
    evidence: &[Evidence],
    worktree: &Path,
) -> Result<Vec<Option<PathBuf>>> {
    let mut stored = Vec::with_capacity(evidence.len());
    for (index, item) in evidence.iter().enumerate() {
        let file = !matches!(item.kind, EvidenceKind::Url | EvidenceKind::Command);
        let Some(relative) = relative_path(&item.path).filter(|_| file) else {
            stored.push(None);
            continue;
        };
        let source = worktree.join(&relative);
        let canonical_root = fs::canonicalize(worktree).ok();
        let canonical_source = fs::canonicalize(&source).ok();
        let inside = match (&canonical_root, &canonical_source) {
            (Some(root), Some(source)) => source.starts_with(root),
            _ => false,
        };
        if !inside {
            stored.push(None);
            continue;
        }
        stored.push(copy_artifact(
            project_id, proposal, index, &item.path, &source,
        )?);
    }
    Ok(stored)
}

/// The stored file for evidence `index` of `proposal`, if the host copied one.
pub fn find_artifact(project_id: &str, proposal: u64, index: usize) -> Option<PathBuf> {
    let dir = crate::workspace::project_data_dir(project_id)
        .ok()?
        .join("evidence")
        .join(proposal.to_string());
    let prefix = format!("{index}-");
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(&prefix))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_reject_escapes_and_clean_dot_segments() {
        assert_eq!(
            relative_path("./docs//plan.png"),
            Some("docs/plan.png".into())
        );
        assert_eq!(relative_path("../secret"), None);
        assert_eq!(relative_path("/tmp/plan.png"), None);
        assert_eq!(relative_path("https://example.invalid/plan"), None);
        assert_eq!(relative_path(""), None);
    }

    #[test]
    fn safe_names_keep_extensions_and_stay_one_file() {
        assert_eq!(safe_name("docs/mock-up.png"), "mock-up.png");
        assert_eq!(safe_name("a/b c?.txt"), "b_c_.txt");
        assert_eq!(safe_name("."), "evidence");
    }
}
