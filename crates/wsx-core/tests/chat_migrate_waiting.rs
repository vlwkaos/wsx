//! A log line placed at a `task-<n>` thread is hidden from readers until the topics migration
//! rewrote it. A chat whose older host still runs waits, so the web server's sweep tries again once
//! that host left (`Swept::waiting`).

use std::fs;
use wsx_core::task::{chat_migrate, chats};

#[test]
fn a_task_place_makes_the_chat_wait_for_its_host_and_is_read_after() {
    let state = tempfile::tempdir().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", state.path().canonicalize().unwrap()) };
    let dir = chats::create("waiting-0a1b2c3d", "demo", None, None, false).unwrap();
    let line = "{\"kind\":\"message\",\"id\":1,\"from\":\"owner\",\"text\":\"hi\",\"thread\":\"task-5\",\"unix_ms\":1000}\n";
    fs::write(dir.path.join("log.jsonl"), line).unwrap();

    let host = std::os::unix::net::UnixListener::bind(dir.socket_path()).unwrap();
    let swept = chat_migrate::sweep(None);
    assert!(swept.waiting && swept.problems.is_empty(), "{swept:?}");
    assert_eq!(
        fs::read_to_string(dir.path.join("log.jsonl")).unwrap(),
        line
    );

    drop(host);
    fs::remove_file(dir.socket_path()).unwrap();
    let swept = chat_migrate::sweep(None);
    assert!(!swept.waiting && swept.problems.is_empty(), "{swept:?}");
    let read = fs::read_to_string(dir.path.join("log.jsonl")).unwrap();
    assert!(!read.contains("\":\"task-"), "{read}");
    assert_eq!(dir.read_log().unwrap().len(), 1);
}
