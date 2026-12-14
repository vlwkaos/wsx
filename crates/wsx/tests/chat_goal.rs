//! A chat's goal (docs/tasks.md "Chats"): `chat goal` shows, sets and clears it, for the main
//! chat too; the first owner message seeds it; the agent's instructions read it at the next turn;
//! a chat's agent sets its own chat's goal freely, another chat's only on the owner's word, as it
//! hands a task back (docs/tasks.md "By hand"). Real host binary, fake
//! Claude (`scripts/fake-claude-stream.py`).

#![cfg(target_os = "macos")]

mod common;

use common::Fixture;
use serde_json::Value;
use std::{
    fs,
    time::{Duration, Instant},
};

/// The text of chat `chat`'s reply to message `id`, polled for up to 30 s.
fn reply_to(fixture: &Fixture, chat: &str, id: u64) -> String {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let log = fixture.json(&["chat", "read", "--chat", chat, "--json"]);
        let reply = log["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|entry| {
                let answers = entry["kind"] == "reply"
                    && entry["answers"]
                        .as_array()
                        .is_some_and(|to| to.contains(&id.into()));
                answers.then(|| entry["text"].as_str().unwrap_or_default().to_string())
            });
        if let Some(reply) = reply {
            return reply;
        }
        assert!(
            Instant::now() < deadline,
            "{chat} did not reply to {id}: {log}"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// Say `text` to `chat` and wait for its answer.
fn say(fixture: &Fixture, chat: &str, text: &str) -> String {
    let said: Value = fixture.json(&["chat", "say", "--to", chat, text, "--json"]);
    reply_to(fixture, chat, said["id"].as_u64().expect("message id"))
}

/// The instructions of the chat agent's latest launch.
fn last_instructions(fixture: &Fixture, chat: &str) -> String {
    fixture
        .traces()
        .iter()
        .rev()
        .find(|trace| {
            !trace["launch"].is_null() && trace["actor"] == format!("chat:{chat}").as_str()
        })
        .and_then(|trace| trace["instructions"].as_str().map(str::to_string))
        .unwrap_or_else(|| panic!("no launch of chat {chat}"))
}

// ref: docs/tasks.md "Chats"
#[test]
fn a_chats_goal_reaches_its_instructions_and_its_own_agent_keeps_it_current() {
    let fixture = Fixture::new();
    let goal_of = |name: &str, text: &str| {
        let path = fixture.root.join(name);
        fs::write(&path, text).unwrap();
        path.to_str().unwrap().to_string()
    };
    let first = goal_of("purpose-1.md", "Keep the invoices exact.\n");
    let second = goal_of("purpose-2.md", "Own the refunds.\n");
    let third = goal_of("purpose-3.md", "Own the VAT.\n");
    let none = goal_of("purpose-none.md", "");
    let goal_file = fixture.root.join("state/wsx/tasks/chats/purpose/goal.md");

    let made = fixture.wsx(&["chat", "new", "purpose", "--goal", &first]);
    assert!(made.status.success(), "{made:?}");
    let made = fixture.wsx(&["chat", "new", "other", "--goal", &first]);
    assert!(made.status.success(), "{made:?}");
    assert_eq!(
        fixture.json(&["chat", "goal", "purpose", "--json"])["goal"],
        "Keep the invoices exact.\n"
    );
    say(&fixture, "purpose", "FIRST TURN");
    assert!(last_instructions(&fixture, "purpose")
        .contains("This chat's goal:\nKeep the invoices exact."));
    // ^ A message in a chat that has a goal does not replace it.
    assert_eq!(
        fs::read_to_string(&goal_file).unwrap(),
        "Keep the invoices exact.\n"
    );

    // ^ The chat's own agent rewrites its goal with no owner message ...
    let own = say(
        &fixture,
        "purpose",
        &format!("RUN wsx chat goal purpose --goal {second} -p demo --json"),
    );
    assert!(own.contains("-> 0 "), "{own}");
    assert_eq!(
        fs::read_to_string(&goal_file).unwrap(),
        "Own the refunds.\n"
    );
    say(&fixture, "purpose", "SECOND TURN");
    let instructions = last_instructions(&fixture, "purpose");
    assert!(
        instructions.contains("This chat's goal:\nOwn the refunds.")
            && !instructions.contains("invoices"),
        "{instructions}"
    );
    // ^ ... but another chat's goal is the owner's: refused without the owner's message, kept ...
    let other_file = fixture.root.join("state/wsx/tasks/chats/other/goal.md");
    let asked = say(
        &fixture,
        "purpose",
        &format!("RUN wsx chat goal other --goal {second} -p demo --json"),
    );
    assert!(asked.contains("chat goal is the owner's"), "{asked}");
    assert_eq!(
        fs::read_to_string(&other_file).unwrap(),
        "Keep the invoices exact.\n"
    );
    // ^ ... until the owner's message says so.
    let allowed = say(
        &fixture,
        "purpose",
        &format!(
            "change the other chat's goal\nRUN wsx chat goal other --goal {third} --owner-said OWNER_SAID -p demo --json"
        ),
    );
    assert!(allowed.contains("-> 0 "), "{allowed}");
    assert_eq!(fs::read_to_string(&other_file).unwrap(), "Own the VAT.\n");
    // ^ The owner clears it; the chat's next message seeds it again (`goal_is_seeded...`).
    let cleared = fixture.wsx(&["chat", "goal", "purpose", "--goal", &none]);
    assert!(cleared.status.success(), "{cleared:?}");
    assert!(!goal_file.exists());
    say(&fixture, "purpose", "THIRD TURN");
    let instructions = last_instructions(&fixture, "purpose");
    assert!(
        instructions.starts_with("You are purpose, a chat of the project demo. Your name is ")
            && instructions.contains(
                ": sign what you send to another chat with it. This chat's goal:\nTHIRD TURN\n\n"
            ),
        "{instructions}"
    );

    // ^ The main chat is the lead with or without a goal (docs/tasks.md "Lead"): its first
    // message seeded one, and it still runs as the lead (`runs_as_lead`: any `wsx` command).
    let lead = say(&fixture, "demo", "RUN wsx session list --json");
    assert!(!lead.contains("only the trusted lead runs"), "{lead}");
    let lead = last_instructions(&fixture, "demo");
    assert!(
        lead.starts_with("You are the lead of the project demo:")
            && lead.contains("This chat's goal:\nRUN wsx session list --json"),
        "{lead}"
    );
    let set = fixture.wsx(&["chat", "goal", "demo", "--goal", &first]);
    assert!(set.status.success(), "{set:?}");
    let lead = say(&fixture, "demo", "RUN wsx session list --json");
    assert!(!lead.contains("only the trusted lead runs"), "{lead}");
    let home = last_instructions(&fixture, "demo");
    assert!(
        home.starts_with("You are the lead of the project demo:")
            && home.contains("This chat's goal:\nKeep the invoices exact.\n\n"),
        "{home}"
    );

    // ^ A goal is bounded.
    let big = fixture.root.join("purpose-big.md");
    fs::write(&big, "x".repeat(9000)).unwrap();
    let refused = fixture.wsx(&["chat", "goal", "purpose", "--goal", big.to_str().unwrap()]);
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("larger than 8192 bytes"));
    let closed = fixture.wsx(&["chat", "close", "purpose"]);
    assert!(closed.status.success(), "{closed:?}");
}

/// The first owner message of a chat with no goal is its goal (the first line, as a fork's), and
/// a later message does not replace it. ref: docs/tasks.md "Chats"
#[test]
fn the_first_owner_message_of_a_chat_becomes_its_goal() {
    let fixture = Fixture::new();
    let made = fixture.wsx(&["chat", "new", "seeded"]);
    assert!(made.status.success(), "{made:?}");
    let goal_of = |fixture: &Fixture| {
        fixture.json(&["chat", "goal", "seeded", "--json"])["goal"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(goal_of(&fixture), "");
    say(&fixture, "seeded", "Fix the refund totals\nthen the VAT");
    assert_eq!(goal_of(&fixture), "Fix the refund totals");
    assert!(last_instructions(&fixture, "seeded")
        .contains("This chat's goal:\nFix the refund totals\n\n"));
    say(&fixture, "seeded", "Something else entirely");
    assert_eq!(goal_of(&fixture), "Fix the refund totals");
}

// ref: docs/tasks.md "By hand"
#[test]
fn a_chat_hands_a_task_back_on_the_owners_message() {
    let fixture = Fixture::new();
    let id = fixture.new_task("NOOP the prompt");
    fixture.settled(&id);
    fixture.json(&["task", "hand", &id, "--json"]);
    let back = say(
        &fixture,
        "demo",
        &format!(
            "take it back\nRUN wsx task hand {id} --back --owner-said OWNER_SAID -p demo --json"
        ),
    );
    assert!(back.contains("-> 0 "), "{back}");
    let task = fixture.settled(&id);
    assert!(
        fixture
            .entries(&task)
            .iter()
            .any(|entry| entry["kind"] == "handback"),
        "{}",
        fixture.log(&task)
    );
    let sessions = fixture.json(&["session", "list", "--json"]).to_string();
    assert!(!sessions.contains(&format!("task-{id}-hand")), "{sessions}");
}
