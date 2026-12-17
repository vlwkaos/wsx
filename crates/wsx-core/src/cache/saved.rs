//! The workspace cache as a saved row (`crate::saved`). Its older shapes are read by
//! `WorkspaceCacheWire` (aliases, dropped selectors, the legacy file names); the folders of
//! `tests/saved` keep each of them opening. ref: docs/saved-formats.md

use super::{legacy_cache_path, GroupSelection, WorkspaceCache};
use crate::saved::{spread, toml_bytes, Saved, PRIVATE};
use serde_json::{json, Value};

const FILE: &str = "workspace-v3.toml";

/// The cache as the JSON of the TOML it is saved as; `cursor_identity` holds one of its variants.
fn cache() -> Value {
    json!({
        "written_at_unix_ms": 1_700_000_000_000u64,
        "tree_selected": 3,
        "muted_terminals": ["5"],
        "stale_collapsed_projects": ["/saved"],
        "dismissed_integration_prompts": ["claude"],
        "worktree_expanded": {"/saved": true},
        "project_expanded": {"/saved": false},
        "project_touched_unix_ms": {"/saved": 1_700_000_000_001u64},
        "adaptive_collapse": {"/saved": {
            "base_hours": 24, "window_hours": 36,
            "last_activity_unix_ms": 1_700_000_000_002u64,
            "last_credit_unix_ms": 1_700_000_000_003u64,
        }},
        "routines_expanded": {"/saved": true},
        "acknowledged_outcomes": {"5": 7},
        "cursor_identity": cursors()[0].clone(),
    })
}

/// One cursor for each variant of `CursorIdentity`.
fn cursors() -> Vec<Value> {
    vec![
        json!({"Session": {"worktree_path": "/saved", "terminal_id": "5", "pane_id": "4"}}),
        json!({"Project": {"path": "/saved"}}),
        json!({"Worktree": {"path": "/saved"}}),
        json!({"RoutinesHeader": {"project_path": "/saved"}}),
        json!({"Routine": {"project_path": "/saved", "routine_name": "nightly"}}),
    ]
}

/// The cache again for each cursor.
fn cache_more() -> Vec<Vec<u8>> {
    spread(&cache(), &[("/cursor_identity", cursors())])
        .iter()
        .map(toml_bytes)
        .collect()
}

pub static CACHE: Saved = Saved {
    owner: "cache",
    file: FILE,
    sample: || toml_bytes(&cache()),
    open: |path| {
        let canonical = path.join(FILE);
        WorkspaceCache::load_from_paths(&canonical, &legacy_cache_path(&canonical)).map(drop)
    },
    write: PRIVATE,
    more: cache_more,
};

const SELECTION_FILE: &str = "group-selection-v1.toml";

fn selection() -> Value {
    json!({"selected": "work", "profile": "alt"})
}

/// The TUI's active group: `ungrouped` as well as a name.
pub static SELECTION: Saved = Saved {
    owner: "cache",
    file: SELECTION_FILE,
    sample: || toml_bytes(&selection()),
    // ^ `load_group_selection_from` gives none for a file that does not parse: this is strict.
    open: |path| {
        let text = std::fs::read_to_string(path.join(SELECTION_FILE))?;
        toml::from_str::<GroupSelection>(&text)
            .map(drop)
            .map_err(Into::into)
    },
    write: PRIVATE,
    more: || {
        spread(&selection(), &[("/selected", vec![json!("ungrouped")])])
            .iter()
            .map(toml_bytes)
            .collect()
    },
};

/// The rows of the cache folder.
pub static ROWS: [&Saved; 2] = [&CACHE, &SELECTION];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_samples_write_back_as_they_are() {
        let same = |bytes: Vec<u8>| {
            let text = String::from_utf8(bytes).unwrap();
            let cache: WorkspaceCache = toml::from_str(&text).unwrap();
            let back: toml::Value = toml::from_str(&toml::to_string(&cache).unwrap()).unwrap();
            assert_eq!(back, toml::from_str::<toml::Value>(&text).unwrap());
        };
        same(toml_bytes(&cache()));
        cache_more().into_iter().for_each(same);
    }
}
