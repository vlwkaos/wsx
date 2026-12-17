//! No non-test code writes a whole file any other way than the ones listed here: a file wsx saves
//! is written through its registry row (`saved::Saved::write`), so a new one has a row, a sample
//! and a fixture before it lands. A list entry says why a file is not a row (yet); a write site
//! that is new, or one that is gone, fails here until the list says so.
//! ref: docs/saved-formats.md

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Where a whole file is written outside a row: `(file, write sites, why)`.
const OTHER: &[(&str, usize, &str)] = &[
    // The agents' and the repo's own files, edited in place: not formats of wsx.
    (
        "wsx/src/task/claude.rs",
        1,
        "a SKILL.md copied into the agent's own folder",
    ),
    (
        "wsx-core/src/config/project.rs",
        1,
        "the repo's wsx.config.yml, edited in place",
    ),
    (
        "wsx-core/src/config/reminder.rs",
        1,
        "the repo's wsx.config.yml, edited in place",
    ),
    (
        "wsx-core/src/config/workflow.rs",
        1,
        "the repo's wsx.config.yml, edited in place",
    ),
    (
        "wsx-core/src/integration/install.rs",
        1,
        "an agent's hook settings, edited in place",
    ),
    ("wsx-core/src/memory/ir.rs", 1, "ir's own config.yml"),
    // A backup of a file a migration rewrote, which nothing reads.
    (
        "wsx-core/src/task/chat_migrate.rs",
        1,
        "the `.pre-places` backup",
    ),
    (
        "wsx-core/src/task/chat_topics.rs",
        1,
        "the `.pre-topics` backup",
    ),
    // One number or one line of text, no schema.
    ("wsx-core/src/ops.rs", 1, "a session's id marker"),
    (
        "wsx-core/src/runtime/client.rs",
        1,
        "a daemon lifecycle reason",
    ),
    (
        "wsx-core/src/task/build.rs",
        2,
        "a copy's seed mark and its size cache",
    ),
    (
        "wsx-core/src/task/chats.rs",
        2,
        "a chat's goal.md and closed mark",
    ),
    (
        "wsx-core/src/task/chats_home.rs",
        2,
        "a chat's dismissed time and Home folder",
    ),
    (
        "wsx-core/src/task/copy.rs",
        2,
        "a copy's seed mark and a text log",
    ),
    ("wsx/src/task/slot.rs", 1, "a turn's learned cost, a number"),
    // Typed files with no row yet: each needs a sample, a fixture and a read test.
    (
        "wsx-core/src/media_store.rs",
        1,
        "media index.json: no row yet",
    ),
    (
        "wsx-core/src/memory/store.rs",
        1,
        "records.jsonl rewrite: no row yet",
    ),
    (
        "wsx-core/src/skill/store.rs",
        2,
        "skill versions: no row yet",
    ),
    (
        "wsx-core/src/task/private_copy.rs",
        4,
        "a private copy's record: no row yet",
    ),
    (
        "wsx-core/src/task/store.rs",
        13,
        "the project's and the accounts' small files: no rows yet",
    ),
    (
        "wsx-daemon/src/routine.rs",
        1,
        "a routine run's result.json: no row yet",
    ),
    (
        "wsx-core/src/task/pictures.rs",
        1,
        "a picture's bytes in the task folder",
    ),
    ("wsx-core/src/task/replace.rs", 1, "the handoff note, text"),
    (
        "wsx-web/src/compact.rs",
        2,
        "compacted conversation text files",
    ),
    ("wsx-web/src/devices.rs", 2, "devices.json: no row yet"),
    ("wsx-web/src/push.rs", 1, "push subscriptions: no row yet"),
    ("wsx-web/src/queue.rs", 1, "the web queue: no row yet"),
    (
        "wsx/src/task/host.rs",
        3,
        "the handoff note, the check-run file (no row yet) and the report",
    ),
];

/// The calls that write a whole file: the primitives and the wrappers over them that a store
/// keeps (a wrapper's own call is one site, and each of its callers is another).
const WRITES: &[&str] = &[
    "write_atomic(",
    "fs::write(",
    "File::create(",
    "write_private(",
    "write_file(",
];

/// The files of every crate's `src` that are not tests, and the saved module and `fs_util`, which
/// hold the writes themselves.
fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() && name != "tests" {
            sources(&path, out);
        } else if name.ends_with(".rs")
            && !name.ends_with("_tests.rs")
            && !["tests.rs", "bench.rs", "saved.rs", "fs_util.rs"].contains(&name.as_str())
        {
            out.push(path);
        }
    }
}

#[test]
fn a_whole_file_is_written_through_a_row_or_a_listed_site() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut found: BTreeMap<String, usize> = BTreeMap::new();
    for krate in std::fs::read_dir(&crates).unwrap().flatten() {
        let mut files = Vec::new();
        sources(&krate.path().join("src"), &mut files);
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            let body = text.split("#[cfg(test)]").next().unwrap();
            let sites = body
                .lines()
                .map(str::trim)
                .filter(|line| !line.starts_with("//") && !line.contains("fn "))
                .filter(|line| WRITES.iter().any(|write| line.contains(write)))
                .count();
            if sites > 0 {
                let name = file
                    .strip_prefix(&crates)
                    .unwrap()
                    .to_string_lossy()
                    .into_owned();
                found.insert(name, sites);
            }
        }
    }
    let listed: BTreeMap<String, usize> = OTHER
        .iter()
        .map(|(file, sites, _)| (file.to_string(), *sites))
        .collect();
    assert_eq!(
        found, listed,
        "a file is written outside `saved::Saved::write`: give it a row (sample, fixture, test) or list it with the reason"
    );
}
