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

/// The fake CLI's launches, in order: (model, first message).
fn launches(fixture: &Fixture) -> Vec<(String, String)> {
    let traces = fixture.traces();
    let mut out: Vec<(String, String)> = Vec::new();
    let mut models: std::collections::HashMap<String, String> = Default::default();
    for row in traces {
        if row["launch"] == true {
            models.insert(
                row["session"].as_str().unwrap_or("").to_string(),
                row["model"].as_str().unwrap_or("").to_string(),
            );
        } else if let Some(text) = row["message"].as_str() {
            let model = models
                .get(row["session"].as_str().unwrap_or(""))
                .cloned()
                .unwrap_or_default();
            out.push((model, text.to_string()));
        }
    }
    out
}

#[test]
fn a_chat_switched_mid_batch_runs_the_batch_again_on_the_new_model() {
    let fixture = Fixture::with_tasks_config("  turns: { waitSeconds: 0 }\n");
    fixture.json(&["workstream", "cutover", "--apply", "--json"]);
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let project_id = wsx_core::workspace::project_id("demo", &fixture.root.join("project"));
    let store = Store::open_existing(fixture.root.join("state/wsx")).unwrap();
    let mut state = ProjectState::new(project_id, "demo");
    let chat = state.create_workstream("Parser", "work", default_agent(), Privacy::Public, 1);
    state
        .owner_message_workstream(chat, "change the parser WAIT worker-free", None, None, vec![], vec![], 1)
        .unwrap();
    store.save(&mut state, 1).unwrap();
    let (_server, site) = serve(&fixture);
    let project = site.project_id("demo");
    let view = format!("?workstream={chat}");
    until(&site, project, &view, "the batch works on opus", |_| {
        launches(&fixture)
            .iter()
            .any(|(model, text)| model == "opus" && text.contains("change the parser"))
            .then_some(())
    });
    let (status, _, body) = site.request(
        "POST",
        &format!("/api/workstreams/{project}/model"),
        Some(&json!({ "workstream": chat, "adapter": "claude", "model": "sonnet" })),
    );
    assert_eq!(status, 200, "{body}");
    until(&site, project, &view, "the switch is said in the chat", |state| {
        state["messages"]
            .as_array()?
            .iter()
            .any(|m| m["kind"] == "alert" && m["body"].as_str().unwrap_or("").contains("from opus to sonnet"))
            .then_some(())
    });
    until(&site, project, &view, "the batch runs again on sonnet, told why", |_| {
        launches(&fixture)
            .iter()
            .any(|(model, text)| model == "sonnet" && text.contains("stopped before it finished"))
            .then_some(())
    });
    std::fs::write(fixture.root.join("project-ws-1/worker-free"), "").unwrap();
    until(&site, project, &view, "the batch ends in a proposal", |state| {
        state["proposals"]
            .as_array()?
            .iter()
            .any(|p| p["workstream"] == chat)
            .then_some(())
    });
}

#[test]
fn a_host_the_runner_did_not_start_is_left_alone_and_a_stop_still_ends_it() {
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
    state.owner_message_front(&format!("ponder WAIT {}", never.display()), None, None, 1);
    store.save(&mut state, 1).unwrap();
    // ^ A Front host started by hand, before the web server.
    let mut cli = fixture
        .command(std::path::Path::new(env!("CARGO_BIN_EXE_wsx")))
        .args(["workstream", "lead", "--project", "demo", "--json"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while launches(&fixture).is_empty() {
        assert!(Instant::now() < deadline, "the hand-started host never asked its agent");
        std::thread::sleep(Duration::from_millis(100));
    }
    let (_server, site) = serve(&fixture);
    let project = site.project_id("demo");
    std::thread::sleep(Duration::from_secs(3));
    assert_eq!(launches(&fixture).len(), 1, "the runner started a second Front turn");
    assert!(cli.try_wait().unwrap().is_none(), "the hand-started host was ended");
    let _ = project;

    let stopped = fixture.wsx(&["project", "stop", "-p", "demo"]);
    assert!(stopped.status.success(), "{stopped:?}");
    let deadline = Instant::now() + Duration::from_secs(20);
    while cli.try_wait().unwrap().is_none() {
        assert!(Instant::now() < deadline, "a stop left the hand-started host running");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The agents of the fixture's fake Claude that run now, by pid.
fn agents(fixture: &Fixture) -> Vec<String> {
    let listed = std::process::Command::new("/bin/ps")
        .args(["-axo", "pid=,command="])
        .output()
        .unwrap();
    let mark = fixture.root.join("bin/claude");
    let mark = mark.to_string_lossy();
    String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter(|line| line.contains(mark.as_ref()))
        .filter_map(|line| line.split_whitespace().next().map(str::to_string))
        .collect()
}

#[test]
fn an_agent_whose_host_is_killed_is_stopped_by_its_guard() {
    // ^ A host closed with its pane gets SIGKILL: nothing in it runs again, so only the guard it
    // started beside its agent (`wsx workstream agent-guard`) can end the agent's turn.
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
    state.owner_message_front(&format!("ponder WAIT {}", never.display()), None, None, 1);
    store.save(&mut state, 1).unwrap();
    let mut host = fixture
        .command(std::path::Path::new(env!("CARGO_BIN_EXE_wsx")))
        .args(["workstream", "lead", "--project", "demo", "--json"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(30);
    while launches(&fixture).is_empty() || agents(&fixture).is_empty() {
        assert!(Instant::now() < deadline, "the host never started its agent");
        std::thread::sleep(Duration::from_millis(100));
    }
    host.kill().unwrap();
    host.wait().unwrap();
    let deadline = Instant::now() + Duration::from_secs(20);
    while !agents(&fixture).is_empty() {
        assert!(
            Instant::now() < deadline,
            "the agent outlived its killed host: {:?}",
            agents(&fixture)
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}
