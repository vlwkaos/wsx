//! What the owner is shown of a private chat's copy is what Apply writes, whatever the copy's
//! agent put in it. ref: docs/tasks.md "Private chats"

use std::path::Path;
use std::process::Command;
use wsx_core::task::{chats, private_copy};

fn git(dir: &Path, args: &[&str]) {
    let done = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"])
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(done.status.success(), "{args:?}: {done:?}");
}

#[test]
fn apply_writes_only_what_the_owner_was_shown() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("private-copy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", root.join("state")) };
    let main = root.join("project");
    std::fs::create_dir(&main).unwrap();
    git(&main, &["init", "-q"]);
    std::fs::write(main.join("run.sh"), "echo start\n").unwrap();
    // ^ git's own diff of a working file would show `$Id: … $` as `$Id$`.
    std::fs::write(main.join(".gitattributes"), "run.sh ident\n").unwrap();
    std::fs::create_dir(main.join("lib")).unwrap();
    std::fs::write(main.join("lib/one"), "one\n").unwrap();
    git(&main, &["add", "."]);
    git(&main, &["commit", "-q", "-m", "start"]);
    chats::create("demo-1", "secret", None, None, false).unwrap();
    let dir = chats::open_chat("secret").unwrap();
    let (copy, made) = private_copy::ensure(&dir, &main).unwrap().unwrap();
    assert!(made);

    // ^ A link, or a repository made inside the copy, is counted and refuses the whole Apply.
    std::os::unix::fs::symlink("/etc/hosts", copy.join("hosts")).unwrap();
    let refused = private_copy::apply(&dir, None).unwrap_err();
    assert!(refused.to_string().contains("hosts is a link"), "{refused}");
    std::fs::remove_file(copy.join("hosts")).unwrap();
    std::fs::create_dir(copy.join("tool")).unwrap();
    git(&copy.join("tool"), &["init", "-q"]);
    std::fs::write(copy.join("tool/work.txt"), "work\n").unwrap();
    assert_eq!(private_copy::pending(&dir).unwrap(), 1);
    let refused = private_copy::apply(&dir, None).unwrap_err();
    assert!(refused.to_string().contains("tool/ is a link"), "{refused}");
    assert!(!main.join("hosts").exists() && !main.join("tool").exists());
    std::fs::remove_dir_all(copy.join("tool")).unwrap();

    // ^ The copy's own attributes would have its patch say only that a binary file differs.
    std::fs::write(copy.join(".gitattributes"), "* binary\n").unwrap();
    std::fs::write(copy.join("run.sh"), "echo shown\n").unwrap();
    // ^ A file where a folder was.
    std::fs::remove_dir_all(copy.join("lib")).unwrap();
    std::fs::write(copy.join("lib"), "all of it\n").unwrap();
    let shown = private_copy::changes(&dir).unwrap().unwrap();
    let patch = &shown
        .files
        .iter()
        .find(|f| f.path == "run.sh")
        .unwrap()
        .patch;
    assert!(patch.contains("+echo shown"), "{patch}");

    // ^ The agent goes on after the owner looked.
    let later = "echo later\n# $Id: unseen $\n";
    std::fs::write(copy.join("run.sh"), later).unwrap();
    let refused = private_copy::apply(&dir, Some(&shown.seal)).unwrap_err();
    assert!(refused.to_string().contains("moved"), "{refused}");
    assert_eq!(
        std::fs::read_to_string(main.join("run.sh")).unwrap(),
        "echo start\n"
    );

    // ^ The patch is of the bytes the seal names: its lines are the ones Apply writes.
    let shown = private_copy::changes(&dir).unwrap().unwrap();
    let patch = &shown
        .files
        .iter()
        .find(|f| f.path == "run.sh")
        .unwrap()
        .patch;
    let added: String = patch
        .lines()
        .filter_map(|line| line.strip_prefix('+'))
        .map(|line| format!("{line}\n"))
        .collect();
    assert_eq!(added, later, "{patch}");
    assert_eq!(private_copy::apply(&dir, Some(&shown.seal)).unwrap(), 4);
    assert_eq!(std::fs::read_to_string(main.join("run.sh")).unwrap(), added);
    assert_eq!(
        std::fs::read_to_string(main.join("lib")).unwrap(),
        "all of it\n"
    );
    let _ = std::fs::remove_dir_all(&root);
}
