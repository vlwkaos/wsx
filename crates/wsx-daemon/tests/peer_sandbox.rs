//! A Seatbelt-sandboxed peer neither stops nor replaces wsxd, and closes only what its own
//! sandbox created (docs/daemon-live-upgrade.md "Who may stop or replace wsxd"). Seatbelt does
//! not nest: inside a task's boundary this runs through `wsx task check-run`.

#![cfg(target_os = "macos")]

mod secret;

use secret::Fixture;
use std::{
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, ChildStdin, ChildStdout, Output, Stdio},
};
use wsx_core::runtime::{
    encode_line, Client, PaneId, Request, Response, SessionId, Snapshot, SplitAxis,
    DAEMON_REVISION, PROTOCOL_VERSION,
};

const PROFILE: &str = "(version 1)\n(allow default)\n";

/// A connection of a sandboxed process: `nc` under `sandbox-exec`, a sandbox of its own.
struct Confined {
    nc: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Confined {
    fn connect(fixture: &Fixture, protocol: u32) -> Self {
        Self::start(fixture, PROFILE, &fixture.socket(), protocol)
    }

    fn start(fixture: &Fixture, profile: &str, socket: &Path, protocol: u32) -> Self {
        let mut nc = fixture
            .command(Path::new("/usr/bin/sandbox-exec"))
            .args(["-p", profile, "/usr/bin/nc", "-U"])
            .arg(socket)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("run nc in a sandbox");
        let input = nc.stdin.take().expect("piped");
        let output = BufReader::new(nc.stdout.take().expect("piped"));
        let mut confined = Self { nc, input, output };
        let hello = confined.ask(&Request::Hello {
            protocol,
            actor: None,
        });
        assert!(matches!(hello, Response::Hello { .. }), "{hello:?}");
        confined
    }

    fn ask(&mut self, request: &Request) -> Response {
        self.input
            .write_all(&encode_line(request).expect("a request"))
            .expect("send");
        let mut line = String::new();
        self.output.read_line(&mut line).expect("receive");
        serde_json::from_str(&line).unwrap_or_else(|error| panic!("{request:?}: {error}: {line:?}"))
    }
}

impl Drop for Confined {
    fn drop(&mut self) {
        let _ = self.nc.kill();
        let _ = self.nc.wait();
    }
}

/// `program <args>` with the fixture's environment, in a sandbox of its own.
fn sandboxed(fixture: &Fixture, program: &Path, args: &[&str]) -> Output {
    fixture
        .command(Path::new("/usr/bin/sandbox-exec"))
        .args(["-p", PROFILE])
        .arg(program)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .expect("run in a sandbox")
}

fn refused(response: &Response) -> bool {
    matches!(response, Response::Error(error) if error.code == "sandboxed_peer")
}

fn refused_by_wsx(output: &Output) -> bool {
    !output.status.success()
        && String::from_utf8_lossy(&output.stderr).contains("sandboxed_peer: a sandboxed process")
}

fn snapshot(client: &Client) -> Snapshot {
    match client.call(&Request::Snapshot).expect("wsxd answers") {
        Response::Snapshot(snapshot) => snapshot,
        other => panic!("{other:?}"),
    }
}

fn pane_revision(client: &Client, id: PaneId) -> u64 {
    snapshot(client)
        .panes
        .iter()
        .find(|pane| pane.id == id)
        .expect("the pane")
        .revision
}

#[test]
fn a_sandboxed_peer_stops_nothing_and_closes_only_its_own() {
    let fixture = Fixture::new("");
    // ^ The owner, outside any sandbox, starts wsxd and a session.
    let created = fixture.json(&["session", "create", "-p", "demo", "--json"]);
    let client = Client::new(fixture.socket());
    let first = snapshot(&client);
    let owned = SessionId(created["session_id"].as_u64().expect("a session id"));
    let session = first
        .sessions
        .iter()
        .find(|session| session.id == owned)
        .expect("the owner's session");
    let (owned_pane, session_revision) = (session.primary_pane, session.revision);

    // ^ Stop and handoff, also as a build of another protocol, which wsxd serves one of these.
    let handoff = Request::PrepareHandoff {
        target_binary_id: "99.0.0:1:2:3:9".into(),
        target_version: "99.0.0".into(),
        target_protocol: PROTOCOL_VERSION,
        target_daemon_revision: DAEMON_REVISION + 1,
        executable: env!("CARGO_BIN_EXE_wsxd").into(),
        restart: true,
        successor: None,
    };
    for protocol in [PROTOCOL_VERSION, PROTOCOL_VERSION + 1] {
        for request in [&Request::Shutdown, &handoff] {
            let answer = Confined::connect(&fixture, protocol).ask(request);
            assert!(refused(&answer), "{protocol} {request:?}: {answer:?}");
        }
    }
    let wsx = secret::wsx_binary();
    for args in [
        ["daemon", "stop", "--force"].as_slice(),
        &["daemon", "restart"],
    ] {
        let output = sandboxed(&fixture, &wsx, args);
        assert!(refused_by_wsx(&output), "{args:?}: {output:?}");
    }

    // ^ The owner's session and pane stay, also for a sandbox that split a pane into it.
    let mut mine = Confined::connect(&fixture, PROTOCOL_VERSION);
    let split = mine.ask(&Request::PaneSplit {
        session_id: owned,
        target: owned_pane,
        axis: SplitAxis::Horizontal,
        label: "mine".into(),
        command: Vec::new(),
        initial_input: None,
        rows: 24,
        cols: 80,
        expected_revision: session_revision,
    });
    let Response::Created { id, .. } = split else {
        panic!("{split:?}")
    };
    let split = PaneId(id);
    let revision = snapshot(&client)
        .sessions
        .iter()
        .find(|session| session.id == owned)
        .expect("the owner's session")
        .revision;
    let close_session = Request::SessionClose {
        session_id: owned,
        expected_revision: revision,
    };
    let answer = mine.ask(&close_session);
    assert!(refused(&answer), "{answer:?}");
    let answer = mine.ask(&Request::PaneClose {
        pane_id: owned_pane,
        expected_revision: pane_revision(&client, owned_pane),
    });
    assert!(refused(&answer), "{answer:?}");
    // ^ Another sandbox closes nothing this one made; this one does.
    let close_split = Request::PaneClose {
        pane_id: split,
        expected_revision: pane_revision(&client, split),
    };
    let answer = Confined::connect(&fixture, PROTOCOL_VERSION).ask(&close_split);
    assert!(refused(&answer), "{answer:?}");
    let answer = mine.ask(&close_split);
    assert!(matches!(answer, Response::Ack { .. }), "{answer:?}");

    // ^ A sandbox is every process under its first one: a later command deletes what an
    // earlier one created; a command of another sandbox does not.
    let script = format!(
        "'{wsx}' session create -p demo --name mine && '{wsx}' session delete mine -p demo",
        wsx = wsx.display()
    );
    let output = sandboxed(&fixture, Path::new("/bin/sh"), &["-c", &script]);
    assert!(output.status.success(), "{output:?}");
    let left = sandboxed(
        &fixture,
        &wsx,
        &["session", "create", "-p", "demo", "--name", "left"],
    );
    assert!(left.status.success(), "{left:?}");
    let output = sandboxed(&fixture, &wsx, &["session", "delete", "left", "-p", "demo"]);
    assert!(refused_by_wsx(&output), "{output:?}");

    // ^ The same wsxd serves, and the owner deletes any session and stops it.
    let last = snapshot(&client);
    assert_eq!(last.epoch, first.epoch);
    assert!(last.sessions.iter().any(|session| session.id == owned));
    fixture.ok(&["session", "delete", "left", "-p", "demo"]);
    fixture.ok(&["daemon", "stop", "--force"]);
    assert!(client.call(&Request::Snapshot).is_err());
}

/// An agent's boundary is told by its process, so no path to the socket serves it: wsxd would
/// start its command outside the boundary.
#[test]
fn an_agent_gets_nothing_by_any_path_to_the_socket() {
    let fixture = Fixture::new("");
    fixture.json(&["session", "create", "-p", "demo", "--json"]);
    let client = Client::new(fixture.socket());
    let first = snapshot(&client);
    let mark = format!(
        "{PROFILE}(deny mach-lookup (global-name \"{}\"))\n",
        wsx_core::runtime::AGENT_MARK.to_string_lossy()
    );
    // ^ The agent makes the hard link itself, as it could in a folder it writes.
    let linked = fixture.socket().with_file_name("h.sock");
    let made = fixture
        .command(Path::new("/usr/bin/sandbox-exec"))
        .args(["-p", &mark, "/bin/ln"])
        .args([&fixture.socket(), &linked])
        .status()
        .expect("run ln in a sandbox");
    assert!(made.success(), "no hard link to try: {made:?}");
    let create = Request::SessionCreate {
        worktree_id: first.worktrees[0].id,
        label: "escaped".into(),
        command: vec!["/usr/bin/true".into()],
        initial_input: None,
        rows: 24,
        cols: 80,
        ends_with_program: false,
    };
    for socket in [fixture.socket(), linked] {
        for protocol in [PROTOCOL_VERSION, PROTOCOL_VERSION + 1] {
            for request in [&Request::Shutdown, &create, &Request::Snapshot] {
                let answer = Confined::start(&fixture, &mark, &socket, protocol).ask(request);
                assert!(refused(&answer), "{socket:?} {protocol}: {answer:?}");
            }
        }
    }
    let last = snapshot(&client);
    assert_eq!(last.epoch, first.epoch);
    assert_eq!(last.sessions.len(), first.sessions.len());
    fixture.ok(&["daemon", "stop", "--force"]);
}
