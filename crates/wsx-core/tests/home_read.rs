//! Home's read (`needs::Home`): every open chat of the given projects, read at once, with no git
//! and no task's result. The projects' folders need not exist, let alone be a repository: a
//! `git` on the PATH that leaves a mark when it runs stays unmarked. Real files in a temp state
//! folder. ref: docs/web-client-tasks.md "Home"

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::sync::Barrier;
use wsx_core::task::{at_once, chats, needs::Home};

#[test]
fn home_reads_every_projects_chats_and_runs_no_git() {
    let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("home-read-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    fs::create_dir_all(&state).unwrap();
    let state = state.canonicalize().unwrap();
    // ^ A `git` that marks its run, first on the PATH.
    let bin = state.join("bin");
    fs::create_dir_all(&bin).unwrap();
    let mark = state.join("git-ran");
    let git = bin.join("git");
    fs::write(&git, format!("#!/bin/sh\ntouch '{}'\n", mark.display())).unwrap();
    fs::set_permissions(&git, fs::Permissions::from_mode(0o755)).unwrap();
    let path = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(std::iter::once(bin).chain(std::env::split_paths(&path)));
    // SAFETY: the other test of this file does not read the environment.
    unsafe {
        std::env::set_var("XDG_STATE_HOME", &state);
        std::env::set_var("PATH", path.unwrap());
    }

    let projects: Vec<(String, bool)> = (0..6).map(|n| (format!("p{n}-0a1b2c3d"), false)).collect();
    for (n, (id, _)) in projects.iter().enumerate() {
        // ^ The first chat of a project is its main chat.
        chats::create(id, &format!("p{n}-lead"), None, None, false).unwrap();
        chats::create(id, &format!("p{n}-side"), None, None, false).unwrap();
    }

    let homes = at_once(&projects, |(id, land_auto)| Home::read(id, *land_auto));
    assert_eq!(homes.len(), projects.len());
    for (n, home) in homes.iter().enumerate() {
        let mut names: Vec<_> = home
            .chats
            .iter()
            .map(|(_, row)| row.name.as_str())
            .collect();
        names.sort();
        assert_eq!(names, [format!("p{n}-lead"), format!("p{n}-side")]);
        let main: Vec<_> = home.chats.iter().filter(|(_, row)| row.main).collect();
        assert_eq!(main.len(), 1, "{names:?}");
        assert!(home.chats.iter().all(|(_, row)| row.counts.is_some()));
    }
    assert!(!mark.exists(), "Home ran git");
}

/// Each read waits for all the others: a read one after another would never get past the
/// barrier, so this passes only when the reads run at once, whatever the load.
#[test]
fn reads_run_at_once_and_come_back_in_order() {
    let barrier = Barrier::new(8);
    let items: Vec<usize> = (0..8).collect();
    let out = at_once(&items, |item| {
        barrier.wait();
        item * 2
    });
    assert_eq!(out, [0, 2, 4, 6, 8, 10, 12, 14]);
}
