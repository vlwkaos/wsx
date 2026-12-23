//! A blocked agent's multi-select question answered from the session chat
//! (docs/web-client-chat.md "Answering"). The agent draws Claude's dialog in a real pane: boxed
//! options a number toggles, an unnumbered Submit row, arrows that move the cursor. The page
//! sees the boxes and a Submit; a tap toggles one, and Submit sends exactly what is checked,
//! from wherever the cursor stands. Real wsxd, real `wsx web serve`, real key events.

#![cfg(target_os = "macos")]

mod common;

use common::{web::serve_with, Fixture};
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

fn until<T>(what: &str, mut test: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(value) = test() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Claude's multi-select dialog, drawn again after every key: digits toggle, arrows move,
/// Enter on Submit writes the checked labels to `argv[1]` and leaves the dialog.
const DIALOG: &str = r#"
import os, sys, tty
out = sys.argv[1]
open(sys.argv[2], "w").write(os.environ.get("WSX_RUNTIME_GENERATION", ""))
labels = ["Apple", "Banana", "Cherry"]
checked = [False] * 3
cursor = 0
fd = sys.stdin.fileno()
tty.setraw(fd)
def draw():
    rows = ["Ask · Fruit", "", "Which fruits?"]
    for i, label in enumerate(labels):
        mark = "❯ " if cursor == i else "  "
        rows.append(f"{mark}{i + 1}. [{'✔' if checked[i] else ' '}] {label}")
    rows.append(("❯ " if cursor == 3 else "  ") + "   Submit")
    rows.append("")
    rows.append("up/down to navigate, space to toggle, esc to cancel")
    os.write(1, ("\x1b[2J\x1b[H" + "\r\n".join(rows)).encode())
draw()
while True:
    key = os.read(fd, 8)
    if key[:1].isdigit() and 1 <= int(key[:1]) <= 3:
        checked[int(key[:1]) - 1] ^= True
    # ^ The arrows wrap, so an arrow too many or too few lands off Submit.
    elif key == b"\x1b[B" or key == b"\x1bOB":
        cursor = (cursor + 1) % 4
    elif key == b"\x1b[A" or key == b"\x1bOA":
        cursor = (cursor - 1) % 4
    elif key in (b"\r", b"\n") and cursor == 3:
        open(out, "w").write(",".join(l for l, c in zip(labels, checked) if c))
        os.write(1, b"\x1b[2J\x1b[Hanswered\r\n")
        # ^ Stays on this screen, as an agent at work does, so the page reads a still one.
        while True:
            os.read(fd, 8)
    draw()
"#;

#[test]
fn a_multi_select_question_is_toggled_and_submitted_from_the_chat() {
    let fixture = Fixture::new();
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let script = fixture.root.join("dialog.py");
    let answer = fixture.root.join("answer");
    let generation_file = fixture.root.join("generation");
    fs::write(&script, DIALOG).unwrap();
    let command = format!(
        "/usr/bin/python3 {} {} {}",
        script.display(),
        answer.display(),
        generation_file.display()
    );
    let made = fixture.json(&[
        "session",
        "create",
        "-p",
        "demo",
        "--name",
        "ask",
        "--json",
        "--command",
        &command,
    ]);
    let session = made["session_id"].as_u64().expect("a session id");
    let pane = made["pane_id"].as_u64().expect("a pane id");
    let generation = until("the agent's runtime generation", || {
        let text = fs::read_to_string(&generation_file).ok()?;
        (!text.trim().is_empty()).then(|| text.trim().to_string())
    });
    // ^ The agent's hook says it waits on the owner, as Claude's does for a question.
    let wsx = Path::new(env!("CARGO_BIN_EXE_wsx"));
    let reported = fixture
        .command(wsx)
        .env("WSX_RUNTIME_GENERATION", &generation)
        .args(["agent", "report", &pane.to_string(), "--provider", "codex"])
        .args(["--state", "blocked", "--session-id", "codex-session-1"])
        .args(["--prompt", "--resume", "--lifecycle"])
        .output()
        .expect("run wsx agent report");
    assert!(reported.status.success(), "{reported:?}");

    let (_server, site) = serve_with(
        &fixture,
        ", \"chat_send\", \"chat_answer\", \"agent_write\"",
        "",
    );
    let question = |test: &dyn Fn(&Value) -> bool| -> Value {
        // ^ Read twice: a dialog drawn in several writes is answered once it holds still, as a
        // person answers what the screen shows (a moving one answers `question_changed`).
        let read = || -> Option<Value> {
            let (status, _, body) =
                site.request("GET", &format!("/api/chat/{session}/timeline"), None);
            let timeline: Value = serde_json::from_str(&body).ok()?;
            (status == 200).then(|| timeline["question"].clone())
        };
        until("the question as the page reads it", || {
            let first = read()?;
            std::thread::sleep(std::time::Duration::from_millis(150));
            let again = read()?;
            (first["stamp"] == again["stamp"] && test(&again)).then_some(again)
        })
    };
    let press = |question: &Value, key: &str| {
        let (status, _, body) = site.request(
            "POST",
            &format!("/api/chat/{session}/answer"),
            Some(&json!({ "stamp": question["stamp"], "key": key })),
        );
        assert_eq!(status, 200, "answer {key}: {body}");
    };
    let checked = |question: &Value| -> Vec<bool> {
        question["options"]
            .as_array()
            .map(|options| options.iter().map(|o| o["checked"] == true).collect())
            .unwrap_or_default()
    };

    // The page sees three boxes, none checked, labels without the box, and a Submit.
    // ^ The whole dialog: three boxes and the Submit row under them.
    let first =
        question(&|q| q["options"].as_array().is_some_and(|o| o.len() == 3) && q["submit"] == true);
    assert_eq!(first["submit"], true, "{first}");
    assert_eq!(first["options"][1]["label"], "Banana", "{first}");
    assert_eq!(checked(&first), [false, false, false]);

    // Two taps check Banana and Cherry; the cursor moves off the top first, so Submit has to
    // count from where it stands, not from the first row.
    press(&first, "down");
    let moved = question(&|q| q["stamp"] != first["stamp"]);
    press(&moved, "2");
    let one = question(&|q| checked(q) == [false, true, false]);
    press(&one, "3");
    let two = question(&|q| checked(q) == [false, true, true]);
    press(&two, "submit");
    let sent = until("the agent's answer", || fs::read_to_string(&answer).ok());
    assert_eq!(sent, "Banana,Cherry");

    // A screen without boxes has no Submit to send.
    let after = question(&|q| q["options"].as_array().is_some_and(|o| o.is_empty()));
    assert_eq!(after["submit"], false, "{after}");
    let (status, _, body) = site.request(
        "POST",
        &format!("/api/chat/{session}/answer"),
        Some(&json!({ "stamp": after["stamp"], "key": "submit" })),
    );
    assert_eq!(status, 409, "{body}");
    assert!(body.contains("no_submit"), "{body}");
}
