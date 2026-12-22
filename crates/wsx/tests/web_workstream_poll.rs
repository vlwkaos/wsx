//! A Front page polls `GET api/workstreams/<project>` (docs/web-client.md "Front"): the reply
//! carries the conversation's newest `limit` messages and how many are left, and a poll that
//! sends back the reply's `rev` gets `unchanged` with no state while nothing it depends on
//! changed; the owner's stop is one of those things. Real wsxd, `wsx workstream say`,
//! `wsx project stop` and `wsx web serve`.

#![cfg(target_os = "macos")]

mod common;

use common::{web::serve, Fixture};
use serde_json::Value;

fn front(site: &common::web::Site, project: u64, query: &str) -> Value {
    let (status, _, body) =
        site.request("GET", &format!("/api/workstreams/{project}?{query}"), None);
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).expect("a JSON reply")
}

fn ids(reply: &Value) -> Vec<u64> {
    reply["state"]["messages"]
        .as_array()
        .expect("messages")
        .iter()
        .map(|message| message["id"].as_u64().expect("an id"))
        .collect()
}

#[test]
fn a_front_poll_windows_its_messages_and_answers_unchanged_until_something_changes() {
    let fixture = Fixture::new();
    fixture.json(&["workstream", "cutover", "--apply", "--json"]);
    // ^ wsxd learns the project, so the page's workspace event names it.
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    for n in 1..=5 {
        let said = fixture.wsx(&["workstream", "say", "-p", "demo", &format!("message {n}")]);
        assert!(said.status.success(), "say {n}: {said:?}");
    }
    // ^ Stopped, the web runner takes no Lead turn, so nothing writes the store while we poll.
    let stopped = fixture.wsx(&["project", "stop", "-p", "demo"]);
    assert!(stopped.status.success(), "{stopped:?}");
    let (_server, site) = serve(&fixture);
    let project = site.project_id("demo");

    let all = front(&site, project, "limit=1000");
    let every = ids(&all);
    assert!(every.len() >= 5, "the five messages: {every:?}");
    assert_eq!(all["state"]["messages_more"], 0);

    let window = front(&site, project, "limit=3");
    assert_eq!(ids(&window), every[every.len() - 3..], "the three newest");
    assert_eq!(window["state"]["messages_more"], every.len() - 3);
    assert_eq!(window["state"]["stopped"], true);
    assert_eq!(window["unchanged"], false);
    let rev = window["rev"].as_str().expect("a rev").to_string();

    let again = front(&site, project, &format!("limit=3&rev={rev}"));
    assert_eq!(again["unchanged"], true, "{again}");
    assert_eq!(again["state"], Value::Null);
    assert_eq!(again["rev"], rev.as_str());

    // ^ Another window is another reply.
    let wider = front(&site, project, &format!("limit=4&rev={rev}"));
    assert_eq!(wider["unchanged"], false);
    assert_eq!(ids(&wider), every[every.len() - 4..]);

    let resumed = fixture.wsx(&["project", "stop", "--off", "-p", "demo"]);
    assert!(resumed.status.success(), "{resumed:?}");
    let after = front(&site, project, &format!("limit=3&rev={rev}"));
    assert_eq!(after["unchanged"], false, "the stop ended: {after}");
    assert_eq!(after["state"]["stopped"], false);
}

#[test]
fn a_front_poll_lists_the_newest_parked_chats_and_every_chat_its_messages_name() {
    use wsx_core::workstream::{
        default_agent, Author, Conversation, Message, MessageKind, MessageState, Privacy,
        ProjectState, Store, WorkstreamState,
    };
    let fixture = Fixture::new();
    fixture.json(&["workstream", "cutover", "--apply", "--json"]);
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let project_id = wsx_core::workspace::project_id("demo", &fixture.root.join("project"));
    let store = Store::open_existing(fixture.root.join("state/wsx")).unwrap();
    let mut state = ProjectState::new(project_id, "demo");
    let mut chats = Vec::new();
    for n in 1..=33u64 {
        let id = state.create_workstream(
            format!("Chat {n}"),
            "done",
            default_agent(),
            Privacy::Public,
            n,
        );
        chats.push(id);
    }
    for (n, ws) in state.workstreams.iter_mut().enumerate() {
        ws.state = WorkstreamState::Parked;
        ws.updated_ms = 100 + n as u64;
    }
    // ^ The oldest chat wrote a message the Front still shows: the page names it by its chat.
    let id = state.alloc_id();
    state.messages.push(Message {
        id,
        conversation: Conversation::Front,
        author: Author::Worker {
            workstream: chats[0],
        },
        body: "done in the oldest chat".into(),
        created_ms: 200,
        thread: None,
        reply_to: None,
        kind: MessageKind::Chat,
        state: MessageState::Answered,
        attachments: vec![],
        by: None,
        stand_in: false,
        from: None,
    });
    store.save(&mut state, 300).unwrap();
    let stopped = fixture.wsx(&["project", "stop", "-p", "demo"]);
    assert!(stopped.status.success(), "{stopped:?}");
    let (_server, site) = serve(&fixture);
    let project = site.project_id("demo");

    let listed = |reply: &Value| -> Vec<u64> {
        reply["state"]["workstreams"]
            .as_array()
            .expect("workstreams")
            .iter()
            .filter_map(|ws| ws["id"].as_u64())
            .collect()
    };
    let poll = front(&site, project, "");
    let shown = listed(&poll);
    // ^ The 30 newest (chats 4 to 33) and the oldest, which the message names.
    let mut expected: Vec<u64> = chats[3..].to_vec();
    expected.push(chats[0]);
    let mut sorted = shown.clone();
    sorted.sort_unstable();
    expected.sort_unstable();
    assert_eq!(sorted, expected);
    assert_eq!(poll["state"]["parked_more"], 2);
    let all = front(&site, project, "chats=all");
    assert_eq!(listed(&all).len(), 33);
}
