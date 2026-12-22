//! The global config as a saved row (`crate::saved`). Its sample is the config with every key
//! set to a value that is not the default (every table filled: projects, groups, profiles, agents)
//! and `more` holds the other values of each choice, so a new, renamed or removed key or variant
//! changes a sample. A key an older file has and the code no longer reads is dropped with a
//! warning, not a refusal (`saved::tolerant_toml`). ref: docs/saved-formats.md

use super::{
    AttentionPriority, AutoCollapsePolicy, GlobalConfig, MemoryEngine, PortVisibility,
    TerminalSidebar, TerminalTitlePosition, CONFIG_V2_FILE, LEGACY_CONFIG_FILE,
};
use crate::every_variant;
use crate::policy::Capability;
use crate::saved::{spread, toml_bytes, variants, Saved, PRIVATE};
use anyhow::bail;
use serde_json::{json, Value};

/// Every number of a table one more than its default, so none is skipped as a default.
fn bumped(value: Value) -> Value {
    match value {
        Value::Number(number) => json!(number.as_u64().expect("a count") + 1),
        Value::Object(table) => table
            .into_iter()
            .map(|(key, value)| (key, bumped(value)))
            .collect(),
        other => other,
    }
}

fn default_of<T: serde::Serialize>(value: T) -> Value {
    serde_json::to_value(toml::Value::try_from(value).expect("a default is TOML"))
        .expect("TOML is JSON")
}

fn config() -> Value {
    let capabilities = variants(every_variant!(
        Capability: Read, Notify, Answer, Backlog, Note, Handoff, CreateTask, Direct, Close,
        Discard, Land, Deploy, Routine, Approve, Result, Recall, Remember, Decide, Ask, Skill
    ));
    let mut chat = bumped(default_of(super::ChatConfig::default()));
    chat["site"] = json!("https://saved.example.test");
    let mut config = default_of(GlobalConfig::default());
    let own = json!({
        "groups": ["work", "play"],
        "profiles": [{"name": "alt", "claude_config_dir": "/saved/claude"}],
        "agents": [{"name": "pi-local", "command": ["pi", "-m"], "adapter": "pi", "model": "m",
                    "budget_usd_per_day": 5, "extension": "/saved/ext.ts", "may": capabilities,
                    "tags": ["plan", "local"], "level": 4, "effort": "high"}],
        "projects": [{"name": "saved", "path": "/saved", "groups": ["work"],
                      "aliases": {"a": "b"}, "worktree_order": ["/saved"], "profile": "alt"}],
        "exclude_worktree_paths": [".claude/worktrees", "build"],
        "terminal_escape_chord": "ctrl+b w",
        "terminal_prefix_shows_sidebar": false,
        "resume_agents_on_restore": false,
        "wake_mode": false,
        "notification_timeout_seconds": 9,
        "show_release_status": false,
        "auto_collapse": {"mode": "flat", "hours": 36},
        "terminal_sidebar": "expanded",
        "terminal_title_position": "top",
        "port_visibility": "all",
        "attention_priority": "workspace_order",
        "memory": {"backend": ["ir"], "engine": "ir"},
        "refresh": bumped(default_of(super::RefreshConfig::default())),
        "skills": bumped(default_of(super::SkillsConfig::default())),
        "chat": chat,
    });
    for (key, value) in own.as_object().expect("a table") {
        config[key] = value.clone();
    }
    config
}

/// The config again for each value of a choice it holds once.
fn config_more() -> Vec<Vec<u8>> {
    let auto = variants([
        AutoCollapsePolicy::Disabled,
        AutoCollapsePolicy::Flat { hours: 36 },
        AutoCollapsePolicy::Adaptive { base_hours: 24 },
    ]);
    spread(
        &config(),
        &[
            ("/auto_collapse", auto),
            (
                "/terminal_sidebar",
                variants(every_variant!(TerminalSidebar: Compact, Expanded)),
            ),
            (
                "/terminal_title_position",
                variants(every_variant!(TerminalTitlePosition: Top, Bottom)),
            ),
            (
                "/port_visibility",
                variants(every_variant!(PortVisibility: Hidden, NonAgentic, All)),
            ),
            (
                "/attention_priority",
                variants(every_variant!(AttentionPriority: BlockedFirst, WorkspaceOrder)),
            ),
            (
                "/memory/engine",
                variants(every_variant!(MemoryEngine: Builtin, Ir)),
            ),
        ],
    )
    .iter()
    .map(toml_bytes)
    .collect()
}

pub static CONFIG: Saved = Saved {
    owner: "config",
    file: CONFIG_V2_FILE,
    sample: || toml_bytes(&config()),
    // ^ A warning is a key that no longer opens.
    open: |path| {
        let canonical = path.join(CONFIG_V2_FILE);
        match GlobalConfig::load_from_paths(&canonical, &path.join(LEGACY_CONFIG_FILE))? {
            (_, Some(warning)) => bail!("{warning}"),
            (_, None) => Ok(()),
        }
    },
    write: PRIVATE,
    more: config_more,
};

/// The rows of the config folder.
pub static ROWS: [&Saved; 1] = [&CONFIG];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saved::tolerant_toml;

    /// What reads back writes the same config again: a key or variant the type lost is not there.
    /// The main sample writes the same TOML; a variant sample may omit a key that holds its default.
    #[test]
    fn the_samples_write_back_as_they_are() {
        let same = |bytes: Vec<u8>, exact: bool| {
            let text = String::from_utf8(bytes).unwrap();
            let config: GlobalConfig = toml::from_str(&text).unwrap();
            let written = toml::to_string(&config).unwrap();
            if exact {
                let back: toml::Value = toml::from_str(&written).unwrap();
                assert_eq!(back, toml::from_str::<toml::Value>(&text).unwrap());
            }
            let again: GlobalConfig = toml::from_str(&written).unwrap();
            assert_eq!(
                serde_json::to_value(&again).unwrap(),
                serde_json::to_value(&config).unwrap()
            );
        };
        same(toml_bytes(&config()), true);
        config_more()
            .into_iter()
            .for_each(|bytes| same(bytes, false));
    }

    #[test]
    fn a_project_that_names_a_profile_stays_when_another_key_is_dropped() {
        let text = "[[profiles]]\nname = \"alt\"\n[[projects]]\nname = \"p\"\npath = \"/p\"\n\
                    profile = \"alt\"\n[chat]\nwide = 90\n";
        let (config, notes) =
            tolerant_toml::<GlobalConfig>(text, super::super::STRICT, &[]).unwrap();
        assert_eq!(config.projects.len(), 1);
        assert_eq!(config.projects[0].profile.as_deref(), Some("alt"));
        assert_eq!(notes.len(), 1, "{notes:?}");
    }

    #[test]
    fn a_section_with_a_removed_key_is_dropped_with_a_note_unless_it_is_retired() {
        let text = "notification_timeout_seconds = 9\n[chat]\nwide = 90\n";
        let (config, notes) = tolerant_toml::<GlobalConfig>(text, &[], &[]).unwrap();
        assert_eq!(config.notification_timeout_seconds, 9);
        assert_eq!(notes.len(), 1);
        assert!(notes[0].starts_with("dropped chat"), "{notes:?}");
        let (_, notes) = tolerant_toml::<GlobalConfig>(text, &[], &["chat"]).unwrap();
        assert!(notes.is_empty());
    }
}
