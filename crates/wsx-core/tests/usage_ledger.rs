//! The usage ledger's age bound on a small file (docs/web-client-tasks.md "Usage"): an append
//! whose first line is past the 40 days, or cut short by a crash, writes the kept lines again
//! first. The size bound and the host's appends are `crates/wsx/tests/usage_ledger.rs`.

use std::fs;
use std::os::unix::fs::DirBuilderExt;
use wsx_core::usage::{Ledger, Role, Turn};

const DAY_MS: u64 = 86_400_000;

fn turn(at_ms: u64) -> Turn {
    Turn {
        at_ms,
        role: Role::Worker,
        workstream: Some(1),
        companion: None,
        adapter: "pi".into(),
        model: "deepseek-v4.1-flash".into(),
        subscription: "opencode-go".into(),
        cost_micro_usd: 10,
        input_tokens: 1,
        cache_read_tokens: 2,
        cache_creation_tokens: 3,
        output_tokens: 4,
    }
}

#[test]
fn an_old_or_cut_first_line_goes_at_the_next_append() {
    let dir = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("usage-age-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .unwrap();
    let ledger = Ledger::at(&dir);
    let now = 1_800_000_000_000;
    let at = |days: u64| now - days * DAY_MS;

    // Each append within 40 days of the first line keeps it.
    ledger.record(&turn(at(45)), at(45)).unwrap();
    ledger.record(&turn(at(30)), at(30)).unwrap();
    let times = |ledger: &Ledger| -> Vec<u64> {
        ledger
            .turns()
            .unwrap()
            .iter()
            .map(|turn| turn.at_ms)
            .collect()
    };
    assert_eq!(times(&ledger), [at(45), at(30)]);

    // Now the first line is past the 40 days: it goes, the rest stays, the new one follows.
    ledger.record(&turn(now), now).unwrap();
    assert_eq!(times(&ledger), [at(30), now]);
    assert_eq!(ledger.turns().unwrap()[1], turn(now));

    // A first line a crash cut short goes too, though nothing is old.
    let file = dir.join("usage.jsonl");
    let text = fs::read_to_string(&file).unwrap();
    fs::write(&file, format!("{{\"at_ms\": 1\n{text}")).unwrap();
    ledger.record(&turn(now + 1), now + 1).unwrap();
    assert_eq!(times(&ledger), [at(30), now, now + 1]);
    assert!(fs::read_to_string(&file)
        .unwrap()
        .starts_with("{\"at_ms\":"));
    assert_eq!(fs::read_to_string(&file).unwrap().lines().count(), 3);
    let _ = fs::remove_dir_all(&dir);
}
