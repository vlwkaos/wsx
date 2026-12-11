//! The web reaches a chat only through a project it runs in (docs/web-client-tasks.md): a site
//! granted `demo` alone gets the answer of an unknown chat for `calm`'s chat, on every route that
//! names one. Its own main chat takes a name for its agent alone, and gives it back. Real
//! `wsx web serve`, paired as a browser is.

#![cfg(target_os = "macos")]

mod common;

use common::Fixture;
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Child, Stdio},
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

struct Site {
    port: u16,
    cookie: String,
}

impl Site {
    /// The open connection after the request is sent; HTTP/1.0, so the server ends it.
    fn send(&self, method: &str, path: &str, body: Option<&Value>) -> BufReader<TcpStream> {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).expect("connect");
        stream
            .set_read_timeout(Some(Duration::from_secs(30)))
            .unwrap();
        let body = body.map(Value::to_string).unwrap_or_default();
        let host = format!("127.0.0.1:{}", self.port);
        write!(
            stream,
            "{method} {path} HTTP/1.0\r\nHost: {host}\r\nOrigin: http://{host}\r\nCookie: {}\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            self.cookie,
            body.len()
        )
        .expect("send the request");
        BufReader::new(stream)
    }

    /// The status, the headers and the body.
    fn request(&self, method: &str, path: &str, body: Option<&Value>) -> (u16, String, String) {
        let mut answer = String::new();
        self.send(method, path, body)
            .read_to_string(&mut answer)
            .expect("read the answer");
        let (head, body) = answer.split_once("\r\n\r\n").expect("an HTTP answer");
        let status = head.split(' ').nth(1).and_then(|code| code.parse().ok());
        (
            status.expect("a status"),
            head.to_string(),
            body.to_string(),
        )
    }

    /// The id of project `name`, from the first `workspace` event.
    fn project_id(&self, name: &str) -> u64 {
        // ^ The stream pings while it is quiet, so no read times out: the wait has its own end.
        let deadline = Instant::now() + Duration::from_secs(30);
        for line in self.send("GET", "/api/events", None).lines() {
            let line = line.expect("an event line");
            assert!(Instant::now() < deadline, "no project {name}; last: {line}");
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let data: Value = serde_json::from_str(data.trim()).unwrap_or_default();
            let found = data["projects"]
                .as_array()
                .and_then(|projects| projects.iter().find(|project| project["name"] == name));
            if let Some(id) = found.and_then(|project| project["id"].as_u64()) {
                return id;
            }
        }
        panic!("no workspace event names {name}");
    }
}

/// A second registered project `calm` with a chat of its own.
fn add_calm(fixture: &Fixture) {
    let calm = fixture.root.join("calm");
    fs::create_dir_all(&calm).unwrap();
    fs::write(calm.join("wsx.config.yml"), "tasks:\n  minFreeGb: 0\n").unwrap();
    for args in [
        &["init", "-q", "--template=", "-b", "main"][..],
        &["add", "."],
        &["commit", "-q", "-m", "start"],
    ] {
        let mut git = fixture.command(Path::new("git"));
        let done = git.arg("-C").arg(&calm).args(args).output().unwrap();
        assert!(done.status.success(), "{done:?}");
    }
    let config = fixture
        .root
        .join("home/Library/Application Support/wsx/config-v2.toml");
    let mut text = fs::read_to_string(&config).unwrap();
    text.push_str(&format!(
        "[[projects]]\nname = \"calm\"\npath = {:?}\n",
        calm.to_str().unwrap()
    ));
    fs::write(config, text).unwrap();
    let made = fixture.wsx(&["chat", "new", "calm", "-p", "calm"]);
    assert!(made.status.success(), "{made:?}");
}

/// `wsx web serve` granted `demo` alone, and a device paired with it.
fn serve(fixture: &Fixture) -> (Server, Site) {
    serve_with(fixture, "", "")
}

/// `serve` with more capabilities (`, "x"`) and more of the site file.
fn serve_with(fixture: &Fixture, capabilities: &str, more: &str) -> (Server, Site) {
    let port = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let file = fixture.root.join("narrow.toml");
    fs::write(
        &file,
        format!(
            "id = \"narrow\"\nname = \"narrow\"\nport = {port}\n\
             public_origin = \"http://127.0.0.1:{port}\"\npanels = [\"chat\"]\n[access]\n\
             projects = [{:?}]\ncapabilities = [\"task_view\", \"task_act\"{capabilities}]\n{more}",
            fixture.root.join("project").to_str().unwrap()
        ),
    )
    .unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
    let wsx = Path::new(env!("CARGO_BIN_EXE_wsx"));
    let file = file.to_str().unwrap();
    let child = fixture
        .command(wsx)
        .args(["web", "serve", "--site", file])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("start the web server");
    let server = Server(child);
    let deadline = Instant::now() + Duration::from_secs(60);
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        assert!(Instant::now() < deadline, "the web server did not listen");
        std::thread::sleep(Duration::from_millis(100));
    }
    let printed = fixture.wsx(&["web", "pair", "--site", file]);
    let printed = String::from_utf8_lossy(&printed.stdout);
    let code = printed
        .lines()
        .next()
        .and_then(|line| line.split(' ').next_back());
    let mut site = Site {
        port,
        cookie: String::new(),
    };
    let paired = json!({ "code": code.expect("a pairing code"), "name": "test" });
    let (status, head, body) = site.request("POST", "/api/pair", Some(&paired));
    assert_eq!(status, 200, "{body}");
    site.cookie = head
        .lines()
        .find_map(|line| line.strip_prefix("set-cookie: "))
        .and_then(|value| value.split(';').next())
        .expect("a session cookie")
        .to_string();
    (server, site)
}

#[test]
fn a_chat_of_another_project_is_not_reached_and_the_main_agent_is_named() {
    let fixture = Fixture::new();
    add_calm(&fixture);
    // ^ wsxd lists the registered projects after a wsx client syncs them.
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let (_server, site) = serve(&fixture);
    let base = format!("/api/tasks/{}", site.project_id("demo"));

    for url in ["/chat?chat=demo", "?chat=demo"] {
        let (status, _, body) = site.request("GET", &format!("{base}{url}"), None);
        assert_eq!(status, 200, "{url}: {body}");
    }
    for (method, url, sent, refused) in [
        ("GET", "/chat?chat=calm", None, 404),
        ("GET", "?chat=calm", None, 404),
        (
            "POST",
            "/say",
            Some(json!({ "text": "STATUS", "chat": "calm" })),
            404,
        ),
        (
            "POST",
            "/chats/calm/rename",
            Some(json!({ "lead": "Intruder" })),
            409,
        ),
        (
            "POST",
            "/chats/calm/folder",
            Some(json!({ "folder": "Mine" })),
            409,
        ),
        ("POST", "/chats/calm/dismiss", Some(json!({})), 409),
        ("POST", "/chats/calm/copy/apply", Some(json!({})), 409),
        ("POST", "/chats/calm/copy/drop", Some(json!({})), 409),
        ("POST", "/chats/calm/close", Some(json!({})), 409),
    ] {
        let (status, _, body) = site.request(method, &format!("{base}{url}"), sent.as_ref());
        assert!(
            status == refused && body.contains("no open chat calm"),
            "{url}: {status} {body}"
        );
    }

    for lead in ["Rowan", ""] {
        let sent = json!({ "lead": lead });
        let url = format!("{base}/chats/demo/rename");
        let (status, _, body) = site.request("POST", &url, Some(&sent));
        assert_eq!(status, 200, "{body}");
        let answer: Value = serde_json::from_str(&body).expect("JSON");
        let named = answer["lead"].as_str().unwrap_or_default();
        assert_eq!(answer["title"], "", "{answer}");
        assert!(!named.is_empty(), "{answer}");
        assert_eq!(named == "Rowan", !lead.is_empty(), "{answer}");
    }
}

/// A task of `demo`, written into its store as its host would leave it.
fn staged(fixture: &Fixture, id: u32, state: &str, extra: Value) {
    // ^ wsx names a project by its real path.
    let project = fixture.root.join("project").canonicalize().unwrap();
    let project_id = wsx_core::task::store::project_id("demo", &project);
    let dir = fixture
        .root
        .join("state/wsx/tasks")
        .join(&project_id)
        .join(id.to_string());
    fs::create_dir_all(&dir).unwrap();
    let mut record = json!({
        "id": id, "project": "demo", "project_id": project_id, "project_path": project,
        "default_branch": "main", "base": "abc", "branch": format!("wsx/t{id}"),
        "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "m",
        "checks": [], "agent_session": null, "state": state, "revision": 0,
        "title": format!("Task {id}"), "created_by": "owner",
        "created_unix_ms": 1, "updated_unix_ms": 2,
    });
    record
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().cloned().unwrap_or_default());
    fs::write(dir.join("task.json"), record.to_string()).unwrap();
}

/// The page places nothing: the overview carries the For you rows and the counts that are them,
/// and a chat read carries what is open, placed (`thread::open_now`), and its Threads list.
#[test]
fn the_server_sends_what_is_open_placed_and_counted() {
    let fixture = Fixture::new();
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let asks = json!({ "waiting": { "on": "owner", "reason": "Pick one\n\n- Wide\n- Narrow" } });
    staged(&fixture, 1, "waiting", asks);
    staged(&fixture, 2, "working", json!({}));
    let (_server, site) = serve(&fixture);
    let base = format!("/api/tasks/{}", site.project_id("demo"));
    let get = |url: &str| -> Value {
        let (status, _, body) = site.request("GET", &format!("{base}{url}"), None);
        assert_eq!(status, 200, "{url}: {body}");
        serde_json::from_str(&body).expect("JSON")
    };

    let overview = get("");
    let rows: Vec<(&str, &str)> = overview["for_you"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["kind"].as_str().unwrap_or_default(),
                row["thread"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    assert_eq!(rows, [("question", "task-1")], "{overview}");
    assert_eq!(overview["counts"]["turns"], 1, "{overview}");
    let words: Vec<(u64, &str)> = overview["tasks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|task| {
            (
                task["id"].as_u64().unwrap_or_default(),
                task["stage"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    assert!(words.contains(&(1, "your_turn")), "{words:?}");
    assert!(words.contains(&(2, "in_progress")), "{words:?}");

    let chat = get("/chat");
    let placed: Vec<(&str, Option<&str>, &str)> = chat["marks"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["key"].as_str().unwrap_or_default(),
                row["thread"].as_str(),
                row["turn"]["kind"].as_str().unwrap_or_default(),
            )
        })
        .collect();
    // ^ #2 asks nothing and has no line in the chat: it is a thread all the same, for the list.
    assert_eq!(
        placed,
        [
            ("task-2", None, ""),
            ("task-1", None, "question"),
            ("ask-task-1-0", Some("task-1"), "question")
        ],
        "{chat}"
    );
    assert_eq!(chat["threads"][0]["key"], "task-1", "{chat}");
    assert_eq!(chat["threads"][0]["thread_state"], "your_turn", "{chat}");
    assert_eq!(chat["threads"][1]["key"], "task-2", "{chat}");
    assert_eq!(chat["threads"][1]["listed_only"], true, "{chat}");
    let (status, _, body) = site.request("GET", "/api/tasks/for-you", None);
    assert_eq!(status, 200, "{body}");
    let listed: Value = serde_json::from_str(&body).expect("JSON");
    assert_eq!(
        listed[0]["for_you"].as_array().map(Vec::len),
        Some(1),
        "{listed}"
    );
}

/// A message said in a thread is in the Threads list on the next read, with where it stands and,
/// while a turn runs, the place that turn answers; Home counts the thread.
#[test]
fn a_message_said_in_a_thread_lists_it_at_once() {
    let fixture = Fixture::new();
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let (_server, site) = serve(&fixture);
    let base = format!("/api/tasks/{}", site.project_id("demo"));
    let get = |url: &str| -> Value {
        let (status, _, body) = site.request("GET", &format!("{base}{url}"), None);
        assert_eq!(status, 200, "{url}: {body}");
        serde_json::from_str(&body).expect("JSON")
    };
    let say = |message: Value| -> u64 {
        let (status, _, body) = site.request("POST", &format!("{base}/say"), Some(&message));
        assert_eq!(status, 200, "{body}");
        serde_json::from_str::<Value>(&body).expect("JSON")["id"]
            .as_u64()
            .expect("message id")
    };
    let until = |label: &str, test: &dyn Fn(&Value) -> bool| -> Value {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let chat = get("/chat");
            if test(&chat) {
                return chat;
            }
            assert!(Instant::now() < deadline, "{label}: {chat}");
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    say(json!({ "text": "hello" }));
    let answered = until("the first reply", &|chat| {
        chat["busy"] == false
            && chat["rows"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|row| row["author"] == "manager"))
    });
    let lead = answered["rows"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["author"] == "manager")
        .unwrap()
        .clone();
    let root = lead["key"].as_str().unwrap().to_string();
    // ^ The turn runs until `go` exists.
    let go = fixture.root.join("go");
    say(json!({ "text": format!("MHANG {}", go.display()) }));
    until("a turn that runs", &|chat| chat["busy"] == true);
    let id = say(json!({ "text": "and this?", "quote": lead["id"], "thread": root })).to_string();

    let chat = get("/chat");
    assert_eq!(chat["threads"][0]["key"], root.as_str(), "{chat}");
    assert_eq!(chat["threads"][0]["thread_state"], "lead_working", "{chat}");
    // ^ A held turn makes no tool call, so it takes nothing more.
    assert_eq!(chat["states"][&id], "waiting", "{chat}");
    let overview = get("");
    assert_eq!(overview["counts"]["threads"], 1, "{overview}");
    assert_eq!(overview["chats"][0]["counts"]["threads"], 1, "{overview}");

    // ^ The places come from the log: the turn's message is in the main chat.
    assert_eq!(chat["reading"], json!([null]), "{chat}");
    fs::write(go, "").unwrap();
    let done = until("both answered", &|chat| {
        chat["states"]
            .as_object()
            .is_some_and(|left| left.is_empty())
    });
    assert_eq!(done["reading"], json!([]), "{done}");
}

/// One turn answers messages of two places: each answer is its own entry where its message is, a
/// message the lead gave no marker gets a pointer in its place, the turn text names each place and
/// quote, and a Reply on the second entry stores that one. ref: docs/design/chat-places.md
#[test]
fn each_answer_lands_in_its_messages_place_and_a_reply_quotes_the_one_picked() {
    let fixture = Fixture::new();
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let (_server, site) = serve(&fixture);
    let base = format!("/api/tasks/{}", site.project_id("demo"));
    let say = |message: Value| -> u64 {
        let (status, _, body) = site.request("POST", &format!("{base}/say"), Some(&message));
        assert_eq!(status, 200, "{body}");
        serde_json::from_str::<Value>(&body).expect("JSON")["id"]
            .as_u64()
            .expect("message id")
    };
    // ^ The rows once the chat is idle and no message waits or is read.
    let settled = |holds: &dyn Fn(&[Value]) -> bool| -> Vec<Value> {
        let deadline = Instant::now() + Duration::from_secs(60);
        loop {
            let (status, _, body) = site.request("GET", &format!("{base}/chat"), None);
            assert_eq!(status, 200, "{body}");
            let chat: Value = serde_json::from_str(&body).expect("JSON");
            let rows = chat["rows"].as_array().cloned().unwrap_or_default();
            if chat["busy"] == false && holds(&rows) {
                return rows;
            }
            assert!(Instant::now() < deadline, "not settled: {chat}");
            std::thread::sleep(Duration::from_millis(200));
        }
    };
    let row = |rows: &[Value], test: &dyn Fn(&Value) -> bool| -> Value {
        rows.iter()
            .find(|row| test(row))
            .cloned()
            .unwrap_or_else(|| panic!("no such row: {rows:#?}"))
    };
    let says =
        |words: &'static str| move |row: &Value| row["author"] == "manager" && row["text"] == words;
    // ^ A turn that runs until `go` exists, so the next two messages share one turn.
    let held = |go: &std::path::Path| {
        say(json!({ "text": format!("MHANG {}", go.display()) }));
    };

    say(json!({ "text": "hello" }));
    let rows = settled(&|rows| rows.iter().any(|row| row["author"] == "manager"));
    let first = row(&rows, &|row| row["author"] == "manager");
    let root = first["key"].as_str().unwrap().to_string();

    let go = fixture.root.join("go");
    held(&go);
    let main = say(json!({ "text": "QUOTE OWNER_SAID the build passes" }));
    let threaded = say(json!({
        "text": format!("QUOTE {} the deploy is live ECHO", main + 1),
        "quote": first["id"], "thread": root,
    }));
    assert_eq!(threaded, main + 1);
    fs::write(&go, "").unwrap();
    let rows = settled(&|rows| rows.iter().any(says("the build passes")));
    let (in_thread, in_main) = (
        row(&rows, &says("the deploy is live ECHO")),
        row(&rows, &says("the build passes")),
    );
    assert_eq!(
        (&in_thread["thread"], &in_thread["quoted_id"]),
        (&json!(root), &json!(threaded)),
        "{rows:#?}"
    );
    assert_eq!(
        (&in_main["thread"], &in_main["quoted_id"]),
        (&Value::Null, &json!(main)),
        "{rows:#?}"
    );

    // ^ The turn text named the thread message's place and what it quotes.
    let named = format!(
        "Owner (message {threaded}, in thread {root}, replying to reply {} in the main chat: \"ok\"):",
        first["id"]
    );
    let turns: Vec<String> = fixture
        .traces()
        .iter()
        .filter_map(|trace| trace["turn"].as_str().map(str::to_string))
        .collect();
    assert!(
        turns.iter().any(|turn| turn.contains(&named)),
        "{named}: {turns:#?}"
    );

    // ^ Reply on the second entry of that turn: its id is stored and its line is the one shown.
    let picked = say(json!({
        "text": "and that?", "quote": in_main["id"], "thread": in_main["key"],
    }));
    let rows = settled(&|rows| rows.iter().any(|row| row["id"] == picked));
    let asked = row(&rows, &|row| row["id"] == picked);
    assert_eq!(
        (&asked["quoted_id"], &asked["quoted"], &asked["thread"]),
        (&in_main["id"], &json!("the build passes"), &in_main["key"])
    );

    // ^ The lead marks only the main message: the thread's one is not lost, its place says
    // where it was answered.
    let go = fixture.root.join("go-again");
    held(&go);
    let marked = say(json!({ "text": "QUOTE OWNER_SAID both are fine" }));
    let unmarked = say(json!({ "text": "what about this?", "thread": root }));
    fs::write(&go, "").unwrap();
    let rows = settled(&|rows| rows.iter().any(says("both are fine")));
    let answer = row(&rows, &says("both are fine"));
    assert_eq!(answer["quoted_id"], marked, "{rows:#?}");
    let pointer = row(&rows, &|row| {
        row["author"] == "manager" && row["quoted_id"] == answer["id"]
    });
    assert_eq!(
        (&pointer["thread"], &pointer["text"], &pointer["quoted"]),
        (
            &json!(root),
            &json!(""),
            &json!("Answered in the main chat: both are fine")
        ),
        "{rows:#?}"
    );
    let state = row(&rows, &|row| row["id"] == unmarked);
    assert_eq!(state["thread"], root.as_str());

    // ^ A Reply on a To check item stores the owner's words as typed, with the item beside
    // them; the turn text the lead gets says the verdict.
    let store = fs::read_dir(fixture.root.join("state/wsx/tasks"))
        .unwrap()
        .filter_map(Result::ok)
        .find(|entry| entry.file_name().to_string_lossy().starts_with("demo-"))
        .expect("the project's task store");
    fs::write(
        store.path().join("checks.jsonl"),
        format!(
            "{}\n",
            json!({ "id": "c1", "task": 7, "revision": 1, "commit": "abc", "check": "the row",
                "pass_if": "it is", "state": "open", "unix_ms": 1, "added_unix_ms": 1 })
        ),
    )
    .unwrap();
    let words = "looks off ECHO";
    let replied = say(json!({ "text": words, "quote": { "check": "c1" } }));
    settled(&|rows| rows.iter().any(|row| row["id"] == replied));
    let log =
        fs::read_to_string(fixture.root.join("state/wsx/tasks/chats/demo/log.jsonl")).unwrap();
    let stored = log
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .find(|line| line["kind"] == "message" && line["id"] == replied)
        .expect("the stored message");
    assert_eq!(
        (&stored["text"], &stored["quote"]),
        (&json!(words), &json!({ "check": "c1" }))
    );
    let named = format!(
        "Owner (message {replied}, in thread task-7, To check c1 replied; the item: \"the row\"):\n{words}"
    );
    wait_for_turn(&fixture, &named);
}

/// Waits until a turn of the fake lead holds `text`.
fn wait_for_turn(fixture: &Fixture, text: &str) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !fixture.traces().iter().any(|trace| {
        trace["turn"]
            .as_str()
            .is_some_and(|turn| turn.contains(text))
    }) {
        assert!(Instant::now() < deadline, "no turn holds {text}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

// ref: docs/web-client-tasks.md "Project screen"
#[test]
fn an_open_page_hears_a_deploy_start_and_a_killed_one_end() {
    // ^ The command runs until `go` exists, at most a minute.
    let fixture = Fixture::with_tasks_config(
        "  deploy:\n    command: 'i=0; while [ ! -e {root}/go ] && [ $i -lt 600 ]; do sleep 0.1; i=$((i+1)); done'\n",
    );
    // ^ wsxd lists the registered projects after a wsx client syncs them.
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let (_server, site) = serve(&fixture);
    let id = site.project_id("demo");
    let mut events = site.send("GET", "/api/events", None).lines();
    // The project's next `tasks` event whose deploy runs, or does not.
    let mut next = |running: bool| -> Value {
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            assert!(Instant::now() < deadline, "no event: running {running}");
            let line = events.next().expect("the stream is open").expect("a line");
            let Some(data) = line.strip_prefix("data:") else {
                continue;
            };
            let data: Value = serde_json::from_str(data.trim()).unwrap_or_default();
            let overview = data["project"] == id && data.get("deploying").is_some();
            if overview && data["deploying"].is_null() != running {
                return data["deploying"].clone();
            }
        }
    };
    let answer = fixture.json(&["project", "deploy", "--json"]);
    let run = next(true);
    assert_eq!(
        (&run["kind"], &run["commit"]),
        (&json!("deploy"), &answer["commit"]),
        "{run}"
    );

    fixture.kill_deploy();
    next(false);
    fs::write(fixture.root.join("go"), "").unwrap();
}

/// A push service on this machine: it takes every push and counts them.
fn push_service() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let origin = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let taken = Arc::new(AtomicUsize::new(0));
    let count = taken.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut length = 0;
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|read| read > 2) {
                let header = line.to_ascii_lowercase();
                if let Some(value) = header.strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
                line.clear();
            }
            let _ = reader.read_exact(&mut vec![0; length]);
            let _ = reader.get_mut().write_all(
                b"HTTP/1.1 201 Created\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
            );
            count.fetch_add(1, Ordering::SeqCst);
        }
    });
    (origin, taken)
}

/// A paired device that takes pushes, with one open page, on `fixture`'s project.
fn push_site(fixture: &Fixture) -> (Server, Site, BufReader<TcpStream>, Arc<AtomicUsize>) {
    let keys = fixture.wsx(&["web", "vapid"]);
    let keys = String::from_utf8_lossy(&keys.stdout).into_owned();
    let word = |mark: &str| {
        let rest = keys.split_once(mark).expect("a key").1;
        rest.split(['"', '\n']).next().unwrap().to_string()
    };
    let (private, public) = (word("private_key = \""), word("reference): "));
    let (service, taken) = push_service();
    let more = format!(
        "[push]\nsubject = \"mailto:t@example.invalid\"\nprivate_key = \"{private}\"\n\
         service_origins = [\"{service}\"]\n[notify.manager]\nmerge_seconds = 1\n"
    );
    let (server, site) = serve_with(fixture, ", \"push\"", &more);
    let subscribe = json!({
        // ^ Any point of the curve is a receiver's key.
        "subscription": { "endpoint": format!("{service}/device"),
            "keys": { "p256dh": public, "auth": "AAAAAAAAAAAAAAAAAAAAAA" } },
        "choices": { "manager": true, "agents": false, "reminders": false, "silent": [] },
    });
    let (status, _, body) = site.request("POST", "/api/push", Some(&subscribe));
    assert_eq!(status, 200, "{body}");
    // ^ The open page: it is there while this stream is.
    let stream = site.send("GET", "/api/events?page=open-page", None);
    (server, site, stream, taken)
}

/// The open page now shows `places`.
fn show(site: &Site, places: &[&str]) {
    let shows = json!({ "page": "open-page", "places": places });
    let (status, _, body) = site.request("POST", "/api/presence", Some(&shows));
    assert_eq!(status, 200, "{body}");
}

/// Waits for the `count`th push.
fn pushed(taken: &AtomicUsize, count: usize) {
    let deadline = Instant::now() + Duration::from_secs(30);
    while taken.load(Ordering::SeqCst) < count {
        assert!(Instant::now() < deadline, "push {count} did not come");
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// No push for what a page has had time to take: past the watch's look (2 s) and the merge
/// window (1 s).
fn no_more_than(taken: &AtomicUsize, count: usize, why: &str) {
    std::thread::sleep(Duration::from_secs(8));
    assert_eq!(taken.load(Ordering::SeqCst), count, "{why}");
}

/// No push for a place a page of the device has on screen; the same kind of ask elsewhere does
/// push. ref: docs/web-client.md "Notifications"
#[test]
fn no_push_for_the_thread_that_is_open() {
    let fixture = Fixture::new();
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let (_server, site, _stream, taken) = push_site(&fixture);
    // ^ The first look at the project, which pushes nothing, is over once this answers.
    let project = site.project_id("demo");
    // ^ As the page of the main chat names an open thread (web/places.js).
    let places = format!("#/p/{project}/thread/task-2");
    show(&site, &["#/c/demo/thread/task-2", &places]);

    let ask = || json!({ "waiting": { "on": "owner", "reason": "Pick one" } });
    staged(&fixture, 1, "waiting", ask());
    pushed(&taken, 1);
    staged(&fixture, 2, "waiting", ask());
    no_more_than(&taken, 1, "#2 was on screen");
    // ^ The watch still pushes what is not on screen.
    staged(&fixture, 3, "waiting", ask());
    pushed(&taken, 2);
}

/// An answer to the owner pushes unless its place is on screen, and what the main chat draws
/// is on screen there, also a post or a question whose push would open its thread.
#[test]
fn an_answer_pushes_when_its_place_is_not_on_screen() {
    let fixture = Fixture::new();
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let made = fixture.wsx(&["chat", "new", "aside", "-p", "demo"]);
    assert!(made.status.success(), "{made:?}");
    let log = fixture.root.join("state/wsx/tasks/chats/aside/log.jsonl");
    let say = |entries: &[Value]| {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&log)
            .unwrap();
        let now = wsx_core::task::now_unix_ms();
        let lines: String = entries
            .iter()
            .map(|entry| {
                let mut entry = entry.clone();
                entry["unix_ms"] = json!(now);
                format!("{entry}\n")
            })
            .collect();
        file.write_all(lines.as_bytes()).unwrap();
    };
    let asked = |id: u64, thread: Option<&str>| {
        let mut message = json!({ "kind": "message", "id": id, "from": "owner", "text": "and?" });
        let mut reply =
            json!({ "kind": "reply", "id": id + 1, "answers": [id], "text": "Merged." });
        if let Some(thread) = thread {
            message["thread"] = json!(thread);
            reply["thread"] = json!(thread);
        }
        [message, reply]
    };
    let (_server, site, _stream, taken) = push_site(&fixture);
    site.project_id("demo");
    // ^ The watch's first look at the chat, which pushes nothing.
    std::thread::sleep(Duration::from_secs(3));

    show(&site, &["#/c/aside"]);
    say(&asked(1, None));
    say(&[
        json!({ "kind": "message", "id": 3, "from": "events", "text": "#7 failed" }),
        json!({ "kind": "reply", "id": 4, "answers": [3], "text": "It broke.", "post": true, "level": "warn" }),
        json!({ "kind": "message", "id": 5, "from": "events", "text": "#8 is ready" }),
        json!({ "kind": "reply", "id": 6, "answers": [5], "text": "Land it?", "asks": true }),
    ]);
    no_more_than(&taken, 0, "the main chat showed all of it");
    say(&asked(7, Some("reply-2")));
    pushed(&taken, 1);
    show(&site, &["#/c/aside/thread/reply-2"]);
    say(&asked(9, Some("reply-2")));
    no_more_than(&taken, 1, "the thread was open");
    say(&asked(11, None));
    pushed(&taken, 2);
}
