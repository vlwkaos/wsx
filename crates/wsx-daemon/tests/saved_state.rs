//! wsxd's `state.json` as every older wsxd wrote it loads with the current code, as it does at
//! startup (`legacy` holds an exchange state `completed` and a request-bound evidence that are
//! aliases now), and the committed `tests/saved/current` is what the code writes.
//! ref: docs/saved-formats.md, docs/daemon-state-store.md

use std::path::Path;
use wsx_core::saved;
use wsx_daemon::saved::ROWS;

#[test]
fn the_samples_are_the_committed_current_shape() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/saved");
    saved::golden(&ROWS, &corpus).unwrap();
}

#[test]
fn every_saved_shape_of_the_daemon_state_loads() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/saved");
    let scratch = tempfile::tempdir().unwrap();
    let mut opened = 0;
    for folder in saved::folders(&corpus) {
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        let path = scratch.path().join(&name);
        if saved::stage(&folder, "daemon", &path).unwrap() {
            saved::open_all(&ROWS, "daemon", &path)
                .unwrap_or_else(|error| panic!("{name}: {error:#}"));
            opened += 1;
        }
    }
    assert!(opened >= 2, "current and legacy");
}
