//! What a deploy shipped: the commits from the previous successful run of its kind to its own, as
//! `(short id, subject)` (`copy::commit_lines`), where `ledger::previous_success` says the range
//! starts. A real repository in a temp folder. ref: docs/tasks.md "Deploy and release"

use std::process::Command;
use wsx_core::task::ledger::previous_success;
use wsx_core::task::{copy, DeployKind, DeployRecord};

fn git(dir: &std::path::Path, args: &[&str]) -> String {
    let done = Command::new("git")
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@example.com")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@example.com")
        .output()
        .expect("run git");
    assert!(done.status.success(), "git {args:?}");
    String::from_utf8(done.stdout).unwrap().trim().to_string()
}

fn record(kind: DeployKind, commit: &str, exit: i32) -> DeployRecord {
    DeployRecord {
        kind,
        commit: commit.into(),
        exit: Some(exit),
        unix_ms: 1,
        duration_ms: 1,
        output: None,
        live: None,
        since: None,
    }
}

#[test]
fn a_range_lists_its_commits_newest_first_from_the_previous_success() {
    let tmp = tempfile::tempdir().unwrap();
    let main = tmp.path();
    git(main, &["init", "-q", "-b", "main"]);
    let mut ids = Vec::new();
    for subject in ["first", "second: a colon", "third"] {
        git(main, &["commit", "-q", "--allow-empty", "-m", subject]);
        ids.push(git(main, &["rev-parse", "HEAD"]));
    }
    let (all, more) = copy::commit_lines(main, None, &ids[2]).unwrap();
    let subjects: Vec<&str> = all.iter().map(|(_, subject)| subject.as_str()).collect();
    assert_eq!(
        (subjects, more),
        (vec!["third", "second: a colon", "first"], false)
    );
    assert!(
        ids[2].starts_with(&all[0].0),
        "the id is the commit's short id"
    );

    // ^ A failed run, and a run of the other kind, are not where the range starts.
    let records = [
        record(DeployKind::Deploy, &ids[0], 0),
        record(DeployKind::Release, &ids[1], 0),
        record(DeployKind::Deploy, &ids[1], 1),
    ];
    let since = previous_success(&records, DeployKind::Deploy);
    assert_eq!(since, Some(ids[0].as_str()));
    let (shipped, _) = copy::commit_lines(main, since, &ids[2]).unwrap();
    let subjects: Vec<&str> = shipped
        .iter()
        .map(|(_, subject)| subject.as_str())
        .collect();
    assert_eq!(subjects, ["third", "second: a colon"]);
    assert_eq!(previous_success(&[], DeployKind::Deploy), None);
}
