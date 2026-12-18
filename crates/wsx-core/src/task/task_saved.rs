//! The files of a task's folder as saved rows (`saved`): `task.json`, `log.jsonl` and
//! `result.json`. A sample is the JSON the current code writes with every field filled; its test
//! reads it back and writes it again, and the two must be the same JSON, so a renamed or removed
//! field or variant fails there. ref: docs/saved-formats.md

use super::pictures::Held;
use super::store::{TaskDir, HELD_LOOK_FILE, LOG_FILE, RECORD_FILE, RESULT_FILE};
use super::{
    Actor, AfterKind, LogEntry, MessageKind, ResultFile, ReviewVerdict, TaskState, TurnTrigger,
    WaitOn,
};
use crate::every_variant;
use crate::saved::{spread, variants, Saved, PRIVATE};
use anyhow::{bail, Context};
use serde_json::{json, Value};
use std::path::Path;

const OWNER: &str = "task";

fn folder(path: &Path) -> TaskDir {
    TaskDir {
        project_id: "saved-0a1b2c3d".into(),
        id: 3,
        path: path.to_path_buf(),
    }
}

fn record() -> Value {
    json!({
        "id": 3, "project": "saved", "project_id": "saved-0a1b2c3d", "project_path": "/saved",
        "default_branch": "main", "base": "0a1b2c3", "branch": "wsx/t3",
        "working_copy": "/saved-t3", "pane_id": 7, "adapter": "claude", "model": "sonnet",
        "effort": "high", "checks": ["cargo test"],
        "steps": [{"name": "plan", "prompt": "plan it with owner:develop"}],
        "step": 1, "env": {"KEY": "value"}, "check_timeout_secs": 600,
        "agent_session": "session-1", "state": "waiting", "revision": 2,
        "paths": ["src/lib.rs"], "paths_total": 4, "commits": 2, "files": ["src/**"],
        "pull_request": {"url": "https://example.test/pull/9", "base": "0a1b2c3"},
        "title": "Saved shapes", "created_by": "chat:other", "moved_to": "other",
        "topic": "reply-40", "hold": "wait for review",
        "after": {"task": 2, "text": "after #2", "since_unix_ms": 1_700_000_000_000u64, "because": "files"},
        "parent": 1, "plan": true, "small": true, "reviewed": true,
        "skills": [{"step": "plan", "picked": [{"skill": "develop", "why": "code", "own": true}],
                    "kinds": ["code"], "read": ["develop"]}],
        "review_asked": true,
        "waiting": {"on": "limit", "reason": "usage limit", "until_ms": 1_700_000_900_000u64},
        "created_unix_ms": 1_700_000_000_000u64, "updated_unix_ms": 1_700_000_100_000u64,
        "state_unix_ms": 1_700_000_050_000u64,
    })
}

/// The record again for each value of what it holds once: its state, what it waits on, why it
/// comes after another task, its topic's thread and who made it.
fn record_more() -> Vec<Vec<u8>> {
    let states = variants(every_variant!(
        TaskState: Working, Waiting, Checking, Ready, Failed, Landed, Closed
    ));
    let waits = variants(every_variant!(
        WaitOn: Owner, Disk, Plan, Hand, Load, CheckSlot, Limit, CheckRun, LandStopped
    ));
    spread(
        &record(),
        &[
            ("/state", states),
            ("/waiting/on", waits),
            ("/after/because", variants(AfterKind::ALL)),
            ("/topic", vec![json!("message-3"), json!("reply-40")]),
            (
                "/created_by",
                variants([Actor::Owner, Actor::Chat("other".into())]),
            ),
        ],
    )
    .iter()
    .map(|value| serde_json::to_vec_pretty(value).expect("a record serializes"))
    .collect()
}

pub static RECORD: Saved = Saved {
    owner: OWNER,
    file: RECORD_FILE,
    sample: || serde_json::to_vec_pretty(&record()).expect("a record serializes"),
    open: |path| folder(path).read_record().map(drop),
    write: PRIVATE,
    more: record_more,
};

fn usage() -> Value {
    json!({"duration_ms": 9000, "input_tokens": 1000, "output_tokens": 200,
           "cache_read_tokens": 3000, "cache_creation_tokens": 400, "cost_micro_usd": 50000,
           "session_cost_micro_usd": 90000, "context_tokens": 4600, "model": "sonnet",
           "adapter": "claude", "calls": 2})
}

fn check() -> Value {
    json!({"command": "cargo test", "exit": 1, "timed_out": true, "output": "failed", "ms": 900,
           "queued_ms": 100, "stored": true})
}

fn turn_triggers() -> Vec<Value> {
    variants(every_variant!(
        TurnTrigger: Step, Message, CheckRetry, Verify, ReviewSkill, CheckRun, Conflict,
        ResultRetry, Limit, Rotation, Disk, Restart, Ping, Review
    ))
}

/// One line for each kind of event, every optional field filled, in the order of `LogEvent`.
fn lines() -> Vec<Value> {
    let stopped = json!([{"pid": 4242, "path": "/saved-t3/target"}]);
    let mut lines = vec![
        json!({"kind": "created", "base": "0a1b2c3", "branch": "wsx/t3"}),
        json!({"kind": "agent", "text": "working", "said": true}),
        json!({"kind": "blocked", "denials": ["rm -rf"]}),
        json!({"kind": "orphan", "reason": "host gone"}),
        json!({"kind": "checks", "results": [check()]}),
        json!({"kind": "lock_cleared", "path": ".git/index.lock", "age_s": 120}),
        json!({"kind": "check_retry", "revision": 2, "attempt": 1, "commands": ["cargo test"]}),
        json!({"kind": "revision", "revision": 2, "commit": "0a1b2c4", "base": "0a1b2c3",
               "paths_total": 4}),
        json!({"kind": "stopped", "reason": "owner"}),
        json!({"kind": "closed", "discarded": true, "dropped": {"reference": "refs/wsx/t3",
               "commits": 2, "files_total": 3, "files": ["a"], "kept_secs": 3600}}),
        json!({"kind": "processes_stopped", "by": "owner", "processes": stopped}),
        json!({"kind": "copy_held", "by": "owner", "processes": stopped}),
        json!({"kind": "build_removed", "folders": ["target"]}),
        json!({"kind": "conflict", "onto": "0a1b2c5", "paths": ["a"]}),
        json!({"kind": "land_stopped", "reason": "stopped"}),
        json!({"kind": "move_refused", "reason": "busy"}),
        json!({"kind": "landed", "commit": "0a1b2c6"}),
        json!({"kind": "delivered", "artifacts": ["/a"]}),
        json!({"kind": "undelivered", "reason": "gone"}),
        json!({"kind": "pr_opened", "url": "https://example.test/pull/9", "branch": "wsx/t3",
               "commit": "0a1b2c4"}),
        json!({"kind": "disk_wait", "free_mb": 100, "min_gb": 5}),
        json!({"kind": "rotated", "tokens": 120000, "reason": "large"}),
        json!({"kind": "ping", "usage": usage()}),
        json!({"kind": "limit_wait", "until_ms": 1_700_000_900_000u64}),
        json!({"kind": "check_queued", "reason": "slot"}),
        json!({"kind": "check_run", "results": [check()]}),
        json!({"kind": "hand", "by": "owner", "dropped": 2}),
        json!({"kind": "handback", "by": "chat:other", "commits": 2}),
        json!({"kind": "child_landed", "child": 4, "commits": 1}),
        json!({"kind": "moved", "chat": "other", "by": "owner"}),
        json!({"kind": "hold", "reason": "wait", "by": "owner"}),
        json!({"kind": "after_ended", "task": 2, "landed": true}),
    ];
    // ^ One line for each value of a field that is one of a few: a value that is gone is a line
    // ^ that no longer parses.
    for mode in variants(every_variant!(MessageKind: Prompt, Steer, Add)) {
        lines.push(json!({"kind": "message", "mode": mode, "text": "also this"}));
    }
    for verdict in variants(every_variant!(ReviewVerdict: Land, Changes, None)) {
        lines.push(
            json!({"kind": "review", "revision": 2, "round": 1, "verdict": verdict,
                          "findings": ["a"], "agent": "claude", "usage": usage()}),
        );
    }
    for trigger in turn_triggers() {
        lines.push(json!({"kind": "result", "status": "done", "summary": "ok",
                          "usage": usage(), "denials": ["x"], "step": "plan",
                          "trigger": trigger, "reexec": true}));
    }
    // ^ One line for each reason a task waits on another: a reason that is gone is a line gone.
    for because in AfterKind::ALL {
        lines.push(
            json!({"kind": "after", "task": 2, "text": "after #2", "because": because,
                          "by": "owner"}),
        );
    }
    lines
}

/// A number for each kind of event: no wildcard, so a new kind is a compile error here and
/// `every_event_is_sampled` then asks for its line.
#[cfg(test)]
fn kind_of(event: &crate::task::LogEvent) -> usize {
    use crate::task::LogEvent::*;
    match event {
        Created { .. } => 0,
        Message { .. } => 1,
        Agent { .. } => 2,
        Blocked { .. } => 3,
        Orphan { .. } => 4,
        Result { .. } => 5,
        Checks { .. } => 6,
        LockCleared { .. } => 7,
        Review { .. } => 8,
        CheckRetry { .. } => 9,
        Revision { .. } => 10,
        Stopped { .. } => 11,
        Closed { .. } => 12,
        ProcessesStopped { .. } => 13,
        CopyHeld { .. } => 14,
        BuildRemoved { .. } => 15,
        Conflict { .. } => 16,
        LandStopped { .. } => 17,
        MoveRefused { .. } => 18,
        Landed { .. } => 19,
        Delivered { .. } => 20,
        Undelivered { .. } => 21,
        PrOpened { .. } => 22,
        DiskWait { .. } => 23,
        Rotated { .. } => 24,
        Ping { .. } => 25,
        LimitWait { .. } => 26,
        CheckQueued { .. } => 27,
        CheckRun { .. } => 28,
        Hand { .. } => 29,
        Handback { .. } => 30,
        ChildLanded { .. } => 31,
        Moved { .. } => 32,
        Hold { .. } => 33,
        After { .. } => 34,
        AfterEnded { .. } => 35,
    }
}

pub static LOG: Saved = Saved {
    owner: OWNER,
    file: LOG_FILE,
    sample: || {
        let mut bytes = Vec::new();
        for (n, mut line) in lines().into_iter().enumerate() {
            line["unix_ms"] = json!(1_700_000_000_000u64 + n as u64);
            bytes.extend(serde_json::to_vec(&line).expect("a line serializes"));
            bytes.push(b'\n');
        }
        bytes
    },
    // ^ `read_log` skips a line it cannot parse, which is an event gone: every line must parse.
    open: |path| {
        let file = path.join(LOG_FILE);
        for (n, line) in std::fs::read(&file)?
            .split(|byte| *byte == b'\n')
            .enumerate()
        {
            if !line.is_empty() && serde_json::from_slice::<LogEntry>(line).is_err() {
                bail!("{} line {} does not parse", file.display(), n + 1);
            }
        }
        Ok(())
    },
    write: PRIVATE,
    more: crate::saved::no_more,
};

fn result() -> Value {
    json!({
        "revision": 2,
        "result": {
            "status": "done", "summary": "ok", "decisions": [{"choice": "a", "reason": "b"}],
            "changed": ["a"], "evidence": [{"check": "c", "proof": "d"}],
            "look": {"say": "it looks so", "pictures": ["look.png"]}, "left_open": ["x"],
            "artifacts": ["/a"], "notes": "n", "question": "q",
            "pull_request": {"url": "https://example.test/pull/9", "base": "0a1b2c3"},
            "memo": "m",
        },
        "checks": [check()],
        "denials": ["rm -rf"],
    })
}

pub static RESULT: Saved = Saved {
    owner: OWNER,
    file: RESULT_FILE,
    sample: || serde_json::to_vec_pretty(&result()).expect("a result serializes"),
    open: |path| {
        let file = path.join(RESULT_FILE);
        serde_json::from_slice::<ResultFile>(&std::fs::read(&file)?)
            .map(drop)
            .with_context(|| format!("cannot parse {}", file.display()))
    },
    write: PRIVATE,
    more: crate::saved::no_more,
};

fn held_look() -> Value {
    json!({
        "signature": 1_234_567_890_123_456_789u64,
        "parts": [
            {"kind": "text", "text": "it looks like this"},
            {"kind": "picture", "name": "captures/l1700000000000-0.png"},
        ],
    })
}

pub static HELD_LOOK: Saved = Saved {
    owner: OWNER,
    file: HELD_LOOK_FILE,
    sample: || serde_json::to_vec_pretty(&held_look()).expect("a held look serializes"),
    open: |path| {
        let file = path.join(HELD_LOOK_FILE);
        serde_json::from_slice::<Held>(&std::fs::read(&file)?)
            .map(drop)
            .with_context(|| format!("cannot parse {}", file.display()))
    },
    write: PRIVATE,
    more: crate::saved::no_more,
};

/// The rows of a task's folder.
pub static ROWS: [&Saved; 4] = [&RECORD, &LOG, &RESULT, &HELD_LOOK];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task::TaskRecord;

    /// What reads back writes the same JSON again: a field or variant the type lost is not there.
    fn same<T: serde::Serialize + serde::de::DeserializeOwned>(value: Value) {
        let back = serde_json::to_value(serde_json::from_value::<T>(value.clone()).unwrap());
        assert_eq!(back.unwrap(), value);
    }

    #[test]
    fn the_samples_write_back_as_they_are() {
        same::<TaskRecord>(record());
        for more in record_more() {
            same::<TaskRecord>(serde_json::from_slice(&more).unwrap());
        }
        same::<ResultFile>(result());
        same::<Held>(held_look());
        for line in lines() {
            let mut line = line;
            line["unix_ms"] = json!(1);
            same::<LogEntry>(line);
        }
    }

    #[test]
    fn every_event_is_sampled() {
        let mut kinds: Vec<usize> = lines()
            .into_iter()
            .map(|mut line| {
                line["unix_ms"] = json!(1);
                kind_of(&serde_json::from_value::<LogEntry>(line).unwrap().event)
            })
            .collect();
        kinds.sort_unstable();
        kinds.dedup();
        assert_eq!(kinds, (0..=35).collect::<Vec<_>>());
    }
}
