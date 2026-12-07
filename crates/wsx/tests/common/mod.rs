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
#[cfg(target_os = "macos")]
use std::{
    io::{Read, Write},
    os::{fd::FromRawFd, unix::process::CommandExt},
    process::{Child, Stdio},
    sync::{Arc, Mutex},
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

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.wsx(&["daemon", "stop", "--force"]);
        let _ = fs::remove_dir_all(&self.root);
    }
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
            e["kind"] == "reply" && e["to"].as_array().is_some_and(|to| to.contains(&id.into()))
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

#[cfg(target_os = "macos")]
/// A program on a PTY, its output kept as bytes: a screen is repainted by changed cells only, so a
/// test waits for text that a key makes the program draw, after `mark`.
pub struct Pty {
    master: std::fs::File,
    child: Child,
    out: Arc<Mutex<Vec<u8>>>,
}

#[cfg(target_os = "macos")]
impl Pty {
    pub fn start(mut command: Command) -> Self {
        let mut size = libc::winsize {
            ws_row: 30,
            ws_col: 100,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let (mut master, mut slave) = (0, 0);
        // SAFETY: openpty fills the two descriptors; they are wrapped once, below.
        let opened = unsafe {
            libc::openpty(
                &mut master,
                &mut slave,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut size,
            )
        };
        assert_eq!(opened, 0, "openpty failed");
        // SAFETY: both descriptors are open and owned here.
        let (master, slave) = unsafe {
            (
                std::fs::File::from_raw_fd(master),
                std::fs::File::from_raw_fd(slave),
            )
        };
        command
            .env("TERM", "xterm-256color")
            .stdin(Stdio::from(slave.try_clone().expect("dup the slave")))
            .stdout(Stdio::from(slave.try_clone().expect("dup the slave")))
            .stderr(Stdio::from(slave));
        // SAFETY: only async-signal-safe calls run between fork and exec.
        unsafe {
            command.pre_exec(|| {
                libc::setsid();
                libc::ioctl(0, libc::TIOCSCTTY as _, 0);
                Ok(())
            });
        }
        let child = command.spawn().expect("start the program on a PTY");
        let out = Arc::new(Mutex::new(Vec::new()));
        let (mut reader, kept) = (master.try_clone().expect("dup the master"), out.clone());
        std::thread::spawn(move || {
            let mut chunk = [0u8; 8192];
            while let Ok(read @ 1..) = reader.read(&mut chunk) {
                kept.lock().unwrap().extend_from_slice(&chunk[..read]);
            }
        });
        Self { master, child, out }
    }

    /// Where the output ends now.
    pub fn mark(&self) -> usize {
        self.out.lock().unwrap().len()
    }

    pub fn send(&mut self, keys: &str) {
        self.master.write_all(keys.as_bytes()).expect("send keys");
    }

    /// The output after `from` once it holds `text`; the test fails with what came instead.
    pub fn wait(&self, from: usize, text: &str) -> String {
        let deadline = Instant::now() + Duration::from_secs(40);
        loop {
            let seen = String::from_utf8_lossy(&self.out.lock().unwrap()[from..]).into_owned();
            if seen.contains(text) {
                return seen;
            }
            assert!(Instant::now() < deadline, "no {text:?} in {seen:?}");
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// Whether the program ended by itself in time, after `q`.
    pub fn ended(&mut self) -> bool {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if self
                .child
                .try_wait()
                .expect("wait for the program")
                .is_some()
            {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let _ = self.child.kill();
        false
    }

    /// How long after `from` the first frame ended (a synchronized update closed), if one did
    /// within `within`.
    pub fn next_frame(&self, from: usize, within: Duration) -> Option<Duration> {
        const END: &[u8] = b"\x1b[?2026l";
        let started = Instant::now();
        while started.elapsed() < within {
            if self.out.lock().unwrap()[from..]
                .windows(END.len())
                .any(|bytes| bytes == END)
            {
                return Some(started.elapsed());
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        None
    }

    /// The output after `from`, as text.
    pub fn since(&self, from: usize) -> String {
        String::from_utf8_lossy(&self.out.lock().unwrap()[from..]).into_owned()
    }
}

#[cfg(target_os = "macos")]
impl Drop for Pty {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}
