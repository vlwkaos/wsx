//! The session chat follows the pane's live runtime (docs/web-client-chat.md "Queue and Stop").
//! wsxd restarts cold and resumes the pane's agent in a new runtime generation; the agent keeps
//! its identity, and the chat's earlier exchange, finished on the old runtime, stays retained.
//! The next message from the page goes to the new runtime in a new exchange instead of
//! failing `stale_runtime` on the old one. Real wsxd, real `wsx web serve`, real
//! `wsx agent report` as the agent's hook runs it.

#![cfg(target_os = "macos")]

mod common;

use common::{link_script, web::serve_with, Fixture};
use serde_json::{json, Value};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

/// Wait for `test` to give a value, or fail naming `what`.
fn until<T>(what: &str, mut test: impl FnMut() -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(value) = test() {
            return value;
        }
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The runtime generation written to `file`, once it differs from `old`.
fn generation(file: &Path, old: Option<&str>) -> String {
    until("a runtime generation", || {
        let text = fs::read_to_string(file).ok()?.trim().to_string();
        (!text.is_empty() && Some(text.as_str()) != old).then_some(text)
    })
}

/// A Codex hook's report for `pane`, inside runtime `generation`.
fn report(fixture: &Fixture, pane: u64, generation: &str, state: &str) {
    let wsx = Path::new(env!("CARGO_BIN_EXE_wsx"));
    let done = fixture
        .command(wsx)
        .env("WSX_RUNTIME_GENERATION", generation)
        .args(["agent", "report", &pane.to_string(), "--provider", "codex"])
        .args(["--state", state, "--session-id", "codex-session-1"])
        .args(["--prompt", "--resume", "--lifecycle"])
        .output()
        .expect("run wsx agent report");
    assert!(done.status.success(), "report {state}: {done:?}");
}

fn exchange(fixture: &Fixture, id: u64) -> Value {
    fixture.json(&["agent", "inspect", &id.to_string(), "--json"])["exchange"].clone()
}

#[test]
fn a_message_after_a_cold_restart_goes_to_the_resumed_runtime() {
    let fixture = Fixture::new();
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let file = fixture.root.join("generation");
    // ^ The first shell writes its generation as the agent's hook would read it.
    let write = format!("printf %s \"$WSX_RUNTIME_GENERATION\" > {}", file.display());
    let made = fixture.json(&[
        "session",
        "create",
        "-p",
        "demo",
        "--name",
        "chat",
        "--json",
        "--command",
        &write,
    ]);
    let session = made["session_id"].as_u64().expect("a session id");
    let pane = made["pane_id"].as_u64().expect("a pane id");
    let first = generation(&file, None);
    report(&fixture, pane, &first, "idle");

    let (_server, site) = serve_with(&fixture, ", \"chat_send\", \"agent_write\"", "");
    let send = |text: &str| -> Value {
        let (status, _, body) = site.request(
            "POST",
            &format!("/api/chat/{session}/send"),
            Some(&json!({ "text": text })),
        );
        assert_eq!(status, 200, "send {text}: {body}");
        serde_json::from_str(&body).expect("a send answer")
    };

    let one = send("true");
    let before = one["exchange"]["id"]
        .as_u64()
        .unwrap_or_else(|| panic!("not delivered: {one}"));
    report(&fixture, pane, &first, "working");
    report(&fixture, pane, &first, "done");
    until("the first exchange to finish", || {
        (exchange(&fixture, before)["state"] == "done_observed").then_some(())
    });

    // wsxd stops; the next start recovers the pane and resumes Codex in a new generation.
    link_script("resumed-agent", &fixture.root.join("bin/codex"));
    let config = fixture
        .root
        .join("home/Library/Application Support/wsx/config-v2.toml");
    let text = fs::read_to_string(&config).unwrap();
    assert!(text.contains("resume_agents_on_restore = false"), "{text}");
    fs::write(
        &config,
        text.replace(
            "resume_agents_on_restore = false",
            "resume_agents_on_restore = true",
        ),
    )
    .unwrap();
    let stopped = fixture.wsx(&["daemon", "stop", "--force"]);
    assert!(stopped.status.success(), "{stopped:?}");
    let started = fixture.wsx(&["status", "--json"]);
    assert!(started.status.success(), "{started:?}");
    let second = generation(&file, Some(&first));
    report(&fixture, pane, &second, "idle");

    let two = send("true");
    assert!(
        two["queued"]["failed"].is_null(),
        "the message failed: {}",
        two["queued"]["failed"]
    );
    let after = two["exchange"]["id"]
        .as_u64()
        .unwrap_or_else(|| panic!("not delivered: {two}"));
    assert_ne!(after, before, "a new exchange carries the message");
    let delivered = exchange(&fixture, after);
    assert_eq!(delivered["runtime_generation"], second.as_str());
    // ^ The case the page met: the agent kept its identity, so the old exchange looked
    // continuable.
    assert_eq!(
        delivered["agent_id"],
        exchange(&fixture, before)["agent_id"]
    );
}
