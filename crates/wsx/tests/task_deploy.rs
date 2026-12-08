//! A failed deploy keeps the end of its output, and `wsx project deployed` shows it once its
//! detached run ends (docs/tasks.md "Deploy and release"); `wsx project push` moves origin's
//! default branch only as asked, and the lead's waiting requests replace one another and
//! run one at a time (docs/tasks.md "Push"). Drives the public CLI on an isolated
//! HOME and state, with a local bare repository as origin; neither needs wsxd.

use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    time::{Duration, Instant},
};

struct Fixture {
    root: PathBuf,
}

impl Fixture {
    fn new(deploy_command: &str) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../..")
            .canonicalize()
            .expect("resolve the repository root")
            .join("target")
            .join(format!("deploy-it-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        // ^ dirs::config_dir(): macOS ignores XDG_CONFIG_HOME, Linux uses it.
        let config = if cfg!(target_os = "macos") {
            root.join("home/Library/Application Support/wsx")
        } else {
            root.join("config/wsx")
        };
        let project = root.join("project");
        fs::create_dir_all(&config).expect("create the config folder");
        fs::create_dir_all(&project).expect("create the project");
        fs::write(
            config.join("config.toml"),
            format!(
                "[[projects]]\nname = \"demo\"\npath = {:?}\n",
                project.to_str().expect("UTF-8 path")
            ),
        )
        .expect("write the wsx config");
        fs::write(
            project.join("wsx.config.yml"),
            format!("tasks:\n  deploy:\n    command: {deploy_command:?}\n    approve: true\n"),
        )
        .expect("write the project config");
        let fixture = Self { root };
        fixture.git(&["init", "-q", "--template=", "-b", "main"]);
        fixture.git(&["add", "."]);
        fixture.git(&["commit", "-q", "-m", "deploy config"]);
        fixture
    }

    fn command(&self, program: &Path) -> Command {
        let mut command = Command::new(program);
        command
            .current_dir(self.root.join("project"))
            .env("HOME", self.root.join("home"))
            .env("WSX_EXIT_WITH_PID", std::process::id().to_string())
            .env("XDG_STATE_HOME", self.root.join("state"))
            .env("XDG_CONFIG_HOME", self.root.join("config"))
            .env("XDG_CACHE_HOME", self.root.join("cache"))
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
    }

    fn git(&self, args: &[&str]) -> String {
        let output = self
            .command(Path::new("git"))
            .args(args)
            .output()
            .expect("run git");
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    /// `wsx` as the lead runs it: a push or a force push asks the owner.
    fn manager(&self, args: &[&str]) -> Output {
        self.command(Path::new(env!("CARGO_BIN_EXE_wsx")))
            .env("WSX_TASK_ACTOR", "chat:demo")
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("run wsx {args:?}: {error}"))
    }

    /// Make a commit on top of `parent` with one file, without moving any branch.
    fn commit_on(&self, parent: &str, file: &str) -> String {
        self.git(&["checkout", "-q", "--detach", parent]);
        fs::write(self.root.join("project").join(file), file).expect("write the file");
        self.git(&["add", file]);
        self.git(&["commit", "-q", "-m", file]);
        let commit = self.git(&["rev-parse", "HEAD"]);
        self.git(&["checkout", "-q", "main"]);
        commit
    }

    fn wsx(&self, args: &[&str]) -> Output {
        self.command(Path::new(env!("CARGO_BIN_EXE_wsx")))
            .args(args)
            .output()
            .unwrap_or_else(|error| panic!("run wsx {args:?}: {error}"))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

impl Fixture {
    /// Start a deploy by hand (as `env` says, in the caller's environment) and wait until
    /// its detached run records one failure; returns the tip it deployed and `wsx project deployed`.
    fn failed_deploy(&self, env: &[(&str, &str)]) -> (String, Value) {
        let tip = self.git(&["rev-parse", "main"]);
        // ^ A deploy by hand answers that it started; its detached run records the result.
        let mut command = self.command(Path::new(env!("CARGO_BIN_EXE_wsx")));
        command.envs(env.iter().copied());
        let deploy = command
            .args(["project", "deploy", "-p", "demo", "--json"])
            .output()
            .expect("run wsx project deploy");
        assert!(deploy.status.success(), "{deploy:?}");
        let started: Value = serde_json::from_slice(&deploy.stdout).expect("deploy JSON");
        assert_eq!(started["started"], true, "{started}");
        assert_eq!(started["commit"], tip.as_str(), "{started}");

        let deadline = Instant::now() + Duration::from_secs(30);
        let status = loop {
            let deployed = self.wsx(&["project", "deployed", "-p", "demo", "--json"]);
            assert!(deployed.status.success(), "{deployed:?}");
            let status: Value = serde_json::from_slice(&deployed.stdout).expect("deployed JSON");
            if status["deploy"]["failed_since"] == 1 {
                break status;
            }
            assert!(
                Instant::now() < deadline,
                "the deploy was not recorded: {status}"
            );
            std::thread::sleep(Duration::from_millis(100));
        };
        (tip, status)
    }
}

/// A run copy goes after its run, also a failed one: what a failed run left in the copy's
/// `.work` (a scenario's diagnostics) is kept in the main checkout's, and the output names it.
/// A run copy gets none of the main checkout's `.work`; a good run keeps nothing.
#[test]
fn a_failed_deploy_keeps_what_its_run_left_in_work() {
    // ^ A failing run first leaves what an earlier run of the same copy name (a reused process
    // id) would have: a folder in the main checkout's `.work` under that name.
    let fixture = Fixture::new(
        "mkdir -p .work/run && ls .work >.work/run/had && echo why >.work/run/diag && \
         { test -e good || { mkdir -p ../project/.work/${PWD##*/}/earlier; exit 1; }; }",
    );
    let project = fixture.root.join("project");
    fs::write(project.join(".gitignore"), ".work/\n").expect("ignore the scratch folder");
    fixture.git(&["add", ".gitignore"]);
    fixture.git(&["commit", "-q", "-m", "ignore .work"]);
    fs::create_dir_all(project.join(".work")).expect("the main checkout's scratch");
    fs::write(project.join(".work/mine"), "mine\n").expect("write the owner's file");
    let kept = || -> Vec<PathBuf> {
        fs::read_dir(project.join(".work"))
            .expect("list .work")
            .map(|entry| entry.expect("an entry").path())
            .filter(|path| path.is_dir())
            .collect()
    };

    let (_, status) = fixture.failed_deploy(&[]);
    let mut found = kept();
    found.sort();
    assert_eq!(found.len(), 2, "{found:?} {status}");
    let name = found[0].file_name().expect("a name").to_string_lossy();
    assert!(name.starts_with("project-deploy-"), "{name}");
    assert!(!fixture.root.join(&*name).exists(), "the run copy stayed");
    assert!(
        found[0].join("earlier").is_dir() && !found[0].join("run").exists(),
        "the earlier run's folder changed"
    );
    assert_eq!(
        fs::read_to_string(found[1].join("run/diag")).expect("the run's file"),
        "why\n"
    );
    assert_eq!(
        fs::read_to_string(found[1].join("run/had")).expect("the run's listing"),
        "run\n",
        "the run copy got the main checkout's scratch"
    );
    let output = status["deploy"]["failed"]["output"]
        .as_str()
        .expect("the failure's output");
    let named = fs::canonicalize(&found[1]).expect("the kept folder");
    assert!(
        output.ends_with(&format!("is kept at {}", named.display())),
        "{output}"
    );

    fs::write(project.join("good"), "").expect("write the file");
    fixture.git(&["add", "good"]);
    fixture.git(&["commit", "-q", "-m", "good"]);
    let deployed = fixture.wsx(&[
        "project", "deploy", "-p", "demo", "--commit", "main", "--json",
    ]);
    assert!(deployed.status.success(), "{deployed:?}");
    let succeeded = || {
        let status = fixture.wsx(&["project", "deployed", "-p", "demo", "--json"]);
        let status: Value = serde_json::from_slice(&status.stdout).expect("deployed JSON");
        status["deploy"]["commit"] == fixture.git(&["rev-parse", "main"]).as_str()
    };
    let deadline = Instant::now() + Duration::from_secs(60);
    while !succeeded() {
        assert!(Instant::now() < deadline, "the good deploy did not record");
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut after = kept();
    after.sort();
    assert_eq!(after, found, "a good deploy kept its scratch");
    assert!(project.join(".work/mine").is_file());
}

#[test]
fn a_failed_deploy_shows_the_end_of_its_output() {
    let fixture = Fixture::new("seq 1 60; echo deploy broke here >&2; exit 3");
    let (tip, status) = fixture.failed_deploy(&[]);
    let deploy = &status["deploy"];
    assert_eq!(deploy["failed"]["commit"], tip.as_str(), "{status}");
    assert_eq!(deploy["failed"]["exit"], 3, "{status}");
    // ^ The last 40 lines: stdout's end, then stderr.
    let expected: Vec<String> = (22..=60)
        .map(|n| n.to_string())
        .chain(["deploy broke here".to_string()])
        .collect();
    assert_eq!(
        deploy["failed"]["output"]
            .as_str()
            .map(|text| text.lines().map(str::to_string).collect::<Vec<_>>()),
        Some(expected),
        "{status}"
    );
    // ^ The temporary copy is gone; only the main checkout stays.
    assert_eq!(
        fixture
            .git(&["worktree", "list", "--porcelain"])
            .matches("worktree ")
            .count(),
        1
    );
}

/// A deploy's tests act as the owner: the caller's `WSX_*` variables (a chat's
/// `WSX_TASK_ACTOR`) stay out;
/// only `WSX_DEPLOY_COMMIT` is set (as for a check, docs/tasks.md "Deploy and release").
#[test]
fn a_deploy_command_gets_no_wsx_variable_from_its_caller() {
    let fixture = Fixture::new("env | grep '^WSX_'; exit 3");
    let (tip, status) = fixture.failed_deploy(&[("WSX_PROBE", "1")]);
    assert_eq!(
        status["deploy"]["failed"]["output"].as_str().map(str::trim),
        Some(format!("WSX_DEPLOY_COMMIT={tip}").as_str()),
        "{status}"
    );
}

#[test]
fn a_push_moves_origin_only_as_asked() {
    let fixture = Fixture::new("true");
    let origin = fixture.root.join("origin.git");
    let origin = origin.to_str().expect("UTF-8 path");
    fixture.git(&["init", "-q", "--bare", "--template=", "-b", "main", origin]);
    fixture.git(&["remote", "add", "origin", origin]);
    fixture.git(&["push", "-q", "origin", "main"]);
    let first = fixture.git(&["rev-parse", "main"]);
    let origin_tip = || fixture.git(&["--git-dir", origin, "rev-parse", "main"]);
    let answer = |output: &Output| -> Value {
        assert!(output.status.success(), "{output:?}");
        serde_json::from_slice(&output.stdout).expect("push JSON")
    };
    let refused = |args: &[&str], words: &str| {
        let output = fixture.wsx(args);
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && stderr.contains(words),
            "{args:?}: {output:?}"
        );
        assert!(
            stderr.to_lowercase().contains("nothing was pushed"),
            "{stderr}"
        );
    };

    // ^ The owner's push of a new commit is a fast-forward of origin.
    fs::write(fixture.root.join("project/a.txt"), "a\n").expect("write a.txt");
    fixture.git(&["add", "a.txt"]);
    fixture.git(&["commit", "-q", "-m", "a"]);
    let tip = fixture.git(&["rev-parse", "main"]);
    let pushed = answer(&fixture.wsx(&["project", "push", "-p", "demo", "--json"]));
    assert_eq!(pushed["commit"], tip.as_str(), "{pushed}");
    assert_eq!(pushed["forced"], false, "{pushed}");
    assert_eq!(origin_tip(), tip);

    // ^ A squash: one commit with main's tree and no parent. Without --force it refuses.
    let squash = fixture.git(&["commit-tree", "main^{tree}", "-m", "squash"]);
    let rewrite = ["project", "push", "-p", "demo", "--commit", &squash];
    refused(&rewrite, "a rewrite needs --force");
    // ^ A lease on a tip origin no longer has: the owner approved another state.
    let stale_lease = format!("--lease={first}");
    refused(
        &[&rewrite[..], &["--force", &stale_lease]].concat(),
        "since the push was asked",
    );
    assert_eq!(origin_tip(), tip);
    assert_eq!(fixture.git(&["rev-parse", "main"]), tip);

    // ^ The owner's uncommitted change to a file the move rewrites refuses it, before origin.
    fs::write(fixture.root.join("project/a.txt"), "mine\n").expect("edit a.txt");
    let other = fixture.git(&["commit-tree", &format!("{first}^{{tree}}"), "-m", "other"]);
    refused(
        &[
            "project", "push", "-p", "demo", "--commit", &other, "--force",
        ],
        "uncommitted changes in a.txt",
    );
    assert_eq!(origin_tip(), tip);
    fixture.git(&["checkout", "-q", "--", "a.txt"]);

    // ^ With the lease seen, both origin's and the local main are rewritten; the working tree
    // stays (git reset --keep).
    let lease = format!("--lease={tip}");
    let forced = answer(&fixture.wsx(&[&rewrite[..], &["--force", &lease, "--json"]].concat()));
    assert_eq!(forced["forced"], true, "{forced}");
    let message = forced["message"].as_str().unwrap_or_default();
    assert!(
        message.contains(&format!("forced over {}", &tip[..12])),
        "{forced}"
    );
    assert_eq!(origin_tip(), squash);
    assert_eq!(fixture.git(&["rev-parse", "main"]), squash);
    assert_eq!(fixture.git(&["status", "--porcelain"]), "");
}

fn approvals_file(dir: &Path) -> Option<PathBuf> {
    for entry in fs::read_dir(dir).ok()?.flatten() {
        let path = entry.path();
        if path
            .file_name()
            .is_some_and(|name| name == "approvals.jsonl")
        {
            return Some(path);
        }
        if path.is_dir() {
            if let Some(found) = approvals_file(&path) {
                return Some(found);
            }
        }
    }
    None
}

fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

#[test]
fn waiting_pushes_replace_one_another_and_run_one_at_a_time() {
    let fixture = Fixture::new("true");
    let origin = fixture.root.join("origin.git");
    let origin = origin.to_str().expect("UTF-8 path");
    fixture.git(&["init", "-q", "--bare", "--template=", "-b", "main", origin]);
    fixture.git(&["remote", "add", "origin", origin]);
    fixture.git(&["push", "-q", "origin", "main"]);
    let base = fixture.git(&["rev-parse", "main"]);
    let origin_tip = || fixture.git(&["--git-dir", origin, "rev-parse", "main"]);
    // ^ Commits that exist in the repository only: main stays at `base` until a push moves it.
    let older = fixture.commit_on(&base, "older.txt");
    let newer = fixture.commit_on(&older, "newer.txt");
    let other = fixture.commit_on(&base, "other.txt");
    let ask = |commit: &str, force: bool| {
        let mut args = vec![
            "project", "push", "-p", "demo", "--commit", commit, "--json",
        ];
        if force {
            args.push("--force");
        }
        fixture.manager(&args)
    };
    let id_of = |output: &Output| -> String {
        assert!(output.status.success(), "{}", text(output));
        let answer: Value = serde_json::from_slice(&output.stdout).expect("request JSON");
        answer["approval"]
            .as_str()
            .expect("approval id")
            .to_string()
    };

    // ^ The newer request contains the older one: the older is dropped, and approving it
    // answers so and runs nothing.
    let first = id_of(&ask(&older, false));
    // ^ Landed tasks: #7 and #8 landed on `older` and `newer`; #3 landed on `base`, which
    // origin has. Commits carry no task ids: the request matches the tasks' `Landed` entries.
    let project_dir = approvals_file(&fixture.root.join("state"))
        .and_then(|file| file.parent().map(Path::to_path_buf))
        .expect("the project folder");
    for (id, commit) in [(3, &base), (7, &older), (8, &newer)] {
        let dir = project_dir.join(id.to_string());
        fs::create_dir_all(&dir).expect("task folder");
        let record = serde_json::json!({
            "id": id, "project": "demo", "project_id": project_dir.file_name().unwrap().to_str(),
            "project_path": fixture.root.join("project"), "default_branch": "main", "base": base,
            "branch": format!("wsx/t{id}"), "working_copy": fixture.root.join("none"),
            "pane_id": null, "adapter": "claude", "model": "m", "checks": [],
            "agent_session": null, "state": "landed", "revision": 1,
            "created_unix_ms": 1, "updated_unix_ms": 1
        });
        fs::write(dir.join("task.json"), record.to_string()).expect("task.json");
        let landed = serde_json::json!({ "unix_ms": 2, "kind": "landed", "commit": commit });
        fs::write(dir.join("log.jsonl"), format!("{landed}\n")).expect("log.jsonl");
    }
    let second = id_of(&ask(&newer, false));
    let pending = |action: &str| -> Vec<Value> {
        let output = fixture.wsx(&["chat", "ledger", "-p", "demo", "--json"]);
        let ledger: Value = serde_json::from_slice(&output.stdout).expect("ledger JSON");
        ledger["approvals"]
            .as_array()
            .expect("approvals")
            .iter()
            .filter(|row| row["action"] == action)
            .cloned()
            .collect()
    };
    // ^ The owner sees the newest request only, and it says what it brings: the tasks landed
    // since origin's tip and the commits (`older`, `newer`).
    let waiting = pending("push");
    assert_eq!(waiting.len(), 1, "{waiting:?}");
    assert_eq!(waiting[0]["id"], second.as_str(), "{waiting:?}");
    assert_eq!(
        waiting[0]["tasks"],
        serde_json::json!([7, 8]),
        "{waiting:?}"
    );
    assert_eq!(waiting[0]["commits"], 2, "{waiting:?}");
    assert_eq!(
        waiting[0]["label"], "Approve push #7 #8 (2 commits)",
        "{waiting:?}"
    );
    let replaced = fixture.wsx(&["chat", "approve", &first, "-p", "demo", "--json"]);
    assert!(!replaced.status.success(), "{}", text(&replaced));
    assert!(
        text(&replaced).contains(&format!("replaced by {second}; nothing ran")),
        "{}",
        text(&replaced)
    );
    assert_eq!(origin_tip(), base);

    // ^ A request that does not contain the waiting one stays beside it; with no landed task
    // it names the commit.
    let third = id_of(&ask(&other, false));
    let waiting = pending("push");
    assert_eq!(
        waiting
            .iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [second.as_str(), third.as_str()],
        "{waiting:?}"
    );
    assert_eq!(
        waiting[1]["label"],
        format!("Approve push {} (1 commit)", &other[..12]),
        "{waiting:?}"
    );
    assert_eq!(origin_tip(), base);

    // ^ A deploy or release follows the same rule: the newer commit replaces the older, a
    // commit on another line stays.
    let deploy = |commit: &str| {
        id_of(&fixture.manager(&[
            "project", "deploy", "-p", "demo", "--commit", commit, "--json",
        ]))
    };
    let (d_old, d_new, d_other) = (deploy(&older), deploy(&newer), deploy(&other));
    let waiting = pending("deploy");
    assert_eq!(
        waiting
            .iter()
            .map(|row| row["id"].as_str().unwrap())
            .collect::<Vec<_>>(),
        [d_new.as_str(), d_other.as_str()],
        "{d_old} {waiting:?}"
    );

    // ^ Two requests that both wait, as an older wsx left them, run one at a time. A receive
    // hook that takes a second makes the overlap certain without the lock.
    let hook = Path::new(origin).join("hooks/pre-receive");
    fs::create_dir_all(hook.parent().unwrap()).expect("hooks folder");
    fs::write(&hook, "#!/bin/sh\nsleep 1\n").expect("write the hook");
    fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).expect("chmod");
    let file = approvals_file(&fixture.root.join("state")).expect("approvals.jsonl");
    let line = |id: &str, commit: &str| {
        format!(
            "{{\"kind\":\"request\",\"id\":\"{id}\",\"action\":\"push\",\"commit\":\"{commit}\",\"unix_ms\":1}}\n"
        )
    };
    fixture.git(&["--git-dir", origin, "update-ref", "refs/heads/main", &base]);
    let mut lines = fs::read_to_string(&file).expect("read approvals");
    lines += &line("a90", &older);
    lines += &line("a91", &newer);
    fs::write(&file, lines).expect("write approvals");
    let run = |id: &str| {
        fixture
            .command(Path::new(env!("CARGO_BIN_EXE_wsx")))
            .args(["chat", "approve", id, "-p", "demo", "--json"])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn approve")
    };
    let (one, two) = (run("a90"), run("a91"));
    let (one, two) = (
        one.wait_with_output().unwrap(),
        two.wait_with_output().unwrap(),
    );
    for output in [&one, &two] {
        assert!(
            !text(output).contains("cannot lock ref"),
            "{}",
            text(output)
        );
    }
    assert_eq!(origin_tip(), newer, "{}{}", text(&one), text(&two));
}

/// A deploy command's list: `wsx task touched-scenarios` prints `name<TAB>command` for each
/// scenario with paths that the change since `--since` touches, nothing for a change no scenario
/// reads, and every scenario with paths when the commit is missing or git does not know it
/// (docs/tasks.md "Deploy and release").
#[test]
fn touched_scenarios_lists_what_the_change_since_a_commit_touches() {
    let fixture = Fixture::new("true");
    let project = fixture.root.join("project");
    fs::write(
        project.join("wsx.config.yml"),
        "tasks:\n  scenarios:\n    ui: echo ui\n    api: echo api\n    named: echo named\n  \
         scenarioPaths:\n    ui: [web]\n    api: [server]\n  scenarioFree: [docs]\n",
    )
    .expect("write the scenarios");
    fixture.git(&["commit", "-q", "-am", "scenarios"]);
    let listed = |since: Option<&str>| -> Vec<String> {
        let mut args = vec!["task", "touched-scenarios"];
        if let Some(since) = since {
            args.extend(["--since", since]);
        }
        let output = fixture.wsx(&args);
        assert!(output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .map(str::to_string)
            .collect()
    };
    let start = fixture.git(&["rev-parse", "HEAD"]);
    for (folder, file) in [("web", "web/page.js"), ("docs", "docs/notes.md")] {
        fs::create_dir_all(project.join(folder)).expect("create the folder");
        fs::write(project.join(file), "x").expect("write the file");
        fixture.git(&["add", file]);
        fixture.git(&["commit", "-q", "-m", file]);
    }
    let docs_only = fixture.git(&["rev-parse", "HEAD~1"]);
    assert_eq!(listed(Some(&start)), ["ui\techo ui"]);
    assert!(listed(Some(&docs_only)).is_empty());
    let every = ["api\techo api", "ui\techo ui"];
    assert_eq!(listed(None), every);
    assert_eq!(
        listed(Some("0123456789abcdef0123456789abcdef01234567")),
        every
    );
}
