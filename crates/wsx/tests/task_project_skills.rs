//! A project's own skills reach its task agents and are counted: a skill proposed from three
//! tasks and activated is copied into a later task's folder, told to its worker by name, routed
//! when a step names it, and its pick and read land in `wsx skill list`. Through the real CLI
//! and the fake worker. ref: docs/skills.md "Delivery", "Uses"
mod common;

use common::Fixture;
use serde_json::Value;
use std::fs;

fn settle(fixture: &Fixture, prompt: &str) -> Value {
    let id = fixture.new_task(prompt);
    fixture.settled(&id)
}

#[test]
fn an_active_project_skill_reaches_the_worker_and_its_uses_are_counted() {
    let fixture = Fixture::new();
    let sources: Vec<String> = ["NOOP", "NOOP", "NOOP"]
        .iter()
        .map(|prompt| format!("task:{}", settle(&fixture, prompt)["record"]["id"]))
        .collect();
    let body = fixture.root.join("body.md");
    fs::write(
        &body,
        "1. Bump the version.\n2. Run the locked checks.\n3. Tag the commit.\n",
    )
    .unwrap();
    let mut propose = vec![
        "skill",
        "propose",
        "cut-release",
        "--description",
        "Cut a release of the demo app",
        "--body-file",
        body.to_str().unwrap(),
        "--memory",
        "release flow",
        "--reason",
        "the same steps ran in three tasks",
        "--json",
    ];
    for source in &sources {
        propose.extend(["--source", source]);
    }
    let draft = fixture.json(&propose);
    assert_eq!(
        (draft["state"].as_str(), draft["version"].as_u64()),
        (Some("draft"), Some(1))
    );
    // ^ A leaky body is refused by the same command, before anything is written.
    fs::write(&body, "1. Open /Users/someone/ws/app\n").unwrap();
    let refused = fixture.refusal(&[
        "skill",
        "propose",
        "leaky",
        "--description",
        "d",
        "--body-file",
        body.to_str().unwrap(),
        "--reason",
        "r",
        "--source",
        &sources[0],
        "--source",
        &sources[1],
        "--source",
        &sources[2],
    ]);
    assert!(refused.contains("absolute or home path"), "{refused}");
    let active = fixture.json(&[
        "skill",
        "activate",
        "cut-release",
        "--by",
        "owner:1",
        "--json",
    ]);
    assert_eq!(active["state"], "active");

    // A step that names the skill picks it; the worker's instructions name it; it reads it.
    let dir = fixture.root.join("config/wsx");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("wsx.config.yml"),
        "tasks:\n  workflow:\n    steps:\n      - name: build\n        prompt: Build it with owner:cut-release\n",
    )
    .unwrap();
    let task = settle(&fixture, "PSKILL cut-release WORK a.txt");
    let told = fixture
        .traces()
        .into_iter()
        .filter_map(|trace| trace["instructions"].as_str().map(str::to_string))
        .any(|text| {
            text.contains("This project's own skills")
                && text.contains("Project skills: cut-release. ")
        });
    assert!(told, "the worker's instructions name the project skill");
    let log = fixture
        .entries(&task)
        .iter()
        .map(Value::to_string)
        .collect::<String>();
    assert!(log.contains("skills for step build: /cut-release"), "{log}");

    let listed = fixture.json(&["skill", "list", "--json"]);
    let skill = &listed[0];
    assert_eq!(skill["name"], "cut-release");
    assert_eq!(
        (
            skill["usage"]["picks"].as_u64(),
            skill["usage"]["reads"].as_u64()
        ),
        (Some(1), Some(1))
    );
    assert!(fixture.wsx(&["skill", "sweep"]).status.success());
}
