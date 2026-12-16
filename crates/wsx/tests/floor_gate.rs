//! A turn on the local model fails at once, with the reason, when the model's endpoint does not
//! answer: a chat on the floor, and the stand-in's note while the lead waits for a limit. The
//! endpoint is a loopback port that answers `/health` and never answers `/v1/models`, as kaos
//! serve did while macOS held its drive. Real host and CLI. ref: docs/local-model.md
mod common;

use common::Fixture;
use serde_json::Value;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

const REASON: &str = "/v1/models gave no answer in 10 s";

/// Answers `/health` 200 and holds every other request open.
fn half_dead_endpoint() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        let mut held = Vec::new();
        for stream in listener.incoming().flatten() {
            // ^ The whole head is read: a close with request bytes unread resets the connection.
            let mut lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let path = lines
                .next()
                .and_then(|line| line.split_whitespace().nth(1).map(str::to_string));
            lines.find(|line| line.is_empty());
            match path.as_deref() {
                Some("/health") => {
                    let _ = (&stream).write_all(b"HTTP/1.0 200 OK\r\n\r\nok");
                }
                _ => held.push(stream),
            }
        }
    });
    url
}

fn entries(fixture: &Fixture, chat: &str) -> Vec<Value> {
    let log = fixture
        .root
        .join("state/wsx/tasks/chats")
        .join(chat)
        .join("log.jsonl");
    std::fs::read_to_string(log)
        .unwrap_or_default()
        .lines()
        .filter_map(|line| serde_json::from_str(line).ok())
        .collect()
}

/// The first entry of `chat` that `test` takes, within 45 s.
fn wait_entry(fixture: &Fixture, chat: &str, test: impl Fn(&Value) -> bool) -> Value {
    let deadline = Instant::now() + Duration::from_secs(45);
    loop {
        let all = entries(fixture, chat);
        if let Some(found) = all.iter().find(|entry| test(entry)) {
            return found.clone();
        }
        assert!(Instant::now() < deadline, "no such entry in {all:?}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

fn text<'a>(entry: &'a Value, key: &str) -> &'a str {
    entry[key].as_str().unwrap_or_default()
}

#[test]
fn a_dead_local_endpoint_fails_a_floor_turn_and_the_stand_in_with_the_reason() {
    let fixture = Fixture::new();
    let url = half_dead_endpoint();
    let key = fixture.root.join("local-model-key");
    std::fs::write(&key, "secret\n").unwrap();
    // SAFETY: nextest runs this test in its own process; the hosts it starts inherit these.
    unsafe {
        std::env::set_var("LOCAL_MODEL_URL", &url);
        std::env::set_var("LOCAL_MODEL_KEY_FILE", &key);
    }
    let reason = format!("the local model does not answer at {url}: {REASON}");

    // ^ A chat whose own agent is the floor: the launch asks the endpoint first.
    let made = fixture.wsx(&["chat", "new", "brain", "--agent", "local-model"]);
    assert!(made.status.success(), "{made:?}");
    let said = Instant::now();
    fixture.json(&["chat", "say", "--to", "brain", "hello", "--json"]);
    let stopped = wait_entry(&fixture, "brain", |entry| entry["kind"] == "stopped");
    assert!(
        said.elapsed() < Duration::from_secs(30),
        "{:?}",
        said.elapsed()
    );
    assert!(text(&stopped, "reason").contains(&reason), "{stopped}");
    let push = wait_entry(&fixture, "brain", |entry| {
        entry["kind"] == "reply" && entry["level"] == "bad"
    });
    let pushed = text(&push, "text");
    assert!(
        pushed.contains(&reason) && pushed.contains("tries again"),
        "{pushed}"
    );
    assert!(!pushed.contains("no output for"), "{pushed}");

    // ^ The main chat's agent hits a limit: the stand-in is the floor, which gives the same reason as `why`,
    // while `until` stays a time.
    fixture.json(&["chat", "say", "LIMIT 600 hello", "--json"]);
    let limit = wait_entry(&fixture, "demo", |entry| {
        entry["kind"] == "limit" && entry["until"].is_string()
    });
    assert!(text(&limit, "why").contains(&reason), "{limit}");
    assert!(!text(&limit, "until").contains(&reason), "{limit}");
}

/// A model server that lists `ids` to the key `secret` and answers 401 to a request without it.
fn keyed_endpoint(ids: &'static [&'static str]) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut lines = BufReader::new(&stream).lines().map_while(Result::ok);
            let path = lines
                .next()
                .and_then(|line| line.split_whitespace().nth(1).map(str::to_string))
                .unwrap_or_default();
            let keyed = lines
                .by_ref()
                .take_while(|line| !line.is_empty())
                .any(|line| line == "Authorization: Bearer secret");
            let data: Vec<Value> = ids
                .iter()
                .map(|id| serde_json::json!({ "id": id }))
                .collect();
            let (status, body) = match (path.as_str(), keyed) {
                ("/health", _) => ("200 OK", "ok".to_string()),
                (_, false) => ("401 Unauthorized", "{}".to_string()),
                ("/v1/models", true) => ("200 OK", serde_json::json!({ "data": data }).to_string()),
                ("/props", true) => (
                    "200 OK",
                    r#"{"default_generation_settings":{"n_ctx":32768}}"#.to_string(),
                ),
                _ => ("404 Not Found", "{}".to_string()),
            };
            let _ = (&stream).write_all(format!("HTTP/1.0 {status}\r\n\r\n{body}").as_bytes());
        }
    });
    url
}

/// `wsx local-model --json` against `url`: the exit status and the report.
fn local_model(fixture: &Fixture, url: &str, key: &std::path::Path, id: &str) -> (bool, Value) {
    let output = fixture
        .command(std::path::Path::new(env!("CARGO_BIN_EXE_wsx")))
        .args(["local-model", "--json"])
        .env("LOCAL_MODEL_URL", url)
        .env("LOCAL_MODEL_KEY_FILE", key)
        .env("LOCAL_MODEL_ID", id)
        .env("PI_CODING_AGENT_DIR", fixture.root.join("pi"))
        .output()
        .unwrap();
    let report =
        serde_json::from_slice(&output.stdout).unwrap_or_else(|e| panic!("{e}: {output:?}"));
    (output.status.success(), report)
}

fn state<'a>(report: &'a Value, name: &str) -> &'a str {
    let step = report["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["name"] == name);
    step.map_or("absent", |step| step["state"].as_str().unwrap())
}

#[test]
fn local_model_names_a_missing_key_file_and_goes_on_to_the_server() {
    let fixture = Fixture::new();
    let url = keyed_endpoint(&["lfm3-coding"]);
    let (ok, report) = local_model(&fixture, &url, &fixture.root.join("no-key"), "lfm3-coding");
    assert!(!ok, "{report}");
    assert_eq!(state(&report, "key file"), "fail");
    assert_eq!(state(&report, "/health"), "ok");
    assert_eq!(state(&report, "/v1/models"), "skip");
    assert_eq!(report["settings"]["url"]["from"], "LOCAL_MODEL_URL");
}

#[test]
fn local_model_names_the_models_the_server_lists_when_the_id_is_not_one() {
    let fixture = Fixture::new();
    let url = keyed_endpoint(&["lfm3-1.7b", "other"]);
    let key = fixture.root.join("key");
    std::fs::write(&key, "secret\n").unwrap();
    let (ok, report) = local_model(&fixture, &url, &key, "lfm3-coding");
    assert!(!ok, "{report}");
    assert_eq!(state(&report, "/v1/models"), "fail");
    assert_eq!(report["models"], serde_json::json!(["lfm3-1.7b", "other"]));
    let steps = report["steps"].to_string();
    assert!(
        steps.contains("LOCAL_MODEL_ID") && steps.contains("lfm3-1.7b"),
        "{steps}"
    );
    assert!(
        !report.to_string().contains("secret"),
        "the key's value is never printed"
    );
}

#[test]
fn local_model_passes_a_healthy_endpoint_and_flags_an_own_provider() {
    use std::os::unix::fs::PermissionsExt;
    let fixture = Fixture::new();
    let url = keyed_endpoint(&["lfm3-coding"]);
    let key = fixture.root.join("key");
    std::fs::write(&key, "secret\n").unwrap();
    std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
    let pi = fixture.root.join("bin/pi");
    std::fs::write(&pi, "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(&pi, std::fs::Permissions::from_mode(0o755)).unwrap();

    let (ok, report) = local_model(&fixture, &url, &key, "lfm3-coding");
    assert!(ok, "{report}");
    for name in [
        "key file",
        "/health",
        "/v1/models",
        "without the key",
        "context window",
        "Pi",
    ] {
        assert_eq!(state(&report, name), "ok", "{name}: {report}");
    }
    assert_eq!(state(&report, "own provider"), "absent");

    // ^ An own `llama-wsx` provider wins over the floor: a note, not a failure.
    let pi_dir = fixture.root.join("pi");
    std::fs::create_dir_all(&pi_dir).unwrap();
    std::fs::write(
        pi_dir.join("models.json"),
        r#"{"providers":{"llama-wsx":{"baseUrl":"http://127.0.0.1:1/v1"}}}"#,
    )
    .unwrap();
    let (ok, report) = local_model(&fixture, &url, &key, "lfm3-coding");
    assert!(ok, "{report}");
    assert_eq!(state(&report, "own provider"), "warn");
}
