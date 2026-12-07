//! A reply stored before `turn_text` left progress lines out starts with them; `fold_progress`
//! (run by the log's windowed readers, `ChatDir::read_back_where` and `read_all_where`) cuts them by
//! the lines the agent logged and the shape of a progress line, not by the shape of the text alone.
//! ref: docs/tasks.md "Reply text"

use serde_json::json;
use wsx_core::task::chat_host::{activity, fold_progress, ChatEntry, ChatEvent};

fn log(lines: &[serde_json::Value]) -> Vec<ChatEntry> {
    lines
        .iter()
        .map(|line| serde_json::from_value(line.clone()).unwrap())
        .collect()
}

fn replies(log: &[ChatEntry]) -> Vec<&str> {
    log.iter()
        .filter_map(|entry| match &entry.event {
            ChatEvent::Reply { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

#[test]
fn leading_progress_lines_leave_an_old_reply() {
    let progress = "Three blank lines before def store; trimming to two, then committing.";
    let answer = "I committed the two FLUX files as befcf1e.\n\nThe gate passes.";
    let mut entries = log(&[
        json!({ "unix_ms": 1, "kind": "message", "id": 1, "from": "owner", "text": "commit" }),
        json!({ "unix_ms": 2, "kind": "agent", "text": "Bash git status" }),
        json!({ "unix_ms": 3, "kind": "agent", "text": progress }),
        // ^ The last block is logged as a line too (clipped, so it can end in `…`).
        json!({ "unix_ms": 4, "kind": "agent", "text": "I committed the two FLUX files as befcf1e. The gate passes." }),
        json!({ "unix_ms": 5, "kind": "reply", "id": 2, "to": [1], "text": format!("{progress}\n\n{answer}") }),
        // ^ A reply without logged lines, and a quote line before the progress, are kept right.
        json!({ "unix_ms": 6, "kind": "reply", "id": 3, "to": [1], "text": "Yes.\n\nNo." }),
        json!({ "unix_ms": 7, "kind": "agent", "text": "Reading the board." }),
        json!({ "unix_ms": 8, "kind": "agent", "text": "Board read, it is fine." }),
        json!({ "unix_ms": 9, "kind": "reply", "id": 4, "to": [1], "text": "> commit\n\nReading the board.\n\nBoard read, it is fine." }),
    ]);
    fold_progress(&mut entries);
    assert_eq!(
        replies(&entries),
        [answer, "Yes.\n\nNo.", "> commit\n\nBoard read, it is fine."]
    );
}

#[test]
fn a_reply_with_one_paragraph_and_a_logged_said_line_is_kept() {
    // ^ A turn written clean logs its lines with `said`: they cut nothing.
    let mut entries = log(&[
        json!({ "unix_ms": 1, "kind": "agent", "text": "Checking.", "said": true }),
        json!({ "unix_ms": 2, "kind": "agent", "text": "Checking. Done, it holds.", "said": true }),
        json!({ "unix_ms": 3, "kind": "reply", "id": 2, "to": [1], "text": "Checking.\n\nDone, it holds." }),
    ]);
    fold_progress(&mut entries);
    assert_eq!(replies(&entries), ["Checking.\n\nDone, it holds."]);
}

#[test]
fn activity_shows_the_last_line_the_agent_wrote_not_a_step() {
    let entries = log(&[
        json!({ "unix_ms": 1, "kind": "agent", "text": "Trimming to two blank lines.", "said": true }),
        json!({ "unix_ms": 2, "kind": "agent", "text": "Bash git commit -m x" }),
    ]);
    assert_eq!(activity(&entries), Some("Trimming to two blank lines."));
    // ^ No line yet: the last step is shown, as before.
    assert_eq!(activity(&entries[1..]), Some("Bash git commit -m x"));
}

#[test]
fn the_chat_and_its_tail_read_an_old_reply_without_its_progress() {
    use wsx_core::task::chat::{page, Names, Window};
    use wsx_core::task::store::ChatDir;
    let path = std::env::temp_dir().join(format!("wsx-chat-progress-{}", std::process::id()));
    std::fs::create_dir_all(&path).unwrap();
    let lines = [
        json!({ "unix_ms": 1, "kind": "message", "id": 1, "from": "owner", "text": "commit" }),
        json!({ "unix_ms": 2, "kind": "agent", "text": "Trimming to two blank lines, then committing." }),
        json!({ "unix_ms": 3, "kind": "agent", "text": "I committed the files as befcf1e." }),
        json!({ "unix_ms": 4, "kind": "reply", "id": 2, "to": [1], "text": "Trimming to two blank lines, then committing.\n\nI committed the files as befcf1e." }),
    ];
    let text: String = lines.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(path.join("log.jsonl"), text).unwrap();
    let dir = ChatDir {
        project_id: "p".into(),
        path: path.clone(),
        chat: "manager".into(),
    };
    let rows = page(
        &dir,
        &Window::Tail,
        &Names { own: "manager" },
        &[],
        10,
        |_| {},
    )
    .unwrap()
    .rows;
    let reply = rows.iter().find(|row| row.key == "reply-2").unwrap();
    assert_eq!(reply.text, "I committed the files as befcf1e.");
    let tail = dir.read_tail(1 << 20).unwrap();
    assert_eq!(replies(&tail), ["I committed the files as befcf1e."]);
    std::fs::remove_dir_all(path).unwrap();
}

#[test]
fn an_old_reply_with_an_answer_before_a_tool_call_stays_whole() {
    // ^ #206 shape, 1: an answer written before a tool call, then a closing line. Old logs hold
    // each block as a clipped line, the first line only.
    let answer = "The gate passes.\n\n- 41 tests\n- none skipped\n\nPosted the answer.";
    // ^ 2: one answer paragraph over 200 characters before a tool call; its line is a clip of 160.
    let long = format!(
        "{}.",
        "The check ran against every platform and all of them passed".repeat(4)
    );
    let both = format!("{long}\n\nPosted the answer.");
    let mut entries = log(&[
        json!({ "unix_ms": 1, "kind": "agent", "text": "The gate passes." }),
        json!({ "unix_ms": 2, "kind": "agent", "text": "Bash wsx chat post" }),
        json!({ "unix_ms": 3, "kind": "agent", "text": "Posted the answer." }),
        json!({ "unix_ms": 4, "kind": "reply", "id": 2, "to": [1], "text": answer }),
        json!({ "unix_ms": 5, "kind": "agent", "text": format!("{}…", &long[..160]) }),
        json!({ "unix_ms": 6, "kind": "agent", "text": "Bash wsx chat post" }),
        json!({ "unix_ms": 7, "kind": "agent", "text": "Posted the answer." }),
        json!({ "unix_ms": 8, "kind": "reply", "id": 3, "to": [1], "text": both }),
    ]);
    fold_progress(&mut entries);
    assert_eq!(replies(&entries), [answer, both.as_str()]);
}
