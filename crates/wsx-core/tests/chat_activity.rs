//! What a chat shows of a lead that works: the last line it wrote since its last reply
//! (`last_line`, the typing bubble), else its last step (`activity`, the TUI's working line).
//! ref: docs/tasks.md "Reply text"

use serde_json::json;
use wsx_core::task::chat_host::{activity, last_line, ChatEntry};

#[test]
fn activity_shows_the_last_line_the_agent_wrote_not_a_step() {
    let entries: Vec<ChatEntry> = [
        json!({ "unix_ms": 1, "kind": "agent", "text": "Trimming to two blank lines.", "said": true }),
        json!({ "unix_ms": 2, "kind": "agent", "text": "Bash git commit -m x" }),
    ]
    .iter()
    .map(|line| serde_json::from_value(line.clone()).unwrap())
    .collect();
    assert_eq!(activity(&entries), Some("Trimming to two blank lines."));
    assert_eq!(last_line(&entries), Some("Trimming to two blank lines."));
    // ^ No line yet: `activity` shows the last step, as before; `last_line` shows nothing.
    assert_eq!(activity(&entries[1..]), Some("Bash git commit -m x"));
    assert_eq!(last_line(&entries[1..]), None);
}
