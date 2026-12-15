//! Pictures and videos are wsx's own data (a look's `captures/`), never the repository's: a land
//! refuses a branch whose commits add one, even one a later commit deletes, unless `tasks.media`
//! allows the path; the worker's checks fail with the same list first; and a look picture written
//! to `.work/look/` is kept in `captures/` while the copy stays clean. Through the real CLI and
//! the fake worker. ref: docs/tasks.md "Looks"
mod common;

use common::Fixture;
use std::fs;
use std::path::{Path, PathBuf};

fn copy_of(fixture: &Fixture, id: &str) -> PathBuf {
    PathBuf::from(
        fixture.json(&["task", "show", id, "--json"])["record"]["working_copy"]
            .as_str()
            .expect("a working copy"),
    )
}

/// `git` in the task's copy.
fn in_copy(fixture: &Fixture, copy: &Path, args: &[&str]) -> String {
    let output = fixture
        .command(Path::new("git"))
        .arg("-C")
        .arg(copy)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.invalid"])
        .args(args)
        .output()
        .expect("run git");
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8_lossy(&output.stdout).trim().to_string()
}

/// A ready task whose branch adds `docs/Shot.PNG` in one commit and deletes it in the next.
fn task_with_a_picture_history(fixture: &Fixture) -> String {
    let id = fixture.new_task("WORK a.txt");
    fixture.settled(&id);
    let copy = copy_of(fixture, &id);
    fs::create_dir_all(copy.join("docs")).unwrap();
    fs::write(copy.join("docs/Shot.PNG"), "not a picture").unwrap();
    in_copy(fixture, &copy, &["add", "docs/Shot.PNG"]);
    in_copy(fixture, &copy, &["commit", "-qm", "a picture"]);
    in_copy(fixture, &copy, &["rm", "-q", "docs/Shot.PNG"]);
    in_copy(fixture, &copy, &["commit", "-qm", "no picture"]);
    id
}

#[test]
fn a_land_refuses_a_picture_in_any_commit_unless_the_project_allows_the_path() {
    let fixture = Fixture::new();
    let id = task_with_a_picture_history(&fixture);
    let main_before = fixture.git(&["rev-parse", "main"]);
    let refused = fixture.wsx(&["task", "land", &id, "--json"]);
    assert!(!refused.status.success(), "{refused:?}");
    let said = String::from_utf8_lossy(&refused.stdout);
    assert!(said.contains("docs/Shot.PNG"), "{said}");
    assert_eq!(fixture.git(&["rev-parse", "main"]), main_before);

    let allowed = Fixture::with_tasks_config("  media: [\"docs/*.PNG\"]\n");
    let id = task_with_a_picture_history(&allowed);
    let landed = allowed.wsx(&["task", "land", &id, "--json"]);
    assert!(
        landed.status.success(),
        "{}{}",
        String::from_utf8_lossy(&landed.stdout),
        String::from_utf8_lossy(&landed.stderr)
    );
}

#[test]
fn the_workers_checks_fail_with_the_pictures_its_commits_add() {
    let fixture = Fixture::new();
    let id = fixture.new_task("WORK shot.png");
    let failed = fixture.wait_task(&id, "the picture fails the checks", |task| {
        let text = task["log"]
            .as_str()
            .and_then(|path| fs::read_to_string(path).ok())
            .unwrap_or_default();
        (text.contains("shot.png") && text.contains("pictures or videos")).then_some(text)
    });
    assert!(failed.contains("shot.png"), "{failed}");
}

#[test]
fn a_look_picture_in_the_scratch_folder_is_kept_and_leaves_the_copy_clean() {
    let fixture = Fixture::new();
    let id = fixture.new_task("WORK a.txt LOOK .work/look/screen.png");
    let task = fixture.settled(&id);
    let captures = Path::new(task["log"].as_str().expect("the log"))
        .parent()
        .expect("the task folder")
        .join("captures");
    let kept: Vec<_> = fs::read_dir(&captures)
        .unwrap_or_else(|error| panic!("{}: {error}", captures.display()))
        .collect();
    assert_eq!(kept.len(), 1, "{kept:?}");
    let copy = copy_of(&fixture, &id);
    assert!(copy.join(".work/look/screen.png").is_file());
    assert_eq!(
        in_copy(
            &fixture,
            &copy,
            &["status", "--porcelain", "--untracked-files=all"]
        ),
        ""
    );
}
