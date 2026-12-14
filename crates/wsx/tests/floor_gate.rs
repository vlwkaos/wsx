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

    // ^ The main chat's agent hits a limit: the stand-in is the floor, which gives the same reason.
    fixture.json(&["chat", "say", "LIMIT 600 hello", "--json"]);
    let limit = wait_entry(&fixture, "demo", |entry| {
        entry["kind"] == "limit" && entry["until"].is_string()
    });
    assert!(text(&limit, "until").contains(&reason), "{limit}");
}
