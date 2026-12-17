//! The global config as a saved row (`crate::saved`). Its sample is the default config as the
//! current code writes it, so a new, renamed or removed key changes it. A key an older file has
//! and the code no longer reads is dropped with a warning, not a refusal (`saved::tolerant_toml`).
//! ref: docs/saved-formats.md

use super::{GlobalConfig, CONFIG_V2_FILE, LEGACY_CONFIG_FILE};
use crate::saved::{Saved, PRIVATE};
use anyhow::bail;

pub static CONFIG: Saved = Saved {
    owner: "config",
    file: CONFIG_V2_FILE,
    sample: || {
        toml::to_string_pretty(&GlobalConfig::default())
            .expect("the default config serializes")
            .into_bytes()
    },
    // ^ A warning is a key that no longer opens.
    open: |path| {
        let canonical = path.join(CONFIG_V2_FILE);
        match GlobalConfig::load_from_paths(&canonical, &path.join(LEGACY_CONFIG_FILE))? {
            (_, Some(warning)) => bail!("{warning}"),
            (_, None) => Ok(()),
        }
    },
    write: PRIVATE,
};

/// The rows of the config folder.
pub static ROWS: [&Saved; 1] = [&CONFIG];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::saved::tolerant_toml;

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
