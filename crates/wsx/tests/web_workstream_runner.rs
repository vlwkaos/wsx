//! The web runner (docs/design/unified-workstreams.md "Web host"): each turn is its own host
//! process, so the Front answers while a work chat works, and a model switch ends the turn that
//! runs on the old model, says so where it happened, and the new model answers the same message.
//! Real wsxd, real `wsx web serve` with its runner, the fake Claude CLI for every turn.

#![cfg(target_os = "macos")]

mod common;

use common::{web::serve, Fixture};
use serde_json::{json, Value};
use std::time::{Duration, Instant};
use wsx_core::workstream::{default_agent, Privacy, ProjectState, Store};

/// Poll the project's state (`GET api/workstreams/<project><view>`) until `test` holds.
fn until<T>(
    site: &common::web::Site,
    project: u64,
    view: &str,
    label: &str,
    mut test: impl FnMut(&Value) -> Option<T>,
) -> T {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        let (status, _, body) =
            site.request("GET", &format!("/api/workstreams/{project}{view}"), None);
        let reply: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        if status == 200 {
            if let Some(found) = test(&reply["state"]) {
                return found;
            }
        }
        assert!(Instant::now() < deadline, "{label}: {body}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn front_messages(state: &Value) -> Vec<Value> {
    state["messages"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .into_iter()
        .filter(|m| m["conversation"]["kind"] == "front")
        .collect()
}

#[test]
fn the_front_answers_while_a_chat_works_and_a_switch_ends_the_old_models_turn() {
    let fixture = Fixture::with_tasks_config("  turns: { waitSeconds: 0 }\n");
    fixture.json(&["workstream", "cutover", "--apply", "--json"]);
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let project_id = wsx_core::workspace::project_id("demo", &fixture.root.join("project"));
    let store = Store::open_existing(fixture.root.join("state/wsx")).unwrap();
    // ^ Inside the chat's worktree (`<repo>-ws-<id>`), where the worker runs.
    let worker_free = fixture.root.join("project-ws-1/worker-free");
    let front_free = fixture.root.join("front-free");
    let mut state = ProjectState::new(project_id, "demo");
    // ^ A trusted Front runs outside the agent sandbox, where the fake CLI writes its trace, as
    // the other Front scenarios do (workstream_run.rs).
    state.settings.lead = wsx_core::workstream::LeadSettings {
        direct_write: true,
        trusted: true,
    };
    let chat = state.create_workstream("Parser", "work", default_agent(), Privacy::Public, 1);
    state
        .owner_message_workstream(
            chat,
            // ^ Relative to the worker's folder, short enough to survive the batch's title cut.
            "change the parser WAIT worker-free",
            None,
            None,
            vec![],
            vec![],
            1,
        )
        .unwrap();
    let asked = state.owner_message_front(
        &format!("how is it going WAIT {}", front_free.display()),
        None,
        None,
        2,
    );
    store.save(&mut state, 2).unwrap();

    let (_server, site) = serve(&fixture);
    let project = site.project_id("demo");
    // ^ Both turns run at once: the Front's answer is under way while the chat's batch works.
    until(&site, project, "", "the Front and the chat both start", |state| {
        let front = front_messages(state)
            .iter()
            .any(|m| m["id"] == asked && m["state"] == "delivered");
        let working = state["workstreams"]
            .as_array()?
            .iter()
            .any(|ws| ws["id"] == chat && ws["state"] == "active");
        (front && working).then_some(())
    });

    let (status, _, body) = site.request(
        "POST",
        &format!("/api/workstreams/{project}/model"),
        Some(&json!({ "adapter": "claude", "model": "sonnet" })),
    );
    assert_eq!(status, 200, "{body}");
    // ^ The opus turn ends and says so in the Front; the message waits for sonnet.
    until(&site, project, "", "the switch is said where it happened", |state| {
        front_messages(state)
            .iter()
            .any(|m| {
                m["kind"] == "alert"
                    && m["body"].as_str().unwrap_or("").contains("from opus to sonnet")
            })
            .then_some(())
    });
    std::fs::write(&front_free, "").unwrap();
    let replies = until(&site, project, "", "sonnet answers the same message", |state| {
        let replies: Vec<Value> = front_messages(state)
            .into_iter()
            .filter(|m| m["author"]["kind"] == "lead")
            .collect();
        let answered = front_messages(state)
            .iter()
            .any(|m| m["id"] == asked && m["state"] == "answered");
        (answered && !replies.is_empty()).then_some(replies)
    });
    assert_eq!(replies.len(), 1, "one answer, never the old model's: {replies:?}");
    assert_eq!(replies[0]["by"], "claude/sonnet", "{replies:?}");

    std::fs::write(&worker_free, "").unwrap();
    let view = format!("?workstream={chat}");
    until(&site, project, &view, "the chat's batch ends in a proposal", |state| {
        state["proposals"]
            .as_array()?
            .iter()
            .any(|p| p["workstream"] == chat)
            .then_some(())
    });
}

#[test]
fn a_stop_ends_the_running_answer_and_says_so() {
    let fixture = Fixture::new();
    fixture.json(&["workstream", "cutover", "--apply", "--json"]);
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let project_id = wsx_core::workspace::project_id("demo", &fixture.root.join("project"));
    let store = Store::open_existing(fixture.root.join("state/wsx")).unwrap();
    let mut state = ProjectState::new(project_id, "demo");
    state.settings.lead = wsx_core::workstream::LeadSettings {
        direct_write: true,
        trusted: true,
    };
    let never = fixture.root.join("never");
    let asked = state.owner_message_front(
        &format!("think it over WAIT {}", never.display()),
        None,
        None,
        1,
    );
    store.save(&mut state, 1).unwrap();
    let (_server, site) = serve(&fixture);
    let project = site.project_id("demo");
    until(&site, project, "", "the answer starts", |state| {
        front_messages(state)
            .iter()
            .any(|m| m["id"] == asked && m["state"] == "delivered")
            .then_some(())
    });
    let stopped = fixture.wsx(&["project", "stop", "-p", "demo"]);
    assert!(stopped.status.success(), "{stopped:?}");
    let messages = until(&site, project, "", "the stop is said in the Front", |state| {
        let messages = front_messages(state);
        messages
            .iter()
            .any(|m| m["kind"] == "alert" && m["body"].as_str().unwrap_or("").starts_with("Stopped"))
            .then_some(messages)
    });
    // ^ Nothing answered: the message waits for the owner's next word, which lifts the stop.
    assert!(
        !messages.iter().any(|m| m["author"]["kind"] == "lead"),
        "{messages:?}"
    );
}
