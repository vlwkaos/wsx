//! The pictures wsx sends the owner (a look's `captures/`) are wsx's own data, never the
//! repository's: a land refuses a branch whose commits add a file with the bytes of one of them,
//! under any name and even one a later commit deletes; any other image lands; the worker's checks
//! fail with the same list first; and a look picture written to `.work/look/` is kept in
//! `captures/` while the copy stays clean. Through the real CLI and the fake worker.
//! A land also refuses a commit that adds a file under a skill folder (`.claude/skills/`): a
//! project's skills are wsx's own data, never the repository's.
//! ref: docs/tasks.md "Looks"; docs/skills.md "Store"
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

/// A ready task that showed `.work/look/screen.png`, and the bytes wsx kept of it.
fn task_with_a_look(fixture: &Fixture) -> (String, Vec<u8>) {
    let id = fixture.new_task("WORK a.txt LOOK .work/look/screen.png");
    let task = fixture.settled(&id);
    let captures = Path::new(task["log"].as_str().expect("the log"))
        .parent()
        .expect("the task folder")
        .join("captures");
    let kept = fs::read_dir(&captures).unwrap().next().unwrap().unwrap();
    (id, fs::read(kept.path()).unwrap())
}

/// Commit `bytes` at `path` in the task's copy.
fn commit_file(fixture: &Fixture, id: &str, path: &str, bytes: &[u8]) {
    let copy = copy_of(fixture, id);
    fs::create_dir_all(copy.join(path).parent().unwrap()).unwrap();
    fs::write(copy.join(path), bytes).unwrap();
    in_copy(fixture, &copy, &["add", path]);
    in_copy(fixture, &copy, &["commit", "-qm", path]);
}

fn land_refused(fixture: &Fixture, id: &str) -> String {
    let main_before = fixture.git(&["rev-parse", "main"]);
    let refused = fixture.wsx(&["task", "land", id, "--json"]);
    assert!(!refused.status.success(), "{refused:?}");
    assert_eq!(fixture.git(&["rev-parse", "main"]), main_before);
    String::from_utf8_lossy(&refused.stdout).to_string()
}

#[test]
fn a_land_refuses_a_copy_of_a_look_picture_under_any_name() {
    let fixture = Fixture::new();
    let (id, bytes) = task_with_a_look(&fixture);
    commit_file(&fixture, &id, "assets/renamed.dat", &bytes);
    let said = land_refused(&fixture, &id);
    assert!(said.contains("assets/renamed.dat"), "{said}");
    assert!(said.contains(".work/look/"), "{said}");
}

#[test]
fn a_land_refuses_a_look_picture_a_later_commit_deletes() {
    let fixture = Fixture::new();
    let (id, bytes) = task_with_a_look(&fixture);
    commit_file(&fixture, &id, "docs/Shot.PNG", &bytes);
    let copy = copy_of(&fixture, &id);
    in_copy(&fixture, &copy, &["rm", "-q", "docs/Shot.PNG"]);
    in_copy(&fixture, &copy, &["commit", "-qm", "no picture"]);
    let said = land_refused(&fixture, &id);
    assert!(said.contains("docs/Shot.PNG"), "{said}");
}

#[test]
fn a_land_refuses_a_skill_added_to_the_repository() {
    let fixture = Fixture::new();
    let id = fixture.new_task("WORK a.txt");
    fixture.settled(&id);
    commit_file(
        &fixture,
        &id,
        ".claude/skills/release/SKILL.md",
        b"---\nname: release\n---\n",
    );
    let said = land_refused(&fixture, &id);
    assert!(said.contains(".claude/skills/release/SKILL.md"), "{said}");
    assert!(said.contains("wsx skill propose"), "{said}");
}

#[test]
fn a_land_lets_other_images_in() {
    let fixture = Fixture::new();
    let (id, _) = task_with_a_look(&fixture);
    commit_file(
        &fixture,
        &id,
        "assets/icon.png",
        b"an icon no message carried",
    );
    commit_file(&fixture, &id, "tests/fixture.jpg", b"a fixture");
    let landed = fixture.wsx(&["task", "land", &id, "--json"]);
    assert!(
        landed.status.success(),
        "{}{}",
        String::from_utf8_lossy(&landed.stdout),
        String::from_utf8_lossy(&landed.stderr)
    );
}

#[test]
fn the_workers_checks_fail_with_the_look_pictures_its_commits_add() {
    let fixture = Fixture::new();
    let id = fixture.new_task("WORK a.txt LOOK .work/look/screen.png LOOKCOPY docs/shot.png");
    let failed = fixture.wait_task(&id, "the copy fails the checks", |task| {
        let text = task["log"]
            .as_str()
            .and_then(|path| fs::read_to_string(path).ok())
            .unwrap_or_default();
        (text.contains("docs/shot.png") && text.contains("copies of pictures")).then_some(text)
    });
    assert!(failed.contains("docs/shot.png"), "{failed}");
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
