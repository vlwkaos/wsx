#![cfg(unix)]

use std::{
    fs,
    io::ErrorKind,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use wsx_core::runtime::{
    binary_identity, AgentCapabilities, AgentState, Client, EventMonitor, EventSignal, KeyCode,
    KeyEvent, PaneId, ProjectSpec, RawTerminalStream, ReplacementBlocker, ReplacementDisposition,
    Request, Response, TerminalClientMessage, TerminalRawServerMessage, TerminalServerMessage,
    TerminalStream, TerminalUpdate, TuiClientPresence, WorktreeSpec, DAEMON_REVISION,
    PROTOCOL_VERSION, WSX_VERSION,
};

static NEXT_FIXTURE_ID: AtomicU64 = AtomicU64::new(0);

struct Fixture {
    root: PathBuf,
    socket: PathBuf,
    source: Option<Child>,
}

impl Fixture {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let sequence = NEXT_FIXTURE_ID.fetch_add(1, Ordering::Relaxed);
        // ^ Keep both canonical and handoff socket names below macOS SUN_LEN,
        // including when the repository itself is an isolated candidate worktree.
        // The process ID and sequence make the name unique; the clock part stays short.
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../.work/s")
            .join(format!(
                "h{:x}{:x}{sequence:x}",
                std::process::id(),
                nonce & 0xffff_ffff
            ));
        fs::create_dir_all(&root).unwrap();
        let root = root.canonicalize().unwrap();
        fs::set_permissions(&root, fs::Permissions::from_mode(0o700)).unwrap();
        // Handoff binaries have their own namespace: XDG_STATE_HOME/wsx is a directory.
        fs::create_dir(root.join("bin")).unwrap();
        link_binary(
            &PathBuf::from(env!("CARGO_BIN_EXE_wsxd")).with_file_name("wsx"),
            &root.join("bin/wsx"),
        );
        let socket = root.join("d.sock");
        Self {
            root,
            socket,
            source: None,
        }
    }

    fn wsxd(&self) -> PathBuf {
        // ^ The daemon re-validates the handoff executable by device, inode, size and mtime
        // after the deferral. A build can relink target/debug/wsxd in that window, so each
        // test hands off its own link, which keeps the file the build replaced.
        let binary = self.root.join("bin/wsxd");
        link_binary(Path::new(env!("CARGO_BIN_EXE_wsxd")), &binary);
        binary
    }

    fn command(&self, executable: &Path) -> Command {
        let mut command = Command::new(executable);
        command
            .env("WSX_SOCKET", &self.socket)
            .env("XDG_STATE_HOME", &self.root)
            .env("HOME", &self.root)
            .env("WSX_EXIT_WITH_PID", std::process::id().to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::from(
                fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(self.root.join("daemon.log"))
                    .unwrap(),
            ));
        command
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        if self.socket.exists() {
            let _ = Client::new(self.socket.clone()).shutdown();
        }
        if let Some(child) = self.source.as_mut() {
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// Hard-links `source` at `destination`, or copies it to another file system.
fn link_binary(source: &Path, destination: &Path) {
    // ^ macOS checks a new executable file at its first exec, one file at a time for the whole
    // machine: under load ten fresh copies wait up to 15 s before main. A link shares the file
    // the build already ran. A rebuild writes a new file, so the link keeps the old one.
    if fs::hard_link(source, destination).is_err() {
        fs::copy(source, destination)
            .expect("build adjacent wsx/wsxd before running daemon lifecycle scenarios");
    }
}

/// Run a replacement binary a test copied (a handoff needs another file) once: macOS checks a new
/// file at its first exec, one at a time for the whole machine, which under load outlasts the
/// handoff's bound. wsxd refuses the argument and ends.
fn launch_once(binary: &Path) {
    Command::new(binary)
        .arg("--first-launch")
        .output()
        .expect("run the copied binary");
}

fn prepare_handoff(target_binary_id: String, executable: PathBuf, restart: bool) -> Request {
    Request::PrepareHandoff {
        target_binary_id,
        target_version: WSX_VERSION.into(),
        target_protocol: PROTOCOL_VERSION,
        target_daemon_revision: DAEMON_REVISION,
        executable,
        restart,
        successor: None,
    }
}

/// Spawns the source wsxd of `fixture` and returns a client of it.
fn start(fixture: &mut Fixture, binary: &Path) -> Client {
    fixture.source = Some(fixture.command(binary).spawn().unwrap());
    wait_for_socket(&fixture.socket, fixture.source.as_mut().unwrap());
    Client::new(fixture.socket.clone())
}

/// Waits for the owner-only socket at `path` while `daemon` runs.
fn wait_for_socket(path: &Path, daemon: &mut Child) {
    // ^ No deadline: under load a daemon start alone can take seconds.
    while daemon.try_wait().unwrap().is_none() {
        // ^ wsxd binds the socket, then restricts it to its owner: a client that connects
        // between the two steps is refused (client.rs `validate_socket`). Wait for the
        // restricted socket, as a client that retries would.
        if fs::symlink_metadata(path).is_ok_and(|meta| meta.permissions().mode() & 0o077 == 0) {
            return;
        }
        thread::sleep(Duration::from_millis(20));
    }
    panic!(
        "wsxd socket did not appear: {} (wsxd {:?}): {}",
        path.display(),
        daemon.try_wait(),
        fs::read_to_string(path.with_file_name("daemon.log")).unwrap_or_default()
    );
}

fn wait_for_socket_removal(path: &Path) {
    while path.exists() {
        thread::sleep(Duration::from_millis(20));
    }
}

fn frame_text(stream: &TerminalStream, expected: &str) -> String {
    let mut latest = String::new();
    loop {
        match stream.try_recv() {
            Ok(TerminalServerMessage::Update(TerminalUpdate::Full(frame))) => {
                latest = frame.cells.into_iter().map(|cell| cell.symbol).collect();
            }
            Ok(TerminalServerMessage::Update(TerminalUpdate::Patch { changed_rows, .. })) => {
                latest.push_str(
                    &changed_rows
                        .into_iter()
                        .flat_map(|row| row.cells)
                        .map(|cell| cell.symbol)
                        .collect::<String>(),
                );
            }
            Ok(TerminalServerMessage::Error(error)) => {
                panic!("terminal stream failed: {}: {}", error.code, error.message)
            }
            Ok(_) | Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => break,
        }
        if latest.contains(expected) {
            return latest;
        }
        thread::sleep(Duration::from_millis(10));
    }
    panic!("terminal stream ended before it rendered {expected:?}: {latest:?}");
}

/// Reads a raw stream until its replay plus later output contains `expected`,
/// or until the stream ends. Returns that text and the code that ended it.
fn raw_text(stream: &RawTerminalStream, expected: &str) -> (String, Option<String>) {
    let mut bytes = Vec::new();
    loop {
        match stream.recv_timeout(Duration::from_millis(50)) {
            Ok(TerminalRawServerMessage::Replay(replay)) => bytes = replay.ansi,
            Ok(TerminalRawServerMessage::Output(output)) => bytes.extend(output),
            Ok(TerminalRawServerMessage::Error(error)) => {
                return (
                    String::from_utf8_lossy(&bytes).into_owned(),
                    Some(error.code),
                )
            }
            Ok(TerminalRawServerMessage::Exited) => {
                return (
                    String::from_utf8_lossy(&bytes).into_owned(),
                    Some("exited".into()),
                )
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                return (
                    String::from_utf8_lossy(&bytes).into_owned(),
                    Some("disconnected".into()),
                )
            }
            Ok(_) | Err(_) => {}
        }
        let text = String::from_utf8_lossy(&bytes);
        if !expected.is_empty() && text.contains(expected) {
            return (text.into_owned(), None);
        }
    }
}

fn reported_value(text: &str, marker: &str) -> String {
    let start = text.find(marker).expect("terminal marker") + marker.len();
    let end = text[start..].find(']').expect("terminal marker terminator");
    text[start..start + end].to_string()
}

fn reported_pid(text: &str) -> String {
    reported_value(text, "pid=[")
}

#[test]
fn daemon_handoff_preserves_live_shell_pid_and_io() {
    let mut fixture = Fixture::new();
    let source_binary = fixture.wsxd();
    let client = start(&mut fixture, &source_binary);

    let worktree = std::env::current_dir().unwrap();
    assert!(matches!(
        client
            .call(&Request::SynchronizeProjects {
                projects: vec![ProjectSpec {
                    path: worktree.clone(),
                    name: "handoff".into(),
                    worktrees: vec![WorktreeSpec {
                        path: worktree,
                        branch: "test".into(),
                    }],
                }],
            })
            .unwrap(),
        Response::Ack { .. }
    ));
    let snapshot = match client.call(&Request::Snapshot).unwrap() {
        Response::Snapshot(snapshot) => snapshot,
        response => panic!("unexpected snapshot response: {response:?}"),
    };
    let worktree_id = snapshot.worktrees[0].id;
    client
        .call(&Request::SessionCreate {
            worktree_id,
            label: "live".into(),
            command: vec![
                "/bin/sh".into(),
                "-c".into(),
                "test \"$WSX_AGENT_REPORT_BIN\" = \"${WSX_SOCKET%.sock}.reporter\" || exit 23; printf 'pid=[%s] gen=[%s]\\n' $$ \"$WSX_RUNTIME_GENERATION\"; while IFS= read -r line; do printf 'echo:%s:pid=[%s]\\n' \"$line\" $$; done".into(),
            ],
            initial_input: None,
            rows: 12,
            cols: 60,
            ends_with_program: false,
        })
        .unwrap();
    let before = match client.call(&Request::Snapshot).unwrap() {
        Response::Snapshot(snapshot) => snapshot,
        response => panic!("unexpected snapshot response: {response:?}"),
    };
    let project_id = before.projects[0].id;
    let project_path = before.projects[0].path.clone();
    let worktree_id = before.worktrees[0].id;
    let worktree_path = before.worktrees[0].path.clone();
    let session_id = before.sessions[0].id;
    let session_label = before.sessions[0].label.clone();
    let pane: PaneId = before.panes[0].id;
    let terminal_id = before.panes[0].terminal_id;
    assert_ne!(
        before.panes[0].agent.as_ref().map(|agent| agent.state),
        Some(AgentState::Error)
    );
    let stream = TerminalStream::connect(&client, pane, 100, true, 12, 60).unwrap();
    let initial_output = frame_text(&stream, "gen=[");
    let pid = reported_pid(&initial_output);
    let runtime_generation = reported_value(&initial_output, "gen=[");
    let old_epoch = stream.epoch();
    let presence_id = "924fe57b-48e4-416c-b4a7-f451c028dc58";
    assert!(matches!(
        client
            .call(&Request::AgentReport {
                pane_id: pane,
                runtime_generation: Some(runtime_generation.clone()),
                provider: "pi".into(),
                state: AgentState::Working,
                attached: true,
                presence_id: Some(presence_id.into()),
                conversation_id: None,
                session_ref: None,
                wake_token: None,
                capabilities: AgentCapabilities {
                    lifecycle: true,
                    ..Default::default()
                },
                received: None,
                compacting: false,
                compacted: false,
            })
            .unwrap(),
        Response::Ack { .. }
    ));

    let rejected_binary = fixture.root.join("wsxd-rejected");
    fs::write(&rejected_binary, fs::read(&source_binary).unwrap()).unwrap();
    let mut permissions = fs::metadata(&rejected_binary).unwrap().permissions();
    use std::os::unix::fs::PermissionsExt;
    permissions.set_mode(0o700);
    fs::set_permissions(&rejected_binary, permissions).unwrap();
    let rejected_identity = binary_identity(&rejected_binary).unwrap();
    assert!(matches!(
        client
            .call(&Request::PrepareHandoff {
                target_binary_id: rejected_identity,
                target_version: WSX_VERSION.into(),
                target_protocol: PROTOCOL_VERSION + 1,
                target_daemon_revision: DAEMON_REVISION,
                executable: rejected_binary,
                restart: false,
                successor: None,
            })
            .unwrap(),
        Response::Replacement { .. }
    ));
    drop(stream);
    loop {
        if let Ok(Response::Lifecycle(status)) = client.call(&Request::LifecycleStatus) {
            if status.epoch == old_epoch && status.replacement_target.is_none() {
                break;
            }
        }
        thread::sleep(Duration::from_millis(20));
    }
    let stream = TerminalStream::connect(&client, pane, 100, true, 12, 60).unwrap();
    stream
        .try_send(TerminalClientMessage::Input(b"rollback\n".to_vec()))
        .unwrap();
    let rollback_output = frame_text(&stream, "echo:rollback:pid=[");
    assert_eq!(
        reported_pid(&rollback_output[rollback_output.find("echo:rollback").unwrap()..]),
        pid
    );

    let target_binary = fixture.root.join("bin/wsxd-next");
    fs::write(&target_binary, fs::read(&source_binary).unwrap()).unwrap();
    let mut permissions = fs::metadata(&target_binary).unwrap().permissions();
    permissions.set_mode(0o700);
    fs::set_permissions(&target_binary, permissions).unwrap();
    launch_once(&target_binary);
    let target_identity = binary_identity(&target_binary).unwrap();

    // A TUI of the target protocol stays attached: its presence must not defer the
    // handoff, and its stream must learn that the daemon, not the terminal, is leaving.
    // The TUI identifies its adjacent daemon; only this test reads the override.
    std::env::set_var("WSX_DAEMON_BIN", &source_binary);
    // ^ docs/daemon-live-upgrade.md "Transition marker": each poll the handoff wakes connects
    // again and is cut off when the source closes its listener. Many windows make it likely
    // that one reads the marker only after the successor has written `ready`.
    let tuis = (0..32)
        .map(|_| {
            let (tui, signals) = EventMonitor::start(client.clone()).unwrap();
            assert_eq!(signals.recv().unwrap(), EventSignal::Connected(None));
            (tui, signals)
        })
        .collect::<Vec<_>>();
    let reading = Arc::new(AtomicBool::new(true));
    let reader = {
        let (client, reading) = (client.clone(), Arc::clone(&reading));
        thread::spawn(move || {
            while reading.load(Ordering::Acquire) {
                if let Err(error) = client.call(&Request::Snapshot) {
                    assert!(
                        !matches!(
                            error.kind(),
                            ErrorKind::ConnectionReset | ErrorKind::UnexpectedEof
                        ),
                        "a read lost its connection to the handoff: {error}"
                    );
                }
            }
        })
    };
    let response = client
        .call(&prepare_handoff(target_identity, target_binary, false))
        .unwrap();
    assert!(
        matches!(
            &response,
            Response::Replacement { blockers, .. } if blockers.is_empty()
        ),
        "an attached current TUI must not defer the handoff: {response:?}"
    );
    let stream_end = loop {
        match stream.try_recv() {
            Ok(TerminalServerMessage::Error(error)) => break error.code,
            Ok(_) | Err(std::sync::mpsc::TryRecvError::Empty) => {}
            Err(std::sync::mpsc::TryRecvError::Disconnected) => break "closed".into(),
        }
        thread::sleep(Duration::from_millis(5));
    };
    assert_eq!(stream_end, "daemon_handoff");
    drop(stream);

    let after = loop {
        if let Ok(Response::Snapshot(snapshot)) = client.call(&Request::Snapshot) {
            if snapshot.epoch != old_epoch {
                break snapshot;
            }
        }
        thread::sleep(Duration::from_millis(25));
    };
    reading.store(false, Ordering::Release);
    reader.join().unwrap();
    // Every attached TUI reconnects to the successor without reporting a failure.
    for (_, signals) in &tuis {
        loop {
            match signals.recv_timeout(Duration::from_millis(100)) {
                Ok(EventSignal::Connected(_)) => break,
                Ok(EventSignal::Disconnected(error)) => {
                    panic!("an attached TUI saw the handoff as a failure: {error}")
                }
                Ok(EventSignal::Dirty) | Err(_) => {}
            }
        }
    }
    drop(tuis);
    assert_eq!(after.projects.len(), 1);
    assert_eq!(after.projects[0].id, project_id);
    assert_eq!(after.projects[0].path, project_path);
    assert_eq!(after.worktrees.len(), 1);
    assert_eq!(after.worktrees[0].id, worktree_id);
    assert_eq!(after.worktrees[0].path, worktree_path);
    assert_eq!(after.sessions.len(), 1);
    assert_eq!(after.sessions[0].id, session_id);
    assert_eq!(after.sessions[0].label, session_label);
    assert_eq!(after.panes.len(), 1);
    assert_eq!(after.panes[0].id, pane);
    assert_eq!(after.panes[0].terminal_id, terminal_id);
    assert_eq!(
        after.panes[0]
            .agent
            .as_ref()
            .unwrap()
            .presence_id
            .as_deref(),
        Some(presence_id)
    );
    assert!(matches!(
        client
            .call(&Request::AgentPresenceRenew {
                pane_id: pane,
                runtime_generation: runtime_generation.clone(),
                presence_id: presence_id.into(),
            })
            .unwrap(),
        Response::Ack { .. }
    ));

    let reporter = fixture.socket.with_extension("reporter");
    assert_eq!(
        fs::read_link(&reporter).unwrap(),
        fixture.root.join("bin/wsx").canonicalize().unwrap()
    );
    let pane_selector = pane.0.to_string();
    let rejected = fixture
        .command(&reporter)
        .env("WSX_PANE_ID", &pane_selector)
        .env("WSX_RUNTIME_GENERATION", "stale-generation")
        .args([
            "agent",
            "report",
            &pane_selector,
            "--provider",
            "pi",
            "--state",
            "done",
            "--lifecycle",
        ])
        .status()
        .unwrap();
    assert!(
        !rejected.success(),
        "stable reporter must retain generation fencing"
    );
    let unchanged = match client.call(&Request::Snapshot).unwrap() {
        Response::Snapshot(snapshot) => snapshot,
        response => panic!("unexpected snapshot response: {response:?}"),
    };
    assert_eq!(
        unchanged.panes[0].agent.as_ref().unwrap().state,
        AgentState::Working
    );
    let report = fixture
        .command(&reporter)
        .env("WSX_PANE_ID", &pane_selector)
        .env("WSX_RUNTIME_GENERATION", &runtime_generation)
        .args([
            "agent",
            "report",
            &pane_selector,
            "--provider",
            "pi",
            "--state",
            "done",
            "--lifecycle",
            "--presence-id",
            presence_id,
        ])
        .status()
        .unwrap();
    assert!(report.success(), "stable reporter failed after handoff");
    let projected = match client.call(&Request::Snapshot).unwrap() {
        Response::Snapshot(snapshot) => snapshot,
        response => panic!("unexpected snapshot response: {response:?}"),
    };
    assert_eq!(
        projected.panes[0].agent.as_ref().unwrap().state,
        AgentState::Done
    );

    // The shell survives an adapter crash; no further presence renewal arrives.
    // The successor must detach the provider without terminating its PTY.
    loop {
        let current = match client.call(&Request::Snapshot).unwrap() {
            Response::Snapshot(snapshot) => snapshot,
            response => panic!("unexpected snapshot response: {response:?}"),
        };
        assert!(!current.panes[0].exited);
        if !current.panes[0].agent.as_ref().unwrap().attached {
            assert_eq!(
                current.panes[0].agent.as_ref().unwrap().state,
                AgentState::Unknown
            );
            break;
        }
        thread::sleep(Duration::from_millis(100));
    }

    let stream = TerminalStream::connect(&client, pane, 101, true, 12, 60).unwrap();
    stream
        .try_send(TerminalClientMessage::Input(b"after\n".to_vec()))
        .unwrap();
    let output = frame_text(&stream, "echo:after:pid=[");
    assert_eq!(
        reported_pid(&output[output.find("echo:after").unwrap()..]),
        pid
    );
    drop(stream);
    client.shutdown().unwrap();
    wait_for_socket_removal(&fixture.socket);
}

// ^ docs/daemon-live-upgrade.md "Transition marker": the extra poll must not hide a daemon
// that died.
#[test]
fn an_attached_tui_hears_of_a_daemon_that_died() {
    let mut fixture = Fixture::new();
    let binary = fixture.wsxd();
    let client = start(&mut fixture, &binary);
    std::env::set_var("WSX_DAEMON_BIN", &binary);
    let (tui, signals) = EventMonitor::start(client).unwrap();
    assert_eq!(signals.recv().unwrap(), EventSignal::Connected(None));
    fixture.source.as_mut().unwrap().kill().unwrap();
    loop {
        match signals.recv_timeout(Duration::from_millis(100)) {
            Ok(EventSignal::Disconnected(_)) => break,
            Ok(EventSignal::Connected(_)) => panic!("a dead daemon answered"),
            Ok(EventSignal::Dirty) | Err(_) => {}
        }
    }
    drop(tui);
}

#[test]
fn daemon_handoff_restores_a_legacy_sized_history_cohort() {
    const PANES: usize = 43;
    let mut fixture = Fixture::new();
    let source_binary = fixture.wsxd();
    let client = start(&mut fixture, &source_binary);
    let worktree = std::env::current_dir().unwrap();
    client
        .call(&Request::SynchronizeProjects {
            projects: vec![ProjectSpec {
                path: worktree.clone(),
                name: "handoff-cohort".into(),
                worktrees: vec![WorktreeSpec {
                    path: worktree,
                    branch: "test".into(),
                }],
            }],
        })
        .unwrap();
    let worktree_id = match client.call(&Request::Snapshot).unwrap() {
        Response::Snapshot(snapshot) => snapshot.worktrees[0].id,
        response => panic!("unexpected snapshot response: {response:?}"),
    };

    let mut identities = Vec::with_capacity(PANES);
    for index in 0..PANES {
        client
            .call(&Request::SessionCreate {
                worktree_id,
                label: format!("history-{index}"),
                command: vec![
                    "/bin/sh".into(),
                    "-c".into(),
                    format!(
                        "i=0; while [ $i -lt 1024 ]; do printf 'history-{index}-%04d-xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx\\n' \"$i\"; i=$((i+1)); done; printf 'ready-{index}:pid=[%s]\\n' $$; while IFS= read -r line; do printf 'echo-{index}:%s:pid=[%s]\\n' \"$line\" $$; done"
                    ),
                ],
                initial_input: None,
                rows: 12,
                cols: 100,
                ends_with_program: false,
            })
            .unwrap();
        let pane = match client.call(&Request::Snapshot).unwrap() {
            Response::Snapshot(snapshot) => snapshot
                .sessions
                .iter()
                .find(|session| session.label == format!("history-{index}"))
                .map(|session| session.primary_pane)
                .expect("created history pane"),
            response => panic!("unexpected snapshot response: {response:?}"),
        };
        let stream =
            TerminalStream::connect(&client, pane, 10_000 + index as u64, true, 12, 100).unwrap();
        let output = frame_text(&stream, &format!("ready-{index}:pid=["));
        identities.push((pane, reported_pid(&output)));
    }
    let old_epoch = match client.call(&Request::LifecycleStatus).unwrap() {
        Response::Lifecycle(status) => status.epoch,
        response => panic!("unexpected lifecycle response: {response:?}"),
    };

    // docs/terminal-raw-stream.md: a raw stream attached during the handoff learns that
    // the daemon, not the terminal, is leaving. Its replay carries the scrollback.
    let (raw_pane, raw_pid) = identities.first().unwrap().clone();
    let raw = RawTerminalStream::connect_raw(&client, raw_pane, 30_000, true, 0, 0).unwrap();
    let (replay, ended) = raw_text(&raw, "ready-0:pid=[");
    assert_eq!(ended, None);
    // More history than the 12 screen rows, in order, up to the newest line.
    assert!(replay.matches("history-0-").count() > 100 && replay.contains("history-0-1023-"));

    let target_binary = fixture.root.join("bin/wsxd-next");
    fs::write(&target_binary, fs::read(&source_binary).unwrap()).unwrap();
    let mut permissions = fs::metadata(&target_binary).unwrap().permissions();
    use std::os::unix::fs::PermissionsExt;
    permissions.set_mode(0o700);
    fs::set_permissions(&target_binary, permissions).unwrap();
    launch_once(&target_binary);
    let response = client
        .call(&prepare_handoff(
            binary_identity(&target_binary).unwrap(),
            target_binary,
            false,
        ))
        .unwrap();
    assert!(matches!(response, Response::Replacement { .. }));

    let after = loop {
        if let Ok(Response::Snapshot(snapshot)) = client.call(&Request::Snapshot) {
            if snapshot.epoch != old_epoch {
                break snapshot;
            }
        }
        thread::sleep(Duration::from_millis(25));
    };
    assert_eq!(after.panes.len(), PANES);
    assert_eq!(raw_text(&raw, "").1.as_deref(), Some("daemon_handoff"));
    drop(raw);
    // The successor's stream starts from a new replay of the restored screen.
    let raw = RawTerminalStream::connect_raw(&client, raw_pane, 30_001, true, 0, 0).unwrap();
    assert_eq!(raw_text(&raw, "ready-0:pid=[").1, None);
    raw.try_send(TerminalClientMessage::Input(b"raw\n".to_vec()))
        .unwrap();
    let (output, ended) = raw_text(&raw, "echo-0:raw:pid=[");
    assert_eq!(ended, None);
    assert_eq!(
        reported_pid(&output[output.find("echo-0:raw:pid=[").unwrap()..]),
        raw_pid
    );
    drop(raw);

    for (client_id, (pane, pid)) in [identities.first().unwrap(), identities.last().unwrap()]
        .into_iter()
        .enumerate()
    {
        let stream =
            TerminalStream::connect(&client, *pane, 20_000 + client_id as u64, true, 12, 100)
                .unwrap();
        stream
            .try_send(TerminalClientMessage::Input(b"after\n".to_vec()))
            .unwrap();
        let output = frame_text(&stream, "after:pid=[");
        assert_eq!(
            reported_pid(&output[output.find("after:pid=[").unwrap()..]),
            *pid
        );
    }
    client.shutdown().unwrap();
    wait_for_socket_removal(&fixture.socket);
}

// docs/daemon-live-upgrade.md: an explicit restart hands off into the running build, a TUI
// that follows does not defer it, and a deferred handoff continues when the blocker leaves.
#[test]
fn a_started_daemon_does_not_keep_the_folder_it_was_started_from() {
    let mut fixture = Fixture::new();
    let binary = fixture.wsxd();
    let folder = fixture.root.join("copy");
    fs::create_dir(&folder).unwrap();
    // ^ A worker's command can start the owner's daemon from inside its task's copy; a daemon
    // that kept that folder would hold the copy for good.
    fixture.source = Some(
        fixture
            .command(&binary)
            .current_dir(&folder)
            .spawn()
            .unwrap(),
    );
    wait_for_socket(&fixture.socket, fixture.source.as_mut().unwrap());
    let pid = serving_pid(&fixture.socket);
    assert_eq!(
        wsx_core::process::cwd(pid).as_deref(),
        Some(Path::new("/")),
        "wsxd {pid} must not stay in {}",
        folder.display()
    );
}

#[test]
fn restart_into_the_same_build_waits_only_for_a_tui_that_cannot_follow() {
    let mut fixture = Fixture::new();
    let binary = fixture.wsxd();
    let client = start(&mut fixture, &binary);
    let worktree = std::env::current_dir().unwrap();
    client
        .call(&Request::SynchronizeProjects {
            projects: vec![ProjectSpec {
                path: worktree.clone(),
                name: "restart".into(),
                worktrees: vec![WorktreeSpec {
                    path: worktree,
                    branch: "test".into(),
                }],
            }],
        })
        .unwrap();
    let worktree_id = match client.call(&Request::Snapshot).unwrap() {
        Response::Snapshot(snapshot) => snapshot.worktrees[0].id,
        response => panic!("unexpected snapshot response: {response:?}"),
    };
    client
        .call(&Request::SessionCreate {
            worktree_id,
            label: "live".into(),
            command: vec![
                "/bin/sh".into(),
                "-c".into(),
                "printf 'pid=[%s]\\n' $$; while IFS= read -r line; do printf 'echo:%s:pid=[%s]\\n' \"$line\" $$; done".into(),
            ],
            initial_input: None,
            rows: 12,
            cols: 60,
            ends_with_program: false,
        })
        .unwrap();
    let (pane, revision) = match client.call(&Request::Snapshot).unwrap() {
        Response::Snapshot(snapshot) => (snapshot.panes[0].id, snapshot.revision),
        response => panic!("unexpected snapshot response: {response:?}"),
    };
    let stream = TerminalStream::connect(&client, pane, 100, true, 12, 60).unwrap();
    let pid = reported_pid(&frame_text(&stream, "pid=["));
    let old_epoch = stream.epoch();
    drop(stream);

    let identity = binary_identity(&binary).unwrap();
    let handoff = |restart| prepare_handoff(identity.clone(), binary.clone(), restart);
    assert!(
        matches!(
            client.call(&handoff(false)).unwrap(),
            Response::Error(error) if error.code == "invalid_request"
        ),
        "an upgrade request must not select the running build"
    );

    // Both TUIs are older than the target protocol. Only one of them follows.
    let presence = |instance_id, follows| Request::Poll {
        after_revision: revision,
        timeout_ms: 0,
        tui: Some(TuiClientPresence {
            instance_id,
            version: WSX_VERSION.into(),
            target_binary_id: identity.clone(),
            target_daemon_revision: DAEMON_REVISION,
            max_protocol: PROTOCOL_VERSION - 1,
            follows,
        }),
    };
    assert!(matches!(
        client.call(&presence(1, true)).unwrap(),
        Response::Events { .. }
    ));
    assert!(matches!(
        client.call(&presence(2, false)).unwrap(),
        Response::Events { .. }
    ));
    // docs/daemon-live-upgrade.md "Adopt": a deferred caller-started handoff leaves no target.
    let by_caller = || {
        let mut request = handoff(true);
        if let Request::PrepareHandoff { successor, .. } = &mut request {
            *successor = Some(wsx_core::runtime::HandoffSuccessor {
                socket: wsx_core::runtime::handoff_socket_path(&fixture.socket, 1).unwrap(),
                token: "token".into(),
            });
        }
        client.call(&request).unwrap()
    };
    let deferred_adopt = |earlier: Option<&str>| {
        let response = by_caller();
        assert!(
            matches!(
                &response,
                Response::Replacement {
                    disposition: ReplacementDisposition::Deferred,
                    ..
                }
            ),
            "{response:?}"
        );
        assert_eq!(lifecycle(&client).replacement_target.as_deref(), earlier);
    };
    deferred_adopt(None);
    let deferred = client.call(&handoff(true)).unwrap();
    assert!(
        matches!(
            &deferred,
            Response::Replacement {
                disposition: ReplacementDisposition::Deferred,
                blockers,
                ..
            } if blockers == &[ReplacementBlocker::OtherTui]
        ),
        "a TUI that cannot follow must defer the restart: {deferred:?}"
    );
    // ^ It keeps the earlier target and no successor of its own: the restart below goes on
    // into the daemon's own child, not a wait for a caller that never comes.
    deferred_adopt(Some(&identity));

    // The TUI that cannot follow quits: its presence expires. The following TUI keeps
    // renewing its presence, which lasts three seconds, until the successor answers.
    loop {
        let _ = client.call(&presence(1, true));
        if let Ok(Response::Lifecycle(status)) = client.call(&Request::LifecycleStatus) {
            if status.epoch != old_epoch {
                break;
            }
            assert_eq!(status.last_handoff_error, None);
        }
        thread::sleep(Duration::from_millis(100));
    }

    let restarted = TerminalStream::connect(&client, pane, 101, true, 12, 60).unwrap();
    restarted
        .try_send(TerminalClientMessage::Input(b"after\n".to_vec()))
        .unwrap();
    let output = frame_text(&restarted, "echo:after:pid=[");
    assert_eq!(
        reported_pid(&output[output.find("echo:after").unwrap()..]),
        pid
    );
    drop(restarted);
    client.shutdown().unwrap();
    wait_for_socket_removal(&fixture.socket);
}

/// One project with one worktree, and a session per `(label, shell command)`; the primary
/// pane of each, in order.
fn sessions(client: &Client, name: &str, commands: &[(&str, &str)]) -> Vec<PaneId> {
    let worktree = std::env::current_dir().unwrap();
    client
        .call(&Request::SynchronizeProjects {
            projects: vec![ProjectSpec {
                path: worktree.clone(),
                name: name.into(),
                worktrees: vec![WorktreeSpec {
                    path: worktree,
                    branch: "test".into(),
                }],
            }],
        })
        .unwrap();
    let worktree_id = match client.call(&Request::Snapshot).unwrap() {
        Response::Snapshot(snapshot) => snapshot.worktrees[0].id,
        response => panic!("unexpected snapshot response: {response:?}"),
    };
    for (label, command) in commands {
        client
            .call(&Request::SessionCreate {
                worktree_id,
                label: (*label).into(),
                command: vec!["/bin/sh".into(), "-c".into(), (*command).into()],
                initial_input: None,
                rows: 12,
                cols: 60,
                ends_with_program: false,
            })
            .unwrap();
    }
    let Response::Snapshot(snapshot) = client.call(&Request::Snapshot).unwrap() else {
        panic!("no snapshot");
    };
    commands
        .iter()
        .map(|(label, _)| {
            snapshot
                .sessions
                .iter()
                .find(|session| session.label == *label)
                .unwrap()
                .primary_pane
        })
        .collect()
}

fn pane_exited(client: &Client, pane: PaneId) -> bool {
    match client.call(&Request::Snapshot).unwrap() {
        Response::Snapshot(snapshot) => snapshot
            .panes
            .iter()
            .find(|candidate| candidate.id == pane)
            .is_some_and(|candidate| candidate.exited),
        response => panic!("unexpected snapshot response: {response:?}"),
    }
}

fn lifecycle(client: &Client) -> wsx_core::runtime::DaemonLifecycle {
    match client.call(&Request::LifecycleStatus).unwrap() {
        Response::Lifecycle(status) => status,
        response => panic!("unexpected lifecycle response: {response:?}"),
    }
}

// An exited pane is one whose program ended: the sweep of exited host sessions closes it
// (docs/tasks.md "Close"). A session whose program wsxd is still starting must not read so.
#[test]
fn a_session_being_started_is_never_listed_as_exited() {
    let mut fixture = Fixture::new();
    let binary = fixture.wsxd();
    let client = start(&mut fixture, &binary);
    sessions(&client, "starting", &[]);
    thread::scope(|scope| {
        // ^ Many starts: each has the moment between the session's listing and its program.
        let starts = scope.spawn(|| {
            for number in 0..30 {
                sessions(&client, "starting", &[(&format!("s{number}"), "sleep 600")]);
            }
        });
        while !starts.is_finished() {
            let Response::Snapshot(snapshot) = client.call(&Request::Snapshot).unwrap() else {
                panic!("no snapshot");
            };
            let exited = snapshot.panes.iter().find(|pane| pane.exited);
            assert_eq!(exited, None, "a running program's pane read as exited");
        }
    });
    // ^ A program that does not start leaves its pane exited, never a live one without a program.
    let Response::Snapshot(snapshot) = client.call(&Request::Snapshot).unwrap() else {
        panic!("no snapshot");
    };
    let refused = client.call(&Request::SessionCreate {
        worktree_id: snapshot.worktrees[0].id,
        label: "missing".into(),
        command: vec!["/no/such/program".into()],
        initial_input: None,
        rows: 12,
        cols: 60,
        ends_with_program: false,
    });
    assert!(matches!(refused, Ok(Response::Error(_))), "{refused:?}");
    let Response::Snapshot(snapshot) = client.call(&Request::Snapshot).unwrap() else {
        panic!("no snapshot");
    };
    let session = snapshot.sessions.iter().find(|s| s.label == "missing");
    let pane = session.expect("the failed start's session").primary_pane;
    let pane = snapshot.panes.iter().find(|listed| listed.id == pane);
    assert!(pane.is_some_and(|pane| pane.exited), "{:?}", snapshot.panes);
}

// docs/daemon-live-upgrade.md "Exited panes": a pane whose program exited used to fail the
// whole handoff (its reader was gone, so the pause wrote into a closed pipe). It now goes
// as its last screen; the live pane keeps its process.
#[test]
fn an_exited_pane_hands_off_as_its_last_screen() {
    let mut fixture = Fixture::new();
    let binary = fixture.wsxd();
    let client = start(&mut fixture, &binary);
    let panes = sessions(
        &client,
        "exited",
        &[
            (
                "live",
                "printf 'pid=[%s]\\n' $$; while IFS= read -r line; do printf 'echo:%s:pid=[%s]\\n' \"$line\" $$; done",
            ),
            ("gone", "printf 'bye from the exited pane\\n'; exit 3"),
        ],
    );
    let (live, gone) = (panes[0], panes[1]);
    while !pane_exited(&client, gone) {
        thread::sleep(Duration::from_millis(50));
    }
    let stream = TerminalStream::connect(&client, live, 200, true, 12, 60).unwrap();
    let pid = reported_pid(&frame_text(&stream, "pid=["));
    drop(stream);
    let old_epoch = lifecycle(&client).epoch;

    // ^ Another file is another binary id: the handoff of an upgrade, not a restart.
    let next = fixture.root.join("bin/next-wsxd");
    fs::copy(&binary, &next).unwrap();
    launch_once(&next);
    let identity = binary_identity(&next).unwrap();
    assert_ne!(identity, lifecycle(&client).binary_id);
    // ^ A loaded Mac can outlast the client's own reply bound while the handoff goes on; the
    // wait below ends on the successor, and reports a rollback.
    let _ = client.call(&prepare_handoff(identity.clone(), next, true));
    loop {
        if let Ok(Response::Lifecycle(status)) = client.call(&Request::LifecycleStatus) {
            if status.epoch != old_epoch {
                break;
            }
            assert!(
                status.last_handoff_error.is_none(),
                "the handoff rolled back: {:?}",
                status.last_handoff_error
            );
        }
        thread::sleep(Duration::from_millis(100));
    }

    // Both panes are listed; the exited one still reads exited and shows its last screen.
    assert_eq!(lifecycle(&client).binary_id, identity);
    assert!(pane_exited(&client, gone));
    assert!(!pane_exited(&client, live));
    let raw = RawTerminalStream::connect_raw(&client, gone, 30_100, true, 0, 0).unwrap();
    let (text, _) = raw_text(&raw, "bye from the exited pane");
    assert!(text.contains("bye from the exited pane"), "{text:?}");
    drop(raw);
    let restarted = TerminalStream::connect(&client, live, 201, true, 12, 60).unwrap();
    restarted
        .try_send(TerminalClientMessage::Input(b"after\n".to_vec()))
        .unwrap();
    let output = frame_text(&restarted, "echo:after:pid=[");
    assert_eq!(
        reported_pid(&output[output.find("echo:after").unwrap()..]),
        pid
    );
    drop(restarted);
    client.shutdown().unwrap();
    wait_for_socket_removal(&fixture.socket);
}

// docs/daemon-live-upgrade.md "A failed handoff": a target that exits before it takes the
// handoff ends the wait at once; the daemon keeps serving and keeps the step and the error.
/// The process that serves `socket`, named by the kernel as the client's `peer_pid` does.
#[cfg(target_os = "macos")]
fn serving_pid(socket: &Path) -> libc::pid_t {
    use std::os::fd::AsRawFd;
    let stream = std::os::unix::net::UnixStream::connect(socket).unwrap();
    let mut pid: libc::pid_t = 0;
    let mut length = std::mem::size_of::<libc::pid_t>() as libc::socklen_t;
    // ^ The kernel writes at most `length` bytes into this pid_t.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&mut pid as *mut libc::pid_t).cast(),
            &mut length,
        )
    };
    assert_eq!(result, 0, "{}", std::io::Error::last_os_error());
    pid
}

#[cfg(not(target_os = "macos"))]
fn serving_pid(socket: &Path) -> libc::pid_t {
    use std::os::fd::AsRawFd;
    let stream = std::os::unix::net::UnixStream::connect(socket).unwrap();
    let mut credentials: libc::ucred = unsafe { std::mem::zeroed() };
    let mut length = std::mem::size_of::<libc::ucred>() as libc::socklen_t;
    // ^ The kernel writes at most `length` bytes into this ucred.
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_SOCKET,
            libc::SO_PEERCRED,
            (&mut credentials as *mut libc::ucred).cast(),
            &mut length,
        )
    };
    assert_eq!(result, 0, "{}", std::io::Error::last_os_error());
    credentials.pid
}

/// How many descriptors of `pid` are open on the PTY multiplexer: one per master, plus the
/// duplicates its reader and writer hold.
fn ptmx_fds(pid: libc::pid_t) -> usize {
    #[cfg(target_os = "linux")]
    {
        fs::read_dir(format!("/proc/{pid}/fd"))
            .unwrap()
            .filter_map(|entry| fs::read_link(entry.ok()?.path()).ok())
            .filter(|target| target == Path::new("/dev/ptmx"))
            .count()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let listed = Command::new("lsof")
            .args(["-n", "-p", &pid.to_string()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&listed.stdout)
            .lines()
            .filter(|line| line.ends_with(" /dev/ptmx"))
            .count()
    }
}

fn wait_for_ptmx_fds(socket: &Path, done: impl Fn(usize) -> bool) -> usize {
    loop {
        let count = ptmx_fds(serving_pid(socket));
        if done(count) {
            return count;
        }
        thread::sleep(Duration::from_millis(100));
    }
}

// ^ The machine has `kern.tty.ptmx_max` masters (macOS 511) for every process. A session whose
// program ended, or that was closed, must not keep its master, and a handoff must not add any.
#[test]
fn ended_and_closed_sessions_give_their_pty_back_also_through_a_handoff() {
    // ^ More ended sessions than `MAX_HANDOFF_PANES`: they must not block the handoff.
    const ENDED: usize = 66;
    const LIVE: usize = 3;
    // ^ Master, the reader's duplicate and the writer: three descriptors a live pane holds.
    const PER_PANE: usize = 3;
    let mut fixture = Fixture::new();
    let binary = fixture.wsxd();
    let client = start(&mut fixture, &binary);
    let mut commands = Vec::new();
    for index in 0..ENDED {
        commands.push((format!("ended-{index}"), "printf 'bye\\n'".to_string()));
    }
    for index in 0..LIVE {
        commands.push((
            format!("live-{index}"),
            "while IFS= read -r line; do printf '%s\\n' \"$line\"; done".to_string(),
        ));
    }
    let listed = commands
        .iter()
        .map(|(label, command)| (label.as_str(), command.as_str()))
        .collect::<Vec<_>>();
    let panes = sessions(&client, "ptys", &listed);
    while !panes[..ENDED]
        .iter()
        .all(|pane| pane_exited(&client, *pane))
    {
        thread::sleep(Duration::from_millis(50));
    }
    let held = wait_for_ptmx_fds(&fixture.socket, |count| count <= LIVE * PER_PANE);
    assert!(held > 0, "the live panes hold no PTY");

    let old_epoch = lifecycle(&client).epoch;
    let next = fixture.root.join("bin/next-wsxd");
    fs::copy(&binary, &next).unwrap();
    launch_once(&next);
    let identity = binary_identity(&next).unwrap();
    client.call(&prepare_handoff(identity, next, true)).unwrap();
    while !matches!(
        client.call(&Request::LifecycleStatus),
        Ok(Response::Lifecycle(status)) if status.epoch != old_epoch
    ) {
        thread::sleep(Duration::from_millis(100));
    }
    wait_for_ptmx_fds(&fixture.socket, |count| {
        (1..=LIVE * PER_PANE).contains(&count)
    });

    for pane in &panes[ENDED..] {
        let Response::Snapshot(snapshot) = client.call(&Request::Snapshot).unwrap() else {
            panic!("no snapshot");
        };
        let session = snapshot
            .sessions
            .iter()
            .find(|session| session.primary_pane == *pane)
            .unwrap();
        client
            .call(&Request::SessionClose {
                session_id: session.id,
                expected_revision: session.revision,
            })
            .unwrap();
    }
    wait_for_ptmx_fds(&fixture.socket, |count| count == 0);
    client.shutdown().unwrap();
    wait_for_socket_removal(&fixture.socket);
}

// ^ An older wsxd saved no `ends_with_program`: a session whose command is wsx's own
// (`task host`) and whose program ended is closed once by the wsxd it hands off to, and the
// owner's exited session stays (docs/daemon-state-store.md "Sessions that end with their program").
#[test]
fn a_handoff_closes_the_exited_sessions_an_older_wsxd_kept_for_wsx_programs() {
    let mut fixture = Fixture::new();
    let binary = fixture.wsxd();
    let client = start(&mut fixture, &binary);
    let panes = sessions(&client, "legacy", &[("kept", "printf 'bye\\n'")]);
    let worktree_id = match client.call(&Request::Snapshot).unwrap() {
        Response::Snapshot(snapshot) => snapshot.worktrees[0].id,
        response => panic!("unexpected snapshot response: {response:?}"),
    };
    let created = client
        .call(&Request::SessionCreate {
            worktree_id,
            label: "task-9".into(),
            command: ["/bin/sh", "-c", "printf 'bye\\n'", "task", "host", "p", "9"]
                .map(String::from)
                .into(),
            initial_input: None,
            rows: 12,
            cols: 60,
            ends_with_program: false,
        })
        .unwrap();
    assert!(matches!(created, Response::Created { .. }), "{created:?}");
    while !match client.call(&Request::Snapshot).unwrap() {
        Response::Snapshot(snapshot) => snapshot.panes.iter().all(|pane| pane.exited),
        response => panic!("unexpected snapshot response: {response:?}"),
    } {
        thread::sleep(Duration::from_millis(50));
    }
    assert!(pane_exited(&client, panes[0]));

    let old_epoch = lifecycle(&client).epoch;
    let next = fixture.root.join("bin/next-wsxd");
    fs::copy(&binary, &next).unwrap();
    launch_once(&next);
    let identity = binary_identity(&next).unwrap();
    client.call(&prepare_handoff(identity, next, true)).unwrap();
    while !matches!(
        client.call(&Request::LifecycleStatus),
        Ok(Response::Lifecycle(status)) if status.epoch != old_epoch
    ) {
        thread::sleep(Duration::from_millis(100));
    }
    let Response::Snapshot(snapshot) = client.call(&Request::Snapshot).unwrap() else {
        panic!("no snapshot");
    };
    let labels = snapshot
        .sessions
        .iter()
        .map(|session| session.label.as_str())
        .collect::<Vec<_>>();
    assert_eq!(labels, ["kept"]);
    assert_eq!(snapshot.panes.len(), 1);
    client.shutdown().unwrap();
    wait_for_socket_removal(&fixture.socket);
}

/// Make `target` a wsxd that cannot start: a link to a committed script. A script written per
/// test waits for macOS's first-launch check, which under load outlasts the rollback's bound.
fn broken_wsxd(target: &Path) {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/broken-wsxd");
    std::os::unix::fs::symlink(script, target).unwrap();
}

#[test]
fn a_failed_handoff_keeps_its_reason() {
    let mut fixture = Fixture::new();
    let binary = fixture.wsxd();
    let client = start(&mut fixture, &binary);
    let panes = sessions(
        &client,
        "failed",
        &[("live", "printf 'pid=[%s]\\n' $$; exec cat")],
    );
    let target = fixture.root.join("bin/broken-wsxd");
    broken_wsxd(&target);
    let old_epoch = lifecycle(&client).epoch;
    let response = client
        .call(&prepare_handoff(
            binary_identity(&target).unwrap(),
            target,
            true,
        ))
        .unwrap();
    assert!(
        matches!(
            response,
            Response::Replacement {
                disposition: ReplacementDisposition::Stopping,
                ..
            }
        ),
        "{response:?}"
    );
    let failure = loop {
        if let Ok(Response::Lifecycle(status)) = client.call(&Request::LifecycleStatus) {
            if let Some(failure) = status.last_handoff_error.clone() {
                if status.replacement_target.is_none() {
                    assert_eq!(status.epoch, old_epoch);
                    break failure;
                }
            }
        }
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(failure.step, "send");
    assert!(
        failure
            .error
            .contains("the new wsxd exited before it took the handoff"),
        "{failure:?}"
    );
    assert!(failure.unix_ms > 0);
    // The daemon serves as before: the live pane is still there and running.
    assert!(!pane_exited(&client, panes[0]));
    let stream = TerminalStream::connect(&client, panes[0], 202, true, 12, 60).unwrap();
    frame_text(&stream, "pid=[");
    drop(stream);
    client.shutdown().unwrap();
    wait_for_socket_removal(&fixture.socket);
}

// docs/daemon-state-store.md "Live handoff": the old daemon holds its saver for the handoff.
// A rollback must release it. A saver left held never writes again, so the reply of the next
// change would wait for ever.
// docs/daemon-discovery.md "Long paths": a socket that fits a Unix socket path while the
// handoff name `h-<hex>.sock` beside it does not still hands off, through the short folder.
#[test]
fn a_handoff_socket_that_does_not_fit_beside_the_daemon_goes_to_the_short_folder() {
    let mut fixture = Fixture::new();
    // `d.sock~` is the longest name the daemon binds: 102 bytes fit macOS's 103.
    let padding = 102usize
        .checked_sub(fixture.root.as_os_str().len() + "//d.sock~".len() + 1)
        .expect("the repository path leaves no room for a long socket folder");
    let folder = fixture.root.join("p".repeat(padding.max(1)));
    fs::create_dir(&folder).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
    fixture.socket = folder.join("d.sock");
    let beside = folder.join("h-ffffffffffff.sock");
    assert!(
        wsx_core::runtime::check_socket_path(&fixture.socket).is_ok()
            && wsx_core::runtime::check_socket_path(&beside).is_err(),
        "the fixture folder must fit the daemon and not the handoff name"
    );
    let binary = fixture.wsxd();
    let client = start(&mut fixture, &binary);
    let before = lifecycle(&client).epoch;
    let response = client
        .call(&prepare_handoff(
            binary_identity(&binary).unwrap(),
            binary.clone(),
            true,
        ))
        .unwrap();
    assert!(
        matches!(response, Response::Replacement { .. }),
        "{response:?}"
    );
    loop {
        // ^ The socket changes owner during the handoff, so a call can fail on the way.
        if let Ok(Response::Lifecycle(status)) = client.call(&Request::LifecycleStatus) {
            if status.epoch != before {
                assert!(status.last_handoff_error.is_none(), "{status:?}");
                break;
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    client.shutdown().unwrap();
    wait_for_socket_removal(&fixture.socket);
}

#[test]
fn a_rolled_back_handoff_saves_state_again() {
    let mut fixture = Fixture::new();
    let binary = fixture.wsxd();
    let client = start(&mut fixture, &binary);
    sessions(&client, "rollback", &[("before", "exec cat")]);
    let state_file = fixture.root.join("state.json");
    assert!(fs::read_to_string(&state_file).unwrap().contains("before"));
    let target = fixture.root.join("bin/broken-wsxd");
    broken_wsxd(&target);
    let response = client
        .call(&prepare_handoff(
            binary_identity(&target).unwrap(),
            target,
            true,
        ))
        .unwrap();
    assert!(
        matches!(response, Response::Replacement { .. }),
        "{response:?}"
    );
    loop {
        if let Ok(Response::Lifecycle(status)) = client.call(&Request::LifecycleStatus) {
            if status.last_handoff_error.is_some() && status.replacement_target.is_none() {
                break;
            }
        }
        thread::sleep(Duration::from_millis(50));
    }
    // The reply of a change waits for its save: it returns only if the saver runs again.
    sessions(&client, "rollback", &[("after", "exec cat")]);
    let saved = fs::read_to_string(&state_file).unwrap();
    assert!(
        saved.contains("before") && saved.contains("after"),
        "{saved}"
    );
    client.shutdown().unwrap();
    wait_for_socket_removal(&fixture.socket);
}

// docs/agent-orchestration.md: when a resumed agent quits, its supervisor opens a shell in
// the same pane. Clearing the agent's record first can fail (a stale runtime generation, a
// full disk), and the agent can quit in its alternate screen with its keyboard modes on;
// the pane must still get a shell that takes typed keys, not a dead or empty screen.
#[test]
fn a_resumed_agent_that_quits_leaves_a_usable_shell() {
    let mut fixture = Fixture::new();
    let binary = fixture.wsxd();
    let client = start(&mut fixture, &binary);
    let command = format!(
        "SHELL=/bin/sh WSX_RUNTIME_GENERATION=stale exec '{}' __wsx_resume_supervisor -- /bin/sh -c 'printf \"agent-quit\\033[?1049h\\033[>31u\\033[?1000h\"'",
        binary.display()
    );
    let pane = sessions(&client, "resume", &[("agent", &command)])[0];
    let stream = TerminalStream::connect(&client, pane, 300, true, 12, 60).unwrap();
    // Keys as the TUI sends them: the pane's emulator encodes them in its current modes.
    let key = |code, text: &str| {
        TerminalClientMessage::Key(KeyEvent {
            code,
            text: text.into(),
            shift: false,
            control: false,
            alt: false,
            super_key: false,
            repeat: false,
        })
    };
    thread::sleep(Duration::from_millis(500));
    for character in "echo shell-$((40+2))".chars() {
        stream
            .try_send(key(KeyCode::Text, &character.to_string()))
            .unwrap();
    }
    stream.try_send(key(KeyCode::Enter, "")).unwrap();
    frame_text(&stream, "shell-42");
    assert!(!pane_exited(&client, pane));
    drop(stream);
    client.shutdown().unwrap();
    wait_for_socket_removal(&fixture.socket);
}

// ^ docs/daemon-live-upgrade.md "Single requests" and "Terminal streams": a client that opens
// a terminal stream or waits on an exchange while wsxd hands off is not told of a failure.
#[test]
fn opening_a_stream_and_waiting_on_an_exchange_go_on_through_a_handoff() {
    let mut fixture = Fixture::new();
    let binary = fixture.wsxd();
    let client = start(&mut fixture, &binary);
    let pane = sessions(
        &client,
        "wait",
        &[(
            "live",
            "printf 'gen=[%s]\\n' \"$WSX_RUNTIME_GENERATION\"; while IFS= read -r line; do :; done",
        )],
    )[0];
    let stream = TerminalStream::connect(&client, pane, 100, true, 12, 60).unwrap();
    let generation = reported_value(&frame_text(&stream, "gen=["), "gen=[");
    drop(stream);
    assert!(matches!(
        client
            .call(&Request::AgentReport {
                pane_id: pane,
                runtime_generation: Some(generation),
                provider: "pi".into(),
                state: AgentState::Done,
                attached: true,
                presence_id: Some("0d5a3f1e-7a1b-4f3c-9a55-5f2f1d6c8b11".into()),
                conversation_id: None,
                session_ref: None,
                wake_token: None,
                capabilities: AgentCapabilities {
                    prompt: true,
                    lifecycle: true,
                    ..Default::default()
                },
                received: None,
                compacting: false,
                compacted: false,
            })
            .unwrap(),
        Response::Ack { .. }
    ));
    let exchange = match client
        .call(&Request::AgentExchangeCreate {
            pane_id: pane,
            prompt: "hold".into(),
            timeout_ms: 60_000,
            access: Default::default(),
            write_claims: Vec::new(),
            command: false,
            takeover: true,
        })
        .unwrap()
    {
        Response::AgentExchange { exchange, .. } => exchange,
        response => panic!("unexpected exchange response: {response:?}"),
    };

    // The wait is open in the source when the handoff starts; nothing changes the exchange.
    let waiter = {
        let (client, id, revision) = (client.clone(), exchange.id, exchange.revision);
        thread::spawn(move || {
            client.wait_agent_exchange(&Request::AgentExchangeWait {
                exchange_id: id,
                after_revision: revision,
                timeout_ms: 8_000,
                include_frame: false,
            })
        })
    };
    let opening = Arc::new(AtomicBool::new(true));
    let opener = {
        let (client, opening) = (client.clone(), Arc::clone(&opening));
        thread::spawn(move || {
            let mut failures = Vec::new();
            let mut opened = 0;
            while opening.load(Ordering::Acquire) {
                match TerminalStream::connect(&client, pane, 100, true, 12, 60) {
                    Ok(_) => opened += 1,
                    Err(error) => failures.push(error.to_string()),
                }
                // ^ About the pace of a client's opens. Hundreds a second race the old
                // daemon's listener close (`live_handoff.rs` drops it at commit) twice in a
                // row, which the one repeat in `subscribe` does not cover.
                thread::sleep(Duration::from_millis(10));
            }
            (opened, failures)
        })
    };
    thread::sleep(Duration::from_millis(300));
    let old_epoch = lifecycle(&client).epoch;
    let response = client
        .call(&prepare_handoff(
            binary_identity(&binary).unwrap(),
            binary,
            true,
        ))
        .unwrap();
    assert!(
        matches!(&response, Response::Replacement { blockers, .. } if blockers.is_empty()),
        "{response:?}"
    );
    while !matches!(client.call(&Request::LifecycleStatus), Ok(Response::Lifecycle(status)) if status.epoch != old_epoch)
    {
        thread::sleep(Duration::from_millis(25));
    }
    opening.store(false, Ordering::Release);
    let (opened, failures) = opener.join().unwrap();
    assert!(
        failures.is_empty(),
        "opening a stream failed {} times, first: {:?}",
        failures.len(),
        failures.first()
    );
    assert!(opened > 0);
    match waiter.join().unwrap() {
        Ok(Response::AgentExchange {
            exchange: after, ..
        }) => assert_eq!(after.id, exchange.id),
        other => panic!("the wait did not go on through the handoff: {other:?}"),
    }
}

// ^ The repeat must not hide a daemon that died: both calls fail with the dead socket's own
// error (refused or gone), not with a retry or a timeout.
#[test]
fn a_daemon_that_died_is_reported_by_opening_a_stream_and_by_a_wait() {
    let mut fixture = Fixture::new();
    let binary = fixture.wsxd();
    let client = start(&mut fixture, &binary);
    let pane = sessions(&client, "dead", &[("live", "sleep 60")])[0];
    fixture.source.as_mut().unwrap().kill().unwrap();
    fixture.source.as_mut().unwrap().wait().unwrap();
    let dead = |kind: ErrorKind| matches!(kind, ErrorKind::ConnectionRefused | ErrorKind::NotFound);
    let Err(opened) = TerminalStream::connect(&client, pane, 100, true, 12, 60) else {
        panic!("a stream opened on a dead daemon");
    };
    assert!(dead(opened.kind()), "{opened:?}");
    let waited = client
        .wait_agent_exchange(&Request::AgentExchangeWait {
            exchange_id: wsx_core::runtime::AgentExchangeId(1),
            after_revision: 0,
            timeout_ms: 1_000,
            include_frame: false,
        })
        .unwrap_err();
    assert!(dead(waited.kind()), "{waited:?}");
}

/// The parent a process's kernel record names.
#[cfg(target_os = "macos")]
fn parent_pid(pid: libc::pid_t) -> u32 {
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: the kernel writes at most `size` bytes into `info`.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDTBSDINFO,
            0,
            (&mut info as *mut libc::proc_bsdinfo).cast(),
            size,
        )
    };
    assert_eq!(written, size, "{}", std::io::Error::last_os_error());
    info.pbi_ppid
}

// docs/daemon-live-upgrade.md "Adopt": the caller starts the successor itself, so the new wsxd
// runs in the caller's launchd context, and the shell keeps its process.
#[cfg(target_os = "macos")]
#[test]
fn a_caller_started_successor_takes_the_sessions_as_its_own_child() {
    let mut fixture = Fixture::new();
    let binary = fixture.wsxd();
    let client = start(&mut fixture, &binary);
    let pane = sessions(
        &client,
        "adopt",
        &[(
            "live",
            "printf 'pid=[%s]\\n' $$; while IFS= read -r line; do printf 'echo:%s:pid=[%s]\\n' \"$line\" $$; done",
        )],
    )[0];
    let stream = TerminalStream::connect(&client, pane, 100, true, 12, 60).unwrap();
    let pid = reported_pid(&frame_text(&stream, "pid=["));
    let old_epoch = stream.epoch();
    drop(stream);
    let old_daemon = serving_pid(&fixture.socket);

    // ^ The successor has this process's environment, as a launchd job's adopt gives its own.
    for (key, value) in fixture.command(&binary).get_envs() {
        std::env::set_var(key, value.unwrap());
    }
    let outcome = wsx_core::runtime::handoff_to_caller(&client, &binary).unwrap();
    assert!(
        matches!(outcome, wsx_core::runtime::DaemonRestart::Restarted { .. }),
        "{outcome:?}"
    );

    let status = lifecycle(&client);
    assert_ne!(status.epoch, old_epoch);
    assert_eq!(status.launch_context, wsx_core::process::launch_context());
    let new_daemon = serving_pid(&fixture.socket);
    assert_ne!(new_daemon, old_daemon);
    assert_eq!(parent_pid(new_daemon), std::process::id());
    // ^ The boot job runs adopt every minute: a daemon already in the caller's context stays.
    std::env::set_var("WSX_DAEMON_BIN", &binary);
    let kept = wsx_core::runtime::adopt_daemon().unwrap();
    assert!(
        matches!(kept, wsx_core::runtime::DaemonAdopt::Kept { .. }),
        "{kept:?}"
    );
    assert_eq!(lifecycle(&client).epoch, status.epoch);
    assert_eq!(serving_pid(&fixture.socket), new_daemon);

    let restarted = TerminalStream::connect(&client, pane, 101, true, 12, 60).unwrap();
    restarted
        .try_send(TerminalClientMessage::Input(b"after\n".to_vec()))
        .unwrap();
    let output = frame_text(&restarted, "echo:after:pid=[");
    assert_eq!(
        reported_pid(&output[output.find("echo:after").unwrap()..]),
        pid
    );
    drop(restarted);
    client.shutdown().unwrap();
    wait_for_socket_removal(&fixture.socket);
}
