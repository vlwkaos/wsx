//! A task being created is no leftover: its copy exists before its record does, and a cleanup
//! pass that read the store before the disk would end the copy as one of no task (a worker
//! then met "cannot start claude" in a folder that was gone). docs/tasks.md "Close"

use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use wsx_core::stale::{leftovers, Kind, Owner, World};
use wsx_core::task::{copy, store::TaskDir};

fn git(dir: &std::path::Path, args: &[&str]) {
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
fn a_copy_made_while_the_pass_looks_is_not_a_copy_of_no_task() {
    let root = std::env::temp_dir().join(format!("wsx-stale-creation-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let main = root.join("repo");
    std::fs::create_dir_all(&main).unwrap();
    std::env::set_var("XDG_STATE_HOME", root.join("state"));
    git(&main, &["init", "-q", "-b", "main"]);
    std::fs::write(main.join("a"), "a").unwrap();
    git(&main, &["add", "."]);
    git(&main, &["commit", "-q", "-m", "start"]);
    let done = AtomicBool::new(false);
    let named = std::thread::scope(|scope| {
        let looking = scope.spawn(|| {
            let world = World {
                snapshot: None,
                processes: Vec::new(),
            };
            let mut named = Vec::new();
            while !done.load(Ordering::Relaxed) {
                for one in leftovers("demo-1", &main, &world) {
                    if one.kind == Kind::Copy && matches!(one.owner, Owner::Nobody(_)) {
                        named.push(one.what);
                    }
                }
            }
            named
        });
        for _ in 0..40 {
            let dir = TaskDir::allocate("demo-1").unwrap();
            copy::create(&main, "main", dir.id).unwrap();
        }
        done.store(true, Ordering::Relaxed);
        looking.join().unwrap()
    });
    let _ = std::fs::remove_dir_all(&root);
    assert!(named.is_empty(), "copies named as of no task: {named:?}");
}
