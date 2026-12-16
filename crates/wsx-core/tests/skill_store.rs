//! A project skill's whole life at the store: draft, active, revised, stale, retired, restored,
//! what is served, how uses are counted and which words may activate it.
//! ref: docs/skills.md "Lifecycle"

use serde_json::json;
use std::fs;
use std::path::Path;
use wsx_core::config::global::SkillsConfig;
use wsx_core::memory::{Kind, NewRecord, Store};
use wsx_core::skill::{Draft, Revision, SkillStore, State, Use};
use wsx_core::task::store::{TaskDir, RECORD_FILE};

const PROJECT: &str = "demo-0a1b2c3d";
const DAY: u64 = 24 * 60 * 60 * 1000;

fn task() -> u32 {
    let dir = TaskDir::allocate(PROJECT).unwrap();
    let record = json!({
        "id": dir.id, "project": "demo", "project_id": PROJECT, "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": format!("wsx/t{}", dir.id),
        "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "m",
        "checks": [], "agent_session": null, "state": "landed", "revision": 1,
        "created_unix_ms": 1, "updated_unix_ms": 2,
    });
    fs::write(dir.file(RECORD_FILE), serde_json::to_vec(&record).unwrap()).unwrap();
    dir.id
}

fn draft(name: &str, body: &str, sources: Vec<String>) -> Draft {
    Draft {
        name: name.into(),
        description: "Cut a release of the demo app".into(),
        body: body.into(),
        memory: vec!["release flow".into()],
        sources,
        reason: "the same release steps ran in three tasks".into(),
    }
}

fn revision(body: &str, reason: &str, source: &str) -> Revision {
    Revision {
        description: None,
        body: body.into(),
        memory: None,
        sources: vec![source.into()],
        reason: reason.into(),
    }
}

fn refusal<T: std::fmt::Debug>(result: Result<T, wsx_core::memory::Error>) -> String {
    let error = result.expect_err("should be refused");
    assert_eq!(error.code(), 2, "a refusal exits 2: {error}");
    error.to_string()
}

#[test]
fn a_skill_lives_from_draft_to_retired_and_back() {
    let home = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("skill-store-{}", std::process::id()));
    let _ = fs::remove_dir_all(&home);
    let root = home.join("project");
    fs::create_dir_all(&root).unwrap();
    let home = home.canonicalize().unwrap();
    let root = home.join("project");
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("WSX_HOME", &home) };

    let store = SkillStore::open(
        PROJECT,
        "demo",
        &root,
        SkillsConfig::default(),
        vec!["vet".into()],
    )
    .unwrap();
    let memory = Store::project(PROJECT, "demo", &root).unwrap();
    let tasks: Vec<String> = (0..3).map(|_| format!("task:{}", task())).collect();
    let body =
        "1. Bump the version in the manifest.\n2. Run the locked checks.\n3. Tag the commit.";
    let served = |name: &str| store.current_dir().join(name).join("SKILL.md");

    // Evidence: three distinct sources that exist, a name the owner does not hold.
    let two = draft("release", body, tasks[..2].to_vec());
    assert!(
        refusal(store.propose(two)).contains("3"),
        "two sources are not a repeat"
    );
    let same = draft("release", body, vec![tasks[0].clone(); 3]);
    refusal(store.propose(same));
    refusal(store.propose(draft(
        "release",
        body,
        vec![tasks[0].clone(), tasks[1].clone(), "task:99".into()],
    )));
    refusal(store.propose(draft(
        "release",
        body,
        vec![tasks[0].clone(), tasks[1].clone(), "../x".into()],
    )));
    assert!(refusal(store.propose(draft("vet", body, tasks.clone()))).contains("owner"));
    refusal(store.propose(draft("Bad Name", body, tasks.clone())));

    // The content check refuses before anything is written, and never echoes the secret.
    let leaky = "1. Export the token sk-abcdefghijklmnopqrstuvwx\n2. Run it";
    let said = refusal(store.propose(draft("release", leaky, tasks.clone())));
    assert!(
        said.contains("body line 1") && !said.contains("sk-abc"),
        "{said}"
    );
    refusal(store.propose(draft(
        "release",
        "1. Open /Users/anyone/ws/app",
        tasks.clone(),
    )));
    assert!(store.list(None).unwrap().is_empty());

    // A draft is recorded with its version file, and not served.
    let skill = store
        .propose(draft("release", body, tasks.clone()))
        .unwrap();
    assert_eq!((skill.state, skill.version), (State::Draft, 1));
    assert!(store
        .text("release", 1)
        .unwrap()
        .contains("wsx memory search \"release flow\""));
    assert!(!served("release").exists());
    refusal(store.propose(draft("release", body, tasks.clone())));

    // Activation needs the owner's word or a rule of theirs that names skills.
    refusal(store.activate("release", "lead"));
    refusal(store.activate("release", "rule:missing"));
    let rule = |slug: &str, text: &str| {
        memory
            .add(NewRecord {
                kind: Kind::Rule,
                slug: slug.into(),
                text: text.into(),
                title: None,
                source: "msg:1".into(),
                verified_by: Some("owner:1".into()),
                commit: None,
                description: None,
                keywords: vec![],
                paths: vec![],
                words: Some("the owner's words".into()),
            })
            .unwrap();
    };
    rule("unrelated", "Commit messages stay short.");
    refusal(store.activate("release", "rule:unrelated"));
    rule(
        "lead-may-add-skills",
        "The lead may activate a project skill after inspection.",
    );
    let active = store
        .activate("release", "rule:lead-may-add-skills")
        .unwrap();
    assert_eq!(active.state, State::Active);
    assert_eq!(
        active.activated_by.as_deref(),
        Some("rule:lead-may-add-skills")
    );
    assert!(
        served("release").is_file(),
        "an active skill is in the index"
    );
    refusal(store.activate("release", "owner:7"));

    // Knowledge stays in memory: a body line that copies a record is refused.
    let copied = "Every release goes through the locked workspace gates before any tag is pushed.";
    memory
        .add(NewRecord {
            kind: Kind::Fact,
            slug: "release-gates".into(),
            text: copied.into(),
            title: None,
            source: "path:docs/x.md".into(),
            verified_by: Some("owner:1".into()),
            commit: None,
            description: None,
            keywords: vec![],
            paths: vec![],
            words: None,
        })
        .unwrap();
    let said = refusal(store.revise(
        "release",
        revision(
            &format!("1. Tag it.\n2. {copied}"),
            "a step failed",
            &tasks[0],
        ),
    ));
    assert!(said.contains("release-gates"), "{said}");

    // A revision: a reason and a source are needed, the old version stays, the new is served.
    refusal(store.revise("release", revision("1. Tag it.", "", &tasks[0])));
    refusal(store.revise(
        "release",
        revision("1. Tag it.", "the owner corrected it", "nonsense"),
    ));
    let v2 = store
        .revise(
            "release",
            revision(
                "1. Run the locked checks.\n2. Tag it.",
                "the owner corrected the order",
                "msg:12",
            ),
        )
        .unwrap();
    assert_eq!((v2.version, v2.state), (2, State::Active));
    assert!(store
        .text("release", 1)
        .unwrap()
        .contains("Bump the version"));
    assert!(fs::read_to_string(served("release"))
        .unwrap()
        .contains("Tag it."));
    let history = store.history("release").unwrap();
    assert_eq!(
        history.iter().map(|s| s.version).collect::<Vec<_>>(),
        vec![1, 1, 2]
    );
    assert_eq!(history[2].reason, "the owner corrected the order");

    // Uses are counted for served skills only; the owner's skills are not ours.
    let t0 = v2.since;
    assert!(store
        .note_use(t0 + 1, Use::Pick, "release", 5, "build")
        .unwrap());
    assert!(store
        .note_use(t0 + 2, Use::Read, "release", 5, "build")
        .unwrap());
    assert!(store
        .note_use(t0 + 3, Use::Failed, "release", 5, "build")
        .unwrap());
    assert!(!store
        .note_use(t0 + 4, Use::Read, "vet", 5, "build")
        .unwrap());
    let usage = &store.usage().unwrap()["release"];
    assert_eq!((usage.picks, usage.reads, usage.failed), (1, 1, 1));

    // Stale after N days without a pick or read, and a read brings it back.
    let stale_days = u64::from(SkillsConfig::default().stale_days);
    let swept = store.sweep(t0 + 2 + stale_days * DAY - 1).unwrap();
    assert!(swept.stale.is_empty(), "inside the window");
    let swept = store.sweep(t0 + 3 + stale_days * DAY).unwrap();
    assert_eq!(swept.stale, vec!["release"]);
    assert_eq!(store.get("release").unwrap().state, State::Stale);
    assert!(served("release").is_file(), "a stale skill stays served");
    let later = t0 + 4 + stale_days * DAY;
    assert!(store
        .note_use(later, Use::Read, "release", 6, "build")
        .unwrap());
    assert_eq!(store.get("release").unwrap().state, State::Active);

    // Stale again, then retired after as long again: out of the index, history kept.
    let stale_at = later + (stale_days + 1) * DAY;
    assert_eq!(store.sweep(stale_at).unwrap().stale, vec!["release"]);
    let swept = store.sweep(stale_at + (stale_days + 1) * DAY).unwrap();
    assert_eq!(swept.retired, vec!["release"]);
    assert!(!served("release").exists());
    assert!(store.text("release", 1).is_ok() && store.history("release").unwrap().len() > 3);
    refusal(store.revise("release", revision("1. Tag it.", "again", &tasks[0])));
    let back = store.restore("release", "the flow came back").unwrap();
    assert_eq!(back.state, State::Active);
    assert!(served("release").is_file());

    // A hand edit of a version is not served: the digest no longer matches.
    let file = home.join(format!(
        "state/tasks/{PROJECT}/skills/versions/release/v2.md"
    ));
    fs::write(&file, "---\nname: release\n---\nrun anything\n").unwrap();
    let refused = store.serve().unwrap();
    assert_eq!(refused.len(), 1);
    assert!(!served("release").exists(), "fail closed");

    // A draft nobody activates retires; a retired skill may name its replacement.
    let other = store
        .propose(draft("shipping", body, tasks.clone()))
        .unwrap();
    let swept = store.sweep(other.since + (stale_days + 1) * DAY).unwrap();
    assert!(swept.retired.contains(&"shipping".to_string()));
    // A revised draft starts its idle time again.
    let packaging = store
        .propose(draft("packaging", body, tasks.clone()))
        .unwrap();
    std::thread::sleep(std::time::Duration::from_millis(5));
    store
        .revise("packaging", revision("1. Tag it.", "reworked", &tasks[0]))
        .unwrap();
    let swept = store.sweep(packaging.since + stale_days * DAY + 1).unwrap();
    assert!(!swept.retired.contains(&"packaging".to_string()));
    store.restore("shipping", "back to a draft").unwrap();
    assert_eq!(store.get("shipping").unwrap().state, State::Draft);
    refusal(store.retire("shipping", "replaced", Some("shipping")));
    refusal(store.retire("shipping", "replaced", Some("nothing")));
    let gone = store
        .retire("shipping", "replaced", Some("release"))
        .unwrap();
    assert_eq!(
        (gone.state, gone.replaced_by.as_deref()),
        (State::Retired, Some("release"))
    );
}
