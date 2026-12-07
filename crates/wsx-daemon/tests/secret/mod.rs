//! An isolated wsx for the secret store's tests: its own HOME, state and socket, the built
//! `wsx` beside `wsxd`, the fake Claude (`scripts/fake-claude-stream.py`) and a throwaway
//! keychain (`security create-keychain`) that `WSX_SECRET_KEYCHAIN` names.
#![allow(dead_code)]

use serde_json::Value;
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicUsize, Ordering},
    time::{Duration, Instant},
};

static NEXT: AtomicUsize = AtomicUsize::new(0);
const KEYCHAIN_PASSWORD: &str = "wsx-test";

pub struct Fixture {
    pub root: PathBuf,
    pub keychain: PathBuf,
}

pub fn wsx_binary() -> PathBuf {
    let wsx = Path::new(env!("CARGO_BIN_EXE_wsxd")).with_file_name("wsx");
    assert!(
        wsx.is_file(),
        "missing {}: build with cargo build -p wsx -p wsx-daemon first",
        wsx.display()
    );
    wsx
}

impl Fixture {
    /// Projects `demo` and `other`; `demo_config`: `demo`'s `wsx.config.yml` after its
    /// `tasks:` agent lines, `{root}` the fixture's folder.
    pub fn new(demo_config: &str) -> Self {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .expect("the repository");
        // ^ Short: the socket path stays below macOS SUN_LEN.
        let root = repository.join("target").join(format!(
            "sx-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&root);
        let config = root.join("home/Library/Application Support/wsx");
        for dir in [&config, &root.join("bin"), &root.join("t")] {
            fs::create_dir_all(dir).expect("a fixture folder");
        }
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).expect("chmod the root");
        let mut projects = String::from("resume_agents_on_restore = false\n");
        for name in ["demo", "other"] {
            let path = root.join(name);
            fs::create_dir_all(&path).expect("a project");
            projects += &format!(
                "[[projects]]\nname = \"{name}\"\npath = {:?}\n",
                path.to_str().expect("UTF-8")
            );
            let extra = if name == "demo" { demo_config } else { "" };
            fs::write(
                path.join("wsx.config.yml"),
                format!(
                    "tasks:\n  minFreeGb: 0\n  land: {{ auto: false }}\n  agent:\n    model: fake-model\n{}",
                    extra.replace("{root}", root.to_str().expect("UTF-8"))
                ),
            )
            .expect("a project config");
        }
        fs::write(config.join("config-v2.toml"), projects).expect("the wsx config");
        std::os::unix::fs::symlink(
            repository.join("scripts/fake-claude-stream.py"),
            root.join("bin/claude"),
        )
        .expect("link the fake claude");
        let keychain = root.join("t/secrets.keychain-db");
        let fixture = Self { root, keychain };
        for args in [
            &["create-keychain", "-p", KEYCHAIN_PASSWORD][..],
            &["unlock-keychain", "-p", KEYCHAIN_PASSWORD],
            &["set-keychain-settings"],
        ] {
            let ran = fixture
                .command(Path::new("/usr/bin/security"))
                .args(args)
                .arg(&fixture.keychain)
                .output()
                .expect("run security");
            assert!(ran.status.success(), "security {args:?}: {ran:?}");
        }
        for name in ["demo", "other"] {
            let git = |args: &[&str]| {
                let ran = fixture
                    .command(Path::new("git"))
                    .current_dir(fixture.root.join(name))
                    .args(args)
                    .output()
                    .expect("run git");
                assert!(ran.status.success(), "git {args:?}: {ran:?}");
            };
            git(&["init", "-q", "--template=", "-b", "main"]);
            git(&["add", "."]);
            git(&["commit", "-q", "-m", "start"]);
        }
        fixture
    }

    pub fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(self.root.join("demo"))
            .env("HOME", self.root.join("home"))
            .env("XDG_STATE_HOME", self.root.join("state"))
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_CACHE_HOME", self.root.join("cache"))
            .env("TMPDIR", self.root.join("t"))
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    self.root.join("bin").display(),
                    std::env::var("PATH").unwrap_or_default()
                ),
            )
            .env("SHELL", "/bin/sh")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com");
        for (name, _) in std::env::vars_os() {
            let name = name.to_string_lossy().into_owned();
            if name.starts_with("WSX_")
                || ["CLAUDE_CONFIG_DIR", "PI_CODING_AGENT_DIR"].contains(&name.as_str())
            {
                command.env_remove(name);
            }
        }
        command
            .env("WSX_EXIT_WITH_PID", std::process::id().to_string())
            .env("WSX_DAEMON_BIN", env!("CARGO_BIN_EXE_wsxd"))
            .env("WSX_SOCKET", self.socket())
            .env("WSX_SECRET_KEYCHAIN", &self.keychain)
            .env("WSX_SCENARIO_SLOTS", "1");
        command
    }

    pub fn socket(&self) -> PathBuf {
        self.root.join("d.sock")
    }

    pub fn wsx(&self, args: &[&str]) -> Output {
        self.command(&wsx_binary())
            .args(args)
            .stdin(Stdio::null())
            .output()
            .unwrap_or_else(|error| panic!("run wsx {args:?}: {error}"))
    }

    /// `wsx <args>` with `input` on stdin.
    pub fn wsx_in(&self, args: &[&str], input: &str) -> Output {
        use std::io::Write;
        let mut child = self
            .command(&wsx_binary())
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("run wsx");
        child
            .stdin
            .take()
            .expect("piped")
            .write_all(input.as_bytes())
            .expect("write stdin");
        child.wait_with_output().expect("wsx ends")
    }

    pub fn ok(&self, args: &[&str]) -> String {
        let output = self.wsx(args);
        assert!(output.status.success(), "wsx {args:?}: {output:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    pub fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(args)).expect("wsx JSON")
    }

    /// Poll `test` for up to 60 s.
    pub fn wait<T>(&self, label: &str, mut test: impl FnMut() -> Option<T>) -> T {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            if let Some(value) = test() {
                return value;
            }
            assert!(Instant::now() < deadline, "{label}: timeout");
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// The hex SHA-1 `shasum` prints for `text`: a value's mark that is not the value.
    pub fn sum(&self, text: &str) -> String {
        use std::io::Write;
        let mut child = Command::new("/usr/bin/shasum")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("run shasum");
        child
            .stdin
            .take()
            .expect("piped")
            .write_all(text.as_bytes())
            .expect("write");
        let output = child.wait_with_output().expect("shasum ends");
        String::from_utf8_lossy(&output.stdout)
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string()
    }

    /// Every file under `dir` whose bytes hold `needle`.
    pub fn files_holding(&self, dir: &Path, needle: &[u8]) -> Vec<PathBuf> {
        let mut found = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(dir) = stack.pop() {
            let Ok(entries) = fs::read_dir(&dir) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                let Ok(kind) = entry.file_type() else {
                    continue;
                };
                if kind.is_dir() {
                    stack.push(path);
                } else if kind.is_file()
                    && fs::read(&path)
                        .is_ok_and(|bytes| bytes.windows(needle.len()).any(|w| w == needle))
                {
                    found.push(path);
                }
            }
        }
        found
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = self.wsx(&["daemon", "stop", "--force"]);
        let _ = self
            .command(Path::new("/usr/bin/security"))
            .arg("delete-keychain")
            .arg(&self.keychain)
            .output();
        let _ = fs::remove_dir_all(&self.root);
    }
}
