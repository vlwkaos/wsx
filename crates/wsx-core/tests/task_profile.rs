//! A language's edit loop is a profile (docs/tasks.md "Profiles"): the shipped Rust one applies
//! to a tree with a `Cargo.toml`, a profile only a project's config names applies to its own
//! marker with no code change, and a changed path names its part from the nearest marker.
//! Real git repositories and the real config loader.

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;
use wsx_core::config::project::load_task_config;
use wsx_core::task::profile::{detect, scoped_lines, task_env, units};

fn repo(files: &[(&str, &str)], config: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let mut all = files.to_vec();
    all.push(("wsx.config.yml", config));
    for (path, text) in all {
        let path = dir.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["add", "."],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.invalid",
            "commit",
            "-q",
            "-m",
            "x",
        ],
    ] {
        let done = Command::new("git")
            .args(args)
            .current_dir(dir.path())
            .status()
            .unwrap();
        assert!(done.success(), "git {args:?}");
    }
    dir
}

const CRATES: [(&str, &str); 4] = [
    ("Cargo.toml", "[workspace]\nmembers = [\"crates/*\"]\n"),
    (
        "crates/a/Cargo.toml",
        "[package]\nname = \"alpha\"\nversion = \"1\"\n",
    ),
    (
        "crates/b/Cargo.toml",
        "[package]\nname.workspace = true\nname = \"beta\"\n",
    ),
    (
        "crates/b/inner/Cargo.toml",
        "[package]\nname = \"beta-inner\" # nested\n",
    ),
];

fn names(repo: &Path) -> Vec<String> {
    let profiles = load_task_config(repo).unwrap().profiles;
    detect(repo, &profiles)
        .into_iter()
        .map(|(name, _)| name.to_string())
        .collect()
}

fn scoped(repo: &Path, edit: &[(&str, &str)]) -> String {
    for (path, text) in edit {
        let path = repo.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    let profiles = load_task_config(repo).unwrap().profiles;
    scoped_lines(repo, &profiles, "HEAD").unwrap()
}

#[test]
fn a_tree_with_a_cargo_toml_gets_the_shipped_rust_profile_and_one_without_gets_none() {
    let rust = repo(&CRATES, "");
    assert_eq!(names(rust.path()), ["rust"]);
    let settings = load_task_config(rust.path()).unwrap();
    let profile = &settings.profiles["rust"];
    assert_eq!(
        profile.quick,
        "CARGO_INCREMENTAL=1 cargo check --workspace --all-targets --locked"
    );
    assert_eq!(profile.scoped, "cargo nextest run --locked {units}");

    let plain = repo(&[("README.md", "hi\n")], "");
    assert!(names(plain.path()).is_empty());
    // ^ A nested manifest alone is not the root's: `Cargo.toml` is a root glob.
    let nested = repo(&[("tools/Cargo.toml", "[package]\nname = \"t\"\n")], "");
    assert!(names(nested.path()).is_empty());
}

#[test]
fn a_profile_only_the_config_names_is_detected_and_scoped_with_no_code_change() {
    let go = "tasks:\n  profiles:\n    go:\n      detect: [\"**/go.mod\"]\n      quick: go vet ./...\n      \
              scoped: go test {units}\n      unit: { marker: go.mod, arg: \"{dir}/...\" }\n";
    let tree = repo(
        &[
            ("svc/go.mod", "module example.com/svc\n"),
            ("svc/pkg/x.go", "package pkg\n"),
        ],
        go,
    );
    assert_eq!(names(tree.path()), ["go"]);
    assert_eq!(
        scoped(
            tree.path(),
            &[("svc/pkg/y.go", "package pkg\n"), ("README.md", "x\n")]
        ),
        "go test ./svc/...\n"
    );
    // ^ The shipped Rust profile stays beside it, its marker absent.
    assert!(load_task_config(tree.path())
        .unwrap()
        .profiles
        .contains_key("rust"));
}

#[test]
fn a_changed_path_names_the_nearest_part_and_a_path_under_none_names_nothing() {
    let tree = repo(&CRATES, "");
    // ^ Committed, modified and untracked files all count; two files of one part give one unit.
    let said = scoped(
        tree.path(),
        &[
            ("crates/a/src/lib.rs", "pub fn f() {}\n"),
            ("crates/a/tests/t.rs", "\n"),
            ("crates/b/inner/src/lib.rs", "\n"),
            ("crates/b/src/lib.rs", "\n"),
            ("docs/x.md", "\n"),
        ],
    );
    assert_eq!(
        said,
        "cargo nextest run --locked -p alpha -p beta -p beta-inner\n"
    );
    // ^ The workspace root's manifest names no package: a path under only it is no part.
    let profiles = load_task_config(tree.path()).unwrap().profiles;
    assert!(units(
        &profiles["rust"],
        tree.path(),
        &["Cargo.lock".into(), "docs/x.md".into()]
    )
    .is_empty());
    // ^ The worker runs the printed line in a shell: a name with a shell character names no part.
    let odd = repo(
        &[
            ("Cargo.toml", "[package]\nname = \"a;b\"\n"),
            ("src/x.rs", "\n"),
        ],
        "",
    );
    assert!(scoped(odd.path(), &[("src/y.rs", "\n")]).starts_with("no touched part"));
    let nothing = repo(&CRATES, "");
    assert!(scoped(nothing.path(), &[("Cargo.lock", "\n")]).starts_with("no touched part"));
}

#[test]
fn a_project_changes_a_shipped_profile_by_field_or_turns_it_off() {
    let tuned = repo(
        &CRATES,
        "tasks:\n  profiles:\n    rust: { quick: cargo check -q }\n",
    );
    let profile = &load_task_config(tuned.path()).unwrap().profiles["rust"];
    assert_eq!(profile.quick, "cargo check -q");
    assert_eq!(profile.scoped, "cargo nextest run --locked {units}");

    let off = repo(&CRATES, "tasks:\n  profiles:\n    rust: { detect: [] }\n");
    assert!(names(off.path()).is_empty());
}

#[test]
fn a_profile_env_goes_under_the_tasks_env() {
    let tree = repo(
        &CRATES,
        "tasks:\n  env: { SHARED: tasks }\n  profiles:\n    rust: { env: { SHARED: profile, ONLY: profile } }\n    go: { detect: [go.mod], env: { GO_ONLY: x } }\n",
    );
    let settings = load_task_config(tree.path()).unwrap();
    let env = task_env(tree.path(), &settings.profiles, settings.env);
    let want: BTreeMap<String, String> = [("SHARED", "tasks"), ("ONLY", "profile")]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    assert_eq!(
        env, want,
        "a profile with no marker in the tree adds nothing"
    );
}

#[test]
fn a_profile_that_cannot_work_is_refused_by_name() {
    for (config, said) in [
        (
            "go: { scoped: go test }",
            "tasks.profiles.go.scoped must hold {units}",
        ),
        ("go: { detect: [\"/abs\"] }", "tasks.profiles.go.detect"),
        (
            "go: { unit: { marker: a/go.mod, arg: x } }",
            "tasks.profiles.go.unit",
        ),
        ("\"a b\": { quick: x }", "tasks.profiles"),
        ("go: { env: { PATH: x } }", "wsx sets PATH"),
        ("go: { quick: \"a\\nb\" }", "control characters"),
    ] {
        let tree = repo(&[], &format!("tasks:\n  profiles:\n    {config}\n"));
        let error = load_task_config(tree.path()).unwrap_err();
        assert!(error.contains(said), "{config}: {error}");
    }
}
