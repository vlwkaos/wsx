//! No full end-to-end journey and no check of screen text: a feature is proven by an integration
//! test at its owner, a screen's general design by the design lint. The PTY and browser drivers
//! (`scripts/tui_pty.py`, `scripts/web-cdp.mjs`) stay only for the design pictures under
//! `docs/design`, which the owner reads, and for the startup bench, which measures and asserts nothing;
//! a test that drives them fails here.
//! ref: AGENTS.md "Test placement"

use std::path::Path;

/// What a screen or browser journey calls.
const DRIVERS: [&str; 5] = [
    "tui_pty",
    "web-cdp",
    "playwright",
    "capture-pane",
    "libc::openpty",
];
/// The drivers themselves, the design lint, which `web-cdp.mjs` runs over a rendered page, and the
/// startup bench (`scripts/bench-startup.sh`), which times the first paint and is never a test.
const ALLOWED: [&str; 6] = [
    "tui_pty.py",
    "web-cdp.mjs",
    "design-lint.js",
    "mobile-audit.js",
    "bench-startup.py",
    "bench-startup.mjs",
];

fn files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            if path
                .file_name()
                .is_some_and(|name| name != "fixtures" && name != "node_modules")
            {
                files(&path, out);
            }
        } else {
            out.push(path);
        }
    }
}

#[test]
fn no_test_drives_a_screen() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut wrong = Vec::new();
    for crate_dir in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
        if crate_dir.path().join("e2e").exists() {
            wrong.push(format!(
                "{}: an end-to-end folder",
                crate_dir.path().display()
            ));
        }
    }
    let mut paths = Vec::new();
    files(&root.join("scripts"), &mut paths);
    for crate_dir in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
        files(&crate_dir.path().join("tests"), &mut paths);
    }
    for path in paths {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if ALLOWED.contains(&name.as_ref()) || name == "no_screen_journeys.rs" {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            continue;
        };
        if let Some(driver) = DRIVERS.iter().find(|driver| text.contains(**driver)) {
            wrong.push(format!("{} uses {driver}", path.display()));
        }
    }
    assert!(
        wrong.is_empty(),
        "a test drives a screen; prove the feature with an integration test at its owner and the \
         screen's design with the design lint (AGENTS.md \"Test placement\"):\n{}",
        wrong.join("\n")
    );
}
