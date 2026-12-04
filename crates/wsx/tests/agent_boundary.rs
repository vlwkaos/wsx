//! What the lead's host runs for its agent (`broker::allowed`, `broker::reach`): a host command is
//! refused wherever its flags sit, the reach into another project covers the `wsx task` verbs
//! the role lists, not a `wsx chat` verb of the same name, any other `wsx` command runs as in a
//! plain session, and a task the lead opens meets no one's files. Real host, fake Claude.
//! ref: docs/tasks.md "Permissions", "Lead"

#![cfg(target_os = "macos")]

mod common;

use common::Fixture;
use std::time::{Duration, Instant};

/// The main chat's reply to the owner's message `text`, which runs commands in its turn.
fn chat_runs(fixture: &Fixture, text: &str) -> String {
    chat_runs_in(fixture, "demo", text)
}

/// The reply of chat `chat` to the owner's message `text`.
fn chat_runs_in(fixture: &Fixture, chat: &str, text: &str) -> String {
    let id = fixture.json(&["chat", "say", "--to", chat, text, "--json"])["id"]
        .as_u64()
        .expect("message id");
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let log = fixture.json(&["chat", "read", "--chat", chat, "--json"])["entries"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        if let Some(reply) = log.iter().find(|e| {
            e["kind"] == "reply" && e["to"].as_array().is_some_and(|to| to.contains(&id.into()))
        }) {
            return reply["text"].as_str().unwrap_or_default().to_string();
        }
        assert!(Instant::now() < deadline, "no reply to {text}: {log:?}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// The line of `ran` that reports `command`.
fn ran<'a>(reply: &'a str, command: &str) -> &'a str {
    reply
        .lines()
        .find(|line| line.contains(&format!("ran: {command}")))
        .unwrap_or_else(|| panic!("no run of {command}: {reply}"))
}

#[test]
fn the_lead_reaches_other_projects_only_through_task_verbs() {
    let fixture = Fixture::new();
    let other = fixture.root.join("home/other");
    std::fs::create_dir_all(&other).unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["commit", "-q", "--allow-empty", "-m", "start"],
    ] {
        let done = fixture
            .command(std::path::Path::new("git"))
            .current_dir(&other)
            .args(args)
            .output()
            .expect("run git");
        assert!(done.status.success(), "{done:?}");
    }
    let added = fixture.wsx(&["project", "add", other.to_str().unwrap()]);
    assert!(added.status.success(), "{added:?}");

    let reply = chat_runs(
        &fixture,
        "RUN wsx task list -p other --json\nRUN wsx chat new spy -p other --json\nRUN wsx task -p demo host x 1",
    );
    // ^ `list` is on the lead's reach list: it runs in the other project.
    assert!(!ran(&reply, "wsx task list").contains("-> 2"), "{reply}");
    // ^ `chat new` shares the word `new` with `task new` and is refused there.
    assert!(ran(&reply, "wsx chat new").contains("-> 2"), "{reply}");
    // ^ A host command after a flag is still refused.
    assert!(
        ran(&reply, "wsx task -p demo host").contains("is not for an agent"),
        "{reply}"
    );
    let chats = fixture.json(&["chat", "list", "-p", "other", "--json"]);
    assert!(!chats.to_string().contains("\"spy\""), "{chats}");
}

/// The open and closed tasks of the fixture's project.
fn task_count(fixture: &Fixture) -> usize {
    fixture.json(&["task", "list", "--all", "--json"])["tasks"]
        .as_array()
        .map_or(0, Vec::len)
}

#[test]
fn the_lead_runs_any_wsx_command_and_opens_only_tasks_that_meet_no_one() {
    let fixture = Fixture::new();
    // ^ A command outside `chat`, `task`, `project` and `memory` runs for a trusted chat.
    let reply = chat_runs(&fixture, "RUN wsx session list --json");
    assert!(ran(&reply, "wsx session list").contains("-> 0"), "{reply}");
    // ^ A command clap does not run gets clap's answer, not a refusal that names the groups.
    let reply = chat_runs(
        &fixture,
        "RUN wsx memory add --kind rule\nRUN wsx memory add --help\nRUN wsx --help\nRUN wsx task",
    );
    assert!(
        ran(&reply, "wsx memory add --kind").contains("-> 2 error:"),
        "{reply}"
    );
    assert!(
        reply.contains("--slug <SLUG>") && !reply.contains("may run only"),
        "{reply}"
    );
    assert!(
        ran(&reply, "wsx memory add --help").contains("-> 0 Store a record"),
        "{reply}"
    );
    assert!(
        ran(&reply, "wsx --help").contains("-> 0 Project-first"),
        "{reply}"
    );
    assert!(
        ran(&reply, "wsx task").contains("-> 2 Headless worker tasks"),
        "{reply}"
    );
    // ^ A chat with a goal is not the lead: it runs only `wsx chat`, `task`, `project` and `memory`.
    let goal = fixture.root.join("goal.md");
    std::fs::write(&goal, "Invoices\n").unwrap();
    let made = fixture.wsx(&["chat", "new", "billing", "--goal", goal.to_str().unwrap()]);
    assert!(made.status.success(), "{made:?}");
    let reply = chat_runs_in(&fixture, "billing", "RUN wsx session list --json");
    assert!(
        ran(&reply, "wsx session list").contains("only the trusted lead runs other `wsx` commands"),
        "{reply}"
    );

    // An open task on x.txt, and the lead's own uncommitted y.txt in the main checkout.
    let open = fixture.json(&[
        "task",
        "new",
        "WORK x.txt alpha",
        "--files",
        "x.txt",
        "--json",
    ])["id"]
        .as_u64()
        .expect("task id");
    std::fs::write(fixture.root.join("project/y.txt"), "mine\n").unwrap();
    let before = task_count(&fixture);
    let reply = chat_runs(
        &fixture,
        "RUN wsx task new --files x.txt 'WORK x.txt beta' --json\nRUN wsx task new --files y.txt 'WORK y.txt' --json",
    );
    let same = ran(&reply, "wsx task new --files x.txt");
    assert!(
        !same.contains("-> 0") && same.contains(&format!("meets open #{open} (x.txt)")),
        "{reply}"
    );
    let mine = ran(&reply, "wsx task new --files y.txt");
    assert!(
        !mine.contains("-> 0") && mine.contains("uncommitted changes in the main checkout (y.txt)"),
        "{reply}"
    );
    assert_eq!(task_count(&fixture), before, "a refused task was made");

    // Files that meet no one's, or a wait for the task it meets, make the task.
    let reply = chat_runs(
        &fixture,
        &format!(
            "RUN wsx task new --files z.txt 'WORK z.txt' --json\nRUN wsx task new --files x.txt --after {open} --because files 'WORK x.txt beta' --json"
        ),
    );
    assert!(
        ran(&reply, "wsx task new --files z.txt").contains("-> 0"),
        "{reply}"
    );
    assert!(
        ran(&reply, "wsx task new --files x.txt --after").contains("-> 0"),
        "{reply}"
    );
    // ^ The owner's own `new` is not judged.
    fixture.json(&[
        "task",
        "new",
        "WORK x.txt gamma",
        "--files",
        "x.txt",
        "--json",
    ]);
    assert_eq!(task_count(&fixture), before + 3);
}
