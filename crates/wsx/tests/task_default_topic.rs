//! A task the lead makes without `--thread` belongs to the thread of the owner message its turn
//! answers: the turn's `delivered` ids in the chat log, read by the lead's own command
//! (`view::default_topic`). The refusal for two places and the topic of a thread's reply are in
//! `wsx-core/tests/chat_topics.rs`. Real host, fake Claude. ref: docs/tasks.md "Chat host"

#![cfg(target_os = "macos")]

mod common;

use common::{chat_runs_in, Fixture};

#[test]
fn a_task_of_the_leads_turn_is_filed_under_the_owner_message_it_answers() {
    let fixture = Fixture::new();
    // ^ The owner's message is the first of the chat, in the main chat: it roots its own thread.
    let reply = chat_runs_in(
        &fixture,
        "demo",
        "RUN wsx task new 'NOOP the work' --files work.txt --json",
    );
    assert!(reply.contains("\"topic\": \"message-1\""), "{reply}");
}

#[test]
fn a_task_the_owner_makes_by_hand_goes_where_the_owner_wrote_newest() {
    let fixture = Fixture::new();
    chat_runs_in(&fixture, "demo", "NOOP hello");
    // ^ No lead's turn runs for the owner's own `task new`: its topic is the thread the owner wrote
    // in last, so its ask has a card in a chat.
    let made = fixture.json(&[
        "task",
        "new",
        "NOOP the work",
        "--files",
        "work.txt",
        "--json",
    ]);
    assert_eq!(made["topic"], "message-1", "{made}");
}
