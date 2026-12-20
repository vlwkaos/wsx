//! End-to-end owner scenario for the unified workstream cutover and worker host:
//! copied legacy task -> automatic cutover -> `wsx workstream run` through the fake Claude
//! adapter -> proposal persisted -> land on main. No wsxd or real model is used.

use serde_json::Value;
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
    let project_id = wsx_core::task::store::project_id("demo", &env.project);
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
    let status = env.wsx_json(&["workstream", "status", "--json"]);
    assert_eq!(status["proposals"][0]["state"], "landed");
    let plan = env.wsx_json(&["workstream", "plan", "--json"]);
    assert_eq!(plan["schema"], "current");
}

#[test]
fn coordinator_lead_turn_answers_front_messages_through_a_real_fake_adapter() {
    let env = Env::new();
    let project_id = wsx_core::task::store::project_id("demo", &env.project);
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
    let mut state = state;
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
