//! A chat's agent has a name of its own (docs/tasks.md "Chats"): one word picked when the chat is
//! made, kept in `chat.json`, told to the agent in its instructions, and the same after its host
//! restarts; two open chats never hold one word. Real host binary, fake Claude
//! (`scripts/fake-claude-stream.py`).

#![cfg(target_os = "macos")]

mod common;

use common::Fixture;
use serde_json::Value;
use std::{
    fs,
    time::{Duration, Instant},
};

/// Say `text` to `chat`, wait for its reply, and return the instructions of its latest launch.
fn instructions_after_saying(fixture: &Fixture, chat: &str, text: &str) -> String {
    let said: Value = fixture.json(&["chat", "say", "--to", chat, text, "--json"]);
    let id = said["id"].as_u64().expect("message id");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let log = fixture.json(&["chat", "read", "--chat", chat, "--json"]);
        let replied = log["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|entry| {
                entry["kind"] == "reply"
                    && entry["to"]
                        .as_array()
                        .is_some_and(|to| to.contains(&id.into()))
            });
        if replied {
            break;
        }
        assert!(Instant::now() < deadline, "{chat} did not reply: {log}");
        std::thread::sleep(Duration::from_millis(200));
    }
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

/// The lead's name `chat.json` of `chat` holds.
fn stored(fixture: &Fixture, chat: &str) -> String {
    let path = fixture
        .root
        .join(format!("state/wsx/tasks/chats/{chat}/chat.json"));
    let file: Value = serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    file["lead"].as_str().unwrap_or_default().to_string()
}

// ref: docs/tasks.md "Chats"
#[test]
fn a_chats_agent_gets_one_name_that_stays_across_a_restart_and_is_in_its_instructions() {
    let fixture = Fixture::new();
    for chat in ["alpha", "beta"] {
        let made = fixture.wsx(&["chat", "new", chat]);
        assert!(made.status.success(), "{made:?}");
    }
    let (alpha, beta) = (stored(&fixture, "alpha"), stored(&fixture, "beta"));
    // ^ One word each at once, not the chat's id, and not shared by the two open chats.
    for name in [&alpha, &beta] {
        let word = name.chars().next().is_some_and(char::is_uppercase)
            && name.chars().all(char::is_alphabetic);
        assert!(word, "{name:?} is not a word");
    }
    assert_ne!(alpha, beta);

    let first = instructions_after_saying(&fixture, "alpha", "FIRST TURN");
    assert!(
        first.starts_with(&format!(
            "You are alpha, a chat of the project demo. Your name is {alpha}: sign what you send to another chat with it."
        )),
        "{first}"
    );
    // ^ The chat's row and its read name it for every surface.
    let rows = fixture.json(&["chat", "list", "--json"]);
    let row = rows["chats"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["name"] == "alpha"))
        .unwrap_or_else(|| panic!("{rows}"));
    assert_eq!(row["lead"], alpha.as_str());

    // ^ Its host leaves and a new one starts: the same name.
    let closed = fixture.wsx(&["chat", "close", "alpha"]);
    assert!(closed.status.success(), "{closed:?}");
    let reopened = fixture.wsx(&["chat", "new", "alpha"]);
    assert!(reopened.status.success(), "{reopened:?}");
    assert_eq!(stored(&fixture, "alpha"), alpha);
    let again = instructions_after_saying(&fixture, "alpha", "SECOND TURN");
    assert!(again.contains(&format!("Your name is {alpha}:")), "{again}");

    // ^ The project's lead gets its own, taken once, on its first read, and the main chat's
    // instructions say it too.
    let lead = instructions_after_saying(&fixture, "demo", "LEAD TURN");
    let main = stored(&fixture, "demo");
    assert!(
        !main.is_empty() && ![&alpha, &beta].contains(&&main),
        "{main:?}"
    );
    assert!(lead.contains(&format!("Your name is {main}:")), "{lead}");
}

// ref: docs/tasks.md "Config" (`tasks.lead.name`)
#[test]
fn the_configured_lead_name_is_the_main_chats_in_every_list_before_any_read_of_the_chat() {
    let fixture = Fixture::with_tasks_config("  lead:\n    name: Atlas\n");
    // ^ Nothing has read the main chat with the project's settings yet: the list does.
    let rows = fixture.json(&["chat", "list", "--json"]);
    let lead_of = |rows: &Value, name: &str| {
        rows["chats"]
            .as_array()
            .and_then(|rows| rows.iter().find(|row| row["name"] == name))
            .map(|row| row["lead"].clone())
            .unwrap_or_else(|| panic!("{rows}"))
    };
    assert_eq!(lead_of(&rows, "demo"), "Atlas", "{rows}");
    assert_eq!(fixture.json(&["chat", "lead", "--json"])["name"], "Atlas");
    // ^ A named chat keeps a picked word: the configured name is the main chat's only.
    assert!(fixture.wsx(&["chat", "new", "alpha"]).status.success());
    let rows = fixture.json(&["chat", "list", "--json"]);
    assert_ne!(lead_of(&rows, "alpha"), "Atlas", "{rows}");
}
