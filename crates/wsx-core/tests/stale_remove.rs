//! A task's copy goes even when it holds read-only folders (a read-only copy of logs left in
//! `.work` made every prune pass fail with EACCES). docs/tasks.md "Close"

use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::Path;
use std::process::Command;
use wsx_core::fs_util::remove_tree;
use wsx_core::task::copy;

fn mode(path: &Path) -> u32 {
    std::fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn lock(path: &Path) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o555)).unwrap();
}

fn scratch(name: &str) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("wsx-stale-remove-{name}-{}", std::process::id()));
    let _ = remove_tree(&root);
    std::fs::create_dir_all(&root).unwrap();
    root
}

/// Read-only folders (one inside another) holding files.
fn read_only_logs(inside: &Path) {
    let logs = inside.join("logs");
    std::fs::create_dir_all(logs.join("deep")).unwrap();
    std::fs::write(logs.join("a.log"), "a").unwrap();
    std::fs::write(logs.join("deep/b.log"), "b").unwrap();
    lock(&logs.join("deep"));
    lock(&logs);
    assert_eq!(mode(&logs), 0o555, "the fixture must be read-only");
}

#[test]
fn a_tree_with_read_only_folders_is_removed_and_a_link_out_keeps_its_target() {
    let root = scratch("tree");
    let outside = root.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("keep"), "k").unwrap();
    lock(&outside);
    let tree = root.join("tree");
    std::fs::create_dir_all(&tree).unwrap();
    read_only_logs(&tree);
    symlink(&outside, tree.join("link")).unwrap();

    remove_tree(&tree).unwrap();

    assert!(!tree.exists());
    assert_eq!(mode(&outside), 0o555, "a link's target keeps its mode");
    assert!(outside.join("keep").exists());
    let _ = remove_tree(&root);
}

fn git(dir: &Path, args: &[&str]) {
    let done = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .status()
        .expect("run git")
        .success();
    assert!(done, "git {args:?}");
}

#[test]
fn a_worktree_with_a_read_only_folder_is_removed_and_forgotten_by_git() {
    let root = scratch("worktree");
    let main = root.join("repo");
    std::fs::create_dir_all(&main).unwrap();
    git(&main, &["init", "-q", "-b", "main"]);
    std::fs::write(main.join("a"), "a").unwrap();
    git(&main, &["add", "."]);
    git(&main, &["commit", "-q", "-m", "start"]);
    let copy_path = root.join("copy");
    git(
        &main,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "task",
            copy_path.to_str().unwrap(),
        ],
    );
    read_only_logs(&copy_path.join(".work"));

    copy::remove_folder(&main, &copy_path).unwrap();

    assert!(!copy_path.exists());
    let listed = Command::new("git")
        .current_dir(&main)
        .args(["worktree", "list", "--porcelain"])
        .output()
        .unwrap();
    assert!(!String::from_utf8_lossy(&listed.stdout).contains("copy"));
    let _ = remove_tree(&root);
}
