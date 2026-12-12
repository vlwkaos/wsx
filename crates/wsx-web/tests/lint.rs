//! The web client's files are served as written, with no build step: a name a change leaves
//! undeclared (`chatIn` after the To check removal) throws at render and blanks the page. oxlint's
//! `no-undef` (`.oxlintrc.json`, pinned in `package.json`) finds it before a land or a deploy, and
//! `import/named` finds an import of an export a change removed, which stops the module loading.

use std::path::Path;
use std::process::Command;

fn pnpm(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new("pnpm")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|error| {
            panic!("pnpm runs the web lint ({error}): install pnpm 11, then `pnpm install --frozen-lockfile` in {}", root.display())
        })
}

#[test]
fn web_client_names_are_declared() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // ^ A no-op once node_modules matches the lockfile; a fresh copy links oxlint from the store.
    let install = pnpm(
        &root,
        &[
            "install",
            "--frozen-lockfile",
            "--prefer-offline",
            "--silent",
        ],
    );
    assert!(
        install.status.success(),
        "pnpm install --frozen-lockfile failed:\n{}{}",
        String::from_utf8_lossy(&install.stdout),
        String::from_utf8_lossy(&install.stderr)
    );
    let lint = pnpm(
        &root,
        &[
            "exec",
            "oxlint",
            "-c",
            ".oxlintrc.json",
            "crates/wsx-web/web",
        ],
    );
    assert!(
        lint.status.success(),
        "{}{}",
        String::from_utf8_lossy(&lint.stdout),
        String::from_utf8_lossy(&lint.stderr)
    );
}
