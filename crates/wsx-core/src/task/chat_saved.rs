//! The files of a chat's folder as saved rows (`saved`): `chat.json`, `state.json`, `log.jsonl`
//! and `turn.json`. `ChatDir::files` is their one list; each sample fills every field and every
//! variant. ref: docs/saved-formats.md

use super::chat_host::{
    Author, ChatEntry, ChatEvent, ChatState, Level, LimitHold, Party, Quote, Seen, Short, Thread,
};
use super::chats::{ChatFile, CHAT_FILE};
use super::pictures::Part;
use super::stall::{Turn, TurnEnd, TURN_FILE};
use super::store::{ChatDir, ChatFileKind, MANAGER_LOG, MANAGER_STATE};
use super::{TaskState, TurnUsage};
use crate::saved::{Saved, PRIVATE};
use anyhow::{bail, Context};
use std::collections::BTreeMap;
use std::path::Path;

const OWNER: &str = "chat";

/// The chat folder at `path`, for a reader of one file.
fn folder(path: &Path) -> ChatDir {
    ChatDir {
        project_id: "saved-0a1b2c3d".into(),
        path: path.to_path_buf(),
        chat: "saved".into(),
    }
}

pub static CHAT: Saved = Saved {
    owner: OWNER,
    file: CHAT_FILE,
    sample: || {
        let file = ChatFile {
            agent: Some("reviewer".into()),
            repos: vec!["demo-0a1b2c3d".into(), "other-4e5f6a7b".into()],
            title: "Saved shapes".into(),
            lead: "Mina".into(),
            owner_lead: "Ro".into(),
            private: true,
        };
        serde_json::to_vec(&file).expect("a chat file serializes")
    },
    // ^ `chat_file` falls back to a default on a bad file, which would make a private chat public.
    open: |path| {
        let bytes = std::fs::read(path.join(CHAT_FILE))?;
        serde_json::from_slice::<ChatFile>(&bytes)?;
        Ok(())
    },
    write: PRIVATE,
    more: crate::saved::no_more,
};

pub static STATE: Saved = Saved {
    owner: OWNER,
    file: MANAGER_STATE,
    sample: || {
        let state = ChatState {
            agent_session: Some("session-1".into()),
            next_id: 51,
            instructions: Some("0a1b2c3d".into()),
            context_tokens: 120_000,
            last_reply_ms: 1_700_000_000_000,
            handover: true,
            turn_seen: Some(BTreeMap::from([(
                7,
                Seen {
                    state: TaskState::Ready,
                    revision: 3,
                    answered: true,
                },
            )])),
            session_cost_micro_usd: 4_200_000,
            limit: Some(LimitHold {
                until_ms: 1_700_000_900_000,
                attempt: 2,
                ids: vec![48, 49],
                events: true,
                switched: true,
                auth: true,
                untold: Some("sign-in failed".into()),
                account: true,
            }),
            provisional_to: 47,
            last_replies: vec![
                (50, Some(Thread::Reply(40))),
                (49, Some(Thread::Message(12))),
                (48, None),
            ],
            provisional: true,
        };
        serde_json::to_vec_pretty(&state).expect("a chat state serializes")
    },
    open: |path| folder(path).read_state().map(drop),
    write: PRIVATE,
    more: crate::saved::no_more,
};

pub static TURN: Saved = Saved {
    owner: OWNER,
    file: TURN_FILE,
    sample: || {
        let turn = Turn {
            started_ms: 1_700_000_000_000,
            agent: "claude".into(),
            output_ms: 1_700_000_010_000,
            quiet_ms: 600_000,
            deadline_ms: 1_700_000_610_000,
            ended: Some(TurnEnd {
                unix_ms: 1_700_000_020_000,
                reason: "answered".into(),
            }),
        };
        serde_json::to_vec(&turn).expect("a turn serializes")
    },
    open: |path| {
        Turn::read(path)
            .map(drop)
            .context("turn.json does not parse")
    },
    write: PRIVATE,
    more: crate::saved::no_more,
};

/// One line for each kind of event, every optional field filled, in the order of `ChatEvent`.
fn events() -> Vec<ChatEvent> {
    let usage = TurnUsage {
        duration_ms: 9_000,
        input_tokens: 1_000,
        output_tokens: 200,
        cache_read_tokens: 3_000,
        cache_creation_tokens: 400,
        cost_micro_usd: 50_000,
        session_cost_micro_usd: 90_000,
        context_tokens: 4_600,
        model: "claude-sonnet".into(),
        adapter: "claude".into(),
        calls: 2,
    };
    let short = Short {
        text: "#7 ready".into(),
        task: Some(7),
        wakes: false,
        state: Some("ready".into()),
        checks: Some([2, 3]),
        pictures: vec!["look.png".into()],
        parts: vec![
            Part::Text {
                text: "the page".into(),
            },
            Part::Picture {
                name: "look.png".into(),
            },
        ],
    };
    let message = |id, from, quote| ChatEvent::Message {
        id,
        from,
        text: format!("message {id}"),
        short: vec![short.clone()],
        quote,
        for_owner: vec![1, 2],
        thread: Some(Thread::Reply(40)),
    };
    vec![
        message(1, Author::Owner, Some(Quote::Entry(1))),
        message(
            2,
            Author::Events,
            Some(Quote::Check {
                check: "c-1".into(),
            }),
        ),
        message(
            3,
            Author::Recap,
            Some(Quote::Task {
                task: 7,
                line: "ready".into(),
            }),
        ),
        message(
            4,
            Author::Peer {
                from: Party::Chat("other".into()),
                reply: true,
            },
            None,
        ),
        ChatEvent::Delivered { ids: vec![1, 2] },
        ChatEvent::Reply {
            id: 5,
            answers: vec![1],
            text: "reply".into(),
            usage: Some(usage.clone()),
            quiet: true,
            asks: true,
            provisional: Some("stand-in".into()),
            level: Some(Level::Warn),
            post: true,
            quote: Some(Quote::Entry(1)),
            thread: Some(Thread::Message(12)),
            see: Some(4),
            about: Some(Thread::Reply(40)),
        },
        ChatEvent::Reply {
            id: 6,
            answers: vec![],
            text: "bad".into(),
            usage: None,
            quiet: false,
            asks: false,
            provisional: None,
            level: Some(Level::Bad),
            post: false,
            quote: None,
            thread: None,
            see: None,
            about: None,
        },
        ChatEvent::Sent {
            to: "other".into(),
            text: "hello".into(),
            reply: true,
        },
        ChatEvent::Agent {
            text: "working".into(),
            said: true,
        },
        ChatEvent::Ping { usage: Some(usage) },
        ChatEvent::Rotated {
            tokens: 120_000,
            reason: Some("large".into()),
        },
        ChatEvent::Limit {
            until: Some("3pm".into()),
            agent: Some("claude".into()),
            stand_in: true,
            why: Some("usage".into()),
        },
        ChatEvent::Stopped {
            reason: "owner".into(),
        },
        ChatEvent::Answered {
            id: 5,
            dismissed: true,
        },
        ChatEvent::ThreadRead {
            key: "reply-40".into(),
        },
        ChatEvent::Moved {
            ids: vec![3],
            to: Some(Thread::Message(12)),
            said: Some(5),
        },
        ChatEvent::Forked {
            to: "fork".into(),
            message: 3,
        },
        ChatEvent::ForkedFrom {
            from: "origin".into(),
            message: 3,
        },
        ChatEvent::ForkUndone { to: "fork".into() },
        ChatEvent::CopyEnded {
            applied: true,
            files: 4,
        },
        ChatEvent::DeployEnded {
            release: true,
            ok: true,
            commit: "0a1b2c3".into(),
            live: vec![7],
            since: Some("0a1b2c0".into()),
            at: 1_700_000_500_000,
        },
        ChatEvent::MoveFailed {
            to: "gone".into(),
            message: 3,
            reason: "no chat".into(),
        },
        ChatEvent::Routed {
            message: 3,
            to: "other".into(),
        },
    ]
}

#[cfg(test)]
/// A number for each kind of event: no wildcard, so a new kind of event is a compile error here
/// and `every_event_is_sampled` then asks for its line.
fn kind_of(event: &ChatEvent) -> usize {
    match event {
        ChatEvent::Message { .. } => 0,
        ChatEvent::Delivered { .. } => 1,
        ChatEvent::Reply { .. } => 2,
        ChatEvent::Sent { .. } => 3,
        ChatEvent::Agent { .. } => 4,
        ChatEvent::Ping { .. } => 5,
        ChatEvent::Rotated { .. } => 6,
        ChatEvent::Limit { .. } => 7,
        ChatEvent::Stopped { .. } => 8,
        ChatEvent::Answered { .. } => 9,
        ChatEvent::ThreadRead { .. } => 10,
        ChatEvent::Moved { .. } => 11,
        ChatEvent::Forked { .. } => 12,
        ChatEvent::ForkedFrom { .. } => 13,
        ChatEvent::ForkUndone { .. } => 14,
        ChatEvent::CopyEnded { .. } => 15,
        ChatEvent::DeployEnded { .. } => 16,
        ChatEvent::MoveFailed { .. } => 17,
        ChatEvent::Routed { .. } => 18,
    }
}

pub static LOG: Saved = Saved {
    owner: OWNER,
    file: MANAGER_LOG,
    sample: || {
        let mut bytes = Vec::new();
        for (n, event) in events().into_iter().enumerate() {
            let entry = ChatEntry {
                unix_ms: 1_700_000_000_000 + n as u64,
                event,
            };
            bytes.extend(serde_json::to_vec(&entry).expect("a chat entry serializes"));
            bytes.push(b'\n');
        }
        bytes
    },
    // ^ `read_log` skips a line it cannot parse, which is a message gone: every line must parse.
    open: |path| {
        for (file, kind) in folder(path).files() {
            if kind != ChatFileKind::Log {
                continue;
            }
            let Ok(bytes) = std::fs::read(&file) else {
                continue;
            };
            for (n, line) in bytes.split(|byte| *byte == b'\n').enumerate() {
                if !line.is_empty() && ChatEntry::read(line).is_none() {
                    bail!("{} line {} does not parse", file.display(), n + 1);
                }
            }
        }
        Ok(())
    },
    write: PRIVATE,
    more: crate::saved::no_more,
};

/// The row of each kind of file of a chat's folder: no wildcard, as in `ChatDir::files`.
pub(super) fn row(kind: ChatFileKind) -> &'static Saved {
    match kind {
        ChatFileKind::Log => &LOG,
        ChatFileKind::State => &STATE,
        ChatFileKind::Config => &CHAT,
        ChatFileKind::Turn => &TURN,
    }
}

/// The rows of a chat's folder.
pub static ROWS: [&Saved; 4] = [&CHAT, &STATE, &LOG, &TURN];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_event_is_sampled() {
        let mut kinds: Vec<usize> = events().iter().map(kind_of).collect();
        kinds.sort_unstable();
        kinds.dedup();
        assert_eq!(kinds, (0..=18).collect::<Vec<_>>());
    }
}
