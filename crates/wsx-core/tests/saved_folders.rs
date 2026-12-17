//! Each owner of wsx-core that has no migration of its own opens every saved shape: the folders
//! of `tests/saved` (`current`, one for each older shape, `legacy`), each owner's files read by the
//! owner's reader. The chat's folder has its own test (`saved_chat_folder`): it migrates first.
//! ref: docs/saved-formats.md

use std::path::Path;
use wsx_core::saved;

/// The owners that are opened as they are.
const OWNERS: [&str; 4] = ["task", "cache", "config", "routine"];

#[test]
fn every_saved_shape_of_each_owner_opens() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/saved");
    let rows = saved::core_rows();
    let scratch = tempfile::tempdir().unwrap();
    for owner in OWNERS {
        let mut opened = 0;
        for folder in saved::folders(&corpus) {
            let name = folder.file_name().unwrap().to_string_lossy().into_owned();
            let path = scratch.path().join(owner).join(&name);
            if saved::stage(&folder, owner, &path).unwrap() {
                saved::open_all(&rows, owner, &path)
                    .unwrap_or_else(|error| panic!("{name}: {error:#}"));
                opened += 1;
            }
        }
        assert!(opened >= 2, "{owner}: current and legacy");
    }
}
