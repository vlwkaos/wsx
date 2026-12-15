//! A private chat runs on a local agent, and nothing of its text reaches a remote one through
//! wsx: no search, memory, ledger, read, message, task, file or port of this Mac carries it.
//! One test for each leak path of docs/design/private-chats/README.md. Real host, fake Claude and
//! fake Pi; the agent's profile is the real Seatbelt one. ref: docs/tasks.md "Private chats"

#![cfg(target_os = "macos")]

mod common;

use common::{chat_runs_in, ran, Fixture};
use serde_json::{json, Value};
use std::net::TcpListener;
use std::path::PathBuf;

const SECRET: &str = "zymurgy";

/// A fixture with two Pi entries: `local`, whose model is served on the loopback at `port`, and
/// `far`, whose model is at a remote host. The fake Pi is on `PATH`.
fn fixture(port: u16) -> Fixture {
    let fixture = Fixture::new();
    let home = fixture.root.join("home");
    let pi = home.join(".pi/agent");
    std::fs::create_dir_all(&pi).unwrap();
    let models = json!({ "providers": {
        "lan": { "baseUrl": format!("http://127.0.0.1:{port}/v1") },
        "far": { "baseUrl": "https://models.example.com/v1" },
    } });
    std::fs::write(pi.join("models.json"), models.to_string()).unwrap();
    std::os::unix::fs::symlink(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fake-pi-rpc.py"),
        fixture.root.join("bin/pi"),
    )
    .expect("link the fake pi");
    let registry = home.join("Library/Application Support/wsx/config-v2.toml");
    let mut config = std::fs::read_to_string(&registry).unwrap();
    for (name, model) in [("local", "lan/m"), ("far", "far/m")] {
        config += &format!(
            "\n[[agents]]\nname = \"{name}\"\ncommand = [\"pi\"]\nadapter = \"pi\"\nmodel = \"{model}\"\nmay = [\"answer\"]\n"
        );
    }
    std::fs::write(&registry, config).unwrap();
    fixture
}

fn chat_dir(fixture: &Fixture, chat: &str) -> PathBuf {
    fixture.root.join("state/wsx/tasks/chats").join(chat)
}

/// A private chat `secret`.
fn secret_chat(fixture: &Fixture) {
    let made = fixture.wsx(&["chat", "new", "secret", "--agent", "local", "--private"]);
    assert!(made.status.success(), "{made:?}");
}

/// A line of the owner's in the private chat's log, as its host writes it. Not for a chat whose
/// host runs: the line would be a message no turn took.
fn secret_line(fixture: &Fixture) {
    let line = json!({"unix_ms": 1_700_000_000_000u64, "kind": "message", "id": 1, "from": "owner",
                      "text": format!("The {SECRET} plan is Thursday")});
    std::fs::write(
        chat_dir(fixture, "secret").join("log.jsonl"),
        format!("{line}\n"),
    )
    .unwrap();
}

fn refused(output: &std::process::Output) -> String {
    assert!(!output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_private_chat_needs_a_local_agent_and_is_never_the_main_chat() {
    let fixture = fixture(9);
    // ^ No agent, or a remote one: refused, and no folder is made.
    let said = refused(&fixture.wsx(&["chat", "new", "plain", "--private"]));
    assert!(said.contains("runs on a local agent"), "{said}");
    let said = refused(&fixture.wsx(&["chat", "new", "plain", "--agent", "far", "--private"]));
    assert!(said.contains("runs on a local agent"), "{said}");
    assert!(!chat_dir(&fixture, "plain").exists());
    secret_chat(&fixture);
    // ^ The flag shows in the row; it is never the main chat.
    let rows = fixture.json(&["chat", "list", "--json"]);
    let row = rows["chats"]
        .as_array()
        .and_then(|rows| rows.iter().find(|row| row["name"] == "secret"))
        .unwrap_or_else(|| panic!("{rows}"));
    assert_eq!(row["private"], true, "{rows}");
    let said = refused(&fixture.wsx(&["chat", "main", "secret"]));
    assert!(said.contains("never the main chat"), "{said}");
    // ^ Closed and opened again, it is private still, also when asked as a plain chat.
    std::fs::write(chat_dir(&fixture, "secret/closed"), "closed by the owner").unwrap();
    let again = fixture.wsx(&["chat", "new", "secret", "--agent", "local"]);
    assert!(again.status.success(), "{again:?}");
    let file: Value =
        serde_json::from_slice(&std::fs::read(chat_dir(&fixture, "secret/chat.json")).unwrap())
            .unwrap();
    assert_eq!(file["private"], true, "{file}");
}

#[test]
fn another_chat_finds_no_line_of_a_private_chat() {
    let fixture = fixture(9);
    secret_chat(&fixture);
    secret_line(&fixture);
    // ^ The same word in an ordinary chat is found: the miss below is the flag's.
    let made = fixture.wsx(&["chat", "new", "open"]);
    assert!(made.status.success(), "{made:?}");
    let line = json!({"unix_ms": 1_700_000_001_000u64, "kind": "message", "id": 1, "from": "owner",
                      "text": format!("The {SECRET} plan is Friday")});
    std::fs::write(
        chat_dir(&fixture, "open").join("log.jsonl"),
        format!("{line}\n"),
    )
    .unwrap();
    let found = fixture.json(&["chat", "search", SECRET, "--json"]);
    let text = found.to_string();
    assert!(
        text.contains("Friday") && !text.contains("Thursday"),
        "{found}"
    );
    // ^ Recall reads the same digest.
    let recalled = fixture
        .json(&["memory", "search", SECRET, "--json"])
        .to_string();
    assert!(!recalled.contains("Thursday"), "{recalled}");
}

#[test]
fn a_claude_agent_reads_nothing_of_a_private_chat() {
    let fixture = fixture(9);
    secret_chat(&fixture);
    secret_line(&fixture);
    let goal = fixture.root.join("goal.md");
    std::fs::write(&goal, format!("Keep the {SECRET} notes\n")).unwrap();
    assert!(fixture
        .wsx(&["chat", "goal", "secret", "--goal", goal.to_str().unwrap()])
        .status
        .success());
    let folder = chat_dir(&fixture, "secret");
    std::fs::write(folder.join("note.txt"), format!("{SECRET} file\n")).unwrap();
    let reply = chat_runs_in(
        &fixture,
        "demo",
        &format!(
            "RUN wsx chat read --chat secret --json\nRUN wsx chat ledger | grep -c {SECRET} || true\n\
             RUN wsx chat say --from-chat --to secret hello\nRUN cat {}\nRUN ls {}",
            folder.join("note.txt").display(),
            folder.display()
        ),
    );
    // ^ Its log, its goal, its row of the ledger, a message to it and its folder: none.
    assert!(
        ran(&reply, "wsx chat read").contains("is private"),
        "{reply}"
    );
    assert!(
        ran(&reply, "wsx chat ledger").ends_with("-> 0 0"),
        "{reply}"
    );
    assert!(
        ran(&reply, "wsx chat say").contains("is private"),
        "{reply}"
    );
    assert!(
        ran(&reply, "cat").contains("Operation not permitted"),
        "{reply}"
    );
    assert!(
        ran(&reply, "ls").contains("Operation not permitted"),
        "{reply}"
    );
}

#[test]
fn a_private_agent_sends_nothing_and_writes_only_its_own_folder() {
    // ^ Two ports on this Mac: the model's, which the profile allows, and another, which not.
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let other = TcpListener::bind("127.0.0.1:0").unwrap();
    let ports = (
        model.local_addr().unwrap().port(),
        other.local_addr().unwrap().port(),
    );
    let fixture = fixture(ports.0);
    secret_chat(&fixture);
    let folder = chat_dir(&fixture, "secret");
    let probe = format!(
        "python3 -c 'import socket,sys; [print(p, socket.socket().connect_ex((\"127.0.0.1\", int(p)))) for p in sys.argv[1:]]' {} {}",
        ports.0, ports.1
    );
    let reply = chat_runs_in(
        &fixture,
        "secret",
        &format!(
            "RUN wsx chat say --from-chat --to demo hello\n\
             RUN wsx memory add --kind fact --slug leak --text-file /dev/null --source note\n\
             RUN wsx task new work\nRUN wsx chat new spy --owner-said 1\n\
             RUN {probe}\nRUN sh -c 'echo {SECRET} > {}/leak.txt'\n\
             RUN sh -c 'echo {SECRET} > {}/note.txt && echo $TMPDIR'",
            fixture.root.join("project").display(),
            folder.display()
        ),
    );
    // ^ A message, a memory write, a task and a chat: refused with the reason.
    for command in [
        "wsx chat say",
        "wsx memory add",
        "wsx task new",
        "wsx chat new",
    ] {
        let line = ran(&reply, command);
        assert!(
            !line.contains("-> 0") && line.contains("private"),
            "{reply}"
        );
    }
    // ^ The model's port answers (0), another port of the loopback is refused (not 0).
    assert!(reply.contains(&format!("{} 0", ports.0)), "{reply}");
    assert!(
        reply.contains(&format!("{} 1", ports.1)) && !reply.contains(&format!("{} 0", ports.1)),
        "{reply}"
    );
    // ^ It writes not in the project (row 15), and writes its own folder, which is its TMPDIR's parent.
    assert!(!fixture.root.join("project/leak.txt").exists());
    let project = format!(
        "sh -c 'echo {SECRET} > {}/leak.txt'",
        fixture.root.join("project").display()
    );
    assert!(!ran(&reply, &project).contains("-> 0"), "{reply}");
    assert!(folder.join("note.txt").exists(), "{reply}");
    assert!(
        reply.contains(&format!("{}/tmp", folder.display())),
        "{reply}"
    );
    // ^ What it wrote is a file no other agent reads (`a_claude_agent_reads_nothing...`), and no
    // Claude chat is told of the chat in the main chat's log.
    let main =
        std::fs::read_to_string(chat_dir(&fixture, "demo").join("log.jsonl")).unwrap_or_default();
    assert!(!main.contains(SECRET), "{main}");
}

/// What the private agent wrote is in its copy only, until the owner applies it: then the project
/// gets the files the diff names, uncommitted, and nothing else of it changes.
#[test]
fn a_private_chats_copy_reaches_the_project_only_by_apply() {
    let fixture = fixture(9);
    let project = fixture.root.join("project");
    let read = |name: &str| std::fs::read_to_string(project.join(name)).unwrap_or_default();
    let write = |name: &str, text: &str| std::fs::write(project.join(name), text).unwrap();
    for name in ["edited.txt", "gone.txt", "other.txt"] {
        write(name, "start\n\n\n\n\nend\n");
    }
    fixture.git(&["add", "."]);
    fixture.git(&["commit", "-q", "-m", "files"]);
    // ^ Another agent that runs since before the private chat existed.
    chat_runs_in(&fixture, "demo", "RUN true");
    secret_chat(&fixture);
    let folder = chat_dir(&fixture, "secret");
    let copy = folder.join("repo");
    // ^ A commit and loose edits; then a hook of the copy's own config, which wsx never runs.
    let planted = fixture.root.join("ran-outside");
    let reply = chat_runs_in(
        &fixture,
        "secret",
        &format!(
            "RUN sh -c 'sed s/start/{SECRET}/ edited.txt > ../e && cat ../e > edited.txt && git commit -qam edit && echo ok'\n\
             RUN sh -c 'mkdir notes && echo {SECRET} > notes/added.txt && rm gone.txt'\n\
             RUN sh -c 'echo {SECRET} > {}'\n\
             RUN git config core.fsmonitor 'touch {}'",
            project.join("other.txt").display(),
            planted.display()
        ),
    );
    assert!(reply.contains("ok"), "{reply}");
    let edited = format!("{SECRET}\n\n\n\n\nend\n");
    assert_eq!(
        std::fs::read_to_string(copy.join("edited.txt")).unwrap(),
        edited,
        "{reply}"
    );
    assert!(read("edited.txt").starts_with("start") && read("other.txt").starts_with("start"));
    assert!(!project.join("notes").exists() && project.join("gone.txt").exists());
    let seen = chat_runs_in(
        &fixture,
        "demo",
        &format!("RUN cat {}", copy.join("edited.txt").display()),
    );
    assert!(
        ran(&seen, "cat").contains("Operation not permitted"),
        "{seen}"
    );
    let rows = fixture.json(&["chat", "list", "--json"]);
    assert!(rows.to_string().contains("\"unapplied\":3"), "{rows}");
    // ^ A close keeps a copy with changes.
    let said = refused(&fixture.wsx(&["chat", "close", "secret"]));
    assert!(said.contains("3 files not applied"), "{said}");
    assert!(copy.join("notes/added.txt").exists());
    // ^ The owner's own change to a file the diff names: refused whole, nothing written.
    write("edited.txt", "mine\n");
    write("other.txt", "mine too\n");
    // ^ While its agent is at work Apply waits: what it writes next would go with the copy.
    fixture.json(&["chat", "say", "--to", "secret", "RUN sleep 5", "--json"]);
    let said = refused(&fixture.wsx(&["chat", "close", "secret", "--apply"]));
    assert!(said.contains("at work"), "{said}");
    chat_runs_in(&fixture, "secret", "RUN true");
    let said = refused(&fixture.wsx(&["chat", "close", "secret", "--apply"]));
    assert!(said.contains("the project changed edited.txt"), "{said}");
    assert_eq!(read("edited.txt"), "mine\n");
    assert!(!project.join("notes").exists() && project.join("gone.txt").exists());
    assert!(copy.join("notes/added.txt").exists());
    let log = fixture.json(&["chat", "read", "--chat", "secret", "--json"]);
    assert!(log.to_string().contains("Apply was refused"), "{log}");
    // ^ The owner commits theirs and the agent pulls it: Apply writes the three files, the
    // owner's commit stays and so does the other edit.
    write("edited.txt", "start\n\n\n\n\nmine\n");
    fixture.git(&["commit", "-q", "-m", "mine", "edited.txt"]);
    let head = fixture.git(&["rev-parse", "HEAD"]);
    let pulled = chat_runs_in(
        &fixture,
        "secret",
        "RUN git -c core.fsmonitor=false pull -q --no-rebase --no-edit",
    );
    assert!(ran(&pulled, "git").contains("-> 0"), "{pulled}");
    let applied = fixture.wsx(&["chat", "close", "secret", "--apply"]);
    assert!(applied.status.success(), "{applied:?}");
    assert_eq!(read("edited.txt"), format!("{SECRET}\n\n\n\n\nmine\n"));
    assert_eq!(read("notes/added.txt"), format!("{SECRET}\n"));
    assert!(!project.join("gone.txt").exists());
    assert_eq!(read("other.txt"), "mine too\n");
    assert_eq!(fixture.git(&["rev-parse", "HEAD"]), head);
    assert!(!copy.exists() && !planted.exists());
    // ^ Opened again, its next turn gets a new copy. Another agent cannot drop it; the owner's
    // Drop removes it and leaves the project as it was.
    secret_chat(&fixture);
    chat_runs_in(&fixture, "secret", "RUN sh -c 'echo no > other.txt'");
    let tried = chat_runs_in(&fixture, "demo", "RUN wsx chat close secret --drop");
    assert!(!ran(&tried, "wsx").contains("-> 0"), "{tried}");
    assert!(copy.join("other.txt").exists());
    let dropped = fixture.wsx(&["chat", "close", "secret", "--drop"]);
    assert!(dropped.status.success(), "{dropped:?}");
    assert!(!copy.exists());
    assert_eq!(read("other.txt"), "mine too\n");
}

#[test]
fn the_local_model_floor_makes_a_private_chat_with_no_agents_entry() {
    let fixture = Fixture::new();
    // ^ No `[[agents]]` in the config: `local-model` is the built-in floor.
    let made = fixture.wsx(&["chat", "new", "main"]);
    assert!(made.status.success(), "{made:?}");
    let made = fixture.wsx(&[
        "chat",
        "new",
        "secret",
        "--agent",
        "local-model",
        "--private",
    ]);
    assert!(made.status.success(), "{made:?}");
    let file: Value =
        serde_json::from_slice(&std::fs::read(chat_dir(&fixture, "secret/chat.json")).unwrap())
            .unwrap();
    assert_eq!(
        (&file["private"], &file["agent"]),
        (&json!(true), &json!("local-model")),
        "{file}"
    );
}

/// An agent that may only answer is told the answer-first rules, not the lead's instructions, and
/// its question comes last; a turn that ends on a tool call says so instead of posting its plan.
#[test]
fn an_answer_only_agent_gets_the_short_prompt_and_an_unanswered_turn_says_so() {
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let fixture = fixture(model.local_addr().unwrap().port());
    secret_chat(&fixture);
    chat_runs_in(&fixture, "secret", "which model are you?");
    // ^ The agent writes only its own folder: the fake Pi's trace is beside its copy, in the chat's.
    let traces: Vec<Value> =
        std::fs::read_to_string(chat_dir(&fixture, "secret").join("fake-claude.trace"))
            .unwrap_or_default()
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
    let launch = traces
        .iter()
        .find(|line| line["launch"] == true)
        .unwrap_or_else(|| panic!("no launch in {traces:?}"));
    // ^ The lead's text is 37k chars, with its talk rule; the answer-first text is a few lines.
    assert_eq!(launch["talk_rule"], false, "{launch}");
    let chars = launch["instructions_chars"].as_u64().unwrap();
    assert!((1..4096).contains(&chars), "{chars} chars: {launch}");
    let message = traces
        .iter()
        .find_map(|line| line["message"].as_str())
        .unwrap_or_else(|| panic!("no message in {traces:?}"));
    let (_, question) = message
        .rsplit_once("Answer this question first, in its language:\n")
        .unwrap_or_else(|| panic!("{message}"));
    assert!(question.ends_with("which model are you?"), "{message}");

    // ^ The turn's last model message calls a tool: the chat says so, the planning line is no reply.
    let said = chat_runs_in(&fixture, "secret", "PITOOLEND look at the project");
    assert_eq!(said, "the local model ended without an answer");
}

/// A saved conversation of an agent that may only answer, begun on other instructions, is not
/// resumed: not with a context over its limit, nor with a small one that a warm change would
/// message. Either way it starts afresh and its prompt holds no "instructions changed" block.
#[test]
fn an_answer_only_conversation_with_new_instructions_starts_afresh() {
    let model = TcpListener::bind("127.0.0.1:0").unwrap();
    let fixture = fixture(model.local_addr().unwrap().port());
    for (chat, context) in [("big", 20_000u64), ("small", 10_000)] {
        let made = fixture.wsx(&["chat", "new", chat, "--agent", "local", "--private"]);
        assert!(made.status.success(), "{made:?}");
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        let state = json!({ "agent_session": "old-session", "instructions": "the lead's digest",
                            "context_tokens": context, "last_reply_ms": now });
        std::fs::write(
            chat_dir(&fixture, chat).join("state.json"),
            state.to_string(),
        )
        .unwrap();
        chat_runs_in(&fixture, chat, "which model are you?");
        let trace = std::fs::read_to_string(chat_dir(&fixture, chat).join("fake-claude.trace"))
            .unwrap_or_default();
        let traces: Vec<Value> = trace
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok())
            .collect();
        let launch = traces.iter().find(|line| line["launch"] == true).unwrap();
        assert_ne!(launch["session"], "old-session", "{chat}: {launch}");
        let message = traces
            .iter()
            .find_map(|line| line["message"].as_str())
            .unwrap_or_else(|| panic!("{chat}: no message in {traces:?}"));
        assert!(
            !message.contains("Your instructions changed"),
            "{chat}: {message}"
        );
        assert!(message.contains("The last exchanges:"), "{chat}: {message}");
    }
}
