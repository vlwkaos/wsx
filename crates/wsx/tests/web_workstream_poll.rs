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
