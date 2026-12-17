//! The workspace cache as a saved row (`crate::saved`). Its older shapes are read by
//! `WorkspaceCacheWire` (aliases, dropped selectors, the legacy file names); the folders of
//! `tests/saved` keep each of them opening. ref: docs/saved-formats.md

use super::{legacy_cache_path, WorkspaceCache};
use crate::saved::{Saved, PRIVATE};

const FILE: &str = "workspace-v3.toml";

const SAMPLE: &str = r#"written_at_unix_ms = 1700000000000
tree_selected = 3
muted_terminals = ["5"]
stale_collapsed_projects = ["/saved"]
dismissed_integration_prompts = ["claude"]

[worktree_expanded]
"/saved" = true

[project_expanded]
"/saved" = false

[project_touched_unix_ms]
"/saved" = 1700000000001

[adaptive_collapse."/saved"]
base_hours = 24
window_hours = 36
last_activity_unix_ms = 1700000000002
last_credit_unix_ms = 1700000000003

[routines_expanded]
"/saved" = true

[acknowledged_outcomes]
"5" = 7

[cursor_identity.Session]
worktree_path = "/saved"
terminal_id = "5"
pane_id = "4"
"#;

pub static CACHE: Saved = Saved {
    owner: "cache",
    file: FILE,
    sample: || SAMPLE.as_bytes().to_vec(),
    open: |path| {
        let canonical = path.join(FILE);
        WorkspaceCache::load_from_paths(&canonical, &legacy_cache_path(&canonical)).map(drop)
    },
    write: PRIVATE,
};

/// The rows of the cache folder.
pub static ROWS: [&Saved; 1] = [&CACHE];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_writes_back_as_it_is() {
        let cache: WorkspaceCache = toml::from_str(SAMPLE).unwrap();
        let back: toml::Value = toml::from_str(&toml::to_string(&cache).unwrap()).unwrap();
        assert_eq!(back, toml::from_str::<toml::Value>(SAMPLE).unwrap());
    }
}
