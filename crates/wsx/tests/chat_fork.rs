//! The owner's `/new` forks a message into a new chat that starts on it; closing that chat
//! before it owns a task undoes the fork. The lead's agent forks nothing. Through the real CLI and
//! the fake lead agent. ref: docs/tasks.md "Lead", "Router"
mod common;

use common::Fixture;
use serde_json::Value;
use std::time::{Duration, Instant};

/// The raw log entries of chat `chat`.
fn entries(fixture: &Fixture, chat: &str) -> Vec<Value> {
    fixture.json(&["chat", "read", "--chat", chat, "--json"])["entries"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// The text of chat `chat`'s reply to its message `id`, polled for up to 30 s. The fixture's
/// own wait reads a task; this one reads a chat.
fn reply_to(fixture: &Fixture, chat: &str, id: u64) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let log = entries(fixture, chat);
        let reply = log.iter().find_map(|entry| {
            let answers = entry["kind"] == "reply"
                && entry["to"]
                    .as_array()
                    .is_some_and(|to| to.contains(&id.into()));
            answers.then(|| entry["text"].as_str().unwrap_or_default().to_string())
        });
        if let Some(reply) = reply {
            return reply;
        }
        assert!(
            Instant::now() < deadline,
            "{chat} did not reply to {id}: {log:?}"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn kinds(entries: &[Value], kind: &str) -> Vec<Value> {
    entries
        .iter()
        .filter(|e| e["kind"] == kind)
        .cloned()
        .collect()
}

/// The owner's `/new <name> <goal>` in the lead: the router forks it with no lead turn.
fn ask_the_lead(fixture: &Fixture, name: &str, goal: &str) {
    let made = fixture.wsx(&["chat", "say", &format!("/new {name} {goal}"), "--json"]);
    assert!(made.status.success(), "{made:?}");
}

/// The id of the forked chat's first message, after its first turn ended. The router forks on
/// its own thread, so the message may come a moment after `say` answers.
fn brief_taken(fixture: &Fixture, chat: &str) -> u64 {
    let deadline = Instant::now() + Duration::from_secs(30);
    let first = loop {
        let read = fixture.wsx(&["chat", "read", "--chat", chat, "--json"]);
        let log: Value = serde_json::from_slice(&read.stdout).unwrap_or_default();
        if let Some(id) = kinds(
            log["entries"].as_array().map_or(&[][..], Vec::as_slice),
            "message",
        )
        .first()
        .and_then(|m| m["id"].as_u64())
        {
            break id;
        }
        assert!(Instant::now() < deadline, "{chat} got no first message");
        std::thread::sleep(Duration::from_millis(200));
    };
    reply_to(fixture, chat, first);
    first
}

#[test]
fn closing_a_fork_before_it_owns_a_task_undoes_it_and_no_later() {
    let fixture = Fixture::new();
    ask_the_lead(&fixture, "docs-fix", "Fix the docs");
    brief_taken(&fixture, "docs-fix");
    let turns_before = kinds(&entries(&fixture, "demo"), "delivered").len();

    // ^ Undo: the owner closes it with no task. The lead gets a note no turn reads, and no
    // hand-back message whose goal it would fork again.
    let closed = fixture.wsx(&["chat", "close", "docs-fix"]);
    let said = String::from_utf8_lossy(&closed.stdout);
    assert!(
        closed.status.success() && said.contains("the fork is undone"),
        "{closed:?}"
    );
    let lead = entries(&fixture, "demo");
    let undone = kinds(&lead, "fork_undone");
    assert_eq!(undone.len(), 1, "{lead:?}");
    assert_eq!(undone[0]["to"], "docs-fix");
    let handed = |lead: &[Value], chat: &str| {
        lead.iter().any(|e| {
            e["kind"] == "message"
                && e["text"]
                    .as_str()
                    .is_some_and(|t| t.contains(&format!("Chat {chat} is closed")))
        })
    };
    assert!(
        !handed(&lead, "docs-fix"),
        "a hand-back reached the lead: {lead:?}"
    );
    std::thread::sleep(Duration::from_secs(2));
    assert_eq!(
        kinds(&entries(&fixture, "demo"), "delivered").len(),
        turns_before
    );

    // ^ Undone once: the name reopened by the owner and closed again is only closed.
    let reopened = fixture.wsx(&["chat", "new", "docs-fix"]);
    assert!(reopened.status.success(), "{reopened:?}");
    let closed = fixture.wsx(&["chat", "close", "docs-fix"]);
    let said = String::from_utf8_lossy(&closed.stdout);
    assert!(
        closed.status.success() && said.contains("open tasks are the main chat's"),
        "{closed:?}"
    );
    let lead = entries(&fixture, "demo");
    assert_eq!(kinds(&lead, "fork_undone").len(), 1, "{lead:?}");
    assert!(
        handed(&lead, "docs-fix"),
        "no hand-back on the second close: {lead:?}"
    );

    // ^ A fork that owned a task is only closed: its hand-back reaches the lead, no undo note.
    ask_the_lead(&fixture, "worker-fork", "Do the work");
    brief_taken(&fixture, "worker-fork");
    let task = fixture.json(&[
        "chat",
        "say",
        "--to",
        "worker-fork",
        "RUN wsx task new 'NOOP the work' -p demo --json",
        "--json",
    ])["id"]
        .as_u64()
        .expect("a message id");
    let made = reply_to(&fixture, "worker-fork", task);
    assert!(made.contains("\"id\""), "{made}");
    let closed = fixture.wsx(&["chat", "close", "worker-fork"]);
    assert!(closed.status.success(), "{closed:?}");
    let lead = entries(&fixture, "demo");
    assert_eq!(kinds(&lead, "fork_undone").len(), 1, "{lead:?}");
    assert!(handed(&lead, "worker-fork"), "no hand-back: {lead:?}");
}

/// The models the fake agent was launched with for the chats' turns, in launch order.
fn launched_models(fixture: &Fixture) -> Vec<String> {
    fixture
        .traces()
        .iter()
        .filter(|t| t["launch"] == true && t["schema"] != true)
        .filter_map(|t| t["model"].as_str().map(str::to_string))
        .collect()
}

/// The lead answers and runs the project's tasks, so it runs on `tasks.lead.model` (unset on Claude:
/// sonnet) while a chat with a goal keeps the lead's model (opus); `tasks.lead.model: same` gives
/// the lead the lead's model again. ref: docs/tasks.md "Lead"
#[test]
fn the_lead_runs_on_its_own_model_and_goal_chats_on_the_chats_model() {
    let fixture = Fixture::new();
    let id = fixture.json(&["chat", "say", "hello", "--json"])["id"]
        .as_u64()
        .unwrap();
    reply_to(&fixture, "demo", id);
    assert_eq!(launched_models(&fixture), ["sonnet"]);
    let goal = fixture.root.join("goal.md");
    std::fs::write(&goal, "Invoices and VAT\n").unwrap();
    let made = fixture.wsx(&["chat", "new", "billing", "--goal", goal.to_str().unwrap()]);
    assert!(made.status.success(), "{made:?}");
    let id = fixture.json(&["chat", "say", "--to", "billing", "hi", "--json"])["id"]
        .as_u64()
        .unwrap();
    reply_to(&fixture, "billing", id);
    assert_eq!(launched_models(&fixture), ["sonnet", "opus"]);
    // ^ A goal set on the main chat ends its lead role: its agent starts again on the lead's model.
    let set = fixture.wsx(&["chat", "goal", "demo", "--goal", goal.to_str().unwrap()]);
    assert!(set.status.success(), "{set:?}");
    let id = fixture.json(&["chat", "say", "again", "--json"])["id"]
        .as_u64()
        .unwrap();
    reply_to(&fixture, "demo", id);
    assert_eq!(launched_models(&fixture), ["sonnet", "opus", "opus"]);

    let same = Fixture::with_tasks_config("  lead:\n    model: same\n");
    let id = same.json(&["chat", "say", "hello", "--json"])["id"]
        .as_u64()
        .unwrap();
    reply_to(&same, "demo", id);
    assert_eq!(launched_models(&same), ["opus"]);
}
