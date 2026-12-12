//! The web client's files are served as written, with no build step: a name or a field a change
//! leaves behind (`chatIn` after the To check removal) throws at render and blanks the page.
//! `tsc` (`tsconfig.json`, TypeScript pinned in `package.json`) checks the JavaScript against the
//! server's own reply types (`web-types/`, written by `tests/types.rs`), so a name that is gone, a
//! field the server stopped sending and a path no route has fail here before a land or a deploy.

use std::path::Path;
use std::process::Command;

fn pnpm(root: &Path, args: &[&str]) -> std::process::Output {
    Command::new("pnpm")
        .args(args)
        .current_dir(root)
        .output()
        .unwrap_or_else(|error| {
            panic!("pnpm runs the web type check ({error}): install pnpm 11, then `pnpm install --frozen-lockfile` in {}", root.display())
        })
}

#[test]
fn web_client_type_checks() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    // ^ A no-op once node_modules matches the lockfile; a fresh copy links the packages from the store.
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
    // ^ The page, then the service worker, whose global scope has its own library.
    for config in ["tsconfig.json", "tsconfig.sw.json"] {
        let check = pnpm(&root, &["exec", "tsc", "-p", config]);
        assert!(
            check.status.success(),
            "tsc -p {config}:\n{}{}",
            String::from_utf8_lossy(&check.stdout),
            String::from_utf8_lossy(&check.stderr)
        );
    }
}
