//! `wsx project stop`: one call stops every chat turn and every task that runs, and nothing
//! starts work again until the owner's next message. The 2026-11-28 case: a chat that was
//! still in its turn restarted a task after the lead had stopped it. Through the real CLI, the
//! fake lead and the fake worker. ref: docs/tasks.md "Stop all"
mod common;

use common::Fixture;
use serde_json::Value;
use std::time::{Duration, Instant};

/// The chat's raw log: `chat read` shows rows, not the `delivered` and `stopped` entries.
fn entries(fixture: &Fixture, chat: &str) -> Vec<Value> {
    let log = fixture
        .root
        .join("state/wsx/tasks/chats")
        .join(chat)
        .join("log.jsonl");
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

fn count(fixture: &Fixture, chat: &str, kind: &str) -> usize {
    entries(fixture, chat)
        .iter()
        .filter(|e| e["kind"] == kind)
        .count()
}

/// Poll `test` for up to 30 s.
fn until(label: &str, mut test: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !test() {
        assert!(Instant::now() < deadline, "{label}: timeout");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The reply text of chat `chat` to its message `id`.
fn reply_to(fixture: &Fixture, chat: &str, id: u64) -> String {
    let mut text = String::new();
    until(&format!("{chat} replies to {id}"), || {
        text = entries(fixture, chat)
            .iter()
            .find(|e| {
                e["kind"] == "reply"
                    && e["answers"]
                        .as_array()
                        .is_some_and(|to| to.contains(&id.into()))
            })
            .and_then(|e| e["text"].as_str().map(str::to_string))
            .unwrap_or_default();
        !text.is_empty()
    });
    text
}

#[test]
fn one_stop_ends_every_turn_and_nothing_starts_work_until_the_owner_writes() {
    let fixture = Fixture::new();
    // ^ A goal chat in the middle of a turn that would go on for minutes.
    let goal = fixture.root.join("goal.md");
    std::fs::write(&goal, "Side work\n").unwrap();
    let made = fixture.wsx(&["chat", "new", "side", "--goal", goal.to_str().unwrap()]);
    assert!(made.status.success(), "{made:?}");
    let hang = fixture.wsx(&["chat", "say", "--to", "side", "HANG", "--json"]);
    assert!(hang.status.success(), "{hang:?}");
    until("side's turn runs", || {
        count(&fixture, "side", "delivered") == 1
    });

    let release = fixture.root.join("release");
    let task = fixture.json(&[
        "task",
        "new",
        &format!("WAIT {}", release.display()),
        "--json",
    ])["id"]
        .as_u64()
        .expect("a task id");
    let task = task.to_string();
    fixture.wait_task(&task, "the worker works", |t| {
        (t["record"]["state"] == "working").then_some(())
    });
    // ^ The lead stops the project, then, in the same turn, tries to go on with the task.
    let said = fixture.json(&[
        "chat",
        "say",
        &format!(
            "RUN wsx project stop -p demo --json\nRUN wsx task add {task} 'go on' -p demo --json"
        ),
        "--json",
    ])["id"]
        .as_u64()
        .expect("a message id");
    let reply = reply_to(&fixture, "demo", said);
    assert!(
        reply.contains("demo is stopped: 1 chat turn(s) and 1 task(s) stopped (chats side)"),
        "{reply}"
    );
    assert!(
        reply.contains("the owner stopped this project: no add until the owner's next message"),
        "{reply}"
    );
    fixture.wait_task(&task, "the task waits on the owner", |t| {
        (t["record"]["state"] == "waiting" && t["record"]["waiting"]["on"] == "owner").then_some(())
    });
    let side = entries(&fixture, "side");
    assert!(
        side.iter()
            .any(|e| e["kind"] == "stopped" && e["reason"] == "the owner stopped the project"),
        "{side:?}"
    );

    // ^ Another chat's message would wake the lead; while stopped it only waits.
    let turns = count(&fixture, "demo", "delivered");
    let peer = fixture
        .command(std::path::Path::new(env!("CARGO_BIN_EXE_wsx")))
        .env("WSX_TASK_ACTOR", "chat:side")
        .args([
            "chat",
            "say",
            "--to",
            "demo",
            "--from-chat",
            "PEER asks",
            "--json",
        ])
        .output()
        .expect("run wsx");
    assert!(peer.status.success(), "{peer:?}");
    std::thread::sleep(Duration::from_secs(4));
    assert_eq!(count(&fixture, "demo", "delivered"), turns);
    let task_now = fixture.json(&["task", "show", &task, "--json"]);
    assert_eq!(task_now["record"]["state"], "waiting", "{task_now}");

    // ^ The owner's next message ends the stop: the lead takes it with what waited.
    let again = fixture.json(&["chat", "say", "hello", "--json"])["id"]
        .as_u64()
        .expect("a message id");
    reply_to(&fixture, "demo", again);
    assert!(count(&fixture, "demo", "delivered") > turns);
    let added = fixture.wsx(&["task", "add", &task, "go on", "--json"]);
    assert!(added.status.success(), "{added:?}");

    // ^ The stop outlives a restart of side's host: its next turn takes only the new message,
    // not the HANG the stop ended.
    let hung = entries(&fixture, "side")
        .iter()
        .find(|e| e["kind"] == "message" && e["text"] == "HANG")
        .and_then(|e| e["id"].as_u64())
        .expect("the HANG message");
    let deleted = fixture.wsx(&["session", "delete", "task-side"]);
    assert!(deleted.status.success(), "{deleted:?}");
    let next = fixture.json(&["chat", "say", "--to", "side", "after the stop", "--json"])["id"]
        .as_u64()
        .expect("a message id");
    reply_to(&fixture, "side", next);
    let taken: Vec<u64> = entries(&fixture, "side")
        .iter()
        .filter(|e| e["kind"] == "delivered")
        .flat_map(|e| e["ids"].as_array().cloned().unwrap_or_default())
        .filter_map(|id| id.as_u64())
        .collect();
    assert_eq!(
        taken.iter().filter(|id| **id == hung).count(),
        1,
        "{taken:?}"
    );
}
