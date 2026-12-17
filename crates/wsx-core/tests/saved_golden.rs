//! The saved shapes of wsx-core's owners are the committed `tests/saved/current`. When a sample
//! no longer equals it, a saved format changed: `scripts/saved-shape.sh` keeps the old shape as a
//! folder every owner's test still opens. ref: docs/saved-formats.md

use std::path::Path;

#[test]
fn the_samples_are_the_committed_current_shape() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/saved");
    wsx_core::saved::golden(&wsx_core::saved::core_rows(), &corpus).unwrap();
}
