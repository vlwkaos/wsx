//! What the lead and another chat said to each other is one `Talk` row for each run in one direction:
//! `from <chat>` when that chat wrote, `to <chat>` when the lead did; a change of direction starts a new
//! row, and a run of one direction stays one row. ref: docs/tasks.md "Chat host"

use serde_json::json;
use wsx_core::task::chat::{chat_rows, Names, RowKind};
use wsx_core::task::chat_host::ChatEntry;

#[test]
fn a_talk_splits_where_its_direction_changes_and_says_which_way() {
    let _tmp_home = tempfile::tempdir().unwrap();
    let home = _tmp_home.path().to_path_buf();
    // SAFETY: nextest runs this test in its own process; nothing else reads the environment.
    unsafe { std::env::set_var("WSX_HOME", &home) };
    let log: Vec<ChatEntry> = [
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "chat:wsx", "text": "How does deploy pick the commit?" }),
        json!({ "unix_ms": 110, "kind": "message", "id": 2, "from": "chat:wsx", "text": "Any commit flag?" }),
        json!({ "unix_ms": 120, "kind": "sent", "to": "chat:wsx", "text": "Main's head." }),
        json!({ "unix_ms": 130, "kind": "sent", "to": "chat:wsx", "text": "No flag." }),
        json!({ "unix_ms": 140, "kind": "message", "id": 3, "from": "chat:wsx", "text": "Thanks." }),
        json!({ "unix_ms": 150, "kind": "sent", "to": "chat:other", "text": "Hello." }),
    ]
    .into_iter()
    .map(|line| serde_json::from_value(line).unwrap())
    .collect();
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Beaver" });
    assert!(rows.iter().all(|row| row.kind == RowKind::Talk), "{rows:?}");
    let tags: Vec<_> = rows.iter().map(|row| row.tag.as_deref()).collect();
    assert_eq!(
        tags,
        [
            Some("from wsx"),
            Some("to wsx"),
            Some("from wsx"),
            Some("to other")
        ]
    );
    // ^ Who wrote each message: the other chat's lead (`peer` set) or this chat's own.
    let writers: Vec<Vec<(&str, bool)>> = rows
        .iter()
        .map(|row| {
            row.said
                .iter()
                .map(|said| (said.name.as_str(), said.peer.is_some()))
                .collect()
        })
        .collect();
    assert_eq!(
        writers,
        [
            vec![("wsx", true), ("wsx", true)],
            vec![("Beaver", false), ("Beaver", false)],
            vec![("wsx", true)],
            vec![("Beaver", false)],
        ]
    );
    assert_eq!(rows[0].unix_ms, 110, "a run takes its last time");
}
