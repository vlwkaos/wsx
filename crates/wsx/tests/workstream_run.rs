//! End-to-end owner scenario for the unified workstream cutover and worker host:
//! copied legacy task -> automatic cutover -> `wsx workstream run` through the fake Claude
//! adapter -> proposal persisted -> land on main. No wsxd or real model is used.

// ^ Every scenario runs a real agent host, which runs only inside the macOS Seatbelt boundary.
#![cfg(target_os = "macos")]

use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Env {
    root: PathBuf,
    project: PathBuf,
    home: PathBuf,
}

impl Env {
    fn new() -> Self {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let root = repository.join("target").join(format!(
            "workstream-run-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let _ = fs::remove_dir_all(&root);
        let project = root.join("project");
        let home = root.join("home");
        for dir in [
            root.join("bin"),
            root.join("config"),
            root.join("state"),
            root.join("t"),
            home.clone(),
            project.clone(),
        ] {
            fs::create_dir_all(dir).unwrap();
        }
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(
            root.join("config/config-v2.toml"),
            format!(
                "resume_agents_on_restore = false\n[[projects]]\nname = \"demo\"\npath = {:?}\n",
                project.to_str().unwrap()
            ),
        )
        .unwrap();
        fs::write(
            project.join("wsx.config.yml"),
            "tasks:\n  minFreeGb: 0\n  land: { auto: false }\n  agent:\n    model: fake-model\n",
        )
        .unwrap();
        let script = repository.join("scripts/fake-claude-stream.py");
        std::os::unix::fs::symlink(&script, root.join("bin/claude")).unwrap();
        let opencode = repository.join("scripts/fake-opencode-run.py");
        std::os::unix::fs::symlink(&opencode, root.join("bin/opencode")).unwrap();
        let env = Self {
            root,
            project,
            home,
        };
        env.git_in(&env.project, &["init", "-q", "--template=", "-b", "main"]);
        fs::write(env.project.join("README.md"), "demo\n").unwrap();
        env.git_in(&env.project, &["add", "README.md"]);
        env.git_in(&env.project, &["commit", "-q", "-m", "start"]);
        env
    }

    fn command(&self, program: &Path, cwd: &Path) -> Command {
        let path = format!(
            "{}:{}",
            self.root.join("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut command = Command::new(program);
        command
            .current_dir(cwd)
            .env("HOME", &self.home)
            .env("WSX_HOME", &self.root)
            .env("XDG_STATE_HOME", self.root.join("state"))
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .env("TMPDIR", self.root.join("t"))
            .env("FAKE_CLAUDE_TRACE", self.root.join("t/fake-claude.trace"))
            .env_remove("OPENCODE_API_KEY")
            .env("PATH", path)
            .env("SHELL", "/bin/sh")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com");
        for (name, _) in std::env::vars_os() {
            let name = name.to_string_lossy().into_owned();
            if name.starts_with("WSX_") && name != "WSX_HOME" {
                command.env_remove(name);
            }
        }
        command
    }

    fn git_in(&self, cwd: &Path, args: &[&str]) -> Output {
        let output = self
            .command(Path::new("git"), cwd)
            .args(args)
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        output
    }

    fn wsx(&self, args: &[&str]) -> Output {
        self.command(Path::new(env!("CARGO_BIN_EXE_wsx")), &self.project)
            .args(args)
            .output()
            .unwrap()
    }

    fn trace(&self) -> Vec<Value> {
        let configured = self.root.join("t/fake-claude.trace");
        let path = if configured.is_file() {
            configured
        } else {
            // ^ The agent's environment keeps only the adapter variables; the fixture's default
            // trace is beside the project folders it runs in.
            self.root.join("fake-claude.trace")
        };
        fs::read_to_string(path)
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str::<Value>(line).ok())
            .collect()
    }

    fn wsx_json(&self, args: &[&str]) -> Value {
        let output = self.wsx(args);
        assert!(
            output.status.success(),
            "wsx {args:?} failed: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
            panic!(
                "wsx {args:?} was not JSON: {error}; stdout={}",
                String::from_utf8_lossy(&output.stdout)
            )
        })
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

#[test]
fn cutover_then_workstream_run_drives_a_real_fake_adapter_turn() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let task_dir = env.root.join("state/tasks").join(&project_id).join("7");
    fs::create_dir_all(&task_dir).unwrap();
    fs::write(
        task_dir.join("task.json"),
        serde_json::to_vec(&serde_json::json!({
            "id": 7,
            "project": "demo",
            "project_id": project_id,
            "project_path": env.project,
            "default_branch": "main",
            "base": "main",
            "branch": "wsx/t7",
            "working_copy": env.project.with_file_name("project-t7"),
            "adapter": "claude",
            "model": "fake-model",
            "effort": "",
            "state": "working",
            "revision": 0,
            "files": [],
            "created_unix_ms": 100,
            "updated_unix_ms": 200
        }))
        .unwrap(),
    )
    .unwrap();
    fs::write(
        task_dir.join("log.jsonl"),
        format!(
            "{}\n",
            serde_json::json!({"kind": "message", "mode": "Prompt", "text": "WORK hello.txt"})
        ),
    )
    .unwrap();

    // The old task's working copy is an existing git worktree.
    env.git_in(
        &env.project,
        &[
            "worktree",
            "add",
            "-b",
            "wsx/t7",
            env.project.with_file_name("project-t7").to_str().unwrap(),
            "main",
        ],
    );

    let cutover = env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], true);
    assert_eq!(cutover["tasks"], 1);
    assert!(!env.root.join("state/tasks").exists());
    assert!(Path::new(cutover["backup"].as_str().unwrap())
        .join(&project_id)
        .join("7/task.json")
        .is_file());

    let run = env.wsx_json(&["workstream", "run", "--json"]);
    assert_eq!(run["workstream"], 1);
    assert_eq!(run["state"], "ready");
    assert_eq!(run["branch"], "wsx/t7");
    assert!(run["commits"].as_u64().unwrap() >= 1, "{run}");
    assert!(run["summary"].as_str().unwrap().contains("did:"), "{run}");

    let worktree = env.project.with_file_name("project-t7");
    assert!(worktree.join("hello.txt").is_file());
    assert!(!env.project.join("hello.txt").exists());
    let log = env.git_in(&worktree, &["log", "--oneline", "-1"]);
    assert!(
        String::from_utf8_lossy(&log.stdout).contains("WORK hello.txt")
            || String::from_utf8_lossy(&log.stdout).contains("hello.txt"),
        "{log:?}"
    );

    let status = env.wsx_json(&["workstream", "status", "--json"]);
    let proposals = status["proposals"].as_array().unwrap();
    assert_eq!(proposals.len(), 1);
    let proposal_id = run["proposal"].as_u64().unwrap();
    assert_eq!(proposals[0]["id"], proposal_id);
    assert_eq!(proposals[0]["state"], "ready");
    assert_eq!(proposals[0]["commits"], run["commits"]);
    assert!(proposals[0]["summary"].as_str().unwrap().contains("did:"));
    let ws = &status["workstreams"][0];
    assert_eq!(ws["state"], "idle");
    assert!(ws["context"]["session_id"].is_string());

    let land = env.wsx_json(&[
        "workstream",
        "land",
        &proposal_id.to_string(),
        "--main",
        "--json",
    ]);
    assert_eq!(land["proposal"]["state"], "landed");
    assert!(land["proposal"]["landed_commit"].as_str().is_some());
    assert!(
        env.project.join("hello.txt").is_file(),
        "landing fast-forwards the main checkout"
    );
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    assert_eq!(status["proposals"][0]["state"], "landed");
    let plan = env.wsx_json(&["workstream", "plan", "--json"]);
    assert_eq!(plan["schema"], "current");
}

#[test]
fn coordinator_lead_turn_answers_front_messages_through_a_real_fake_adapter() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let cutover = env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false);
    let plan = env.wsx_json(&["workstream", "plan", "--json"]);
    assert_eq!(plan["schema"], "current");

    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "claude".into();
    state.settings.default_agent.model = "fake-model".into();
    state.settings.default_agent.effort = "".into();
    state.settings.lead = wsx_core::workstream::LeadSettings {
        direct_write: true,
        trusted: true,
    };
    state.create_workstream(
        "Demo",
        "Fake work",
        state.settings.default_agent.clone(),
        wsx_core::workstream::Privacy::Public,
        1,
    );
    state.owner_message_front("hello there", None, None, 2);
    store.save(&mut state, 2).unwrap();

    let lead = env.wsx_json(&["workstream", "lead", "--json"]);
    assert_eq!(lead["processed"], 1);
    assert!(lead["answer"].as_str().unwrap().contains("did:"), "{lead}");
    assert!(lead["reply"].as_u64().is_some());
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    let messages = status["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["state"], "answered");
    assert_eq!(messages[1]["author"]["kind"], "lead");
    assert!(messages[1]["body"].as_str().unwrap().contains("did:"));
    assert_eq!(messages[1]["conversation"]["kind"], "front");
    assert_eq!(messages[1]["reply_to"], messages[0]["id"]);

    // No pending Front message: a second lead turn does no adapter call.
    let again = env.wsx_json(&["workstream", "lead", "--json"]);
    assert_eq!(again["processed"], 0);
    assert!(again["actions"].as_array().unwrap().is_empty());
}

#[test]
fn front_lead_turn_uses_the_opencode_cli_adapter_and_resumes_its_session() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let cutover = env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false);
    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "opencode".into();
    state.settings.default_agent.model = "opencode-go/deepseek-v4.1-flash".into();
    state.settings.default_agent.effort = "high".into();
    store.save(&mut state, 1).unwrap();

    env.wsx_json(&["workstream", "say", "first opencode question", "--json"]);
    let first = env.wsx_json(&["workstream", "lead", "--json"]);
    assert_eq!(first["answer"], "Lead reply from opencode.");
    assert_eq!(first["processed"], 1);
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    let session = status["front_context"]["session_id"]
        .as_str()
        .expect("the opencode session id is stored")
        .to_string();
    assert_eq!(session, "ses_fake000000000000000000001");

    let trace_path = env.root.join("t/fake-opencode.trace");
    let trace = || -> Vec<Value> {
        fs::read_to_string(&trace_path)
            .unwrap_or_default()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect()
    };
    let rows = trace();
    let launch = rows
        .iter()
        .find(|row| row["args"][0] == "run")
        .expect("an opencode run launch");
    let args = launch["args"].as_array().unwrap();
    let has = |flag: &str| args.iter().any(|arg| arg == flag);
    assert!(has("--standalone") && has("--format") && has("json") && has("--auto"));
    assert_eq!(launch["env"]["OPENCODE_API_KEY"], "wsx-test-opencode-token");
    assert!(launch["env"]["OPENCODE_DB"]
        .as_str()
        .unwrap()
        .ends_with("state/opencode/opencode.db"));
    assert!(launch["env"]["OPENCODE_CONFIG_CONTENT"]
        .as_str()
        .unwrap()
        .contains("project Lead"));
    assert!(args
        .windows(2)
        .any(|pair| pair[0] == "--model" && pair[1] == "opencode-go/deepseek-v4.1-flash#high"));
    assert!(
        !has("--session"),
        "a fresh turn lets OpenCode create its session"
    );
    assert!(launch["message"]
        .as_str()
        .unwrap()
        .contains("first opencode question"));

    env.wsx_json(&["workstream", "say", "second opencode question", "--json"]);
    env.wsx_json(&["workstream", "lead", "--json"]);
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    assert_eq!(status["front_context"]["turns"], 2);
    assert_eq!(status["front_context"]["session_id"], session);
    let rows = trace();
    let resumed = rows
        .iter()
        .filter(|row| row["args"][0] == "run")
        .nth(1)
        .expect("a resumed opencode run launch");
    let args = resumed["args"].as_array().unwrap();
    assert!(args
        .windows(2)
        .any(|pair| pair[0] == "--session" && pair[1] == session));
    assert!(!resumed["message"]
        .as_str()
        .unwrap()
        .contains("first opencode question"));
}

#[test]
fn workstream_batch_captures_checks_evidence_and_knowledge_then_land_applies_knowledge() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let cutover = env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false);

    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "claude".into();
    state.settings.default_agent.model = "fake-model".into();
    state.settings.default_agent.effort = "".into();
    let agent = state.settings.default_agent.clone();
    let ws = state.create_workstream(
        "Capture structured result",
        "Persist checks, evidence and knowledge",
        agent,
        wsx_core::workstream::Privacy::Public,
        1,
    );
    state
        .owner_message_workstream(
            ws,
            "WORK hello.txt WSTRUCT docs/diagram.png",
            None,
            None,
            vec![],
            vec![],
            2,
        )
        .unwrap();
    store.save(&mut state, 2).unwrap();

    let run = env.wsx_json(&["workstream", "run", "--json"]);
    assert_eq!(run["workstream"], ws);
    assert_eq!(run["state"], "ready");
    assert_eq!(run["title"], "Workstream fixture change");
    assert_eq!(run["checks"], 2, "{run}");
    assert_eq!(run["evidence"], 2, "{run}");
    assert_eq!(run["knowledge"], 2, "{run}");

    let status = env.wsx_json(&["workstream", "status", "--json"]);
    let proposals = status["proposals"].as_array().unwrap();
    assert_eq!(proposals.len(), 1);
    let proposal = &proposals[0];
    let proposal_id = proposal["id"].as_u64().unwrap();
    assert_eq!(proposal["title"], "Workstream fixture change");
    let checks = proposal["checks"].as_array().unwrap();
    assert_eq!(checks.len(), 2);
    assert_eq!(checks[0]["command"], "cargo test fixture");
    assert_eq!(checks[0]["exit"], 0);
    assert_eq!(checks[0]["output"], "fixture check passed");
    assert_eq!(checks[1]["command"], "fixture lint");
    assert_eq!(checks[1]["exit"], 1);
    assert_eq!(checks[1]["output"], "fixture failure line");

    let evidence = proposal["evidence"].as_array().unwrap();
    assert_eq!(evidence.len(), 2);
    assert_eq!(evidence[0]["kind"], "image");
    assert_eq!(evidence[0]["path"], "docs/diagram.png");
    assert_eq!(evidence[0]["caption"], "Fixture diagram");
    assert_eq!(evidence[1]["kind"], "url");
    assert_eq!(evidence[1]["path"], "https://example.invalid/plan");

    let knowledge = proposal["knowledge"].as_array().unwrap();
    assert_eq!(knowledge.len(), 2);
    assert_eq!(
        knowledge[0]["text"],
        "The fixture keeps one evidence image in the repository."
    );
    assert_eq!(knowledge[1]["kind"], "episode");

    let worktree = PathBuf::from(run["worktree"].as_str().unwrap());
    assert!(worktree.join("hello.txt").is_file());
    let evidence_dir = env
        .root
        .join("state/workstreams/data")
        .join(&project_id)
        .join("evidence")
        .join(proposal_id.to_string());
    let stored: Vec<PathBuf> = fs::read_dir(&evidence_dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(stored.len(), 1, "{stored:?}");
    assert_eq!(
        fs::read(&stored[0]).unwrap(),
        fs::read(worktree.join("docs/diagram.png")).unwrap()
    );

    let memory_log = env
        .root
        .join("state/workstreams/data")
        .join(&project_id)
        .join("memory/records.jsonl");
    assert!(
        !memory_log.exists(),
        "pending proposal knowledge must not be active before landing"
    );

    let land = env.wsx_json(&[
        "workstream",
        "land",
        &proposal_id.to_string(),
        "--main",
        "--json",
    ]);
    assert_eq!(land["proposal"]["state"], "landed");
    assert_eq!(land["knowledge_applied"].as_array().unwrap().len(), 2);

    let records: Vec<Value> = fs::read_to_string(&memory_log)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let fact = records
        .iter()
        .find(|record| record["text"] == "The fixture keeps one evidence image in the repository.")
        .expect("landed fact is applied to project memory");
    assert_eq!(fact["kind"], "fact");
    assert_eq!(fact["source"], format!("task:{proposal_id}"));
    assert_eq!(fact["verified_by"], format!("task:{proposal_id}"));
    assert!(fact["paths"]
        .as_array()
        .unwrap()
        .contains(&Value::String("docs/diagram.png".into())));
    let episode = records
        .iter()
        .find(|record| record["text"] == "The fixture workflow records short checks.")
        .expect("landed episode is applied to project memory");
    assert_eq!(episode["kind"], "episode");
    assert!(episode.get("verified_by").is_none());
}

#[test]
fn failed_worker_turn_clears_the_lane_and_records_a_failed_proposal() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let cutover = env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false);

    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    let mut agent = state.settings.default_agent.clone();
    agent.adapter = "missing-adapter".into();
    agent.model = "model".into();
    state.settings.default_agent = agent.clone();
    let ws = state.create_workstream(
        "Broken worker",
        "Should fail without getting stuck",
        agent,
        wsx_core::workstream::Privacy::Public,
        1,
    );
    state
        .owner_message_workstream(ws, "do the work", None, None, vec![], vec![], 2)
        .unwrap();
    store.save(&mut state, 2).unwrap();

    let output = env.wsx(&["workstream", "run", "--project", "demo", "--json"]);
    assert!(
        !output.status.success(),
        "the missing adapter must fail: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    assert_eq!(status["active"], serde_json::Value::Null);
    let ws = &status["workstreams"][0];
    assert_eq!(ws["state"], "idle");
    assert!(ws
        .get("batches")
        .is_some_and(|batches| batches[0]["done"] == true));
    let proposal = &status["proposals"][0];
    assert_eq!(proposal["state"], "failed");
    assert!(proposal["summary"]
        .as_str()
        .unwrap()
        .contains("worker turn failed"));
    let item = &status["items"][0];
    assert_eq!(item["placement"]["kind"], "done");
}

#[test]
fn failed_lead_turn_answers_the_message_with_a_visible_error_instead_of_waiting() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let cutover = env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false);

    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "missing-adapter".into();
    state.settings.default_agent.model = "model".into();
    state.owner_message_front("hello", None, None, 2);
    store.save(&mut state, 2).unwrap();

    let output = env.wsx(&["workstream", "lead", "--project", "demo", "--json"]);
    assert!(
        !output.status.success(),
        "the missing adapter must fail: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    let messages = status["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["state"], "answered");
    assert_eq!(messages[1]["author"]["kind"], "lead");
    assert!(messages[1]["body"]
        .as_str()
        .unwrap()
        .contains("I couldn't answer"));
    let again = env.wsx_json(&["workstream", "lead", "--json"]);
    assert_eq!(again["processed"], 0);
}

#[test]
fn front_lead_resumes_its_session_and_rebuilds_from_transcript_after_model_switch() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let cutover = env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false);
    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "claude".into();
    state.settings.default_agent.model = "fake-model".into();
    state.settings.default_agent.effort = "".into();
    state.settings.lead = wsx_core::workstream::LeadSettings {
        direct_write: true,
        trusted: true,
    };
    store.save(&mut state, 1).unwrap();

    env.wsx_json(&["workstream", "say", "first question", "--json"]);
    env.wsx_json(&["workstream", "lead", "--json"]);
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    let first_session = status["front_context"]["session_id"]
        .as_str()
        .expect("first lead session stored")
        .to_string();
    assert_eq!(status["front_context"]["turns"], 1);
    let trace = env.trace();
    let first_launch = trace
        .iter()
        .rev()
        .find(|row| row["launch"] == true)
        .unwrap();
    assert_eq!(first_launch["resume"], false);
    let first_message = trace
        .iter()
        .rev()
        .find(|row| row.get("message").is_some())
        .unwrap()["message"]
        .as_str()
        .unwrap();
    assert!(first_message.contains("first question"));

    env.wsx_json(&["workstream", "say", "second question", "--json"]);
    env.wsx_json(&["workstream", "lead", "--json"]);
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    assert_eq!(status["front_context"]["turns"], 2);
    assert_eq!(
        status["front_context"]["session_id"].as_str().unwrap(),
        first_session
    );
    let trace = env.trace();
    let second_launch = trace
        .iter()
        .rev()
        .find(|row| row["launch"] == true)
        .unwrap();
    assert_eq!(second_launch["resume"], true);
    let second_message = trace
        .iter()
        .rev()
        .find(|row| row.get("message").is_some())
        .unwrap()["message"]
        .as_str()
        .unwrap();
    assert!(second_message.contains("second question"));
    assert!(
        !second_message.contains("first question"),
        "a resumed session appends only the new turn instead of resending a transcript"
    );

    let switched = env.wsx_json(&[
        "workstream",
        "switch-model",
        "--lead",
        "--adapter",
        "claude",
        "--model",
        "fake-model-2",
        "--json",
    ]);
    assert_eq!(switched["context_action"], "renew");
    assert!(switched["warning"].as_str().unwrap().contains("digest"));
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    // ^ The switch defers disposal: the old session stays for a bounded checkpoint on the
    // next turn, and only then is it cleared and the generation bumped.
    assert_eq!(status["front_context"]["handover_pending"], true);
    assert_eq!(
        status["front_context"]["session_id"].as_str().unwrap(),
        first_session
    );
    assert_eq!(status["front_context"]["generation"], 0);

    env.wsx_json(&["workstream", "say", "third question", "--json"]);
    env.wsx_json(&["workstream", "lead", "--json"]);
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    let rebuilt_session = status["front_context"]["session_id"].as_str().unwrap();
    assert_ne!(rebuilt_session, first_session);
    let trace = env.trace();
    let rebuilt_launch = trace
        .iter()
        .rev()
        .find(|row| row["launch"] == true)
        .unwrap();
    assert_eq!(rebuilt_launch["resume"], false);
    let rebuilt_message = trace
        .iter()
        .rev()
        .find(|row| row.get("message").is_some())
        .unwrap()["message"]
        .as_str()
        .unwrap();
    assert!(rebuilt_message.contains("first question"));
    assert!(rebuilt_message.contains("second question"));
    assert!(rebuilt_message.contains("third question"));
}

#[test]
fn account_limit_keeps_front_message_queued_and_records_a_wait() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let cutover = env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false);
    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "claude".into();
    state.settings.default_agent.model = "fake-model".into();
    state.settings.default_agent.effort = "".into();
    state.settings.lead = wsx_core::workstream::LeadSettings {
        direct_write: true,
        trusted: true,
    };
    store.save(&mut state, 1).unwrap();

    env.wsx_json(&["workstream", "say", "LIMIT 60", "--json"]);
    let wait = env.wsx_json(&["workstream", "lead", "--json"]);
    assert_eq!(wait["processed"], 0);
    assert!(wait["waiting_until_ms"].as_u64().unwrap() > 0);
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    let messages = status["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0]["state"], "queued");
    assert_eq!(
        status["front_context"]["wait"]["until_ms"],
        wait["waiting_until_ms"]
    );
    // A second turn while the wait is active does not call the model or add an error bubble.
    let again = env.wsx_json(&["workstream", "lead", "--json"]);
    assert_eq!(again["processed"], 0);
    assert_eq!(again["waiting_until_ms"], wait["waiting_until_ms"]);
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    assert_eq!(status["messages"].as_array().unwrap().len(), 1);
}

#[test]
fn account_limit_keeps_worker_batch_active_for_retry() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let cutover = env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false);
    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "claude".into();
    state.settings.default_agent.model = "fake-model".into();
    state.settings.default_agent.effort = "".into();
    let agent = state.settings.default_agent.clone();
    let ws = state.create_workstream(
        "Limited worker",
        "Retry after the limit",
        agent,
        wsx_core::workstream::Privacy::Public,
        1,
    );
    state
        .owner_message_workstream(ws, "LIMIT 60", None, None, vec![], vec![], 2)
        .unwrap();
    store.save(&mut state, 2).unwrap();

    let wait = env.wsx_json(&["workstream", "run", "--json"]);
    assert_eq!(wait["started"], false);
    assert!(wait["waiting_until_ms"].as_u64().unwrap() > 0);
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    assert_eq!(status["active"], ws);
    assert_eq!(status["proposals"].as_array().unwrap().len(), 0);
    let batch = status["workstreams"][0]["batches"][0]["id"]
        .as_u64()
        .unwrap();
    assert_eq!(status["workstreams"][0]["batches"][0]["done"], false);
    let model = &status["messages"][0];
    assert_eq!(model["state"], "queued");
    let again = env.wsx_json(&["workstream", "run", "--batch", &batch.to_string(), "--json"]);
    assert_eq!(again["started"], false);
    assert_eq!(again["waiting_until_ms"], wait["waiting_until_ms"]);
}

#[test]
fn landing_a_conflicting_branch_leaves_the_proposal_ready() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let cutover = env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false);
    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "claude".into();
    state.settings.default_agent.model = "fake-model".into();
    state.settings.default_agent.effort = "".into();
    let agent = state.settings.default_agent.clone();
    let ws = state.create_workstream(
        "Conflict test",
        "Conflict handling",
        agent,
        wsx_core::workstream::Privacy::Public,
        1,
    );
    state
        .owner_message_workstream(ws, "LINE README.md 1 branch", None, None, vec![], vec![], 2)
        .unwrap();
    store.save(&mut state, 2).unwrap();
    let run = env.wsx_json(&["workstream", "run", "--json"]);
    let proposal = run["proposal"].as_u64().unwrap();

    // Main moves the same line after the worker branch was cut, so landing must rebase and
    // detect the conflict without corrupting main or closing the proposal.
    fs::write(env.project.join("README.md"), "main edit\n").unwrap();
    env.git_in(&env.project, &["add", "README.md"]);
    env.git_in(&env.project, &["commit", "-q", "-m", "main edit"]);

    let output = env.wsx(&[
        "workstream",
        "land",
        &proposal.to_string(),
        "--main",
        "--json",
    ]);
    assert!(
        !output.status.success(),
        "the conflicting branch must not land"
    );
    assert_eq!(
        fs::read_to_string(env.project.join("README.md")).unwrap(),
        "main edit\n"
    );
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    assert_eq!(status["proposals"][0]["state"], "ready");
    assert!(status["proposals"][0]["landed_commit"].is_null());
}

#[test]
fn peer_message_to_front_runs_a_lead_turn_and_is_answered() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let cutover = env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false);
    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "claude".into();
    state.settings.default_agent.model = "fake-model".into();
    state.settings.default_agent.effort = "".into();
    state.settings.lead = wsx_core::workstream::LeadSettings {
        direct_write: true,
        trusted: true,
    };
    let ws = state.create_workstream(
        "Chat one",
        "Chat one goal",
        state.settings.default_agent.clone(),
        wsx_core::workstream::Privacy::Public,
        1,
    );
    state
        .send_peer_message(
            wsx_core::workstream::Conversation::Workstream(ws),
            wsx_core::workstream::Conversation::Front,
            "Chat · Chat one",
            "please check this",
            true,
            vec![],
            vec![],
            2,
        )
        .unwrap();
    store.save(&mut state, 2).unwrap();

    let lead = env.wsx_json(&["workstream", "lead", "--json"]);
    assert_eq!(lead["processed"], 1);
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    let messages = status["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 2);
    assert_eq!(messages[0]["author"]["kind"], "peer");
    assert_eq!(messages[0]["state"], "answered");
    assert_eq!(messages[1]["author"]["kind"], "lead");
}

#[test]
fn companion_lead_turn_is_isolated_from_front_and_resumes_its_session() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let cutover = env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false);
    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "claude".into();
    let companion_agent = wsx_core::workstream::AgentSpec {
        adapter: "opencode".into(),
        model: "opencode-go/deepseek-v4.1-flash".into(),
        effort: "high".into(),
        level: 1,
    };
    let companion = state.create_companion("Billing epic", "Rewrite billing", companion_agent, 1);
    store.save(&mut state, 1).unwrap();

    env.wsx_json(&[
        "workstream",
        "say",
        "--companion",
        &companion.to_string(),
        "plan the epic",
        "--json",
    ]);
    let first = env.wsx_json(&[
        "workstream",
        "lead",
        "--companion",
        &companion.to_string(),
        "--json",
    ]);
    assert_eq!(first["answer"], "Lead reply from opencode.");
    assert_eq!(first["processed"], 1);
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    let saved = status["companions"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["id"] == companion)
        .expect("companion stored");
    assert_eq!(saved["context"]["turns"], 1);
    assert_eq!(
        saved["context"]["session_id"],
        "ses_fake000000000000000000001"
    );
    assert_eq!(status["front_context"]["turns"], 0, "Front stays untouched");
    let messages = status["messages"].as_array().unwrap();
    assert!(messages
        .iter()
        .all(|m| m["conversation"]["kind"] == "companion"));

    env.wsx_json(&[
        "workstream",
        "say",
        "--companion",
        &companion.to_string(),
        "and then?",
        "--json",
    ]);
    env.wsx_json(&[
        "workstream",
        "lead",
        "--companion",
        &companion.to_string(),
        "--json",
    ]);
    let trace_path = env.root.join("t/fake-opencode.trace");
    let trace: Vec<Value> = fs::read_to_string(&trace_path)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let launches: Vec<&Value> = trace.iter().filter(|row| row["args"][0] == "run").collect();
    assert_eq!(launches.len(), 2);
    let resumed_args = launches[1]["args"].as_array().unwrap();
    assert!(resumed_args
        .windows(2)
        .any(|pair| pair[0] == "--session" && pair[1] == "ses_fake000000000000000000001"));
    assert!(launches[1]["env"]["OPENCODE_CONFIG_CONTENT"]
        .as_str()
        .unwrap()
        .contains("project Lead"));
    assert!(launches[0]["message"]
        .as_str()
        .unwrap()
        .contains("Companion: Billing epic"));
}

#[test]
fn host_configured_checks_gate_the_proposal_not_the_workers_word() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let cutover = env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false);
    fs::write(
        env.project.join("wsx.config.yml"),
        "tasks:\n  minFreeGb: 0\n  checks: [\"false\"]\n  agent:\n    model: fake-model\n",
    )
    .unwrap();

    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "claude".into();
    state.settings.default_agent.model = "fake-model".into();
    state.settings.default_agent.effort = "".into();
    let agent = state.settings.default_agent.clone();
    let ws = state.create_workstream(
        "Host check gate",
        "Checks are host-run",
        agent,
        wsx_core::workstream::Privacy::Public,
        1,
    );
    state
        .owner_message_workstream(ws, "WORK hello.txt", None, None, vec![], vec![], 2)
        .unwrap();
    store.save(&mut state, 2).unwrap();

    let run = env.wsx_json(&["workstream", "run", "--json"]);
    assert_eq!(run["state"], "failed", "{run}");
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    let proposal = &status["proposals"].as_array().unwrap()[0];
    assert_eq!(proposal["state"], "failed");
    assert_eq!(proposal["checks"][0]["command"], "false");
    assert_eq!(proposal["checks"][0]["exit"], 1);
    assert!(
        proposal["summary"]
            .as_str()
            .unwrap()
            .contains("host checks failed"),
        "{}",
        proposal["summary"]
    );
}

#[test]
fn landing_removes_the_worktree_and_merged_branch() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let cutover = env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false);

    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "claude".into();
    state.settings.default_agent.model = "fake-model".into();
    state.settings.default_agent.effort = "".into();
    let agent = state.settings.default_agent.clone();
    let ws = state.create_workstream(
        "Cleanup after land",
        "Worktree lifecycle",
        agent,
        wsx_core::workstream::Privacy::Public,
        1,
    );
    state
        .owner_message_workstream(ws, "WORK hello.txt", None, None, vec![], vec![], 2)
        .unwrap();
    store.save(&mut state, 2).unwrap();

    let run = env.wsx_json(&["workstream", "run", "--json"]);
    assert_eq!(run["state"], "ready", "{run}");
    let worktree = PathBuf::from(run["worktree"].as_str().unwrap());
    let branch = run["branch"].as_str().unwrap().to_string();
    assert!(worktree.is_dir());
    let mid = env.wsx_json(&["workstream", "status", "--json"]);
    assert!(
        mid["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["kind"] == "notice"),
        "live progress is persisted as a notice during the turn: {}",
        mid["messages"]
    );

    let land = env.wsx_json(&[
        "workstream",
        "land",
        &run["proposal"].to_string(),
        "--main",
        "--json",
    ]);
    assert_eq!(land["proposal"]["state"], "landed", "{land}");
    assert!(!worktree.exists(), "landed worktree is removed");
    let branches = env.git_in(&env.project, &["branch", "--list", &branch]);
    assert!(
        !String::from_utf8_lossy(&branches.stdout).contains(&branch),
        "merged branch deleted: {}",
        String::from_utf8_lossy(&branches.stdout)
    );
    assert!(env.project.join("hello.txt").is_file());
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    let saved = &status["workstreams"][0];
    assert!(saved["worktree"].is_null(), "{saved}");
}

#[test]
fn blocked_worker_waits_on_the_owner_with_its_question() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let cutover = env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false);

    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "claude".into();
    state.settings.default_agent.model = "fake-model".into();
    state.settings.default_agent.effort = "".into();
    let agent = state.settings.default_agent.clone();
    let ws = state.create_workstream(
        "Needs an answer",
        "Blocked worker",
        agent,
        wsx_core::workstream::Privacy::Public,
        1,
    );
    state
        .owner_message_workstream(ws, "OWNERQ", None, None, vec![], vec![], 2)
        .unwrap();
    store.save(&mut state, 2).unwrap();

    let run = env.wsx_json(&["workstream", "run", "--json"]);
    assert_eq!(run["state"], "closed", "{run}");
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    let saved = &status["workstreams"][0];
    assert_eq!(saved["state"], "waiting_owner", "{saved}");
    let item = &status["items"][0];
    assert_eq!(item["placement"]["kind"], "held", "{item}");
    assert!(
        item["placement"]["reason"]
            .as_str()
            .unwrap()
            .contains("layouts"),
        "{item}"
    );
}

#[test]
fn the_stand_in_answers_while_the_fronts_model_waits_on_its_limit() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    // ^ The owner's stand-in role (Settings > Models): a favorite on another account.
    let config = env.root.join("config/config-v2.toml");
    let mut text = fs::read_to_string(&config).unwrap();
    text.push_str(
        "[[agents]]\nname = \"spare\"\ncommand = [\"opencode\"]\nadapter = \"opencode\"\n\
         model = \"opencode-go/deepseek-v4.1-flash\"\n[roles]\nstand_in = \"spare\"\n",
    );
    fs::write(&config, text).unwrap();
    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "claude".into();
    state.settings.default_agent.model = "fake-model".into();
    state.settings.default_agent.effort = "".into();
    state.settings.lead = wsx_core::workstream::LeadSettings {
        direct_write: true,
        trusted: true,
    };
    store.save(&mut state, 1).unwrap();

    // ^ Claude's account is on its usage limit for ten minutes, as a limited turn records it.
    let limits = env.root.join("state/workstreams/runtime/agents");
    fs::create_dir_all(&limits).unwrap();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;
    fs::write(
        limits.join("claude.json"),
        format!("{{\"since_ms\":{now},\"until_ms\":{}}}", now + 600_000),
    )
    .unwrap();
    env.wsx_json(&["workstream", "say", "how far along are we", "--json"]);
    let turn = env.wsx_json(&["workstream", "lead", "--json"]);
    assert_eq!(
        turn["stand_in"], "opencode/opencode-go/deepseek-v4.1-flash",
        "{turn}"
    );
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    let messages = status["messages"].as_array().unwrap();
    assert_eq!(messages[0]["state"], "answered", "{messages:?}");
    let reply = &messages[1];
    assert_eq!(reply["stand_in"], true);
    assert_eq!(reply["by"], "opencode/opencode-go/deepseek-v4.1-flash");
    assert_eq!(reply["body"], "Lead reply from opencode.");
    // ^ The Front's own model still waits; its session was not touched.
    assert!(
        status["front_context"]["wait"]["until_ms"]
            .as_u64()
            .unwrap()
            > 0
    );

    // ^ A later message while the limit holds goes to the stand-in too.
    env.wsx_json(&["workstream", "say", "and the tests?", "--json"]);
    let again = env.wsx_json(&["workstream", "lead", "--json"]);
    assert_eq!(
        again["stand_in"], "opencode/opencode-go/deepseek-v4.1-flash",
        "{again}"
    );

    // ^ The limit is over (its account record and the Front's wait go, as at its reset): the own
    // model's next turn is told what the stand-in said.
    fs::remove_file(limits.join("claude.json")).unwrap();
    let mut state = store.load(&project_id).unwrap().unwrap();
    state.front_context.wait = None;
    // ^ The own model's conversation from before the limit resumes (a fresh one would replay the
    // transcript, whose LIMIT word the fake obeys again).
    state.front_context.session_id = Some("own-session".into());
    store.save(&mut state, 1).unwrap();
    env.wsx_json(&["workstream", "say", "ECHO thanks", "--json"]);
    let own = env.wsx_json(&["workstream", "lead", "--json"]);
    assert!(own["stand_in"].is_null(), "{own}");
    let told = env
        .trace()
        .iter()
        .filter_map(|row| row["message"].as_str().map(str::to_string))
        .any(|text| {
            text.contains("a stand-in answered for you")
                && text.contains("Lead reply from opencode.")
        });
    assert!(told, "the own model's turn names the stand-in's answers");
}

#[test]
fn a_worker_folder_made_group_readable_before_is_tightened_not_refused() {
    let env = Env::new();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    // ^ As an older wsx left it on the owner's Mac: the umask's 0755.
    let folder = env
        .root
        .join("state/workstreams/runtime")
        .join(&project_id)
        .join("agent");
    fs::create_dir_all(&folder).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.model = "fake-model".into();
    let ws = state.create_workstream(
        "Work",
        "work",
        state.settings.default_agent.clone(),
        wsx_core::workstream::Privacy::Public,
        1,
    );
    state
        .owner_message_workstream(ws, "do the work", None, None, vec![], vec![], 2)
        .unwrap();
    store.save(&mut state, 2).unwrap();
    let run = env.wsx(&["workstream", "run", "--project", "demo", "--json"]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let mode = fs::metadata(&folder).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o700);
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    assert_ne!(status["proposals"][0]["state"], "failed", "{status}");
}

/// The owner's favorites and roles (Settings > Models) for the planner and advisor scenarios.
fn roles_config(env: &Env, roles: &str) {
    let config = env.root.join("config/config-v2.toml");
    let mut text = fs::read_to_string(&config).unwrap();
    for (name, model) in [("planner", "plan-model"), ("advisor", "advice-model")] {
        text.push_str(&format!(
            "[[agents]]\nname = \"{name}\"\ncommand = [\"claude\"]\nadapter = \"claude\"\nmodel = \"{model}\"\nlevel = 5\n"
        ));
    }
    text.push_str(&format!("[roles]\n{roles}"));
    fs::write(&config, text).unwrap();
}

fn one_chat(env: &Env, words: &str) -> (wsx_core::workstream::Store, String) {
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.model = "fake-model".into();
    let ws = state.create_workstream(
        "Parser",
        "parse",
        state.settings.default_agent.clone(),
        wsx_core::workstream::Privacy::Public,
        1,
    );
    state
        .owner_message_workstream(ws, words, None, None, vec![], vec![], 2)
        .unwrap();
    store.save(&mut state, 2).unwrap();
    (store, project_id)
}

#[test]
fn the_planner_plans_the_batch_and_the_advisor_answers_the_stuck_worker_in_its_own_session() {
    let env = Env::new();
    roles_config(&env, "planner = \"planner\"\nadvisor = \"advisor\"\n");
    let (store, project_id) = one_chat(&env, "fix the parser ADVISE");
    let run = env.wsx(&["workstream", "run", "--project", "demo", "--json"]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );

    let rows = env.trace();
    let sessions: std::collections::HashMap<String, (String, String)> = rows
        .iter()
        .filter(|row| row["launch"] == true)
        .map(|row| {
            (
                row["session"].as_str().unwrap_or("").to_string(),
                (
                    row["model"].as_str().unwrap_or("").to_string(),
                    row["instructions"].as_str().unwrap_or("").to_string(),
                ),
            )
        })
        .collect();
    let said = |model: &str| -> Vec<String> {
        rows.iter()
            .filter(|row| row["message"].is_string())
            .filter(|row| {
                sessions
                    .get(row["session"].as_str().unwrap_or(""))
                    .is_some_and(|(m, _)| m == model)
            })
            .map(|row| row["message"].as_str().unwrap().to_string())
            .collect()
    };
    assert!(
        sessions
            .values()
            .any(|(m, i)| m == "plan-model" && i.contains("You are the planner")),
        "the planner ran on its own model"
    );
    let worker = said("fake-model");
    assert!(
        worker[0].contains("The planner's plan for this batch"),
        "{worker:?}"
    );
    assert!(
        sessions
            .values()
            .any(|(m, i)| m == "advice-model" && i.contains("You advise a worker")),
        "the advisor ran on its own model"
    );
    assert!(
        worker
            .iter()
            .any(|text| text.starts_with("The advisor (advice-model) answers")),
        "{worker:?}"
    );
    // ^ The advisor's answer went into the worker's own conversation: one worker session.
    let worker_sessions: std::collections::HashSet<&str> = rows
        .iter()
        .filter(|row| row["message"].is_string())
        .filter(|row| {
            sessions
                .get(row["session"].as_str().unwrap_or(""))
                .is_some_and(|(m, _)| m == "fake-model")
        })
        .filter_map(|row| row["session"].as_str())
        .collect();
    assert_eq!(worker_sessions.len(), 1, "{worker_sessions:?}");

    let state = store.load(&project_id).unwrap().unwrap();
    let batch = &state.workstreams[0].batches[0];
    assert!(batch.done);
    assert!(batch.plan.is_some());
    assert_eq!(batch.advice, 1);
    assert!(state
        .messages
        .iter()
        .any(|m| m.kind == wsx_core::workstream::MessageKind::Plan
            && m.by.as_deref() == Some("claude/plan-model")));
    assert_ne!(
        state.proposals[0].state,
        wsx_core::workstream::ProposalState::Failed
    );
}

#[test]
fn a_worker_that_keeps_asking_gets_three_answers_then_its_question_goes_to_the_owner() {
    let env = Env::new();
    roles_config(&env, "advisor = \"advisor\"\n");
    let (store, project_id) = one_chat(&env, "fix the parser ADVISEALWAYS");
    let run = env.wsx(&["workstream", "run", "--project", "demo", "--json"]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let state = store.load(&project_id).unwrap().unwrap();
    let batch = &state.workstreams[0].batches[0];
    assert!(batch.done, "the batch ends");
    assert_eq!(batch.advice, wsx_core::workstream::ADVICE_PER_BATCH);
    // ^ Not a done result with no checks: the question waits for the owner.
    assert_eq!(
        state.workstreams[0].state,
        wsx_core::workstream::WorkstreamState::WaitingOwner
    );
    assert!(batch.plan.is_none(), "no planner role, no plan");
    let told = env
        .trace()
        .iter()
        .filter_map(|row| row["message"].as_str().map(str::to_string))
        .filter(|text| text.starts_with("No advisor answers"))
        .count();
    assert_eq!(told, 1);
}

#[test]
fn a_planner_that_writes_files_is_undone_and_its_plan_not_used() {
    let env = Env::new();
    roles_config(&env, "planner = \"planner\"\n");
    let (store, project_id) = one_chat(&env, "fix the parser PLANWRITE");
    let run = env.wsx(&["workstream", "run", "--project", "demo", "--json"]);
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    let state = store.load(&project_id).unwrap().unwrap();
    let worktree = state.workstreams[0]
        .worktree
        .clone()
        .expect("the chat's worktree");
    assert!(
        !worktree.join("planner-was-here").exists(),
        "the planner's file stayed"
    );
    assert!(state.workstreams[0].batches[0].plan.is_none());
    assert!(state
        .messages
        .iter()
        .any(|m| m.body.starts_with("The planner did not plan")));
}

/// Tries each `{op, path}` of the spec from inside the agent's boundary and writes what
/// happened, `ok` or `denied`, keyed `<op> <path>`.
const BOUNDARY_PROBE: &str = r#"
import json, sys
results = {}
for item in json.load(open(sys.argv[1])):
    try:
        if item["op"] == "read":
            open(item["path"]).read()
        else:
            open(item["path"], "w").write("probe")
        results[item["op"] + " " + item["path"]] = "ok"
    except OSError:
        results[item["op"] + " " + item["path"]] = "denied"
json.dump(results, open(sys.argv[2], "w"))
"#;

#[test]
fn a_front_the_owner_did_not_let_write_still_reads_its_sign_in_and_writes_no_project_file() {
    // ^ The default `LeadSettings`: before, they put Claude in the strict profile, where it
    // reads no login (the keychain) and reaches no provider, so every Front turn on Claude
    // answered "Not logged in" and its message waited for good.
    let env = Env::new();
    env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    let keychain = env.home.join("Library/Keychains/login.keychain-db");
    fs::create_dir_all(keychain.parent().unwrap()).unwrap();
    fs::write(&keychain, "sign-in").unwrap();
    let readme = env.project.join("README.md");
    let (script, spec, out) = (
        env.root.join("probe.py"),
        env.root.join("spec.json"),
        env.root.join("probe-out.json"),
    );
    fs::write(&script, BOUNDARY_PROBE).unwrap();
    fs::write(
        &spec,
        json!([
            {"op": "read", "path": keychain},
            {"op": "write", "path": readme},
        ])
        .to_string(),
    )
    .unwrap();
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id, "demo");
    state.settings.default_agent.adapter = "claude".into();
    state.settings.default_agent.model = "fake-model".into();
    assert_eq!(
        state.settings.lead,
        wsx_core::workstream::LeadSettings::default()
    );
    let probe = format!(
        "look PROBE {} {} {}",
        script.display(),
        spec.display(),
        out.display()
    );
    state.owner_message_front(&probe, None, None, 1);
    store.save(&mut state, 1).unwrap();

    let lead = env.wsx_json(&["workstream", "lead", "--json"]);
    assert_eq!(lead["processed"], 1, "{lead}");
    let seen: Value =
        serde_json::from_str(&fs::read_to_string(&out).expect("the probe ran")).unwrap();
    assert_eq!(seen[format!("read {}", keychain.display())], "ok", "{seen}");
    assert_eq!(
        seen[format!("write {}", readme.display())],
        "denied",
        "{seen}"
    );
    assert!(!fs::read_to_string(&readme)
        .unwrap_or_default()
        .contains("probe"));
}

#[test]
fn a_front_whose_sign_in_keeps_failing_says_so_once() {
    // ^ Each retry runs the agent again and it prints the same failure; the live wsx Front
    // gathered 67 identical "Not logged in" lines in five hours.
    let env = Env::new();
    env.wsx_json(&["workstream", "cutover", "--apply", "--json"]);
    let project_id = wsx_core::workspace::project_id("demo", &env.project);
    let store = wsx_core::workstream::Store::open_existing(env.root.join("state")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "claude".into();
    state.settings.default_agent.model = "fake-model".into();
    let never = env.root.join("never");
    state.owner_message_front(
        &format!("hello WAUTHFAIL {}", never.display()),
        None,
        None,
        1,
    );
    store.save(&mut state, 1).unwrap();
    let lines = || {
        let state = store.load(&project_id).unwrap().unwrap();
        let mut seen: Vec<String> = state
            .messages
            .iter()
            .filter(|m| m.kind == wsx_core::workstream::MessageKind::Notice)
            .map(|m| m.body.clone())
            .collect();
        seen.sort();
        seen
    };
    for _ in 0..3 {
        // ^ The retry time passes: the account's record and the Front's wait go.
        let _ = fs::remove_dir_all(env.root.join("state/workstreams/runtime/agents"));
        store
            .update(&project_id, 2, |state| {
                state.front_context.wait = None;
                Ok(())
            })
            .unwrap();
        env.wsx_json(&["workstream", "lead", "--json"]);
    }
    let seen = lines();
    let mut distinct = seen.clone();
    distinct.dedup();
    assert!(!seen.is_empty(), "the failure said nothing");
    assert_eq!(
        seen, distinct,
        "a repeated failure line was added again: {seen:?}"
    );
}
