//! Threads are a view over the chat's rows (`thread::place`, run by `chat_rows`): a reply opens
//! a thread on the row it answers, a row that asks the owner is a thread from the start, and a
//! task's event lines fold into one row. ref: docs/design/task-threads.md "Threads"

use serde_json::json;
use std::collections::HashSet;
use wsx_core::task::chat::{
    chat_rows, open_asks, page, paused_until, waiting_task, ChatRow, Names, TaskChip, Window,
};
use wsx_core::task::chat_host::{ChatEntry, ChatEvent, Quote, Thread};
use wsx_core::task::compose::{compose_reply, named};
use wsx_core::task::feed;
use wsx_core::task::needs::{Ask, AskKind, TopicTask, Word};
use wsx_core::task::store::ChatDir;
use wsx_core::task::thread::{
    arrange, bars, in_main, listed, mark_unread, open_count, preview, read_since, reading, rows_of,
    set_life, tasks_line, to_queue, MessageState, ThreadLife, ThreadState,
};

fn entries(lines: &[serde_json::Value]) -> Vec<ChatEntry> {
    lines
        .iter()
        .map(|line| serde_json::from_value(line.clone()).unwrap())
        .collect()
}

#[test]
fn an_unread_reply_lists_its_thread_until_the_owner_reads_it() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "text": "#3 and #4.", "thread": "reply-2" }),
        json!({ "unix_ms": 140, "kind": "reply", "id": 5, "answers": [1], "asks": true, "text": "Land #3?" }),
        json!({ "unix_ms": 150, "kind": "message", "id": 6, "from": "owner", "text": "when it is green", "quote": 5, "thread": "reply-5" }),
    ]);
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    mark_unread(&mut rows, &log);
    set_life(&mut rows, 200, 3);
    let keys = |rows: &[wsx_core::task::chat::ChatRow]| {
        listed(rows)
            .iter()
            .map(|row| (row.key.clone(), row.thread_state))
            .collect::<Vec<_>>()
    };
    // ^ reply-2's thread has the lead's newest reply (130) after the owner's last (120); reply-5's
    // newest is the owner's (150), so it comes first: the list goes by each thread's newest message.
    let order = [
        ("reply-5".into(), Some(ThreadState::LeadWorking)),
        ("reply-2".into(), Some(ThreadState::Done)),
    ];
    assert_eq!(keys(&rows), order);
    assert!(listed(&rows)[1].unread);
    // ^ Reading it clears the mark: it stays listed, quiet, in its place.
    let mut log = log;
    log.push(
        serde_json::from_value(json!({ "unix_ms": 200, "kind": "thread_read", "key": "reply-2" }))
            .unwrap(),
    );
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    mark_unread(&mut rows, &log);
    set_life(&mut rows, 200, 3);
    assert_eq!(keys(&rows), order);
    assert!(!listed(&rows)[1].unread);
    // ^ Home's news of a reply in a thread ends with that read, and a later reply is news again.
    assert!(read_since(&log, "reply-2", 130) && !read_since(&log, "reply-2", 201));
}

/// What wsx writes for its own upkeep is the lead's: the log keeps it, the owner's rows have none
/// of it, and the pause is the header's.
#[test]
fn the_owners_rows_hold_no_upkeep_and_the_pause_is_the_headers() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "hello" }),
        json!({ "unix_ms": 101, "kind": "delivered", "ids": [1] }),
        json!({ "unix_ms": 110, "kind": "message", "id": 2, "from": "events", "text": "#7 waiting", "short": [{ "task": 7, "text": "#7 waiting" }] }),
        // ^ The phone reminder is a post for the push watch, not a row.
        json!({ "unix_ms": 120, "kind": "reply", "id": 3, "answers": [2], "post": true, "level": "warn", "text": "wsx #7 waits on you for 4 h: a question" }),
        json!({ "unix_ms": 130, "kind": "message", "id": 4, "from": "events", "text": "check-in: demo #7: look; add to #7 when free", "short": [{ "text": "check-in: demo #7: look" }] }),
        json!({ "unix_ms": 140, "kind": "message", "id": 5, "from": "events", "text": "pruned: removed a.log" }),
        // ^ A failed deploy wakes the lead (`failed_deploy` in the service); the owner's chat has no row of it.
        json!({ "unix_ms": 145, "kind": "message", "id": 7, "from": "events", "text": "deploy of 0123456789ab failed (exit 1)\nerror: port 4699 in use", "short": [{ "text": "deploy of 0123456789ab failed (exit 1)" }] }),
        json!({ "unix_ms": 150, "kind": "rotated", "tokens": 223000, "reason": "idle over 60 min" }),
        json!({ "unix_ms": 160, "kind": "limit", "until": "13:30" }),
        json!({ "unix_ms": 170, "kind": "reply", "id": 6, "answers": [1], "text": "Hi." }),
    ]);
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    let keys: Vec<&str> = rows.iter().map(|row| row.key.as_str()).collect();
    // ^ The limit is a note of its own (`limit_words`); the header says the pause too.
    assert_eq!(keys, ["message-1", "limit-160", "reply-6"], "{rows:#?}");
    assert_eq!(paused_until(&log).as_deref(), Some("13:30"));
    // ^ The pause ends with the limit's next entry, which says no time.
    let mut resumed = log;
    resumed.extend(entries(&[json!({ "unix_ms": 180, "kind": "limit" })]));
    assert_eq!(paused_until(&resumed), None);
    assert_eq!(
        waiting_task("wsx #7 waits on you for 4 h: a question"),
        Some(7)
    );
}

/// Reply on a message of the main chat opens that message's thread: what the owner writes there
/// and the lead's answer to it are stored in the thread, and the main chat shows the root once, with its bar. ref: docs/design/task-threads/README.md
#[test]
fn a_reply_from_the_main_chat_lands_in_that_messages_thread() {
    for (root, key) in [(1, "message-1"), (2, "reply-2")] {
        let log = entries(&[
            json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
            json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
            json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which ones?", "quote": root, "thread": key }),
            json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "text": "#3 and #4.", "thread": key }),
            json!({ "unix_ms": 140, "kind": "message", "id": 5, "from": "owner", "text": "a new message" }),
        ]);
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        let place = |key: &str| {
            rows.iter()
                .find(|row| row.key == key)
                .unwrap()
                .thread
                .as_deref()
        };
        assert_eq!(
            (place("message-3"), place("reply-4")),
            (Some(key), Some(key))
        );
        assert_eq!(
            place("message-5"),
            None,
            "the main composer writes a new message"
        );
        let shown: HashSet<&str> = rows.iter().map(|row| row.key.as_str()).collect();
        let main: Vec<&str> = rows
            .iter()
            .filter(|row| in_main(row, &shown))
            .map(|row| row.key.as_str())
            .collect();
        assert_eq!(main, ["message-1", "reply-2", "message-5"]);
        let bar = &bars(&rows)[key];
        assert_eq!((bar.replies, bar.newest.key.as_str()), (2, "reply-4"));
    }
}

#[test]
fn a_messages_state_says_where_it_stands_and_its_thread_follows() {
    let mut lines = vec![
        json!({ "unix_ms": 100, "kind": "reply", "id": 1, "answers": [], "text": "Header only." }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [], "text": "Three sounds." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "in the TUI too?", "quote": 1, "thread": "reply-1" }),
        json!({ "unix_ms": 130, "kind": "message", "id": 4, "from": "owner", "text": "can one be off?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 140, "kind": "delivered", "ids": [3, 4] }),
        // ^ Sent during the final text: no turn has it.
        json!({ "unix_ms": 150, "kind": "message", "id": 5, "from": "owner", "text": "and today?" }),
    ];
    let read = |lines: &[serde_json::Value]| {
        let log = entries(lines);
        let refs: Vec<&ChatEntry> = log.iter().collect();
        chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" })
    };
    let state = |rows: &[ChatRow], key: &str| {
        let row = rows.iter().find(|row| row.key == key).unwrap();
        (row.message_state, row.thread_state)
    };
    use MessageState::{Answered, Held, Read, Waiting};
    use ThreadState::{Done, LeadWorking};

    let rows = read(&lines);
    for (message, root) in [("message-3", "reply-1"), ("message-4", "reply-2")] {
        assert_eq!(state(&rows, message).0, Some(Read), "{rows:#?}");
        assert_eq!(state(&rows, root).1, Some(LeadWorking));
    }
    assert_eq!(state(&rows, "message-5").0, Some(Waiting));
    assert_eq!(reading(&rows), [Some("reply-1"), Some("reply-2")]);
    assert_eq!(open_count(&rows), 2);

    // ^ A turn that ends with no reply leaves its messages waiting, and their threads working.
    let mut limited = lines.clone();
    limited.push(json!({ "unix_ms": 155, "kind": "limit", "until": "11:00" }));
    let rows = read(&limited);
    assert_eq!(state(&rows, "message-3").0, Some(Held));
    assert_eq!(state(&rows, "reply-1").1, Some(ThreadState::Held));
    // ^ The owner's stop drops what a turn had: no turn takes it again.
    limited.push(
        json!({ "unix_ms": 156, "kind": "stopped", "reason": "the owner stopped the project" }),
    );
    let rows = read(&limited);
    assert_eq!(state(&rows, "message-3").0, None);
    assert_eq!(state(&rows, "reply-1").1, Some(Done));
    assert_eq!(state(&rows, "message-5").0, Some(Waiting));

    // ^ A turn that answers both writes one entry in each place; the late message is read by the
    // next turn.
    lines.push(json!({ "unix_ms": 160, "kind": "reply", "id": 6, "answers": [3], "quote": 3, "thread": "reply-1", "text": "Yes." }));
    lines.push(json!({ "unix_ms": 160, "kind": "reply", "id": 7, "answers": [4], "quote": 4, "thread": "reply-2", "text": "Yes, per sound.", "usage": {} }));
    lines.push(json!({ "unix_ms": 170, "kind": "delivered", "ids": [5] }));
    let rows = read(&lines);
    for (message, root, part) in [
        ("message-3", "reply-1", "reply-6"),
        ("message-4", "reply-2", "reply-7"),
    ] {
        assert_eq!(state(&rows, message).0, Some(Answered), "{rows:#?}");
        assert_eq!(state(&rows, root).1, Some(Done));
        let part = rows.iter().find(|row| row.key == part).unwrap();
        assert_eq!(part.thread.as_deref(), Some(root));
    }
    assert_eq!(state(&rows, "message-5").0, Some(Read));
    assert_eq!(reading(&rows), [None]);
}

// ref: docs/tasks.md "Chat host"
#[test]
fn a_restarted_host_queues_what_no_turn_ended_with() {
    let message = |id: u64, from: &str| json!({ "unix_ms": id, "kind": "message", "id": id, "from": from, "text": "x" });
    let mut lines = vec![
        message(1, "owner"),
        message(2, "events"),
        message(3, "owner"),
        message(4, "events"),
        message(5, "owner"),
        // ^ A turn has 1 to 4; a stand-in answers 3, and the limit holds 4.
        json!({ "unix_ms": 20, "kind": "delivered", "ids": [1, 2, 3, 4] }),
        json!({ "unix_ms": 21, "kind": "reply", "id": 6, "answers": [3], "text": "Me.", "provisional": "Pi" }),
    ];
    let queued = |lines: &[serde_json::Value], held: &[u64]| {
        let mut queued: Vec<u64> = to_queue(&entries(lines), held).into_iter().collect();
        queued.sort_unstable();
        queued
    };
    assert_eq!(queued(&lines, &[4]), [1, 2, 5]);
    // ^ The owner's stop: only an owner message no turn had stays.
    lines.push(
        json!({ "unix_ms": 30, "kind": "stopped", "reason": "the owner stopped the project" }),
    );
    assert_eq!(queued(&lines, &[]), [5]);
}

/// The turn's reply is written as one entry per place: the 7240/7243 shape and 7298-7303 of the
/// chat that showed them, with the ids of the log kept small.
#[test]
fn a_reply_is_written_as_one_entry_in_each_place_it_answers() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "reply", "id": 1, "answers": [], "text": "#617 is landing. Which screens?" }),
        json!({ "unix_ms": 110, "kind": "message", "id": 2, "from": "owner", "text": "그리고 지금 문제" }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "지금도 오버뷰", "thread": "reply-1" }),
        json!({ "unix_ms": 130, "kind": "message", "id": 4, "from": "owner", "text": "also this" }),
        json!({ "unix_ms": 200, "kind": "message", "id": 5, "from": "owner", "text": "해줘", "quote": 1, "thread": "reply-1" }),
        json!({ "unix_ms": 210, "kind": "message", "id": 6, "from": "owner", "text": "맥락이 끊긴거같은데", "quote": 1, "thread": "reply-1" }),
        json!({ "unix_ms": 220, "kind": "message", "id": 7, "from": "owner", "text": "알림 Ux 검토해줘" }),
    ]);
    let mut next = 7;
    let mut write = |words: &str, to: &[u64]| {
        let (written, notes) = compose_reply(
            words,
            to,
            &log,
            |_| None,
            || {
                next += 1;
                next
            },
        );
        assert_eq!(notes, Vec::<String>::new());
        written
    };
    // ^ (id, answers, thread, text, asks, see)
    type Entry = (u64, Vec<u64>, Option<Thread>, String, bool, Option<u64>);
    let shape = |written: &[ChatEvent]| -> Vec<Entry> {
        written
            .iter()
            .map(|event| match event {
                ChatEvent::Reply {
                    id,
                    answers,
                    thread,
                    text,
                    asks,
                    see,
                    ..
                } => (*id, answers.clone(), *thread, text.clone(), *asks, *see),
                other => panic!("{other:?}"),
            })
            .collect()
    };
    let task = Some(Thread::Reply(1));

    let first = write(
        "> message 2\nAll three are fixed.\n\n> message 3\nGone.\n\n> message 4\nDone.",
        &[2, 3, 4],
    );
    assert_eq!(
        shape(&first),
        [
            (8, vec![2], None, "All three are fixed.".into(), false, None),
            (9, vec![3], task, "Gone.".into(), false, None),
            (10, vec![4], None, "Done.".into(), false, None),
        ]
    );

    // ^ Two answers in one thread are two entries, and the question stays with its own words.
    let second = write(
        "> message 5\nI took it as yes.\n\n> message 6\nFound where it broke.\n\n> message 7\nOne list. Should I go with B?",
        &[5, 6, 7],
    );
    assert_eq!(
        shape(&second)
            .iter()
            .map(|entry| (entry.1.clone(), entry.2, entry.4))
            .collect::<Vec<_>>(),
        [
            (vec![5], task, false),
            (vec![6], task, false),
            (vec![7], None, true)
        ]
    );

    // ^ A marker with no words after it shares the words before, which keep their place.
    let trailing = write("> message 3\nGone.\n\n> message 2", &[2, 3]);
    assert_eq!(
        shape(&trailing)
            .iter()
            .map(|entry| (entry.1.clone(), entry.2))
            .collect::<Vec<_>>(),
        [(vec![3], task), (vec![2], None)]
    );

    // ^ A message the lead gave no marker: with a part in its place it joins that part, with none
    // its place gets a pointer to the answer.
    let joined = write("> message 5\nBoth done.", &[5, 6]);
    assert_eq!(shape(&joined)[0].1, [5, 6]);
    let pointed = write("Both done.", &[3, 4]);
    assert_eq!(
        shape(&pointed),
        [
            (17, vec![4], None, "Both done.".into(), false, None),
            (18, vec![3], task, String::new(), false, Some(17)),
        ]
    );

    // ^ Drawn: each entry in its stored place; a pointer is its quote line, which says where.
    let mut all = log.clone();
    all.extend(pointed.into_iter().map(|event| ChatEntry {
        unix_ms: 300,
        event,
    }));
    let refs: Vec<&ChatEntry> = all.iter().collect();
    let rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    let pointer = rows.iter().find(|row| row.key == "reply-18").unwrap();
    assert_eq!(
        (
            pointer.thread.as_deref(),
            pointer.text.as_str(),
            pointer.quoted.as_deref(),
            pointer.quoted_id
        ),
        (
            Some("reply-1"),
            "",
            Some("Answered in the main chat: Both done."),
            Some(17)
        )
    );

    // ^ The turn text names the place and what is quoted.
    assert_eq!(
        named(&log[4], &log),
        "message 5, in thread reply-1, replying to reply 1 in the main chat: \"#617 is landing. Which screens?\""
    );
    let asked: ChatEntry = ChatEntry {
        unix_ms: 400,
        event: ChatEvent::Message {
            id: 20,
            from: wsx_core::task::chat_host::Author::Owner,
            text: "x".into(),
            short: Vec::new(),
            quote: Some(Quote::Task {
                task: 617,
                line: "#617: Pick A or B".into(),
            }),
            for_owner: Vec::new(),
            thread: task,
        },
    };
    assert_eq!(
        named(&asked, &log),
        "message 20, in thread reply-1, answering #617: Pick A or B"
    );
}

/// The lead's `> link` line is stored on the reply it is in, which stays where its answer is:
/// the thread of a task or of a message, never the thread the words are already in.
#[test]
fn a_link_line_is_written_as_the_replys_thread() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "reply", "id": 1, "answers": [], "text": "Two tasks run." }),
        json!({ "unix_ms": 110, "kind": "message", "id": 2, "from": "owner", "text": "which?", "quote": 1, "thread": "reply-1" }),
        json!({ "unix_ms": 200, "kind": "message", "id": 3, "from": "owner", "text": "and #617?" }),
        json!({ "unix_ms": 150, "kind": "reply", "id": 5, "answers": [], "text": "#617 is landing." }),
        json!({ "unix_ms": 210, "kind": "message", "id": 4, "from": "owner", "text": "here too", "thread": "reply-5" }),
    ]);
    // ^ A task is in its topic: a link to it links the topic.
    let topic_of = |task: u32| (task == 617).then_some(Thread::Reply(5));
    let write = |words: &str, to: u64| {
        let mut next = 10;
        let (written, notes) = compose_reply(words, &[to], &log, topic_of, || {
            next += 1;
            next
        });
        let said: Vec<_> = written
            .into_iter()
            .filter_map(|event| match event {
                ChatEvent::Reply {
                    text,
                    thread,
                    about,
                    ..
                } => Some((text, thread, about)),
                _ => None,
            })
            .collect();
        (said, notes)
    };
    let one = |words: &str, to, about| {
        let thread = (to == 4).then_some(Thread::Reply(5));
        assert_eq!(
            write(words, to),
            (vec![("Merged.".to_string(), thread, about)], Vec::new()),
            "{words}"
        );
    };
    one("Merged.\n> link task 617", 3, Some(Thread::Reply(5)));
    one("Merged.\n> link message 4", 3, Some(Thread::Reply(5)));
    one("Merged.\n> link message 2", 3, Some(Thread::Reply(1)));
    // ^ A main-chat message that roots no thread is no thread to point into.
    assert_eq!(write("> link message 3\nMerged.", 3).0[0].2, None);
    let notes = write("> link message 3\nMerged.", 3).1;
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0].starts_with("message 3 roots no thread: link line dropped")
            && notes[0].contains("names a message inside the thread"),
        "{notes:?}"
    );
    // ^ A link is of a main-chat answer: said from a thread it is dropped with a note.
    let (said, notes) = write("Merged.\n> link task 617", 4);
    assert_eq!(
        said,
        vec![("Merged.".to_string(), Some(Thread::Reply(5)), None)]
    );
    assert_eq!(notes.len(), 1);
    assert!(
        notes[0].contains("link line dropped") && notes[0].contains("under the main-chat answer"),
        "{notes:?}"
    );
    assert_eq!(
        write("Merged.\n> link message 99", 3).1,
        ["no message 99 to link: line dropped"]
    );
}

#[test]
fn a_reply_in_a_thread_quotes_and_links_nothing_that_sits_right_above_it() {
    // ^ The owner's two messages of one turn: 2478 in the main chat, 2479 in thread reply-2475.
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "reply", "id": 2475, "answers": [], "text": "Task done." }),
        json!({ "unix_ms": 110, "kind": "message", "id": 2478, "from": "owner", "text": "뭐야 누가한거야" }),
        json!({ "unix_ms": 120, "kind": "message", "id": 2479, "from": "owner", "text": "어디서나온거야 그거", "quote": 2475, "thread": "reply-2475" }),
    ]);
    let later = entries(&[
        json!({ "unix_ms": 130, "kind": "message", "id": 2480, "from": "owner", "text": "and then", "thread": "reply-2475" }),
    ]);
    let write = |words: &str, to: &[u64], log: &[ChatEntry]| {
        let mut next = 2500;
        let (written, notes) = compose_reply(
            words,
            to,
            log,
            |_| None,
            || {
                next += 1;
                next
            },
        );
        let said: Vec<_> = written
            .into_iter()
            .filter_map(|event| match event {
                ChatEvent::Reply {
                    thread,
                    quote,
                    about,
                    ..
                } => Some((thread, quote, about)),
                _ => None,
            })
            .collect();
        (said, notes)
    };
    let turn =
        "> message 2478\nIt was the lead.\n> message 2479\nFrom the log.\n> link message 2478";
    let (said, notes) = write(turn, &[2478, 2479], &log);
    // ^ 2478 is the last item of the main chat, 2479 of its thread: no quote; the link of the
    // thread's answer points back at a main message, so it goes with a note.
    assert_eq!(
        said,
        vec![(None, None, None), (Some(Thread::Reply(2475)), None, None)]
    );
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].starts_with("message 2478 roots no thread: link line dropped"),
        "{notes:?}"
    );
    // ^ A link to a message of a thread, said from a thread, is dropped.
    let (said, notes) = write(
        "> message 2479\nFrom the log.\n> link message 2479",
        &[2479],
        &log,
    );
    assert_eq!(said[0].2, None);
    assert!(
        notes.len() == 1 && notes[0].starts_with("a link said from a thread: link line dropped"),
        "{notes:?}"
    );
    // ^ Another item of the same place between: the answer quotes its message.
    let after = [log.clone(), later].concat();
    let (said, _) = write("> message 2479\nFrom the log.", &[2479], &after);
    assert_eq!(said[0].1, Some(Quote::Entry(2479)));
    // ^ A link into a thread that holds something keeps its card, under a main answer.
    let (said, notes) = write(
        "> message 2478\nIt was the lead.\n> link message 2479",
        &[2478],
        &log,
    );
    assert_eq!(said[0].2, Some(Thread::Reply(2475)), "{notes:?}");
    assert_eq!(notes, Vec::<String>::new());
}

#[test]
fn a_thread_is_active_quiet_then_past_and_a_new_message_brings_it_back() {
    const DAY: u64 = 24 * 60 * 60 * 1000;
    let asked = [
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "text": "#3 and #4.", "thread": "reply-2" }),
    ];
    let read = json!({ "unix_ms": 140, "kind": "thread_read", "key": "reply-2" });
    let again = json!({ "unix_ms": 10 * DAY, "kind": "reply", "id": 5, "answers": [], "text": "#4 landed.", "thread": "reply-2" });
    let life = |lines: &[&serde_json::Value], now: u64| {
        let log: Vec<ChatEntry> = lines
            .iter()
            .map(|line| serde_json::from_value((*line).clone()).unwrap())
            .collect();
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        mark_unread(&mut rows, &log);
        arrange(&mut rows, &[], &[], &[], now, 3);
        listed(&rows)
            .iter()
            .map(|row| (row.key.clone(), row.life.unwrap()))
            .collect::<Vec<_>>()
    };
    let all: Vec<&serde_json::Value> = asked.iter().collect();
    let thread = |life| ("reply-2".to_string(), life);

    assert_eq!(life(&all, 200), [thread(ThreadLife::Active)], "unread");
    let mut seen = all.clone();
    seen.push(&read);
    // ^ Read and quiet, it keeps its place by its newest message (130).
    assert_eq!(life(&seen, 200), [thread(ThreadLife::Quiet)]);
    assert_eq!(life(&seen, 4 * DAY), [thread(ThreadLife::Past)]);
    // ^ A past thread is out of the activity feed too; a main-chat reply that links to it brings
    // it up again, as a message in it does.
    let said = |lines: &[&serde_json::Value], now: u64| {
        let log = entries(&lines.iter().map(|line| (*line).clone()).collect::<Vec<_>>());
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        arrange(&mut rows, &[], &[], &[], now, 3);
        feed::of_chat(&rows)
            .into_iter()
            .filter_map(|event| event.thread)
            .collect::<Vec<_>>()
    };
    assert_eq!(said(&seen, 200), ["reply-2"]);
    assert_eq!(said(&seen, 4 * DAY), [""; 0]);
    let up = json!({ "unix_ms": 10 * DAY, "kind": "reply", "id": 5, "answers": [], "text": "That one again.", "about": "reply-2" });
    let _tmp_path = tempfile::tempdir().unwrap();
    let path = _tmp_path.path().to_path_buf();
    let lines: String = seen
        .iter()
        .chain([&&up])
        .map(|line| format!("{line}\n"))
        .collect();
    std::fs::write(path.join("log.jsonl"), lines).unwrap();
    let dir = ChatDir {
        project_id: "p".into(),
        path: path.clone(),
        chat: "demo".into(),
    };
    // ^ A real read: `page` fills the card's words before it says who has read what.
    let names = Names { own: "Atlas" };
    let mut rows = page(&dir, &Window::Tail, &names, &[], 10 * DAY, |_| {})
        .unwrap()
        .rows;
    let card = rows.iter().find_map(|row| row.about.as_ref()).unwrap();
    assert_eq!(
        (card.thread.as_str(), card.words.as_deref()),
        ("reply-2", Some("Two tasks run."))
    );
    arrange(&mut rows, &[], &[], &[], 10 * DAY, 3);
    let up: Vec<_> = listed(&rows)
        .iter()
        .map(|row| (row.key.clone(), row.life))
        .collect();
    assert_eq!(up, [("reply-2".to_string(), Some(ThreadLife::Active))]);

    seen.push(&again);
    assert_eq!(life(&seen, 10 * DAY), [thread(ThreadLife::Active)]);
}

/// The Threads list keeps a thread through each turn of it, and its line is the newest message:
/// the owner's answer too, which the activity feed leaves out.
#[test]
fn a_listed_thread_says_what_happened_last_at_each_step() {
    let lines = [
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "asks": true, "text": "**Ship** #3 first?\nIt is ready.", "thread": "reply-2" }),
        json!({ "unix_ms": 140, "kind": "message", "id": 5, "from": "owner", "text": "yes", "quote": 4, "thread": "reply-2" }),
        json!({ "unix_ms": 150, "kind": "reply", "id": 6, "answers": [5], "text": "#3 landed.", "thread": "reply-2" }),
    ];
    let after = |count: usize| {
        let log = entries(&lines[..count]);
        let refs: Vec<&ChatEntry> = log.iter().collect();
        let asks = open_asks(&log, &[], "demo", 200);
        let mut rows = chat_rows(&refs, &[], &asks, &[], &Names { own: "Atlas" });
        mark_unread(&mut rows, &log);
        arrange(&mut rows, &[], &[], &[], 200, 3);
        let row = listed(&rows)[0];
        let last = row.last.clone().unwrap();
        assert_eq!(row.key, "reply-2");
        // ^ The lead is not named: it is who answers in a thread.
        let said = match &last.who {
            Some(who) => format!("{who}: {}", last.line),
            None => last.line.clone(),
        };
        (row.thread_state.unwrap(), row.unread, said, last.unix_ms)
    };
    let step = |state, unread, line: &str, at| (state, unread, line.to_string(), at);
    assert_eq!(
        after(4),
        step(ThreadState::YourTurn, true, "Ship #3 first?", 130)
    );
    assert_eq!(
        after(5),
        step(ThreadState::LeadWorking, false, "You: yes", 140)
    );
    assert_eq!(after(6), step(ThreadState::Done, true, "#3 landed.", 150));
}

/// The activity feed says the newest thing told the owner in each place: the main chat and each
/// thread by its title, newest first; the owner's own words and a pointer are none.
#[test]
fn the_feed_holds_the_newest_line_of_each_place() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "text": "#3 and #4.\nBoth build.", "thread": "reply-2" }),
        json!({ "unix_ms": 140, "kind": "reply", "id": 5, "answers": [3], "text": "", "see": 4 }),
        json!({ "unix_ms": 150, "kind": "message", "id": 6, "from": "owner", "text": "ok" }),
    ]);
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    mark_unread(&mut rows, &log);
    let said: Vec<_> = feed::of_chat(&rows)
        .into_iter()
        .map(|event| (event.thread, event.title, event.who, event.line))
        .collect();
    let line = |thread: Option<&str>, title: &str, line: &str| {
        (
            thread.map(str::to_string),
            title.to_string(),
            "Atlas".to_string(),
            line.to_string(),
        )
    };
    assert_eq!(
        said,
        [
            line(Some("reply-2"), "Two tasks run.", "#3 and #4."),
            line(None, "main", "Two tasks run."),
        ]
    );
}

/// A question of no task is answered in the thread of the reply that asks, so that reply carries
/// the ask. A dismiss leaves one line there; a question settled by an answer leaves none.
#[test]
fn a_main_chat_question_is_asked_on_its_reply_and_a_dismiss_leaves_its_line() {
    let _tmp_path = tempfile::tempdir().unwrap();
    let path = _tmp_path.path().to_path_buf();
    let dir = ChatDir {
        project_id: "p".into(),
        path: path.clone(),
        chat: "demo".into(),
    };
    let ask = Ask {
        chat: "demo".into(),
        kind: AskKind::Question,
        thread: "reply-2".into(),
        ask: Some(2),
        options: vec!["Wide".into(), "Narrow".into()],
        ..Ask::default()
    };
    let read = |dismissed: Option<bool>| {
        let mut lines = vec![
            json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "rows?" }),
            json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "asks": true, "text": "Which?" }),
        ];
        lines.extend(dismissed.map(
            |dismissed| json!({ "unix_ms": 120, "kind": "answered", "id": 2, "dismissed": dismissed }),
        ));
        let lines: String = lines.iter().map(|line| format!("{line}\n")).collect();
        std::fs::write(path.join("log.jsonl"), lines).unwrap();
        let names = Names { own: "Atlas" };
        page(&dir, &Window::Tail, &names, &[], 200, |_| {})
            .unwrap()
            .rows
    };
    let mut rows = read(None);
    arrange(&mut rows, std::slice::from_ref(&ask), &[], &[], 200, 3);
    let reply = rows.iter().find(|row| row.key == "reply-2").unwrap();
    assert_eq!(reply.thread, None);
    assert_eq!(reply.turn.as_deref(), Some(&ask));

    let left = |rows: Vec<ChatRow>| {
        rows.into_iter()
            .filter(|row| row.thread.as_deref() == Some("reply-2"))
            .map(|row| row.text)
            .collect::<Vec<_>>()
    };
    assert_eq!(left(read(Some(true))), ["Dismissed"]);
    assert_eq!(left(read(Some(false))), [""; 0]);
}

/// `> main` ends a `> task` part, and a `> task` part never swallows the answer to a message of
/// the turn: the 7836 shape (a reply to a chat's message that opened on a task's news).
#[test]
fn a_main_marker_ends_a_task_part_and_a_message_of_the_turn_is_never_left_unanswered() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "disk?" }),
        json!({ "unix_ms": 110, "kind": "message", "id": 2, "from": "chat:dgv3", "text": "ORICO?" }),
    ]);
    let write = |words: &str, to: &[u64]| {
        let mut next = 10;
        let (written, notes) = compose_reply(
            words,
            to,
            &log,
            |task| (task == 5).then_some(Thread::Reply(50)),
            || {
                next += 1;
                next
            },
        );
        let said: Vec<_> = written
            .into_iter()
            .filter_map(|event| match event {
                ChatEvent::Reply {
                    text,
                    thread,
                    answers,
                    see,
                    ..
                } => Some((text, thread, answers, see.is_some())),
                _ => None,
            })
            .collect();
        (said, notes)
    };
    let task = Some(Thread::Reply(50));
    // ^ Task words, then the main chat's: two entries, the task's topic and main.
    let (said, notes) = write("> task 5\n#5 landed.\n\n> main\nThe disk is fine.", &[1]);
    assert_eq!(
        said,
        [
            ("#5 landed.".into(), task, vec![], false),
            ("The disk is fine.".into(), None, vec![1], false),
        ]
    );
    assert!(notes.is_empty(), "{notes:?}");
    // ^ Words under `> task` only, in a turn with an owner message: it is answered by a pointer
    // in its place, and the agent is told.
    for to in [1, 2] {
        let (said, notes) = write("> task 5\n#5 landed. The disk is fine.", &[to]);
        assert_eq!(
            said,
            [
                ("#5 landed. The disk is fine.".into(), task, vec![], false),
                (String::new(), None, vec![to], true),
            ],
            "{to}"
        );
        assert_eq!(notes.len(), 1, "{notes:?}");
    }
    // ^ A message marker and `> main` in one group: the message's place wins.
    let (said, _) = write("> message 1\n> main\nFine.", &[1]);
    assert_eq!(said, [("Fine.".into(), None, vec![1], false)]);
}

/// A task is data of its topic: its card is a row of the topic's page, its looks and what the lead
/// said of it are there too, and no row of the Threads list is the task's.
#[test]
fn a_topic_counts_its_tasks_in_plain_words() {
    let chip = |id, word| TaskChip {
        id,
        title: String::new(),
        word,
    };
    let line = |tasks: &[TaskChip]| tasks_line(tasks);
    assert_eq!(
        line(&[chip(718, Word::YourTurn)]),
        "1 task needs your answer (#718)"
    );
    assert_eq!(line(&[chip(716, Word::Live)]), "1 task, put into main");
    assert_eq!(
        line(&[
            chip(1, Word::Live),
            chip(2, Word::Live),
            chip(3, Word::Live)
        ]),
        "3 tasks, all put into main"
    );
    assert_eq!(
        line(&[chip(715, Word::InProgress)]),
        "1 task in progress (#715)"
    );
    assert_eq!(
        line(&[chip(1, Word::YourTurn), chip(2, Word::YourTurn)]),
        "2 tasks need your answer (#1, #2)"
    );
    assert_eq!(
        line(&[
            chip(1, Word::Stopped),
            chip(2, Word::Live),
            chip(3, Word::Live)
        ]),
        "3 tasks: 1 is stopped, 2 put into main"
    );
}

/// Line 2 of a topic is what waits on the owner, else what happened last: tasks that are all done
/// leave the last message, and a question of the thread is not hidden by tasks that only work.
#[test]
fn line_two_of_a_topic_says_what_waits_on_the_owner_not_its_done_tasks() {
    let log = entries(&[
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "asks": true, "text": "Which layout?" }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "wide", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "asks": true, "text": "Dark or light?", "thread": "reply-2" }),
    ]);
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let task = |id, word| TopicTask {
        id,
        title: format!("Task {id}"),
        word,
        since_unix_ms: 150,
        ended: None,
        topic: Thread::Reply(2),
    };
    let ask = Ask {
        chat: "demo".into(),
        kind: AskKind::Question,
        thread: "reply-2".into(),
        line: "Dark or light?".into(),
        since_unix_ms: 130,
        text: "Dark or light?".into(),
        ask: Some(4),
        ..Ask::default()
    };
    let line_of = |tasks: &[TopicTask], asks: &[Ask]| {
        let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
        arrange(&mut rows, asks, &[], tasks, 200, 3);
        let root = rows.iter().find(|row| row.key == "reply-2").unwrap();
        root.last.as_ref().map(|last| last.line.clone())
    };
    // ^ Tasks all put into main: the thread's own last words stand.
    let done = line_of(&[task(7, Word::Live)], &[]);
    assert!(!done.unwrap().contains("task"), "the last message stands");
    // ^ A question of the thread, and a task that only works: the question is not hidden.
    let asked = line_of(&[task(7, Word::InProgress)], std::slice::from_ref(&ask));
    assert!(!asked.unwrap().contains("in progress"));
    // ^ A task that works, and nothing asked: the line counts it.
    let works = line_of(&[task(7, Word::InProgress)], &[]);
    assert_eq!(works.as_deref(), Some("1 task in progress (#7)"));
}

#[test]
fn a_task_is_a_card_in_its_topic_and_no_row_of_the_threads_list() {
    let log: Vec<ChatEntry> = [
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Two tasks run." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which ones?", "quote": 2, "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "text": "#3 and #4.", "thread": "reply-2" }),
        json!({ "unix_ms": 140, "kind": "message", "id": 5, "from": "events", "text": "#3 started", "short": [{ "task": 3, "text": "#3 started" }] }),
        json!({ "unix_ms": 150, "kind": "message", "id": 6, "from": "events", "text": "#3 ready", "short": [{ "task": 3, "text": "#3 ready" }] }),
        json!({ "unix_ms": 160, "kind": "reply", "id": 7, "answers": [6], "asks": true, "text": "Land #3?", "thread": "reply-2" }),
        json!({ "unix_ms": 170, "kind": "message", "id": 8, "from": "owner", "text": "after the check", "quote": 7, "thread": "reply-2" }),
        json!({ "unix_ms": 185, "kind": "message", "id": 13, "from": "owner", "text": "and the docs?" }),
    ]
    .iter()
    .map(|line| serde_json::from_value(line.clone()).unwrap())
    .collect();
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let task = |id, word, topic| TopicTask {
        id,
        title: format!("Task {id}"),
        word,
        since_unix_ms: 150,
        ended: None,
        topic,
    };
    let tasks = [
        task(3, Word::YourTurn, Thread::Reply(2)),
        task(4, Word::InProgress, Thread::Reply(2)),
    ];
    let asks = [Ask {
        chat: "demo".into(),
        kind: AskKind::Land,
        task: Some(3),
        thread: "reply-2".into(),
        line: "#3: land it".into(),
        since_unix_ms: 150,
        text: "Land it?".into(),
        ..Ask::default()
    }];
    let mut rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    arrange(&mut rows, &asks, &[], &tasks, 200, 3);
    // ^ Task 3 asks: its card is a row of its topic. Task 4 has no row: its chip says it.
    let card = rows.iter().find(|row| row.key == "task-3").unwrap();
    assert_eq!(card.thread.as_deref(), Some("reply-2"));
    let page: Vec<&str> = rows_of(&rows, "task-3")
        .iter()
        .map(|row| row.key.as_str())
        .collect();
    assert_eq!(page.first(), Some(&"reply-2"), "{page:?}");
    assert!(
        page.contains(&"task-3") && page.contains(&"message-8"),
        "{page:?}"
    );
    assert_eq!(rows_of(&rows, "message-8").len(), page.len());
    // ^ The Threads list: the topic only, standing at its most urgent task; no task row.
    let list: Vec<&str> = listed(&rows).iter().map(|row| row.key.as_str()).collect();
    assert_eq!(list, ["reply-2"]);
    let root = rows.iter().find(|row| row.key == "reply-2").unwrap();
    assert_eq!(root.thread_state, Some(ThreadState::YourTurn));
    let chips: Vec<u32> = root.tasks.iter().map(|chip| chip.id).collect();
    assert_eq!(chips, [3, 4]);
    // ^ Task 4 has no row in the window, and a link to it still opens the topic, where a message
    // written goes (`root_key` is what the composer and the TUI send to).
    assert!(rows.iter().all(|row| row.key != "task-4"));
    assert_eq!(wsx_core::task::thread::root_key(&rows, "task-4"), "reply-2");
    assert_eq!(
        rows_of(&rows, "task-4").len(),
        rows_of(&rows, "reply-2").len()
    );
    // ^ Its second line counts them in plain words: no row, no `land`, no `r3`.
    assert_eq!(
        root.last.as_ref().map(|last| last.line.as_str()),
        Some("2 tasks: 1 needs your answer, 1 in progress")
    );
    assert_eq!(open_count(&rows), 1);
    // ^ Outside the chat a reply in the thread is named with it.
    let said = preview(
        &log,
        log.iter().find(|entry| entry.id() == Some(7)).unwrap(),
        120,
    );
    assert_eq!(
        said,
        (
            "in thread: Two tasks run. · Land #3?".into(),
            Some("reply-2".into())
        )
    );
    // ^ The bars: the topic's replies, no bar of a task.
    let bars = bars(&rows);
    assert!(bars.contains_key("reply-2") && !bars.contains_key("task-3"));
}

/// A thread opens where the owner reads next, one value on its root that both clients follow: at
/// its ask, else at its end.
#[test]
fn a_thread_opens_at_its_ask_or_its_end() {
    use wsx_core::task::thread::{arrange, Opens};
    let task = |id, word, topic| TopicTask {
        id,
        title: format!("Task {id}"),
        word,
        since_unix_ms: 100,
        ended: None,
        topic: Thread::Reply(topic),
    };
    let tasks = [
        task(3, Word::Stopped, 1),
        task(4, Word::InProgress, 2),
        task(5, Word::Live, 3),
    ];
    let mut rows: Vec<ChatRow> = (1..=4)
        .map(|id| ChatRow::line(format!("reply-{id}"), 100, "a reply".into()))
        .collect();
    for row in &mut rows {
        row.thread_state = Some(ThreadState::Done);
    }
    arrange(&mut rows, &[], &[], &tasks, 200, 3);
    let opens = |key: &str| rows.iter().find(|row| row.key == key).unwrap().opens;
    assert_eq!(opens("reply-1"), Some(Opens::Ask), "a stopped task asks");
    assert_eq!(opens("reply-2"), Some(Opens::End));
    assert_eq!(opens("reply-3"), Some(Opens::End));
    assert_eq!(opens("reply-4"), Some(Opens::End));
}

/// A pointer to an answer in a thread names the thread by its root's first words, not "a thread".
#[test]
fn a_pointer_into_a_thread_names_the_thread_by_its_root() {
    let log: Vec<ChatEntry> = [
        json!({ "unix_ms": 100, "kind": "message", "id": 1, "from": "owner", "text": "status?" }),
        json!({ "unix_ms": 110, "kind": "reply", "id": 2, "answers": [1], "text": "Release: two tasks run.\nMore." }),
        json!({ "unix_ms": 120, "kind": "message", "id": 3, "from": "owner", "text": "which?", "thread": "reply-2" }),
        json!({ "unix_ms": 130, "kind": "reply", "id": 4, "answers": [3], "text": "Done.", "thread": "reply-2" }),
        json!({ "unix_ms": 140, "kind": "message", "id": 5, "from": "owner", "text": "and later?" }),
        json!({ "unix_ms": 150, "kind": "reply", "id": 6, "answers": [5], "see": 4, "text": "" }),
    ]
    .into_iter()
    .map(|line| serde_json::from_value(line).unwrap())
    .collect();
    let refs: Vec<&ChatEntry> = log.iter().collect();
    let rows = chat_rows(&refs, &[], &[], &[], &Names { own: "Atlas" });
    let pointer = rows.iter().find(|row| row.pointer).unwrap();
    assert_eq!(
        pointer.quoted.as_deref(),
        Some("Answered in Release two tasks run.: Done."),
        "the root's first line, its colon gone"
    );
}
