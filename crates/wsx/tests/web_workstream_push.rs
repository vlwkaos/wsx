//! A device that turned on "A chat needs me" gets a push when the project's Front answers the
//! owner, and nothing for what was there before the server started (docs/web-client.md
//! "Notifications"). Real wsxd, real `wsx web serve` with a `[push]` section whose push service is
//! a local endpoint, the device's subscription through `POST api/push`, and a Lead reply saved to
//! the workstream store as the Front's host saves one.

#![cfg(target_os = "macos")]

mod common;

use common::{web::serve_with, Fixture};
use serde_json::json;
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpListener,
    sync::mpsc,
    time::{Duration, Instant},
};
use wsx_core::workstream::{
    Author, Conversation, Message, MessageKind, MessageState, ProjectState, Store,
};

/// A push service on 127.0.0.1: each request's path, once it was read whole and answered 201.
fn push_service() -> (u16, mpsc::Receiver<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (sent, received) = mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut first = String::new();
            reader.read_line(&mut first).unwrap_or(0);
            let mut length = 0;
            loop {
                let mut line = String::new();
                if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            let _ = reader
                .get_mut()
                .write_all(b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\n\r\n");
            let path = first.split(' ').nth(1).unwrap_or("").to_string();
            if sent.send(path).is_err() {
                return;
            }
        }
    });
    (port, received)
}

fn lead_reply(store: &Store, project_id: &str, body: &str) {
    let mut state = store
        .load(project_id)
        .unwrap()
        .expect("the project's state");
    let id = state.alloc_id();
    state.messages.push(Message {
        id,
        conversation: Conversation::Front,
        author: Author::Lead,
        body: body.into(),
        created_ms: 2,
        thread: None,
        reply_to: None,
        kind: MessageKind::Chat,
        state: MessageState::Answered,
        attachments: vec![],
        by: None,
        stand_in: false,
        from: None,
    });
    store.save(&mut state, 2).unwrap();
}

#[test]
fn a_front_reply_pushes_once_and_what_came_before_the_server_does_not() {
    let fixture = Fixture::new();
    fixture.json(&["workstream", "cutover", "--apply", "--json"]);
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let project_id = wsx_core::workspace::project_id("demo", &fixture.root.join("project"));
    let store = Store::open_existing(fixture.root.join("state/wsx")).unwrap();
    store
        .save(&mut ProjectState::new(project_id.clone(), "demo"), 1)
        .unwrap();
    lead_reply(
        &store,
        &project_id,
        "an answer from before the server started",
    );

    let vapid = fixture.wsx(&["web", "vapid"]);
    let vapid = String::from_utf8_lossy(&vapid.stdout);
    let key = vapid
        .lines()
        .find_map(|line| line.strip_prefix("private_key = "))
        .expect("a private key line");
    let (port, pushes) = push_service();
    let more = format!(
        "[push]\nsubject = \"mailto:test@example.com\"\nprivate_key = {key}\n\
         service_origins = [\"http://127.0.0.1:{port}\"]\n"
    );
    let (_server, site) = serve_with(&fixture, ", \"push\"", &more);
    // ^ A browser's subscription keys (RFC 8291's example receiver).
    let subscribe = json!({
        "subscription": {
            "endpoint": format!("http://127.0.0.1:{port}/device-1"),
            "keys": {
                "p256dh": "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
                "auth": "BTBZMqHH6r4Tts7J_aSIgg",
            },
        },
        "choices": { "manager": true, "agents": false },
    });
    let (status, _, body) = site.request("POST", "/api/push", Some(&subscribe));
    assert_eq!(status, 200, "{body}");

    // ^ The watch looks every 3 s; two looks pass with no news.
    assert!(
        pushes.recv_timeout(Duration::from_secs(7)).is_err(),
        "a reply from before the server started pushed"
    );
    lead_reply(&store, &project_id, "the answer the owner waits for");
    let started = Instant::now();
    let path = pushes
        .recv_timeout(Duration::from_secs(15))
        .expect("a push for the Front's reply");
    assert_eq!(path, "/device-1");
    assert!(started.elapsed() < Duration::from_secs(15));
    assert!(
        pushes.recv_timeout(Duration::from_secs(7)).is_err(),
        "one reply pushed twice"
    );
}
