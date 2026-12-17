//! A new task copy clones its build output from the seed, the copy that landed last, and keeps
//! its folders' mtimes, so cargo finds the tree built. The reclaimer gives a copy's own output
//! back by cloning the seed again. ref: docs/tasks.md "Build output"
#![cfg(target_os = "macos")]

use std::fs;
use std::path::Path;
use std::process::Command;
use std::time::{Duration, SystemTime};
use wsx_core::task::{build, copy};

fn git(dir: &Path, args: &[&str]) {
    let done = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"])
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(done.status.success(), "{args:?}: {done:?}");
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_default()
}

#[test]
fn a_new_copy_clones_the_seed_and_the_reclaimer_clones_it_again() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let main = root.join("proj");
    fs::create_dir(&main).unwrap();
    git(&main, &["init", "-q"]);
    write(&main.join(".gitignore"), "target/\n.env\n.work/\n");
    write(&main.join("crates/a/x.rs"), "fn main() {}\n");
    git(&main, &["add", "."]);
    git(&main, &["commit", "-q", "-m", "start"]);
    write(&main.join(".env"), "old\n");
    write(&main.join("target/debug/deps/lib.rlib"), "main's build");

    // ^ Before any land there is no seed: a new copy has main's build output.
    let first = root.join("first");
    copy::create_detached(&main, "HEAD", &first).unwrap();
    assert_eq!(
        read(&first.join("target/debug/deps/lib.rlib")),
        "main's build"
    );

    // ^ The landed copy built the tree and its folder has an mtime of its own.
    write(&first.join("target/debug/deps/lib.rlib"), "landed build");
    write(&first.join("target/debug/incremental/unit"), "not cloned");
    write(&first.join(".work/note"), "scratch");
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    fs::File::open(first.join("crates/a"))
        .unwrap()
        .set_modified(long_ago)
        .unwrap();
    copy::seed(&main, &first).unwrap();
    let seed = build::seed_path(&main).unwrap();
    assert!(!seed.join(".git").exists() && !seed.join(".work").exists());
    assert!(!seed.join("target/debug/incremental").exists());

    // ^ Main has since changed what git ignores: that is not taken from the seed.
    write(&main.join(".env"), "fresh\n");
    let second = root.join("second");
    copy::create_detached(&main, "HEAD", &second).unwrap();
    assert_eq!(
        read(&second.join("target/debug/deps/lib.rlib")),
        "landed build"
    );
    assert_eq!(read(&second.join(".env")), "fresh\n");
    let kept = fs::metadata(second.join("crates/a"))
        .unwrap()
        .modified()
        .unwrap();
    assert_eq!(kept, long_ago, "a clone keeps the folders' mtimes");

    // ^ The copy built on its own; the reclaimer takes that and clones the seed again.
    std::thread::sleep(Duration::from_millis(20));
    write(&second.join("target/debug/deps/own"), "its own");
    assert!(build::reset_target(&main, &second));
    assert!(!second.join("target/debug/deps/own").exists());
    assert_eq!(
        read(&second.join("target/debug/deps/lib.rlib")),
        "landed build"
    );
    assert!(
        !build::reset_target(&main, &second),
        "nothing of its own to give back"
    );

    // ^ A land makes another seed: a copy cloned from the old one now holds the only copy of
    // what it built, even when it built nothing since the clone.
    write(&second.join("target/debug/deps/own2"), "its own again");
    assert!(build::reset_target(&main, &second));
    copy::seed(&main, &first).unwrap();
    assert!(
        build::reset_target(&main, &second),
        "a copy cloned from an older seed has its own output"
    );
    assert!(
        !build::reset_target(&main, &second),
        "cloned from the new seed, nothing of its own"
    );

    // ^ A seed no land refreshed goes after the idle time, and never when that is zero.
    assert!(!build::drop_seed(&main, Duration::ZERO));
    assert!(seed.exists());
    assert!(build::drop_seed(&main, Duration::from_nanos(1)));
    assert!(!seed.exists());
}

/// The last check passed: the copy's build output is removed after the seed is made from it. The
/// seed outlives it, a copy without output makes no seed that would replace it, and the copy's
/// next build starts from the seed again (`build::warm`). ref: docs/tasks.md "Build output"
#[test]
fn the_seed_made_before_the_output_goes_warms_the_copy_again() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let main = root.join("proj");
    fs::create_dir(&main).unwrap();
    git(&main, &["init", "-q"]);
    write(&main.join(".gitignore"), "target/\n");
    write(&main.join("a.txt"), "a\n");
    git(&main, &["add", "."]);
    git(&main, &["commit", "-q", "-m", "start"]);
    let first = root.join("first");
    copy::create_detached(&main, "HEAD", &first).unwrap();
    write(&first.join("target/debug/deps/lib.rlib"), "checked build");

    copy::seed(&main, &first).unwrap();
    fs::remove_dir_all(first.join("target")).unwrap();
    // ^ Land finds no build output in the copy: the seed stays.
    copy::seed(&main, &first).unwrap();
    let seed = build::seed_path(&main).unwrap();
    assert_eq!(
        read(&seed.join("target/debug/deps/lib.rlib")),
        "checked build"
    );

    // ^ A copy with its output keeps it; one without gets the seed's.
    build::warm(&main, &first);
    assert_eq!(
        read(&first.join("target/debug/deps/lib.rlib")),
        "checked build"
    );
    write(&first.join("target/debug/deps/lib.rlib"), "newer");
    build::warm(&main, &first);
    assert_eq!(read(&first.join("target/debug/deps/lib.rlib")), "newer");
}

#[test]
fn a_folder_that_is_not_the_seed_is_never_read_replaced_or_removed() {
    let root = tempfile::tempdir().unwrap();
    let root = root.path().canonicalize().unwrap();
    let main = root.join("app");
    fs::create_dir(&main).unwrap();
    git(&main, &["init", "-q"]);
    write(&main.join(".gitignore"), "target/\n");
    write(&main.join("a.txt"), "a\n");
    git(&main, &["add", "."]);
    git(&main, &["commit", "-q", "-m", "start"]);
    write(&main.join("target/debug/deps/lib.rlib"), "main's build");

    // ^ The user's own project `app-seed` next to `app`, old, with a `target/` of its own.
    let theirs = root.join("app-seed");
    write(&theirs.join("target/debug/deps/lib.rlib"), "theirs");
    write(&theirs.join("seeds.sql"), "insert");
    let half = root.join("app-seed-new-1");
    write(&half.join("data"), "theirs too");
    let long_ago = SystemTime::UNIX_EPOCH + Duration::from_secs(1_000_000_000);
    for folder in [&theirs, &half] {
        fs::File::open(folder)
            .unwrap()
            .set_modified(long_ago)
            .unwrap();
    }

    assert!(!build::drop_seed(&main, Duration::from_nanos(1)));
    assert_eq!(read(&theirs.join("seeds.sql")), "insert");
    assert_eq!(read(&half.join("data")), "theirs too");

    // ^ A new copy takes main's build output, not theirs.
    let first = root.join("first");
    copy::create_detached(&main, "HEAD", &first).unwrap();
    assert_eq!(
        read(&first.join("target/debug/deps/lib.rlib")),
        "main's build"
    );
    assert!(!first.join("seeds.sql").exists());

    // ^ A land does not replace it: there is no seed.
    assert!(copy::seed(&main, &first).is_err());
    assert_eq!(read(&theirs.join("seeds.sql")), "insert");
    assert_eq!(read(&theirs.join("target/debug/deps/lib.rlib")), "theirs");
}
