//! A task's To check items exist from `ready`: a new revision replaces the open ones, an answer
//! before the land stays after it and the land adds none, and a task closed before it landed
//! takes its open items with it. Real files in a temp state folder. ref: docs/tasks.md "To check"

use std::fs;
use wsx_core::task::checks::{self, CheckState};
use wsx_core::task::HumanVerify;

const PROJECT: &str = "demo-0a1b2c3d";

fn verify(check: &str) -> HumanVerify {
    HumanVerify {
        check: check.into(),
        place: "/orders".into(),
        captures: vec![],
        poster: String::new(),
        pass_if: format!("{check} looks right"),
    }
}

fn open(task: u32) -> Vec<(String, String, u32)> {
    checks::open_items(PROJECT)
        .unwrap()
        .into_iter()
        .filter(|item| item.task == task)
        .map(|item| (item.id, item.check, item.revision))
        .collect()
}

#[test]
fn items_exist_from_ready_and_follow_the_revisions() {
    let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("checks-ready-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    fs::create_dir_all(&state).unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", state.canonicalize().unwrap()) };

    // ^ Ready at r1: both items are open before any land, and asking again adds none.
    let first = [verify("sort"), verify("filter")];
    assert_eq!(
        checks::collect(PROJECT, 4, 1, "r1-commit", &first, false)
            .unwrap()
            .len(),
        2
    );
    assert!(checks::collect(PROJECT, 4, 1, "r1-commit", &first, false)
        .unwrap()
        .is_empty());
    assert_eq!(open(4).len(), 2);

    // ^ A pass before the land stays passed; the land writes its commit and adds nothing.
    let sort = open(4)[0].0.clone();
    checks::close(
        PROJECT,
        std::slice::from_ref(&sort),
        CheckState::Passed,
        None,
    )
    .unwrap();
    checks::landed(PROJECT, 4, 1, "landed-commit").unwrap();
    let items = checks::read(PROJECT).unwrap();
    assert_eq!(items.len(), 2);
    assert!(items.iter().all(|item| item.commit == "landed-commit"));
    assert_eq!(
        items.iter().find(|item| item.id == sort).unwrap().state,
        CheckState::Passed
    );
    assert_eq!(open(4).len(), 1);
    assert!(
        checks::collect(PROJECT, 4, 1, "landed-commit", &first, false)
            .unwrap()
            .is_empty()
    );
    assert_eq!(checks::read(PROJECT).unwrap().len(), 2);

    // ^ A new revision replaces the open item of r1 and leaves the passed one; another task's
    // items are not touched; ids go on after the withdrawn row.
    checks::collect(PROJECT, 5, 1, "other", &[verify("other")], false).unwrap();
    let second =
        checks::collect(PROJECT, 4, 2, "r2-commit", &[verify("sort again")], false).unwrap();
    assert_eq!(second.len(), 1);
    assert_eq!(open(4).iter().map(|item| item.2).collect::<Vec<_>>(), [2]);
    assert_eq!(open(5).len(), 1);
    let ids: Vec<String> = checks::read(PROJECT)
        .unwrap()
        .into_iter()
        .map(|item| item.id)
        .collect();
    assert_eq!(ids.len(), 3, "the withdrawn item is not listed");
    assert_eq!(second[0].id, "c4", "an id is never reused");

    // ^ A task closed before it landed takes its open items; a passed one stays.
    checks::withdraw_open(PROJECT, 4).unwrap();
    assert!(open(4).is_empty());
    assert!(checks::read(PROJECT)
        .unwrap()
        .iter()
        .any(|item| item.id == sort));
    assert_eq!(open(5).len(), 1);

    // ^ The revision a land's rebase makes carries the same items: the pass stays, the open
    // one stays open, none is added or withdrawn, and the land names its commit on both.
    let same = [verify("sort"), verify("filter")];
    checks::collect(PROJECT, 6, 1, "r1", &same, false).unwrap();
    let pass = open(6)[0].0.clone();
    checks::close(
        PROJECT,
        std::slice::from_ref(&pass),
        CheckState::Passed,
        None,
    )
    .unwrap();
    let before = checks::read(PROJECT).unwrap().len();
    checks::collect(PROJECT, 6, 2, "r2", &same, true).unwrap();
    assert_eq!(checks::read(PROJECT).unwrap().len(), before, "no duplicate");
    assert_eq!(open(6).len(), 1);
    checks::landed(PROJECT, 6, 2, "landed").unwrap();
    let mine: Vec<_> = checks::read(PROJECT)
        .unwrap()
        .into_iter()
        .filter(|item| item.task == 6)
        .collect();
    assert!(mine
        .iter()
        .all(|item| item.revision == 2 && item.commit == "landed"));
    let passed = mine.iter().find(|item| item.id == pass).unwrap();
    assert_eq!(passed.state, CheckState::Passed);
    // ^ A check the carrying revision adds is added; one it drops is withdrawn.
    checks::collect(PROJECT, 6, 3, "r3", &[verify("sort"), verify("new")], true).unwrap();
    assert_eq!(
        open(6)
            .iter()
            .map(|item| item.1.as_str())
            .collect::<Vec<_>>(),
        ["new"]
    );

    let _ = fs::remove_dir_all(&state);
}
