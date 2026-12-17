//! Two tasks of one topic that both wait are two rows of For you and two in the counts: a task is
//! data of its topic, so the topic alone does not make a row (`needs::rows`).

use serde_json::json;
use std::fs;
use wsx_core::task::chats;
use wsx_core::task::needs;
use wsx_core::task::store::{TaskDir, RECORD_FILE};

const PROJECT: &str = "demo-0a1b2c3d";

fn waiting(topic: &str, reason: &str) -> u32 {
    let dir = TaskDir::allocate(PROJECT).unwrap();
    let body = json!({
        "id": dir.id, "project": "demo", "project_id": PROJECT, "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": format!("wsx/t{}", dir.id),
        "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "m",
        "checks": [], "agent_session": null, "state": "waiting", "revision": 0,
        "created_by": "owner", "created_unix_ms": 1, "updated_unix_ms": 2, "topic": topic,
        "waiting": { "on": "owner", "reason": reason },
    });
    fs::write(dir.file(RECORD_FILE), serde_json::to_vec(&body).unwrap()).unwrap();
    dir.id
}

#[test]
fn two_waiting_tasks_of_one_topic_are_two_rows() {
    let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("for-you-topic-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    fs::create_dir_all(&state).unwrap();
    let state = state.canonicalize().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", &state) };
    let home = chats::create(PROJECT, "demo", None, None, false).unwrap();
    let one = waiting("message-70", "**Pick a layout** for the list");
    let two = waiting("message-70", "**Pick a color** for the list");

    let attention = needs::Attention::read(PROJECT, false);
    let you = attention.of(home.name());
    let turns = needs::rows(&you);
    let tasks: Vec<Option<u32>> = turns.iter().map(|turn| turn.task).collect();
    assert_eq!(tasks, [Some(one), Some(two)], "{you:?}");
    assert!(
        turns.iter().all(|turn| turn.thread == "message-70"),
        "{turns:?}"
    );
    let own = attention.counts[home.name()];
    assert_eq!((own.turns, own.needs), (2, 2), "{own:?}");
}
