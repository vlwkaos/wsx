//! A session wsx launches for its own program ends with it: wsxd removes the session and its
//! panes when the program exits, and a cold start never brings it back. The owner's own sessions
//! keep the exited-and-restartable rule. ref: docs/daemon-state-store.md "Sessions that end with
//! their program"
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

use wsx_core::runtime::{Client, Request, Response, Snapshot, WorktreeId};

static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(0);

/// An isolated wsxd with a project and one worktree (id 2) in its state.
struct Daemon {
    root: PathBuf,
    client: Client,
    child: Option<Child>,
}

impl Daemon {
    fn start(sessions: serde_json::Value, panes: serde_json::Value) -> Self {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .unwrap()
            .join(".work/ls")
            .join(format!(
                "{}-{}",
                std::process::id(),
                NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed)
            ));
        let worktree = root.join("worktree");
        let state_dir = root.join("state/wsx");
        for dir in [&root, &root.join("home"), &worktree, &state_dir] {
            fs::create_dir_all(dir).unwrap();
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let cwd = worktree.display().to_string();
        let state = serde_json::json!({
            "next_id": 2000,
            "projects": [{"id": 1, "path": cwd, "name": "launch", "revision": 1,
                "last_agent_active_unix_ms": null, "last_terminal_active_unix_ms": null}],
            "worktrees": [{"id": 2, "project_id": 1, "path": cwd, "branch": "main", "revision": 1}],
            "sessions": sessions,
            "panes": panes,
        });
        let saved = state_dir.join("state.json");
        fs::write(&saved, serde_json::to_vec_pretty(&state).unwrap()).unwrap();
        fs::set_permissions(&saved, fs::Permissions::from_mode(0o600)).unwrap();
        let socket = state_dir.join("wsx.sock");
        let child = Command::new(env!("CARGO_BIN_EXE_wsxd"))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .env("HOME", root.join("home"))
            .env("WSX_EXIT_WITH_PID", std::process::id().to_string())
            .env("XDG_STATE_HOME", root.join("state"))
            .env("XDG_CONFIG_HOME", root.join("config"))
            .env("XDG_CACHE_HOME", root.join("cache"))
            .env("WSX_SOCKET", &socket)
            .spawn()
            .expect("start wsxd");
        let daemon = Self {
            root,
            client: Client::new(&socket),
            child: Some(child),
        };
        wait(|| daemon.client.call(&Request::Snapshot).is_ok());
        daemon
    }

    fn snapshot(&self) -> Snapshot {
        match self.client.call(&Request::Snapshot).unwrap() {
            Response::Snapshot(snapshot) => snapshot,
            other => panic!("snapshot: {other:?}"),
        }
    }

    fn create(&self, label: &str, command: &[&str], ends_with_program: bool) -> u64 {
        let created = self.client.call(&Request::SessionCreate {
            worktree_id: WorktreeId(2),
            label: label.into(),
            command: command.iter().map(|part| part.to_string()).collect(),
            initial_input: None,
            rows: 24,
            cols: 80,
            ends_with_program,
        });
        match created.unwrap() {
            Response::Created { id, .. } => id,
            other => panic!("create {label}: {other:?}"),
        }
    }

    fn labels(&self) -> Vec<String> {
        let mut labels = self
            .snapshot()
            .sessions
            .into_iter()
            .map(|session| session.label)
            .collect::<Vec<_>>();
        labels.sort();
        labels
    }

    fn saved(&self) -> String {
        fs::read_to_string(self.root.join("state/wsx/state.json")).unwrap_or_default()
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            if self.client.shutdown().is_err() {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Polls `until` true; a hang past a minute is a failure, not a wait.
fn wait(mut until: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(60);
    while !until() {
        assert!(Instant::now() < deadline, "the wait ended unmet");
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_launched_session_is_gone_when_its_program_exits() {
    let daemon = Daemon::start(serde_json::json!([]), serde_json::json!([]));
    daemon.create("run-a1", &["/bin/sh", "-c", "exit 0"], true);
    daemon.create("shell", &["/bin/sh", "-c", "exit 0"], false);
    wait(|| daemon.labels() == ["shell"]);
    let snapshot = daemon.snapshot();
    assert_eq!(snapshot.panes.len(), 1, "the launched pane is gone too");
    wait(|| !daemon.saved().contains("run-a1"));
}

#[test]
fn an_owner_session_stays_exited_and_restarts() {
    let daemon = Daemon::start(serde_json::json!([]), serde_json::json!([]));
    daemon.create("shell", &["/bin/sh", "-c", "exit 0"], false);
    wait(|| daemon.snapshot().panes.iter().all(|pane| pane.exited));
    let pane = daemon.snapshot().panes[0].clone();
    let restarted = daemon
        .client
        .call(&Request::SessionRestart {
            pane_id: pane.id,
            expected_revision: pane.revision,
        })
        .unwrap();
    assert!(!matches!(restarted, Response::Error(_)), "{restarted:?}");
    assert_eq!(daemon.labels(), ["shell"]);
}

#[test]
fn a_launched_session_that_never_starts_leaves_nothing() {
    let daemon = Daemon::start(serde_json::json!([]), serde_json::json!([]));
    let refused = daemon.client.call(&Request::SessionCreate {
        worktree_id: WorktreeId(2),
        label: "run-a2".into(),
        command: vec!["/nonexistent/wsx-program".into()],
        initial_input: None,
        rows: 24,
        cols: 80,
        ends_with_program: true,
    });
    let _ = refused;
    wait(|| daemon.snapshot().sessions.is_empty());
    assert!(daemon.snapshot().panes.is_empty());
}

/// What an older wsxd saved: no `ends_with_program` anywhere. A task host, an approved run
/// behind an account's `env`, the owner's `task-1-hand` and an owner shell named like a host.
fn legacy_state() -> (serde_json::Value, serde_json::Value) {
    let session = |id: u64, label: &str, pane: u64| {
        serde_json::json!({
            "id": id, "worktree_id": 2, "label": label, "primary_pane": pane,
            "focused_pane": pane, "panes": [pane],
            "layout": {"kind": "leaf", "pane_id": pane}, "revision": 1
        })
    };
    let pane = |id: u64, session: u64, argv: &[&str]| {
        serde_json::json!({
            "id": id, "terminal_id": id + 1000, "session_id": session, "label": "terminal",
            "agent": null, "exited": true, "revision": 1,
            "recovery": {"command": argv, "rows": 24, "cols": 80},
            "recovery_quarantined": false
        })
    };
    (
        serde_json::json!([
            session(10, "task-1", 11),
            session(12, "run-a1", 13),
            session(14, "task-1-hand", 15),
            session(16, "task-x", 17),
        ]),
        serde_json::json!([
            pane(
                11,
                10,
                &["/bin/sh", "-c", "exit 0", "task", "host", "p", "1"]
            ),
            pane(
                13,
                12,
                &[
                    "/usr/bin/env",
                    "CLAUDE_CONFIG_DIR=/a",
                    "/w/wsx",
                    "task",
                    "ran",
                    "a1"
                ]
            ),
            pane(15, 14, &["/bin/sh", "-c", "exit 0"]),
            pane(17, 16, &["/bin/sh", "-c", "exit 0"]),
        ]),
    )
}

#[test]
fn an_old_state_loses_its_exited_launched_sessions_once_and_never_restores_them() {
    let (sessions, panes) = legacy_state();
    let daemon = Daemon::start(sessions, panes);
    assert_eq!(daemon.labels(), ["task-1-hand", "task-x"]);
    wait(|| !daemon.saved().contains("run-a1") && !daemon.saved().contains("\"task-1\""));
    let saved = daemon.saved();
    assert!(
        saved.contains("task-1-hand") && saved.contains("task-x"),
        "the owner's sessions stay: {saved}"
    );
}
