//! A task's folder as every older wsx wrote it opens with the current code: each folder of
//! `tests/saved` has its `task.json`, `log.jsonl` and `result.json` read by the task's readers
//! (`legacy` holds the names `simplified` and `asks` that are aliases now).
//! ref: docs/saved-formats.md, docs/tasks.md "Store"

use std::path::Path;
use wsx_core::saved;
use wsx_core::task::task_saved::ROWS;

#[test]
fn every_saved_shape_of_a_task_folder_opens() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/saved");
    let scratch = tempfile::tempdir().unwrap();
    let mut opened = 0;
    for folder in saved::folders(&corpus) {
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        let path = scratch.path().join(&name);
        if saved::stage(&folder, "task", &path).unwrap() {
            saved::open_all(&ROWS, "task", &path).unwrap_or_else(|error| panic!("{name}: {error:#}"));
            opened += 1;
        }
    }
    assert!(opened >= 2, "current and legacy");
}
