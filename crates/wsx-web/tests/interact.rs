//! The web client's interaction recognizers (web/interact.js), checked by `interact.test.mjs`
//! under Node's own test runner: plain functions, no browser.

use std::path::Path;
use std::process::Command;

#[test]
fn interaction_recognizers() {
    let test = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/interact.test.mjs");
    let output = Command::new("node")
        .arg("--test")
        .arg(&test)
        .output()
        .expect("node runs the web client's unit tests");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
