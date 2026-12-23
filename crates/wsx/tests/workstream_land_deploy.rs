//! A workstream proposal landed on main deploys the landed commit when the project has
//! `tasks.deploy.auto` (docs/tasks.md "Deploy and release"): the owner lands, the deploy command
//! runs in a copy of that commit through the fixture's wsxd, and the record names it.

// ^ Its batch runs a real agent host, which runs only inside the macOS Seatbelt boundary.
#![cfg(target_os = "macos")]

mod common;

use common::Fixture;
use std::time::{Duration, Instant};

#[test]
fn landing_a_proposal_deploys_the_landed_commit() {
    let fixture = Fixture::with_tasks_config(
        "  deploy: { command: \"git rev-parse HEAD >> {root}/deployed\", auto: true, quietMinutes: 0 }\n",
    );
    let project = fixture.root.join("project");
    let project_id = wsx_core::workspace::project_id("demo", &project);
    let cutover = fixture.json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false, "{cutover}");

    let store = wsx_core::workstream::Store::open_existing(fixture.root.join("state/wsx")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id, "demo");
    state.settings.default_agent.adapter = "claude".into();
    state.settings.default_agent.model = "fake-model".into();
    state.settings.default_agent.effort = "".into();
    let agent = state.settings.default_agent.clone();
    let ws = state.create_workstream(
        "Deploy after land",
        "Land then deploy",
        agent,
        wsx_core::workstream::Privacy::Public,
        1,
    );
    state
        .owner_message_workstream(ws, "WORK hello.txt", None, None, vec![], vec![], 2)
        .unwrap();
    store.save(&mut state, 2).unwrap();
    let run = fixture.json(&["workstream", "run", "--json"]);
    assert_eq!(run["state"], "ready", "{run}");

    let land = fixture.json(&[
        "workstream",
        "land",
        &run["proposal"].to_string(),
        "--main",
        "--json",
    ]);
    assert_eq!(land["proposal"]["state"], "landed", "{land}");
    let landed = land["proposal"]["landed_commit"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(landed, fixture.git(&["rev-parse", "main"]));

    let deadline = Instant::now() + Duration::from_secs(60);
    let deployed = loop {
        let deployed = fixture.json(&["project", "deployed", "-p", "demo", "--json"]);
        if deployed["deploy"]["commit"] == landed.as_str() {
            break deployed;
        }
        assert!(
            Instant::now() < deadline,
            "no deploy of {landed}: {deployed}\nfollow-up log:\n{}",
            std::fs::read_dir(fixture.root.join("state/wsx/tasks"))
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(
                    |entry| std::fs::read_to_string(entry.path().join("follow-up.log")).ok()
                )
                .collect::<String>()
        );
        std::thread::sleep(Duration::from_millis(200));
    };
    assert_eq!(deployed["deploy"]["behind"], 0, "{deployed}");
    assert_eq!(deployed["deploy"]["failed_since"], 0, "{deployed}");
    let ran = std::fs::read_to_string(fixture.root.join("deployed")).unwrap();
    assert_eq!(
        ran.lines().collect::<Vec<_>>(),
        [landed.as_str()],
        "the command ran once, in a copy of the landed commit"
    );
}
