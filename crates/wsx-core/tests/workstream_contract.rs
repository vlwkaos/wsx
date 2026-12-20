//! Owner-level contract for the unified workstream store: automatic one-shot migration from the
//! legacy tasks/chats layout, then versioned persistence and a single active lane.

use serde_json::json;
use std::fs;
use std::path::Path;
use wsx_core::workstream::coordinator::{BatchResult, DispatchOutcome};
use wsx_core::workstream::model::{
    Conversation, ItemPlacement, MessageState, ProposalState, WorkstreamState,
};
use wsx_core::workstream::{Store, SCHEMA_VERSION};

fn write(path: &Path, value: &serde_json::Value) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, serde_json::to_vec(value).unwrap()).unwrap();
}

fn write_lines(path: &Path, values: &[serde_json::Value]) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    let mut text = String::new();
    for value in values {
        text.push_str(&serde_json::to_string(value).unwrap());
        text.push('\n');
    }
    fs::write(path, text).unwrap();
}

#[test]
fn automatic_upgrade_migrates_legacy_tasks_and_chats_then_uses_only_the_new_store() {
    let temp = tempfile::tempdir().unwrap();
    let state = temp.path();
    let legacy = state.join("tasks");
    let project = "wsx-12345678";
    let task_dir = legacy.join(project).join("7");
    write(
        &task_dir.join("task.json"),
        &json!({
            "id": 7,
            "project": "wsx",
            "project_id": project,
            "project_path": "/tmp/wsx",
            "default_branch": "main",
            "base": "main",
            "branch": "wsx/t7",
            "working_copy": "/tmp/wsx-t7",
            "adapter": "pi",
            "model": "opencode-go/kimi-k3.1-pro",
            "effort": "high",
            "state": "working",
            "revision": 0,
            "files": ["src/**"],
            "created_unix_ms": 100,
            "updated_unix_ms": 200
        }),
    );
    write_lines(
        &task_dir.join("log.jsonl"),
        &[
            json!({"kind": "created", "base": "main", "branch": "wsx/t7"}),
            json!({"kind": "message", "mode": "Prompt", "text": "implement auth refresh"}),
        ],
    );

    let ready_dir = legacy.join(project).join("8");
    write(
        &ready_dir.join("task.json"),
        &json!({
            "id": 8,
            "project": "wsx",
            "project_id": project,
            "project_path": "/tmp/wsx",
            "default_branch": "main",
            "base": "main",
            "branch": "wsx/t8",
            "working_copy": "/tmp/wsx-t8",
            "adapter": "claude",
            "model": "sonnet",
            "state": "ready",
            "revision": 1,
            "title": "Fix docs",
            "created_unix_ms": 100,
            "updated_unix_ms": 300
        }),
    );
    write(
        &ready_dir.join("result.json"),
        &json!({
            "revision": 1,
            "result": {"status": "done", "summary": "docs fixed", "memo": "docs live in docs/"},
            "checks": [{"command": "cargo check", "exit": 0, "timed_out": false, "output": "ok", "ms": 12}]
        }),
    );

    let chat_dir = legacy.join("chats").join("main");
    write(
        &chat_dir.join("chat.json"),
        &json!({"repos": [project], "title": "wsx main"}),
    );
    write_lines(
        &chat_dir.join("log.jsonl"),
        &[
            json!({"kind": "message", "from": "owner", "text": "please fix docs", "unix_ms": 1}),
            json!({"kind": "reply", "text": "on it", "unix_ms": 2}),
        ],
    );
    // The runtime never reads these files through legacy structs; this test proves the migrator
    // handles the old shapes and archives them before the first open.
    let _ = fs::read_dir(&legacy).unwrap();

    let store = Store::at(state).unwrap();
    let schema: serde_json::Value =
        serde_json::from_slice(&fs::read(store.store_root().join("schema.json")).unwrap()).unwrap();
    assert_eq!(schema["version"], SCHEMA_VERSION);
    assert!(
        !legacy.exists(),
        "legacy store is archived, not left in place"
    );
    let backup = fs::read_dir(state)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .find(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("tasks.migrated-"))
        })
        .expect("legacy backup exists");
    assert!(backup.join(project).join("7").join("task.json").is_file());

    let mut state = store.load(project).unwrap().expect("project migrated");
    assert_eq!(state.migration.as_ref().unwrap().tasks, 2);
    assert_eq!(state.migration.as_ref().unwrap().chats, 1);
    assert_eq!(
        state
            .messages
            .iter()
            .filter(|m| m.conversation == Conversation::Front)
            .count(),
        3
    );
    assert!(state
        .messages
        .iter()
        .any(|m| m.body == "please fix docs" && m.author == wsx_core::workstream::Author::Owner));

    let ready = state
        .proposals
        .iter()
        .find(|p| p.id == 8)
        .expect("ready proposal keeps number");
    assert_eq!(ready.state, ProposalState::Ready);
    assert_eq!(ready.summary, "docs fixed");
    assert_eq!(ready.checks.len(), 1);
    assert_eq!(ready.knowledge.len(), 1);
    let ready_ws = state.workstream(ready.workstream).unwrap();
    assert_eq!(ready_ws.state, WorkstreamState::Parked);

    let queued_ws = state
        .workstreams
        .iter()
        .find(|ws| ws.title == "Task #7")
        .unwrap();
    let queued_id = queued_ws.id;
    assert_eq!(queued_ws.agent.model, "opencode-go/kimi-k3.1-pro");
    assert_eq!(queued_ws.branch.as_deref(), Some("wsx/t7"));
    assert_eq!(queued_ws.files, vec!["src/**"]);
    assert_eq!(queued_ws.state, WorkstreamState::Queued);
    let item = state.items.iter().find(|item| {
        matches!(item.placement, ItemPlacement::Queued { workstream } if workstream == queued_id)
    }).unwrap();
    assert_eq!(state.item_text(item), "implement auth refresh");

    let (outcome, prompt) = state.dispatch_batch(500);
    let (ws_id, batch) = match outcome {
        DispatchOutcome::Started {
            workstream, batch, ..
        } => (workstream, batch),
        other => panic!("migrated open workstream should start on the single lane: {other:?}"),
    };
    assert_eq!(ws_id, queued_id);
    assert!(prompt.unwrap().contains("implement auth refresh"));

    let completion = state
        .complete_batch(
            batch,
            BatchResult {
                summary: "auth refresh done".into(),
                title: Some("Auth refresh".into()),
                context_tokens: 12_000,
                session_id: Some("pi-session-1".into()),
                ..BatchResult::default()
            },
            600,
        )
        .unwrap();
    assert_eq!(completion.state, ProposalState::Ready);
    store.save(&mut state, 700).unwrap();

    // Re-open: only the new store is used, no second migration, state is identical.
    let reopened = Store::at(temp.path()).unwrap();
    let loaded = reopened.load(project).unwrap().unwrap();
    assert_eq!(loaded.proposals.len(), 2);
    assert_eq!(
        loaded
            .workstreams
            .iter()
            .find(|ws| ws.id == ws_id)
            .unwrap()
            .context
            .tokens,
        12_000
    );
    assert!(loaded.migration.as_ref().unwrap().at_ms > 0);
    // Front message state is preserved as a view row, not a second copy.
    assert!(loaded
        .messages
        .iter()
        .any(|m| m.author == wsx_core::workstream::Author::Lead));
    assert!(loaded
        .messages
        .iter()
        .any(|m| m.state == MessageState::Answered));
}

#[test]
fn cutover_quiesce_selects_only_hidden_orchestration_sessions() {
    use wsx_core::workstream::legacy_orchestration_session;
    for (label, provider) in [
        ("task-7", None),
        ("task-7-hand", None),
        ("task-manager", None),
        ("task-repo-wsx-12345678", None),
        ("anything", Some("task")),
        ("anything", Some("manager")),
    ] {
        assert!(
            legacy_orchestration_session(label, provider),
            "{label} {provider:?}"
        );
    }
    for (label, provider) in [
        ("main", Some("claude")),
        ("task-foo", Some("claude")),
        ("wsx-fix", None),
        ("", Some("shell")),
    ] {
        assert!(
            !legacy_orchestration_session(label, provider),
            "{label} {provider:?}"
        );
    }
}

#[test]
fn opening_a_fresh_state_root_creates_schema_without_legacy_data() {
    let temp = tempfile::tempdir().unwrap();
    let store = Store::at(temp.path()).unwrap();
    assert!(store.store_root().join("schema.json").is_file());
    assert!(store.list_projects().unwrap().is_empty());
}

fn legacy_one_task(state: &Path) -> &'static str {
    let project = "wsx-abcdef12";
    let task_dir = state.join("tasks").join(project).join("7");
    write(
        &task_dir.join("task.json"),
        &json!({
            "id": 7,
            "project": "wsx",
            "project_id": project,
            "project_path": "/tmp/wsx",
            "default_branch": "main",
            "base": "main",
            "branch": "wsx/t7",
            "working_copy": "/tmp/wsx-t7",
            "adapter": "claude",
            "model": "opus",
            "state": "working",
            "revision": 0,
            "created_unix_ms": 100,
            "updated_unix_ms": 200
        }),
    );
    write_lines(
        &task_dir.join("log.jsonl"),
        &[json!({"kind": "message", "mode": "Prompt", "text": "work"})],
    );
    project
}

#[test]
fn cutover_plan_is_read_only_and_open_existing_refuses_legacy_store() {
    let temp = tempfile::tempdir().unwrap();
    let project = legacy_one_task(temp.path());
    let plan = Store::plan(temp.path(), 9).unwrap();
    assert_eq!(plan.schema, wsx_core::workstream::SchemaState::Missing);
    assert!(plan.legacy_exists);
    assert_eq!(plan.tasks, 1);
    assert_eq!(plan.projects.len(), 1);
    assert_eq!(plan.projects[0].project_id, project);
    assert_eq!(plan.projects[0].workstreams, 1);
    assert_eq!(plan.projects[0].open_items, 1);
    assert!(!temp.path().join("workstreams").exists());
    assert!(temp.path().join("tasks").exists());

    let error = Store::open_existing(temp.path()).unwrap_err().to_string();
    assert!(error.contains("not migrated"));
    assert!(temp.path().join("tasks").exists());
    assert!(!temp.path().join("workstreams").exists());
}

#[test]
fn migration_writes_a_verified_receipt_and_refuses_partial_targets() {
    let temp = tempfile::tempdir().unwrap();
    legacy_one_task(temp.path());
    let store = Store::at(temp.path()).unwrap();
    let receipt: serde_json::Value =
        serde_json::from_slice(&fs::read(store.store_root().join("migration.json")).unwrap())
            .unwrap();
    assert_eq!(receipt["schema_version"], SCHEMA_VERSION);
    assert_eq!(receipt["verified"], true);
    assert_eq!(receipt["projects"], 1);
    assert_eq!(receipt["tasks"], 1);
    assert_eq!(receipt["from"], "tasks");
    let backup = Path::new(receipt["backup"].as_str().unwrap());
    assert!(backup
        .join("wsx-abcdef12")
        .join("7")
        .join("task.json")
        .is_file());

    // A target directory without a schema is refused before archiving the legacy store.
    let blocked = tempfile::tempdir().unwrap();
    legacy_one_task(blocked.path());
    fs::create_dir_all(blocked.path().join("workstreams")).unwrap();
    assert!(Store::at(blocked.path()).is_err());
    assert!(blocked.path().join("tasks").exists());
    assert!(!blocked
        .path()
        .join("workstreams")
        .join("schema.json")
        .exists());

    // A newer store schema is refused and the legacy store stays untouched.
    let newer = tempfile::tempdir().unwrap();
    legacy_one_task(newer.path());
    write(
        &newer.path().join("workstreams").join("schema.json"),
        &json!({"version": 999}),
    );
    let error = Store::at(newer.path()).unwrap_err().to_string();
    assert!(error.contains("newer"));
    assert!(newer.path().join("tasks").exists());
}
