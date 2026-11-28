//! The isolated HOME, state and wsxd of the task and chat integration tests, with the stream-json fake Claude (`scripts/fake-claude-stream.py`).

#![allow(dead_code)]

use serde_json::Value;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

static NEXT_ROOT: AtomicU64 = AtomicU64::new(0);

pub struct Fixture {
    pub root: PathBuf,
}

impl Fixture {
    pub fn new() -> Self {
        Self::with_tasks_config("")
    }

    /// `extra`: more lines of the project's `tasks:` section (two-space indent), as `scenarios:`;
    /// `{root}` is the fixture's folder.
    pub fn with_tasks_config(extra: &str) -> Self {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .expect("resolve the repository root");
        let wsx = Path::new(env!("CARGO_BIN_EXE_wsx"));
        let wsxd = wsx.with_file_name("wsxd");
        assert!(
            wsxd.is_file(),
            "missing adjacent wsxd: {}; build with cargo build -p wsx -p wsx-daemon first",
            wsxd.display()
        );
        // ^ Short: the daemon socket must stay below macOS SUN_LEN.
        let root = repository.join("target").join(format!(
            "launch-it-{}-{}",
            std::process::id(),
            NEXT_ROOT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        let config = root.join("home/Library/Application Support/wsx");
        let project = root.join("project");
        for dir in [&config, &project, &root.join("bin"), &root.join("t")] {
            fs::create_dir_all(dir).expect("create a fixture folder");
        }
        // ^ The daemon socket's folder must be the owner's alone.
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).expect("chmod the root");
        fs::write(
            config.join("config-v2.toml"),
            format!(
                "resume_agents_on_restore = false\n[[projects]]\nname = \"demo\"\npath = {:?}\n",
                project.to_str().expect("UTF-8 path")
            ),
        )
        .expect("write the wsx config");
        fs::write(
            project.join("wsx.config.yml"),
            format!(
                "tasks:\n  minFreeGb: 0\n  land: {{ auto: false }}\n  agent:\n    model: fake-model\n{}",
                extra.replace("{root}", root.to_str().expect("UTF-8 path"))
            ),
        )
        .expect("write the project config");
        let fake = root.join("bin/claude");
        fs::write(
            &fake,
            format!(
                "#!/bin/sh\nexec python3 {:?} \"$@\"\n",
                repository.join("scripts/fake-claude-stream.py")
            ),
        )
        .expect("write the fake claude");
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).expect("chmod the fake");
        let fixture = Self { root };
        fixture.git(&["init", "-q", "--template=", "-b", "main"]);
        fixture.git(&["add", "."]);
        fixture.git(&["commit", "-q", "-m", "start"]);
        // ^ A repo has no chat of its own: the project's first chat is its main chat, which hears
        // what no chat owns (docs/tasks.md "Chats").
        let made = fixture.wsx(&["chat", "new", "demo"]);
        assert!(made.status.success(), "{made:?}");
        fixture
    }

    pub fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        let path = format!(
            "{}:{}",
            self.root.join("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        command
            .current_dir(self.root.join("project"))
            .env("HOME", self.root.join("home"))
            .env("WSX_EXIT_WITH_PID", std::process::id().to_string())
            .env("XDG_STATE_HOME", self.root.join("state"))
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .env("TMPDIR", self.root.join("t"))
            .env("PATH", path)
            .env("SHELL", "/bin/sh")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com");
        // ^ A worker's broker or actor would route or refuse the commands.
        for (name, _) in std::env::vars_os() {
            if name.to_string_lossy().starts_with("WSX_") {
                command.env_remove(name);
            }
        }
        command
            .env(
                "WSX_DAEMON_BIN",
                Path::new(env!("CARGO_BIN_EXE_wsx")).with_file_name("wsxd"),
            )
            .env("WSX_SOCKET", self.root.join("d.sock"))
            // ^ A fixed lane width is first come, first served: the load of the Mac that runs the
            // tests must not hold a scenario check-run (docs/design/scheduler.md).
            .env("WSX_SCENARIO_SLOTS", "1");
        command
    }

    pub fn git(&self, args: &[&str]) -> String {
        let output = self
            .command(Path::new("git"))
            .args(args)
            .output()
            .expect("run git");
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    pub fn wsx(&self, args: &[&str]) -> Output {
        self.command(Path::new(env!("CARGO_BIN_EXE_wsx")))
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("run wsx {args:?}: {error}"))
    }

    pub fn json(&self, args: &[&str]) -> Value {
        let output = self.wsx(args);
        assert!(output.status.success(), "wsx {args:?}: {output:?}");
        serde_json::from_slice(&output.stdout).expect("wsx JSON")
    }

    /// The fake's trace lines (it writes beside the task copies).
    pub fn traces(&self) -> Vec<Value> {
        fs::read_to_string(self.root.join("fake-claude.trace"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    pub fn log(&self, task: &Value) -> String {
        task["log"]
            .as_str()
            .and_then(|path| fs::read_to_string(path).ok())
            .unwrap_or_default()
    }

    /// The task's log as JSON entries (docs/tasks.md "Store": `log.jsonl`).
    pub fn entries(&self, task: &Value) -> Vec<Value> {
        self.log(task)
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect()
    }

    /// `wsx task new <prompt>`: the new task's id.
    /// The raw log entries of chat `chat`, of project `project` (none: the fixture's own);
    /// none while the chat does not exist yet.
    pub fn chat_entries(&self, project: Option<&str>, chat: &str) -> Vec<Value> {
        let mut args = vec!["chat", "read", "--chat", chat, "--json"];
        if let Some(project) = project {
            args.extend(["-p", project]);
        }
        serde_json::from_slice::<Value>(&self.wsx(&args).stdout)
            .ok()
            .and_then(|read| read["entries"].as_array().cloned())
            .unwrap_or_default()
    }

    pub fn new_task(&self, prompt: &str) -> String {
        self.json(&["task", "new", prompt, "--json"])["id"]
            .as_u64()
            .expect("task id")
            .to_string()
    }

    /// Wait for task `id` to end its turn: `ready` or `failed`.
    pub fn settled(&self, id: &str) -> Value {
        self.wait_task(id, "the task settles", |task| {
            matches!(task["state"].as_str(), Some("ready" | "failed")).then(|| task.clone())
        })
    }

    /// Run wsx, expect a refusal and return its stderr.
    pub fn refusal(&self, args: &[&str]) -> String {
        let output = self.wsx(args);
        assert!(!output.status.success(), "{args:?}: {output:?}");
        String::from_utf8_lossy(&output.stderr).to_string()
    }

    /// Poll `test` on task 1 for up to 30 s; on a timeout fail with what the task host logged.
    pub fn wait<T>(&self, label: &str, test: impl FnMut(&Value) -> Option<T>) -> T {
        self.wait_task("1", label, test)
    }

    pub fn wait_task<T>(
        &self,
        id: &str,
        label: &str,
        mut test: impl FnMut(&Value) -> Option<T>,
    ) -> T {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            let task = self.json(&["task", "show", id, "--json"]);
            if let Some(value) = test(&task) {
                return value;
            }
            assert!(
                Instant::now() < deadline,
                "{label} timeout\ntask: {task}\nlog.jsonl:\n{}",
                self.log(&task)
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Poll `test` for up to 40 s.
pub fn until<T>(label: &str, mut test: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(40);
    loop {
        if let Some(value) = test() {
            return value;
        }
        assert!(Instant::now() < deadline, "{label} timeout");
        std::thread::sleep(Duration::from_millis(100));
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.wsx(&["daemon", "stop", "--force"]);
        let _ = fs::remove_dir_all(&self.root);
    }
}
