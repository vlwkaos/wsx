//! The web client's plain functions, checked under Node's own test runner with no browser: the
//! interaction recognizers (web/interact.js, `interact.test.mjs`), when the typing bubble joins
//! the lead's (web/bubbles.js `leadSpeaksLast`, `typing.test.mjs`), which decisions raise a
//! failure notice (web/task-api.js `noteDecisions`, `decisions.test.mjs`) and a message's skill
//! words (web/task-words.js `withChips`, `skills.test.mjs`).

use std::path::Path;
use std::process::Command;

#[test]
fn interaction_recognizers() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let output = Command::new("node")
        .arg("--test")
        .args(
            [
                "interact.test.mjs",
                "typing.test.mjs",
                "decisions.test.mjs",
                "skills.test.mjs",
            ]
            .map(|name| tests.join(name)),
        )
        .output()
        .expect("node runs the web client's unit tests");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
