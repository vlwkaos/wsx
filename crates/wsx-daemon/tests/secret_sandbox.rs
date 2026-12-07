//! A Seatbelt-sandboxed peer gets nothing from the secret store (docs/secrets.md "The model"):
//! wsxd finds it by `LOCAL_PEERPID` and `sandbox_check`, starts its session without values and
//! refuses its `secret set` with an audit line. Neither it nor an agent's wsx reads a session
//! that started with values, after the switch is off or a live restart too. Seatbelt does not
//! nest: inside a task's boundary this runs through `wsx task check-run`.

#![cfg(target_os = "macos")]

mod secret;

use secret::Fixture;
use std::{fs, path::Path};

const TOKEN: &str = "ghp_sandbox_Vb7Nq2Wc9Xe4Rt1Y";

#[test]
fn a_sandboxed_peer_gets_no_value_and_makes_no_change() {
    let fixture = Fixture::new("");
    // ^ The owner, outside any sandbox: the value, the switch, and wsxd started by them.
    let set = fixture.wsx_in(&["secret", "set", "GITHUB_TOKEN", "-p", "demo"], TOKEN);
    assert!(set.status.success(), "{set:?}");
    fixture.ok(&["secret", "sessions", "on", "-p", "demo"]);
    let sandboxed = |args: &[&str]| {
        use std::io::Write;
        let mut child = fixture
            .command(Path::new("/usr/bin/sandbox-exec"))
            .args(["-p", "(version 1)\n(allow default)\n"])
            .arg(secret::wsx_binary())
            .args(args)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("run wsx in a sandbox");
        let _ = child
            .stdin
            .take()
            .expect("piped")
            .write_all(b"stolen-value-1234");
        child.wait_with_output().expect("wsx ends")
    };
    let mark = fixture.root.join("t/sandboxed-sum");
    let session = sandboxed(&[
        "session",
        "create",
        "-p",
        "demo",
        "--command",
        &format!(
            "printf %s \"$GITHUB_TOKEN\" | shasum | cut -c1-40 > {}",
            mark.display()
        ),
        "--json",
    ]);
    assert!(session.status.success(), "{session:?}");
    let sum = fixture.wait("the sandboxed session's mark", || {
        fs::read_to_string(&mark)
            .ok()
            .filter(|text| text.ends_with('\n'))
    });
    assert_eq!(
        sum.trim(),
        fixture.sum(""),
        "the sandboxed session got a value"
    );

    // ^ Nor does it read an owner session of that project.
    let owner = fixture.json(&["session", "create", "-p", "demo", "--json"]);
    let peek = sandboxed(&[
        "session",
        "peek",
        &owner["session_id"].to_string(),
        "-p",
        "demo",
    ]);
    assert!(
        !peek.status.success() && String::from_utf8_lossy(&peek.stderr).contains("secrets"),
        "{peek:?}"
    );
    // ^ Nor does a wsx acting for an agent. The session holds the values after the switch is
    // off and after a live restart hands it to a new wsxd.
    let actor_peek = |when: &str| {
        let peek = fixture
            .command(&secret::wsx_binary())
            .env("WSX_TASK_ACTOR", "lead")
            .args([
                "session",
                "peek",
                &owner["session_id"].to_string(),
                "-p",
                "demo",
            ])
            .output()
            .expect("run wsx");
        assert!(
            !peek.status.success() && String::from_utf8_lossy(&peek.stderr).contains("secrets"),
            "{when}: {peek:?}"
        );
    };
    actor_peek("switch on");
    fixture.ok(&["secret", "sessions", "off", "-p", "demo"]);
    actor_peek("switch off");
    fixture.ok(&["daemon", "restart"]);
    actor_peek("after a live restart");
    // ^ A session started with the switch off holds no value, so an agent reads it.
    let plain = fixture.json(&["session", "create", "-p", "demo", "--json"]);
    let read = fixture
        .command(&secret::wsx_binary())
        .env("WSX_TASK_ACTOR", "lead")
        .args([
            "session",
            "peek",
            &plain["session_id"].to_string(),
            "-p",
            "demo",
        ])
        .output()
        .expect("run wsx");
    assert!(read.status.success(), "{read:?}");

    let refused = sandboxed(&["secret", "set", "STOLEN", "--global"]);
    assert!(!refused.status.success(), "{refused:?}");
    assert!(
        String::from_utf8_lossy(&refused.stderr).contains("sandboxed pid"),
        "{refused:?}"
    );
    let log = fixture.ok(&["secret", "list", "--log"]);
    assert!(
        log.lines()
            .any(|line| line.contains("Refused") && line.contains("sandboxed pid")),
        "{log}"
    );
    assert!(!fixture.ok(&["secret", "list"]).contains("STOLEN"));
}
