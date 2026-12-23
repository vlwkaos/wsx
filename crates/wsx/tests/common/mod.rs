//! The isolated HOME, state and wsxd of the task and chat integration tests, with the stream-json fake Claude (`scripts/fake-claude-stream.py`).

#![allow(dead_code)]

pub mod web;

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

/// Make `at` the committed script `tests/fixtures/<name>`. A link, never a file the test writes:
/// see [`Fixture::with_tasks_config`] on a new executable's first launch.
pub fn link_script(name: &str, at: &Path) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    std::os::unix::fs::symlink(script, at).unwrap_or_else(|error| panic!("link {name}: {error}"));
}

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
        // ^ Where wsx reads its config: macOS follows HOME, Linux XDG_CONFIG_HOME (set below).
        let config = if cfg!(target_os = "macos") {
            root.join("home/Library/Application Support/wsx")
        } else {
            root.join("config/wsx")
        };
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
        // ^ A symlink, not a script of its own: macOS checks a new executable file at its first
        // launch, one at a time for the whole Mac, so under load a fake written per test started
        // after the test's wait. Nor a hard link of the build per test: first launches of a new
        // binary through several links are checked once for each.
        std::os::unix::fs::symlink(
            repository.join("scripts/fake-claude-stream.py"),
            root.join("bin/claude"),
        )
        .expect("link the fake claude");
        let fixture = Self { root };
        fixture.git(&["init", "-q", "--template=", "-b", "main"]);
        fixture.git(&["add", "."]);
        fixture.git(&["commit", "-q", "-m", "start"]);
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
        // ^ A worker's broker or actor would route or refuse the commands; the runner's agent
        // folders would stand in for the fixture's own under HOME.
        for (name, _) in std::env::vars_os() {
            let name = name.to_string_lossy().into_owned();
            if name.starts_with("WSX_")
                || ["CLAUDE_CONFIG_DIR", "PI_CODING_AGENT_DIR"].contains(&name.as_str())
            {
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
            .env("WSX_SCENARIO_SLOTS", "1")
            // ^ A host looks at a low disk again every 30 s, which is as long as a test waits.
            .env("WSX_TEST_DISK_POLL_SECS", "1")
            // ^ A test's free disk: the MiB in this file stand for it once the file exists.
            .env("WSX_TEST_FREE_MB_FILE", self.root.join("free-mb"));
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
    /// Kill the `wsx` of the running deploy (its record's pid), as a crash would: the record it
    /// wrote stays. The record's path and content.
    pub fn kill_deploy(&self) -> (PathBuf, Value) {
        let record = fs::read_dir(self.root.join("state/wsx/tasks"))
            .expect("the store")
            .filter_map(|entry| entry.ok().map(|entry| entry.path().join("deploying.json")))
            .find(|record| record.exists())
            .expect("a running record");
        let left: Value = serde_json::from_slice(&fs::read(&record).expect("read the record"))
            .expect("the record's JSON");
        let pid = i32::try_from(left["pid"].as_u64().expect("a pid")).expect("a pid");
        // SAFETY: the pid of a deploy this test started.
        assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0, "{left}");
        (record, left)
    }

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

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.wsx(&["daemon", "stop", "--force"]);
        // ^ A web server's runner starts turns that outlive it (they finish across a restart);
        // a test's end stops every process that runs from its folder.
        let root = self.root.to_string_lossy().into_owned().into_bytes();
        wsx_core::process::stop_found(
            |argv, _| {
                argv.iter()
                    .any(|arg| arg.windows(root.len()).any(|w| w == root.as_slice()))
            },
            std::time::Duration::from_secs(1),
        );
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// The owner's own workflow steps (name, prompt) in the fixture's config.
pub fn owner_steps(fixture: &Fixture, steps: &[(&str, &str)]) {
    let dir = fixture.root.join("config/wsx");
    fs::create_dir_all(&dir).expect("owner config folder");
    let mut text = String::from("tasks:\n  workflow:\n    steps:\n");
    for (name, prompt) in steps {
        text.push_str(&format!("      - name: {name}\n        prompt: {prompt}\n"));
    }
    fs::write(dir.join("wsx.config.yml"), text).expect("write the owner config");
}

/// The reply of chat `chat` to the owner's message `text`.
pub fn chat_runs_in(fixture: &Fixture, chat: &str, text: &str) -> String {
    let id = fixture.json(&["chat", "say", "--to", chat, text, "--json"])["id"]
        .as_u64()
        .expect("message id");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let log = fixture.json(&["chat", "read", "--chat", chat, "--json"])["entries"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if let Some(reply) = log.iter().find(|e| {
            e["kind"] == "reply"
                && e["answers"]
                    .as_array()
                    .is_some_and(|to| to.contains(&id.into()))
        }) {
            return reply["text"].as_str().unwrap_or_default().to_string();
        }
        assert!(Instant::now() < deadline, "no reply to {text}: {log:?}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The line of `ran` that reports `command`.
pub fn ran<'a>(reply: &'a str, command: &str) -> &'a str {
    reply
        .lines()
        .find(|line| line.contains(&format!("ran: {command}")))
        .unwrap_or_else(|| panic!("no run of {command}: {reply}"))
}
