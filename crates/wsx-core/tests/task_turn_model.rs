//! The model a turn runs on (`wsx_core::task::turn_model`, docs/tasks.md "Workflow"): a
//! plan-only model (`tasks.agent.planOnlyModels`, default `fable`) runs the plan turn only.

use serde_json::json;
use wsx_core::config::project::load_task_config;
use wsx_core::model::workspace::TaskConfig;
use wsx_core::task::turn_model::turn_model;
use wsx_core::task::TaskRecord;

fn record(model: &str, adapter: &str, steps: &[&str], step: u32) -> TaskRecord {
    let steps: Vec<_> = steps
        .iter()
        .map(|name| json!({ "name": name, "prompt": "p" }))
        .collect();
    serde_json::from_value(json!({
        "id": 1, "project": "demo", "project_id": "demo-0a1b2c3d", "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": "wsx/t1", "working_copy": "/p-t",
        "pane_id": null, "adapter": adapter, "model": model, "checks": [],
        "agent_session": null, "state": "working", "revision": 0, "created_by": "owner",
        "created_unix_ms": 1, "updated_unix_ms": 2, "topic": "message-101",
        "steps": steps, "step": step,
    }))
    .expect("a task record")
}

fn project(config: &str) -> TaskConfig {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("turn-model-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("wsx.config.yml"), config).unwrap();
    let settings = load_task_config(&dir).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    settings
}

#[test]
fn a_config_without_the_key_names_fable_and_the_key_overrides_it() {
    let own = project("tasks:\n  agent: { model: sonnet }\n");
    assert_eq!(own.plan_only_models, ["fable"]);
    assert_eq!(own.plan_only_models, TaskConfig::default().plan_only_models);
    let named = project("tasks:\n  agent: { model: sonnet, planOnlyModels: [fable, opus] }\n");
    assert_eq!(named.plan_only_models, ["fable", "opus"]);
    assert!(project("tasks:\n  agent: { planOnlyModels: [] }\n")
        .plan_only_models
        .is_empty());
}

#[test]
fn only_the_plan_turn_keeps_a_plan_only_model() {
    let settings = project("tasks:\n  agent: { model: sonnet }\n");
    let steps = ["plan", "build", "review"];
    for (step, want) in [(0, "fable"), (1, "sonnet"), (2, "sonnet")] {
        assert_eq!(
            turn_model(&record("fable", "claude", &steps, step), &settings),
            want,
            "step {step}"
        );
    }
    // ^ An id matches as the alias does, whatever the case; a longer name does not.
    for (model, want) in [
        ("claude-fable-5-2", "sonnet"),
        ("Fable", "sonnet"),
        ("fablex", "fablex"),
        ("opus", "opus"),
        ("sonnet", "sonnet"),
    ] {
        assert_eq!(
            turn_model(&record(model, "claude", &steps, 1), &settings),
            want,
            "{model}"
        );
    }
    // ^ No steps: the only turn is the plan turn. A skipped plan step: the build is no plan.
    assert_eq!(
        turn_model(&record("fable", "claude", &[], 0), &settings),
        "fable"
    );
    assert_eq!(
        turn_model(&record("fable", "claude", &["build"], 0), &settings),
        "sonnet"
    );
    // ^ The setting belongs to its adapter.
    assert_eq!(
        turn_model(&record("fable", "pi", &steps, 1), &settings),
        "fable"
    );
}
