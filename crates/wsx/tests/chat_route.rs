//! Where words go between chats. The router: `/new <name>` forks the owner's message into a new
//! chat; the chat it was written in takes no turn on it. A consult: another chat's answer to a
//! question asked for the owner is passed on as a bubble. Through the real CLI and the fake lead
//! agent. ref: docs/tasks.md "Router", "Chat host"
mod common;

use common::Fixture;
use serde_json::Value;
use std::time::{Duration, Instant};

/// The raw log entries of chat `chat`; none while it does not exist yet (a fork goes on from
/// its host's own thread).
fn entries(fixture: &Fixture, chat: &str) -> Vec<Value> {
    let out = fixture.wsx(&["chat", "read", "--chat", chat, "--json"]);
    serde_json::from_slice::<Value>(&out.stdout)
        .ok()
        .and_then(|v| v["entries"].as_array().cloned())
        .unwrap_or_default()
}

fn kinds(entries: &[Value], kind: &str) -> Vec<Value> {
    entries
        .iter()
        .filter(|e| e["kind"] == kind)
        .cloned()
        .collect()
}

/// Poll chat `chat` for up to 30 s until `test` finds something.
fn wait_for<T>(fixture: &Fixture, chat: &str, mut test: impl FnMut(&[Value]) -> Option<T>) -> T {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let log = entries(fixture, chat);
        if let Some(found) = test(&log) {
            return found;
        }
        assert!(Instant::now() < deadline, "{chat}: timeout: {log:?}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The owner's message `text` to chat `to` (none: the main chat `demo`); its id there.
fn say(fixture: &Fixture, to: Option<&str>, text: &str) -> u64 {
    let mut args = vec!["chat", "say"];
    if let Some(to) = to {
        args.extend(["--to", to]);
    }
    args.extend([text, "--json"]);
    let said = fixture.json(&args);
    said["id"]
        .as_u64()
        .unwrap_or_else(|| panic!("no message id: {said}"))
}

/// The id of the first owner message in chat `chat` whose text is `text`, once its agent replied.
fn taken(fixture: &Fixture, chat: &str, text: &str) -> u64 {
    let id = wait_for(fixture, chat, |log| {
        log.iter()
            .find(|e| e["kind"] == "message" && e["from"] == "owner" && e["text"] == text)
            .and_then(|e| e["id"].as_u64())
    });
    wait_for(fixture, chat, |log| {
        log.iter()
            .any(|e| {
                e["kind"] == "reply"
                    && e["answers"]
                        .as_array()
                        .is_some_and(|to| to.contains(&id.into()))
            })
            .then_some(())
    });
    id
}

/// No reply in chat `chat` answers its message `id`.
fn untaken(fixture: &Fixture, chat: &str, id: u64) {
    let log = entries(fixture, chat);
    let answered = log.iter().any(|e| {
        e["kind"] == "reply"
            && e["answers"]
                .as_array()
                .is_some_and(|to| to.contains(&id.into()))
    });
    assert!(!answered, "{chat} took a turn on {id}: {log:?}");
    // ^ The chat view leaves out `routed`; the log file has it before the message, so a
    // restarted host does not take the message.
    let raw = std::fs::read_to_string(
        fixture
            .root
            .join(format!("state/wsx/tasks/chats/{chat}/log.jsonl")),
    )
    .unwrap_or_default();
    let routed = raw
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .any(|e| e["kind"] == "routed" && e["message"] == id);
    assert!(routed, "{chat} did not log {id} as routed: {raw}");
}

#[test]
fn the_router_forks_the_owners_message_into_a_new_chat() {
    let fixture = Fixture::new();

    // ^ `/new`: the new chat starts on the words after the name, its goal their first line; the
    // main chat logs the message, takes no turn on it and notes the fork.
    let forked = say(
        &fixture,
        None,
        "/new fees-csv CSV export for fees\nwith totals",
    );
    let brief = taken(&fixture, "fees-csv", "CSV export for fees\nwith totals");
    let chats = fixture.json(&["chat", "list", "--json"]);
    let row = chats["chats"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["name"] == "fees-csv"))
        .cloned()
        .unwrap_or_else(|| panic!("no chat fees-csv: {chats}"));
    assert_eq!(row["goal"], "CSV export for fees", "{row}");
    let from = kinds(&entries(&fixture, "fees-csv"), "forked_from");
    assert_eq!(
        (&from[0]["from"], &from[0]["message"]),
        (&"demo".into(), &forked.into())
    );
    untaken(&fixture, "demo", forked);
    let forks = kinds(&entries(&fixture, "demo"), "forked");
    assert_eq!(
        (&forks[0]["to"], &forks[0]["message"]),
        (&"fees-csv".into(), &forked.into())
    );
    assert!(brief > 0);

    // ^ A restart of the main chat's host takes none of the routed messages.
    stop_main_host(&fixture);
    taken_here(&fixture, "after the restart");
    untaken(&fixture, "demo", forked);

    // ^ Stays: an `@<chat>` is only text, and a message with no prefix is the chat's own; both
    // are taken here.
    taken_here(&fixture, "@fees-csv hello");
    taken_here(&fixture, "plain words");

    // ^ Refused, nothing logged: a used name, a prefix with no words after it.
    for (text, why) in [
        ("/new fees-csv again", "a fork needs a new name"),
        ("/new empty-one", "write the message after `/new empty-one`"),
    ] {
        let before = kinds(&entries(&fixture, "demo"), "message").len();
        let out = fixture.wsx(&["chat", "say", text, "--json"]);
        let said = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(said.contains(why), "{text}: {said}");
        assert_eq!(
            kinds(&entries(&fixture, "demo"), "message").len(),
            before,
            "{text}"
        );
    }
    assert!(!fixture
        .json(&["chat", "list", "--json"])
        .to_string()
        .contains("empty-one"));
}

/// Stop the main chat's host and wait until its socket answers no more.
fn stop_main_host(fixture: &Fixture) {
    let socket = fixture.json(&["chat", "lead", "--json"])["socket"]
        .as_str()
        .map(std::path::PathBuf::from)
        .expect("the main chat's socket");
    let stopped = fixture.wsx(&["session", "delete", "task-demo", "-p", "demo"]);
    assert!(stopped.status.success(), "{stopped:?}");
    let deadline = Instant::now() + Duration::from_secs(30);
    while std::os::unix::net::UnixStream::connect(&socket).is_ok() {
        assert!(
            Instant::now() < deadline,
            "the main chat's host did not stop"
        );
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The fake agent's command line that sends the text of a new file `name` from the acting chat
/// to chat `to`.
fn send(fixture: &Fixture, name: &str, to: &str, reply: bool, text: &str) -> String {
    let path = fixture.root.join(name);
    std::fs::write(&path, text).expect("write a message file");
    format!(
        "RUN wsx chat say --to {to} --from-chat{} --prompt-file {} -p demo --json",
        if reply { " --reply" } else { "" },
        path.display()
    )
}

/// The main chat's `nth` answer from chat `side`, once the main chat replied to it: the answer,
/// the reply, and whether `chat read` shows that reply as a bubble.
fn passed_on(fixture: &Fixture, nth: usize) -> (Value, Value, bool) {
    let (answer, reply) = wait_for(fixture, "demo", |log| {
        let answer = log
            .iter()
            .filter(|e| e["kind"] == "message" && e["from"] == "chat-reply:side")
            .nth(nth)?;
        let reply = log.iter().find(|e| {
            e["kind"] == "reply"
                && e["answers"]
                    .as_array()
                    .is_some_and(|to| to.contains(&answer["id"]))
        })?;
        Some((answer.clone(), reply.clone()))
    });
    let read = fixture.json(&["chat", "read", "--chat", "demo", "--json"]);
    let bubble = read["bubbles"]
        .as_array()
        .expect("bubbles")
        .contains(&reply["id"]);
    (answer, reply, bubble)
}

// ref: docs/tasks.md "Chat host"
#[test]
fn a_chats_answer_to_the_owners_question_is_passed_on_as_a_bubble() {
    let fixture = Fixture::new();
    let made = fixture.wsx(&["chat", "new", "side"]);
    assert!(made.status.success(), "{made:?}");

    // ^ The owner's message makes the lead ask `side`; the first answer makes the lead ask once
    // more. Both replies that pass an answer on are bubbles, though the agent says only "ok".
    let last = send(&fixture, "a2", "demo", true, "the final answer");
    let more = send(&fixture, "q2", "side", false, &last);
    let first = send(
        &fixture,
        "a1",
        "demo",
        true,
        &format!("not sure yet\n{more}"),
    );
    let asked = say(&fixture, None, &send(&fixture, "q1", "side", false, &first));
    for nth in 0..2 {
        let (answer, reply, bubble) = passed_on(&fixture, nth);
        assert_eq!(answer["for_owner"], serde_json::json!([asked]), "{answer}");
        assert!(bubble && reply["quiet"] != true, "{answer} {reply}");
    }

    // ^ A short reply to a turn of only events is a bubble too: no length makes it a muted line.
    let answer = send(&fixture, "a3", "demo", true, "all fine");
    let why = send(&fixture, "q3", "side", false, &answer);
    let set = fixture
        .command(std::path::Path::new(env!("CARGO_BIN_EXE_wsx")))
        .env("WSX_TEST_CHECKIN_MINUTE_SECS", "1")
        .args(["chat", "checkin", "-p", "demo", "--in", "1m", "--why", &why])
        .output()
        .expect("run wsx");
    assert!(set.status.success(), "{set:?}");
    let (answer, reply, bubble) = passed_on(&fixture, 2);
    assert!(answer["for_owner"].is_null(), "{answer}");
    assert!(bubble && reply["quiet"] != true, "{answer} {reply}");

    // ^ An answer the host logged and no turn took before it stopped still goes to the owner.
    stop_main_host(&fixture);
    let log = fixture.root.join("state/wsx/tasks/chats/demo/log.jsonl");
    let untaken = serde_json::json!({"unix_ms": 1, "kind": "message", "id": 900,
        "from": "chat-reply:side", "text": "one more thing", "for_owner": [asked]});
    let mut text = std::fs::read_to_string(&log).expect("the main chat's log");
    text.push_str(&format!("{untaken}\n"));
    std::fs::write(&log, text).expect("append to the log");
    fixture.json(&["chat", "lead", "--json"]);
    let (_, reply, bubble) = passed_on(&fixture, 3);
    assert!(bubble && reply["quiet"] != true, "{reply}");
}

/// The owner's `text` to the main chat stays there: the main chat takes it.
fn taken_here(fixture: &Fixture, text: &str) {
    say(fixture, None, text);
    taken(fixture, "demo", text);
}

/// A task's thread key is the same in every chat of a project: reading it in one chat marks that
/// chat's alone.
#[test]
fn a_thread_is_read_in_the_chat_it_is_in() {
    let fixture = Fixture::new();
    let made = fixture.wsx(&["chat", "new", "side"]);
    assert!(made.status.success(), "{made:?}");
    let read = fixture.wsx(&["chat", "read-thread", "task-1", "--chat", "side"]);
    assert!(read.status.success(), "{read:?}");
    let marked = |chat: &str| {
        let log = fixture
            .root
            .join(format!("state/wsx/tasks/chats/{chat}/log.jsonl"));
        let raw = std::fs::read_to_string(log).unwrap_or_default();
        raw.contains("thread_read")
    };
    assert!(marked("side") && !marked("demo"));
    fixture.refusal(&["chat", "read-thread", "task-1", "--chat", "none"]);
}

/// The lead reads which question the owner dismissed.
#[test]
fn chat_read_names_the_reply_a_dismiss_was_of() {
    let fixture = Fixture::new();
    let made = fixture.wsx(&["chat", "new", "side"]);
    assert!(made.status.success(), "{made:?}");
    let log = [
        r#"{ "unix_ms": 100, "kind": "reply", "id": 2, "answers": [], "text": "Which?", "asks": true }"#,
        r#"{ "unix_ms": 120, "kind": "answered", "id": 2, "dismissed": true }"#,
    ];
    let path = fixture.root.join("state/wsx/tasks/chats/side/log.jsonl");
    std::fs::write(path, log.map(|line| format!("{line}\n")).concat()).unwrap();
    let read = fixture.wsx(&["chat", "read", "--chat", "side"]);
    let said = String::from_utf8_lossy(&read.stdout);
    assert!(said.contains("(Dismissed [2])"), "{read:?}");
}
