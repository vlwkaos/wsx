//! What of the project memory only wsx's hosts call, so `scripts/test-memory.py` cannot reach it:
//! the commit a task landed with, a memo captured for another project's lead, a conversation's
//! handoff notes, the deletion rule at a land and the rules a goal chat hands back.
//! ref: docs/memory.md "Capture", "Deletion"

use serde_json::json;
use std::fs;
use std::path::Path;
use std::process::Command;
use wsx_core::memory::manage::{self, Land};
use wsx_core::memory::{Kind, NewRecord, Store};
use wsx_core::task::store::{project_id, TaskDir, RECORD_FILE};
use wsx_core::task::LogEvent;

fn git(root: &Path, args: &[&str]) -> String {
    let done = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .output()
        .expect("run git");
    assert!(done.status.success(), "git {args:?}: {done:?}");
    String::from_utf8_lossy(&done.stdout).trim().to_string()
}

/// A task of `project` in `state`, with the commit it landed when it has one.
fn task(project: &str, state: &str, commit: Option<&str>) -> TaskDir {
    let dir = TaskDir::allocate(project).unwrap();
    let record = json!({
        "id": dir.id, "project": "demo", "project_id": project, "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": format!("wsx/t{}", dir.id),
        "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "m",
        "checks": [], "agent_session": null, "state": state, "revision": 1,
        "created_unix_ms": 1, "updated_unix_ms": 2,
    });
    fs::write(dir.file(RECORD_FILE), serde_json::to_vec(&record).unwrap()).unwrap();
    if let Some(commit) = commit {
        let commit = commit.to_string();
        dir.append(LogEvent::Landed { commit }).unwrap();
    }
    dir
}

#[test]
fn a_land_captures_memos_and_deletes_what_is_past() {
    let home = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("memory-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    let root = home.join("project");
    let other = home.join("other");
    for dir in [&root.join("src"), &other, &home.join("config")] {
        fs::create_dir_all(dir).unwrap();
    }
    let home = home.canonicalize().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("WSX_HOME", &home) };
    fs::write(
        home.join("config/config-v2.toml"),
        format!("groups = []\n[[projects]]\nname = \"Other One\"\npath = {other:?}\n"),
    )
    .unwrap();

    git(&root, &["init", "-q"]);
    for file in ["gone.rs", "kept.rs", "held.rs", "src/a.rs"] {
        fs::write(root.join(file), file).unwrap();
    }
    git(&root, &["add", "."]);
    git(&root, &["commit", "-qm", "one"]);
    git(&root, &["rm", "-q", "gone.rs"]);
    git(&root, &["commit", "-qm", "two"]);
    let head = git(&root, &["rev-parse", "HEAD"]);

    const PROJECT: &str = "demo-0a1b2c3d";
    let store = Store::project(PROJECT, "demo", &root).unwrap();

    // The commit of a landed task; a closed one has none.
    let landed = task(PROJECT, "landed", Some(&head));
    let read = |dir: &TaskDir| manage::landed_commit(dir, &dir.read_record().unwrap());
    assert_eq!(read(&landed).as_deref(), Some(head.as_str()));
    assert_eq!(read(&task(PROJECT, "closed", Some(&head))), None);

    // One fact per landed task, each about other paths.
    let capture = |project: Option<&str>, n: u32, memo: &str, paths: &[&str]| {
        let paths: Vec<String> = paths.iter().map(|p| p.to_string()).collect();
        manage::capture(&store, project, n, memo, Some(&head), &paths)
            .unwrap()
            .record
    };
    let fact = |memo: &str, paths: &[&str]| {
        let n = task(PROJECT, "landed", Some(&head)).id;
        let record = capture(None, n, memo, paths);
        assert_eq!(record.kind, Kind::Fact, "{memo}");
        record.slug
    };
    let gone = fact("aardvark digs", &["gone.rs"]);
    let kept = fact("bison grazes", &["kept.rs"]);
    let held = fact("civet hides", &["held.rs"]);
    let half = fact("dingo runs", &["gone.rs", "kept.rs"]);
    let globbed = fact("egret wades", &["src/**"]);

    // A task another project's lead ran there: verified there, and no number heads its slug.
    let theirs = project_id("Other One", &other);
    let n = task(&theirs, "landed", Some(&head)).id;
    let foreign = capture(Some("Other One"), n, "ferret darts", &["gone.rs"]);
    assert_eq!(
        (foreign.kind, foreign.verified_by.as_deref()),
        (Kind::Fact, Some(format!("task:Other One#{n}").as_str()))
    );
    assert!(
        foreign.slug.starts_with(&format!("memo-in-other-one-{n}-")),
        "{}",
        foreign.slug
    );
    assert_eq!(foreign.commit.as_deref(), Some(head.as_str()));

    // Handoff notes over the text limit keep their head and name the whole; one text, one record.
    let long = "gibbon ".repeat(2000);
    let whole = Path::new("/notes/rotate-notes.md");
    let add = || manage::add_episode(&store, "rotation-99", "task:99", &long, whole).unwrap();
    let first = add();
    assert!(first.written && first.record.kind == Kind::Episode);
    assert!(first.record.text.len() <= store.text_bytes());
    assert!(
        first.record.text.ends_with(&format!(
            "\n[cut: {} bytes; the whole is in /notes/rotate-notes.md]",
            long.len()
        )),
        "{}",
        first.record.text
    );
    assert!(first.record.slug.starts_with("rotation-99-"));
    assert!(!add().written);

    // At a land: a fact whose paths are all gone, or all held by the land's own, is deleted.
    let own = task(PROJECT, "landed", Some(&head)).id;
    let mine = capture(None, own, "heron waits", &["held.rs"]).slug;
    let paths = vec!["held.rs".to_string()];
    let swept = manage::sweep(
        &store,
        Some(&Land {
            task: own,
            commit: &head,
            paths: &paths,
        }),
    )
    .unwrap();
    let mut deleted = swept.records;
    deleted.sort();
    let mut past = vec![gone, held];
    past.sort();
    assert_eq!(deleted, past);
    for slug in [kept, half, globbed, mine, foreign.slug, first.record.slug] {
        store.get(&slug).unwrap();
    }

    // The rules decided since a time, oldest first, as their lines of decisions.md.
    let rule = |slug: &str, words: &str| {
        let new = NewRecord {
            kind: Kind::Rule,
            slug: slug.into(),
            text: words.into(),
            title: None,
            source: "msg:1".into(),
            verified_by: Some("owner:1".into()),
            commit: None,
            description: None,
            keywords: Vec::new(),
            paths: Vec::new(),
            words: None,
        };
        let record = manage::add(&store, new, None).unwrap().record;
        std::thread::sleep(std::time::Duration::from_millis(5));
        record.decided.unwrap()
    };
    rule("before", "Ibis stands");
    let since = rule("then", "Jackal\ncalls");
    rule("after", "Kudu leaps");
    let day = wsx_core::task::text::day_of(since);
    assert_eq!(
        manage::rules_since(&store, since).unwrap(),
        [format!("{day} Jackal calls"), format!("{day} Kudu leaps")]
    );
    // ^ A pass leaves no folder; a failed run keeps it to read.
    let _ = fs::remove_dir_all(&home);
}
