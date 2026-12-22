//! A real `wsx web serve` for one fixture, paired as a browser is.

use super::Fixture;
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

pub struct Server(Child);

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub struct Site {
    pub port: u16,
    pub cookie: String,
}

impl Site {
    /// The open connection after the request is sent; HTTP/1.0, so the server ends it.
    pub fn send(&self, method: &str, path: &str, body: Option<&Value>) -> BufReader<TcpStream> {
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
    pub fn request(&self, method: &str, path: &str, body: Option<&Value>) -> (u16, String, String) {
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
    pub fn project_id(&self, name: &str) -> u64 {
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

/// `wsx web serve` granted `demo` alone, and a device paired with it.
pub fn serve(fixture: &Fixture) -> (Server, Site) {
    serve_with(fixture, "", "")
}

/// `serve` with more capabilities (`, "x"`) and more of the site file.
pub fn serve_with(fixture: &Fixture, capabilities: &str, more: &str) -> (Server, Site) {
    let projects = format!("[{:?}]", fixture.root.join("project").to_str().unwrap());
    serve_site(fixture, "[\"chat\"]", &projects, capabilities, more)
}

/// `serve_with` showing `panels` and granted `projects` (`"all"` or a TOML list of paths).
pub fn serve_site(
    fixture: &Fixture,
    panels: &str,
    projects: &str,
    capabilities: &str,
    more: &str,
) -> (Server, Site) {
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
             public_origin = \"http://127.0.0.1:{port}\"\npanels = {panels}\n[access]\n\
             projects = {projects}\ncapabilities = [\"task_view\", \"task_act\"{capabilities}]\n{more}",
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
