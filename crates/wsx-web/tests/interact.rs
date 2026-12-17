//! The web client's plain functions, checked under Node's own test runner with no browser: the
//! interaction recognizers (web/interact.js, `interact.test.mjs`), when the typing bubble joins
//! the lead's (web/bubbles.js `leadSpeaksLast`, `typing.test.mjs`), which decisions raise a
//! failure notice (web/task-api.js `noteDecisions`, `decisions.test.mjs`), a message's skill
//! words (web/task-words.js `withChips`, `skills.test.mjs`), where a chat's log is scrolled after
//! a jump to the end and at a render (web/lib.js `useFollowEnd`, `follow.test.mjs`) and where the
//! system's back goes (web/store.js `stackUnder`, `openOverlay`, `back.test.mjs`), what a
//! press on a bubble leaves and where a look's pictures sit (web/asks.js, web/bubbles.js `LookParts`, `asks.test.mjs`) and the list a link asks for before
//! its chat is read (web/trays.js `useTray`, `tray.test.mjs`) and which mark each Threads state has
//! (web/thread-mark.js, `thread-mark.test.mjs`), which rows a thread page holds, a topic's tasks among them (web/thread-rows.js, `thread-rows.test.mjs`) and where a tap on a notification
//! goes (web/sw.js, web/store.js `openNotified`, `push-tap.test.mjs`; the thread it opens at its
//! message, web/threads.js `ThreadPage`, `thread-aim.test.mjs`) and what a deploy's end note
//! opens onto (web/deploy.js, `deploy.test.mjs`) and that a chat whose turns fail draws the owner's
//! messages with the error replies (web/threads.js `pageRows`, `failed-turns.test.mjs`) and that a
//! screen's first read that fails is read again (web/lib.js `useCoalescedLoad`, `first-read.test.mjs`) and that a
//! stand-in's reply and a message held by the lead's limit are drawn apart from the lead's (`limit.test.mjs`) and
//! what a start paints before the server answers (web/store.js `restoreSnapshot`, `snapshot.test.mjs`),
//! what a task's story says at the head of its thread (web/story.js `TaskStory`, `task-story.test.mjs`) and that a
//! Home row's Dismiss and folder change the row at once, not at the overview read (web/task-api.js `dismissChat`, `row-action.test.mjs`).

use std::path::Path;
use std::process::Command;

#[test]
fn interaction_recognizers() {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let output = Command::new("node")
        .arg("--test")
        .args(
            [
                "interact.test.mjs",
                "typing.test.mjs",
                "talk.test.mjs",
                "decisions.test.mjs",
                "skills.test.mjs",
                "follow.test.mjs",
                "back.test.mjs",
                "asks.test.mjs",
                "tray.test.mjs",
                "home-line.test.mjs",
                "thread-mark.test.mjs",
                "thread-rows.test.mjs",
                "push-tap.test.mjs",
                "deploy.test.mjs",
                "thread-aim.test.mjs",
                "task-story.test.mjs",
                "failed-turns.test.mjs",
                "first-read.test.mjs",
                "limit.test.mjs",
                "snapshot.test.mjs",
                "row-action.test.mjs",
                "file-read.test.mjs",
            ]
            .map(|name| tests.join(name)),
        )
        .output()
        .expect("node runs the web client's unit tests");
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}
