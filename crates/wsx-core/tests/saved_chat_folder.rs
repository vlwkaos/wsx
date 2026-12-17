//! A chat's folder as every older wsx wrote it opens with the current code: each folder of
//! `tests/saved` (`legacy` is the shape of 788980eb, whose `state.json` held `task-<n>` places and
//! stopped three chats) goes through the chat's migrations, then every file of it is opened by its
//! reader. ref: docs/saved-formats.md, docs/tasks.md "Chat host"

use std::path::Path;
use wsx_core::saved;
use wsx_core::task::chat_migrate;
use wsx_core::task::chat_saved::ROWS;
use wsx_core::task::chat_topics::migrate_topics;
use wsx_core::task::store::ChatDir;

#[test]
fn every_saved_shape_of_a_chat_folder_opens_after_its_migrations() {
    let corpus = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/saved");
    let scratch = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("saved-chat-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    std::fs::create_dir_all(&scratch).unwrap();
    let scratch = scratch.canonicalize().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", scratch.join("state")) };

    let folders = saved::folders(&corpus);
    assert!(folders.len() >= 2, "current and legacy: {folders:?}");
    for folder in folders {
        let name = folder.file_name().unwrap().to_string_lossy().into_owned();
        let path = scratch.join(&name);
        if !saved::stage(&folder, "chat", &path).unwrap() {
            continue;
        }
        let dir = ChatDir {
            project_id: "saved-0a1b2c3d".into(),
            path,
            chat: "saved".into(),
        };
        chat_migrate::migrate(&dir).unwrap();
        migrate_topics(&dir).unwrap();
        saved::open_all(&ROWS, "chat", &dir.path)
            .unwrap_or_else(|error| panic!("{name}: {error:#}"));
        // ^ The move rewrote `state.json`: it names no `task-<n>` place any more, and a reader that
        // ^ drops what does not parse would not have told (`read_state` is one).
        let raw = std::fs::read(dir.path.join("state.json")).unwrap_or_default();
        assert!(
            !String::from_utf8_lossy(&raw).contains("\"task-"),
            "{name}: state.json still names a task place"
        );
        if name == "legacy" {
            let replies = dir.read_state().unwrap().last_replies;
            assert_eq!(replies, vec![(5, None), (4, None)], "{name}");
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
}
