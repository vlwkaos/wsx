//! The owner's work lanes (docs/design/unified-workstreams.md "Lanes"): `POST
//! api/workstreams/<project>/lanes` sets how many work chats run at once and the model the next
//! new one starts with. The host's dispatch (`wsx workstream dispatch`) starts no batch past the
//! count, its wait override included, and lowering the count stops no running batch. Real wsxd,
//! `wsx web serve` and the CLI's dispatch over the real store.

#![cfg(target_os = "macos")]

mod common;

use common::{web::serve, Fixture};
use serde_json::{json, Value};
use wsx_core::workstream::{default_agent, Privacy, ProjectState, Store};

fn dispatch(fixture: &Fixture) -> bool {
    let answer = fixture.json(&["workstream", "dispatch", "-p", "demo", "--json"]);
    answer["outcome"]
        .as_str()
        .expect("an outcome")
        .starts_with("Started")
}

fn running(reply: &Value) -> usize {
    reply["state"]["workstreams"]
        .as_array()
        .expect("workstreams")
        .iter()
        .filter(|ws| ws["state"] == "active")
        .count()
}

#[test]
fn lanes_cap_new_starts_and_lowering_them_stops_nothing() {
    // ^ Every queued item has waited out the gate, so only the owner's count holds it back.
    let fixture = Fixture::with_tasks_config("  turns: { waitSeconds: 0 }\n");
    fixture.json(&["workstream", "cutover", "--apply", "--json"]);
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let project_id = wsx_core::workspace::project_id("demo", &fixture.root.join("project"));
    let store = Store::open_existing(fixture.root.join("state/wsx")).unwrap();
    let mut state = ProjectState::new(project_id, "demo");
    for n in 1..=3 {
        let ws = state.create_workstream(
            format!("Chat {n}"),
            "work",
            default_agent(),
            Privacy::Public,
            n,
        );
        state
            .owner_message_workstream(ws, &format!("work {n}"), None, None, vec![], vec![], n)
            .unwrap();
    }
    store.save(&mut state, 4).unwrap();
    // ^ Stopped, the web runner starts nothing; the CLI dispatches.
    let stopped = fixture.wsx(&["project", "stop", "-p", "demo"]);
    assert!(stopped.status.success(), "{stopped:?}");
    let (_server, site) = serve(&fixture);
    let project = site.project_id("demo");
    let lanes = |body: Value| -> (u16, Value) {
        let (status, _, text) = site.request(
            "POST",
            &format!("/api/workstreams/{project}/lanes"),
            Some(&body),
        );
        (status, serde_json::from_str(&text).unwrap_or(Value::Null))
    };

    let (status, one) = lanes(json!({ "lanes": 1 }));
    assert_eq!(status, 200, "{one}");
    assert_eq!(one["state"]["settings"]["lanes"], 1);
    assert!(dispatch(&fixture), "the first chat starts");
    assert!(!dispatch(&fixture), "a second start past one lane");

    let (_, two) = lanes(json!({ "lanes": 2 }));
    assert_eq!(running(&two), 1);
    assert!(dispatch(&fixture), "a second lane starts the next chat");
    assert!(!dispatch(&fixture), "a third start past two lanes");

    let (_, lowered) = lanes(json!({ "lanes": 1 }));
    assert_eq!(running(&lowered), 2, "both running chats go on");
    assert!(!dispatch(&fixture), "no start while two run under one lane");

    let (status, refused) = lanes(json!({ "lanes": 9 }));
    assert_eq!(status, 400, "{refused}");

    let (_, worker) = lanes(json!({ "worker": { "adapter": "opencode", "model": "next-model" } }));
    assert_eq!(
        worker["state"]["settings"]["worker_agent"]["model"],
        "next-model"
    );
    let (_, same) = lanes(json!({ "worker": { "adapter": "" } }));
    assert_eq!(same["state"]["settings"]["worker_agent"], Value::Null);
}
