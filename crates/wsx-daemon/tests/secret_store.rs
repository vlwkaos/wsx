//! The secret store end to end (docs/secrets.md "Proof"): values set by the CLI reach a
//! deploy, routines (one an agent added through its broker), a panel and an owner session as
//! env; each stored output holds `‹NAME›` instead, and no file under the wsx state, `.work`, a
//! copy or `$TMPDIR` holds a value's bytes. A task's check gets no stored name; the broker
//! refuses a worker's `wsx secret set` and a chat's `session send-text`. Real wsxd and wsx, a
//! throwaway keychain, the fake Claude.

#![cfg(target_os = "macos")]

mod secret;

use secret::Fixture;
use serde_json::Value;
use std::{fs, path::Path};

const GLOBAL_TOKEN: &str = "ghp_global_7Qx2LmN9pR4sT8vW";
const DEMO_TOKEN: &str = "ghp_demo_3Kd8FjH1zY6cB0nM";
const DEPLOY_KEY: &str = "dk_live_5Gt9QwE2rT7yU4iO";
/// Prints DEPLOY_KEY whole, then split across two writes 0.3 s apart, then a mark of
/// GITHUB_TOKEN that tells which list's value the command got.
const PRINT: &str = r#"echo "whole $DEPLOY_KEY"; printf %s "$DEPLOY_KEY" | cut -c1-9 | tr -d "\n"; sleep 0.3; printf %s "$DEPLOY_KEY" | cut -c10-; echo "gh $(printf %s "$GITHUB_TOKEN" | shasum | cut -c1-40)""#;
const REDACTED: &str = "whole ‹DEPLOY_KEY›\n‹DEPLOY_KEY›\n";

/// The deploy fails first (exit 3, its output kept). Run again, it restarts the fixture's wsxd,
/// which started it, and prints once more after that: a deploy outlives the wsxd it ran under.
/// A deploy's environment has no `WSX_*` but `WSX_HOME`, so it names the fixture's own.
fn config() -> String {
    let deploy = format!(
        "{PRINT}; if [ -e {{root}}/t/deployed-once ]; then WSX_SOCKET={{root}}/d.sock WSX_DAEMON_BIN={} \
         WSX_SECRET_KEYCHAIN={{root}}/t/secrets.keychain-db WSX_EXIT_WITH_PID={} {} daemon restart \
         && echo \"restarted $DEPLOY_KEY\"; exit $?; fi; touch {{root}}/t/deployed-once; exit 3",
        env!("CARGO_BIN_EXE_wsxd"),
        std::process::id(),
        secret::wsx_binary().display(),
    );
    format!(
        "  checks:\n    - \"env\"\n  deploy:\n    command: {deploy:?}\n    approve: true\npanels:\n  - name: leak\n    command: [\"/bin/sh\", \"-c\", {PRINT:?}]\n",
    )
}

/// The text of chat `demo`'s reply to what we said, once it comes.
fn say(fixture: &Fixture, text: &str) -> String {
    let said = fixture.json(&["chat", "say", "--to", "demo", text, "--json"]);
    let id = said["id"].as_u64().expect("message id");
    fixture.wait("the lead's reply", || {
        let log = fixture.json(&["chat", "read", "--chat", "demo", "--json"]);
        log["entries"]
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|entry| {
                let answers = entry["kind"] == "reply"
                    && entry["answers"]
                        .as_array()
                        .is_some_and(|to| to.contains(&id.into()));
                answers.then(|| entry["text"].as_str().unwrap_or_default().to_string())
            })
    })
}

fn routine_output(fixture: &Fixture, mark: &str) -> String {
    fixture.wait(&format!("a routine's stored output with {mark:?}"), || {
        fixture
            .files_holding(&fixture.root, mark.as_bytes())
            .into_iter()
            .find(|path| path.ends_with("stdout.log"))
            .map(|path| fs::read_to_string(path).expect("the run's stdout"))
    })
}

#[test]
fn values_reach_project_commands_and_nothing_stored_holds_one() {
    let fixture = Fixture::new(&config());
    let demo = fixture.root.join("demo");

    // ^ A list is always named; a value goes in by stdin, never by an argument.
    let unnamed = fixture.wsx_in(&["secret", "set", "GITHUB_TOKEN"], GLOBAL_TOKEN);
    assert_eq!(unnamed.status.code(), Some(2), "{unnamed:?}");
    let set = fixture.wsx_in(&["secret", "set", "GITHUB_TOKEN", "--global"], GLOBAL_TOKEN);
    assert!(set.status.success(), "{set:?}");
    let lines = format!(
        "# demo's\nexport GITHUB_TOKEN={DEMO_TOKEN}\nDEPLOY_KEY=\"{DEPLOY_KEY}\"\nnot a pair\n"
    );
    let set = fixture.wsx_in(&["secret", "set", "-p", "demo"], &lines);
    assert!(set.status.success(), "{set:?}");
    assert!(
        String::from_utf8_lossy(&set.stderr).contains("line 4 skipped"),
        "{set:?}"
    );
    fixture.ok(&["secret", "sessions", "on", "-p", "demo"]);
    let listed = fixture.ok(&["secret", "list", "-p", "demo"]);
    for line in ["GITHUB_TOKEN", "DEPLOY_KEY", "new sessions get these: on"] {
        assert!(listed.contains(line), "{listed}");
    }
    assert!(
        !listed.contains("global"),
        "demo overrides Global's one name: {listed}"
    );

    // ^ The store is one item of the throwaway keychain, and its names are inside it.
    let dump = fixture
        .command(Path::new("/usr/bin/security"))
        .arg("dump-keychain")
        .arg(&fixture.keychain)
        .output()
        .expect("dump the keychain");
    let dump = String::from_utf8_lossy(&dump.stdout);
    assert_eq!(
        dump.matches("\"svce\"<blob>=\"wsx secrets\"").count(),
        1,
        "{dump}"
    );
    assert!(
        !dump.contains("GITHUB_TOKEN") && !dump.contains(DEPLOY_KEY),
        "{dump}"
    );

    // ^ An owner session of demo, whose switch is on, has demo's values.
    let session = fixture.json(&[
        "session",
        "create",
        "-p",
        "demo",
        "--command",
        &format!(
            "printf %s \"$GITHUB_TOKEN\" | shasum | cut -c1-40 > {}",
            fixture.root.join("t/session-sum").display()
        ),
        "--json",
    ]);
    let sum = fixture.wait("the session's mark", || {
        fs::read_to_string(fixture.root.join("t/session-sum"))
            .ok()
            .filter(|text| text.ends_with('\n'))
    });
    assert_eq!(sum.trim(), fixture.sum(DEMO_TOKEN));

    // ^ Routines: each project's gets its own list's value, Global's where it has none.
    for project in ["demo", "other"] {
        fixture.ok(&[
            "routine",
            "add",
            "leak",
            "--cron",
            "0 0 1 1 *",
            "--arg=/bin/sh",
            "--arg=-c",
            &format!("--arg={PRINT}"),
            "-p",
            project,
        ]);
        fixture.ok(&["routine", "run", "leak", "-p", project]);
    }
    let own = routine_output(&fixture, &format!("gh {}", fixture.sum(DEMO_TOKEN)));
    assert!(own.starts_with(REDACTED), "{own}");
    let global = routine_output(&fixture, &format!("gh {}", fixture.sum(GLOBAL_TOKEN)));
    assert!(
        global.starts_with("whole \ngh "),
        "other has no DEPLOY_KEY: {global}"
    );

    // ^ A panel's result.
    let client = wsx_core::runtime::Client::new(fixture.socket());
    let panel = fixture.wait("the panel's result", || {
        let view = wsx_core::panel::request(
            &client,
            Some(&demo),
            wsx_core::panel::Action::Get {
                name: "leak".into(),
                run: false,
            },
        )
        .expect("the panel");
        let text = serde_json::to_string(&view).expect("JSON");
        if !text.contains("\"output\"") {
            let _ = wsx_core::panel::request(
                &client,
                Some(&demo),
                wsx_core::panel::Action::Get {
                    name: "leak".into(),
                    run: true,
                },
            );
        }
        text.contains("gh ").then_some(text)
    });
    assert!(
        panel.contains("whole ‹DEPLOY_KEY›\\n‹DEPLOY_KEY›\\n"),
        "{panel}"
    );

    // ^ A deploy runs in wsxd with the values; its kept output is redacted.
    fixture.ok(&[
        "project", "deploy", "-p", "demo", "--commit", "main", "--json",
    ]);
    let deployed = fixture.wait("the deploy's record", || {
        let status = fixture.json(&["project", "deployed", "-p", "demo", "--json"]);
        status["deploy"]["failed"]["output"]
            .as_str()
            .map(str::to_string)
    });
    assert!(deployed.contains(REDACTED.trim_end()), "{deployed}");
    assert!(
        deployed.contains(&format!("gh {}", fixture.sum(DEMO_TOKEN))),
        "{deployed}"
    );

    // ^ A routine the lead adds through its broker on the owner's word gets values too; its
    // stored output and its event show the name.
    fixture.ok(&["chat", "new", "demo"]);
    let added = say(
        &fixture,
        "add the agent routine\nRUN wsx project routine add agent --cron '0 0 1 1 *' --arg=/bin/sh --arg=-c --arg='echo \"agent $DEPLOY_KEY\"' --owner-said OWNER_SAID -p demo --json",
    );
    assert!(added.contains("-> 0 "), "{added}");
    // ^ The chat's own session is wsx's, not the owner's: with demo's switch on, its runner, and
    // every command its broker runs for the agent, has no stored name.
    let processes = fixture
        .command(Path::new("/bin/ps"))
        .args(["-wwEAx", "-o", "command="])
        .output()
        .expect("run ps");
    let home = format!("HOME={}", fixture.root.join("home").display());
    let runners: Vec<String> = String::from_utf8_lossy(&processes.stdout)
        .lines()
        .filter(|line| line.contains(" task chat-host ") && line.contains(&home))
        .map(str::to_string)
        .collect();
    assert!(
        !runners.is_empty(),
        "no chat runner with its environment: {processes:?}"
    );
    for runner in &runners {
        assert!(
            !runner.contains(" GITHUB_TOKEN=") && !runner.contains(" DEPLOY_KEY="),
            "{runner}"
        );
    }
    fixture.ok(&["routine", "run", "agent", "-p", "demo"]);
    let agent = routine_output(&fixture, "agent ");
    assert_eq!(agent.trim(), "agent ‹DEPLOY_KEY›");
    fixture.wait("the routine's event in the chat", || {
        let log = fixture.ok(&["chat", "read", "--chat", "demo", "--json"]);
        log.contains("agent ‹DEPLOY_KEY›").then_some(())
    });

    // ^ The broker: a chat's `secret set` and its `session send-text` into a session that has
    // values exit 2.
    let refused = say(
        &fixture,
        "RUN wsx secret set STOLEN --global < /dev/null\nRUN wsx secret list -p demo",
    );
    assert!(refused.contains("-> 2 "), "{refused}");
    assert!(
        refused.contains("-> 0 ") && refused.contains("DEPLOY_KEY"),
        "{refused}"
    );
    let typed = say(
        &fixture,
        &format!(
            "RUN wsx session send-text {} 'env' -p demo",
            session["session_id"]
        ),
    );
    assert!(typed.contains("-> 2 "), "{typed}");

    // ^ A task's check gets no stored name, though its host started with them; the worker's
    // `wsx secret set` exits 2.
    fs::write(
        fixture.root.join("probe.py"),
        "import json, subprocess, sys\n\
         ran = subprocess.run(['wsx', 'secret', 'set', 'STOLEN', '--global'], stdin=subprocess.DEVNULL, capture_output=True, text=True)\n\
         json.dump({'code': ran.returncode, 'stderr': ran.stderr}, open(sys.argv[2], 'w'))\n",
    )
    .expect("the probe");
    let new = fixture
        .command(&secret::wsx_binary())
        .env("GITHUB_TOKEN", DEMO_TOKEN)
        .env("DEPLOY_KEY", DEPLOY_KEY)
        .args([
            "task",
            "new",
            &format!(
                "WORK w.txt PROBE {} - probe.json",
                fixture.root.join("probe.py").display()
            ),
            "-p",
            "demo",
            "--json",
        ])
        .output()
        .expect("wsx task new");
    assert!(new.status.success(), "{new:?}");
    let task: Value = serde_json::from_slice(&new.stdout).expect("task JSON");
    let id = task["id"].to_string();
    fixture.wait("the task's checks", || {
        let task = fixture.json(&["task", "show", &id, "-p", "demo", "--json"]);
        matches!(task["state"].as_str(), Some("ready" | "failed")).then_some(())
    });
    let trace = fs::read_to_string(fixture.root.join("fake-claude.trace")).unwrap_or_default();
    let probe = trace
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find_map(|line| line.get("probe").cloned())
        .unwrap_or_else(|| panic!("no probe: {trace}"));
    assert_eq!(probe["code"], 2, "{probe}");
    let checked = fixture.files_holding(&fixture.root.join("state"), b"PATH=");
    assert!(!checked.is_empty(), "no check log under the state");
    for log in &checked {
        let text = fs::read_to_string(log).unwrap_or_default();
        assert!(
            !text.contains("GITHUB_TOKEN=") && !text.contains("DEPLOY_KEY="),
            "{}: {text}",
            log.display()
        );
    }

    // ^ A deploy that restarts wsxd: its supervisor is no child of a connection, so the run
    // goes on, is recorded as a success, and its output is redacted.
    fixture.ok(&[
        "project", "deploy", "-p", "demo", "--commit", "main", "--json",
    ]);
    fixture.wait("the restarting deploy's success", || {
        let status = fixture.json(&["project", "deployed", "-p", "demo", "--json"]);
        status["deploy"]["commit"].as_str().map(|_| ())
    });
    let restarted = fixture.wait("the deploy's output", || {
        fixture
            .files_holding(&fixture.root, "restarted ‹".as_bytes())
            .into_iter()
            .find_map(|path| fs::read_to_string(path).ok())
    });
    assert!(
        restarted.contains("restarted ‹DEPLOY_KEY›") && restarted.contains(REDACTED.trim_end()),
        "{restarted}"
    );

    // ^ Nothing stored holds a value: wsx's state, the checkouts' .work, task copies, $TMPDIR
    // (the throwaway keychain in it too, which holds them encrypted).
    fixture.ok(&["daemon", "stop", "--force"]);
    for value in [GLOBAL_TOKEN, DEMO_TOKEN, DEPLOY_KEY] {
        let found = fixture.files_holding(&fixture.root, value.as_bytes());
        assert!(found.is_empty(), "{value} is in {found:?}");
    }
}
