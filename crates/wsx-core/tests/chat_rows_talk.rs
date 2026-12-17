//! What the lead and another chat said to each other is one `Talk` row for an exchange: `with <chat>`,
//! every message in order whichever way it went (`Said::peer` set: that chat wrote). Another chat's talk or
//! any other row of the chat starts a new row. ref: docs/tasks.md "Chat host"

use serde_json::json;
use wsx_core::task::chat::{chat_rows, Names, RowKind};
use wsx_core::task::chat_host::ChatEntry;

#[test]
fn an_exchange_with_one_chat_is_one_row_that_a_message_from_elsewhere_splits() {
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
        json!({ "unix_ms": 160, "kind": "message", "id": 4, "from": "owner", "text": "Back here." }),
        json!({ "unix_ms": 170, "kind": "sent", "to": "chat:wsx", "text": "After the owner." }),
    ]
    .into_iter()
    .map(|line| serde_json::from_value(line).unwrap())
    .collect();
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Beaver" });
    let kinds: Vec<_> = rows.iter().map(|row| row.kind).collect();
    assert_eq!(
        kinds,
        [
            RowKind::Talk,
            RowKind::Talk,
            RowKind::Message,
            RowKind::Talk
        ]
    );
    let tags: Vec<_> = rows.iter().map(|row| row.tag.as_deref()).collect();
    assert_eq!(tags[0], Some("with wsx"));
    assert_eq!(tags[1], Some("with other"));
    assert_eq!(tags[3], Some("with wsx"));
    // ^ Every message of the exchange in order, each with who wrote it (the other chat's lead has
    // `peer`, the chat's own has none) and when.
    let said: Vec<(&str, bool, u64)> = rows[0]
        .said
        .iter()
        .map(|said| (said.name.as_str(), said.peer.is_some(), said.unix_ms))
        .collect();
    assert_eq!(
        said,
        [
            ("wsx", true, 100),
            ("wsx", true, 110),
            ("Beaver", false, 120),
            ("Beaver", false, 130),
            ("wsx", true, 140),
        ]
    );
    assert_eq!(rows[0].unix_ms, 140, "an exchange takes its last time");
}
