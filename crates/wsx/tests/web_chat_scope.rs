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
             projects = [{:?}]\ncapabilities = [\"task_view\", \"task_act\"]\n",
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
    assert_eq!(
        placed,
        [
            ("task-1", None, "question"),
            ("ask-task-1-0", Some("task-1"), "question")
        ],
        "{chat}"
    );
    assert_eq!(chat["threads"][0]["key"], "task-1", "{chat}");
    assert_eq!(chat["threads"][0]["thread_state"], "your_turn", "{chat}");
    let (status, _, body) = site.request("GET", "/api/tasks/for-you", None);
    assert_eq!(status, 200, "{body}");
    let listed: Value = serde_json::from_str(&body).expect("JSON");
    assert_eq!(
        listed[0]["for_you"].as_array().map(Vec::len),
        Some(1),
        "{listed}"
    );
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

    let store = fs::read_dir(fixture.root.join("state/wsx/tasks"))
        .unwrap()
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .find(|path| path.join("deploying.json").exists())
        .expect("the running record");
    let left: Value =
        serde_json::from_slice(&fs::read(store.join("deploying.json")).unwrap()).unwrap();
    let pid = i32::try_from(left["pid"].as_u64().unwrap()).unwrap();
    // SAFETY: the pid of the deploy this test started.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGKILL) }, 0, "{left}");
    next(false);
    fs::write(fixture.root.join("go"), "").unwrap();
}
