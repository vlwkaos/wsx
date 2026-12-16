//! The local model floor: the built-in stand-in, known to wsx without an `[[agents]]` entry or
//! a list edit. It counts only while its endpoint answers. Serving
//! belongs to projk; wsx starts no server. ref: docs/local-model.md, docs/tasks.md "Agents"

use super::agent::{self, Choice};
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The Pi provider name of the floor in the per-launch `models.json`.
pub const PROVIDER: &str = wsx_core::task::local::FLOOR_PROVIDER;
/// How long an answer (or no answer) of the endpoint holds.
const CACHE: Duration = Duration::from_secs(15);
const CONNECT: Duration = Duration::from_secs(1);
const IO: Duration = Duration::from_secs(10);

/// The endpoint's settings: `LOCAL_MODEL_URL`, `LOCAL_MODEL_KEY_FILE` and `LOCAL_MODEL_ID`,
/// with the defaults of docs/local-model.md.
struct Endpoint {
    url: String,
    key_file: PathBuf,
    id: String,
}

fn endpoint() -> Endpoint {
    let env = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
    Endpoint {
        url: wsx_core::task::local::floor_url(),
        key_file: env("LOCAL_MODEL_KEY_FILE").map_or_else(
            || {
                dirs::home_dir()
                    .unwrap_or_default()
                    .join(".local/state/local-model/api-key")
            },
            PathBuf::from,
        ),
        id: wsx_core::task::local::floor_model_id(),
    }
}

/// `GET path` on `url` (plain http): the status and the body, or why there is none.
fn get(url: &str, path: &str, key: Option<&str>) -> Result<(u16, String), String> {
    let silent = || format!("{path} gave no answer in {} s", IO.as_secs());
    let unreachable = |error: std::io::Error| match error.kind() {
        std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => silent(),
        _ => format!("{path} could not be reached: {error}"),
    };
    let authority = url
        .strip_prefix("http://")
        .and_then(|rest| rest.split('/').next())
        .ok_or_else(|| format!("{url} is not an http:// URL"))?;
    let with_port = match authority.contains(':') {
        true => authority.to_string(),
        false => format!("{authority}:80"),
    };
    let addr = with_port
        .to_socket_addrs()
        .ok()
        .and_then(|mut addrs| addrs.next())
        .ok_or_else(|| format!("{authority} does not resolve"))?;
    let mut stream = TcpStream::connect_timeout(&addr, CONNECT).map_err(unreachable)?;
    let timeouts = |stream: &TcpStream| {
        stream.set_read_timeout(Some(IO))?;
        stream.set_write_timeout(Some(IO))
    };
    timeouts(&stream).map_err(unreachable)?;
    let auth = key.map_or(String::new(), |key| {
        format!("Authorization: Bearer {key}\r\n")
    });
    // ^ HTTP/1.0: the answer is not chunked and ends with the connection. One write: a server
    // that closes after its answer must not find a part of the request unread (it would reset).
    let request = format!("GET {path} HTTP/1.0\r\nHost: {authority}\r\n{auth}\r\n");
    stream.write_all(request.as_bytes()).map_err(unreachable)?;
    let mut text = Vec::new();
    stream
        .take(64 * 1024)
        .read_to_end(&mut text)
        .map_err(unreachable)?;
    let text = String::from_utf8_lossy(&text);
    let parsed = text.split_once("\r\n\r\n").and_then(|(head, body)| {
        let status = head.split_whitespace().nth(1)?.parse().ok()?;
        Some((status, body.to_string()))
    });
    parsed.ok_or_else(|| format!("{path} gave no HTTP answer"))
}

fn key_of(file: &Path) -> Option<String> {
    let key = std::fs::read_to_string(file).ok()?;
    Some(key.trim().to_string()).filter(|key| !key.is_empty())
}

/// `get` that must answer 200: the body, or why not.
fn get_ok(url: &str, path: &str, key: Option<&str>) -> Result<String, String> {
    match get(url, path, key)? {
        (200, body) => Ok(body),
        (status, _) => Err(format!("{path} gave status {status}")),
    }
}

/// One line of the report. `fail`: the floor would not answer; `warn`: it answers, but not as
/// docs/local-model.md says; `skip`: not checked for want of an earlier answer.
#[derive(serde::Serialize)]
pub struct Step {
    pub name: &'static str,
    pub state: &'static str,
    pub detail: String,
    /// The one thing to do. Only the command says it; a launch's reason is `detail`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fix: Option<String>,
}

#[derive(serde::Serialize)]
pub struct Report {
    pub ok: bool,
    pub settings: Value,
    pub steps: Vec<Step>,
    /// The ids `/v1/models` lists.
    pub models: Vec<String>,
}

fn step(
    name: &'static str,
    state: &'static str,
    detail: impl Into<String>,
    fix: Option<String>,
) -> Step {
    Step {
        name,
        state,
        detail: detail.into(),
        fix,
    }
}

fn model_ids(body: &str) -> Vec<String> {
    let models = serde_json::from_str::<Value>(body).ok();
    let data = models
        .as_ref()
        .and_then(|models| models.get("data")?.as_array());
    data.into_iter()
        .flatten()
        .filter_map(|model| model.get("id")?.as_str().map(str::to_string))
        .collect()
}

/// The folders of `PATH` hold an executable `pi`.
fn pi_on_path() -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join("pi"))
        .find(|pi| {
            std::fs::metadata(pi)
                .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
        })
}

/// The report of the endpoint's steps. `full` runs every step past a failure, for the command;
/// else the checks of a launch only (key, `/health`, `/v1/models` lists the model), which stop
/// at the first failure.
fn check(endpoint: &Endpoint, full: bool) -> Report {
    let (url, id) = (&endpoint.url, &endpoint.id);
    let from = |name: &str| match std::env::var(name).is_ok_and(|value| !value.is_empty()) {
        true => name.to_string(),
        false => "default".to_string(),
    };
    let mut report = Report {
        ok: true,
        settings: json!({
            "url": {"value": url, "from": from("LOCAL_MODEL_URL")},
            "key_file": {"value": endpoint.key_file, "from": from("LOCAL_MODEL_KEY_FILE")},
            "model_id": {"value": id, "from": from("LOCAL_MODEL_ID")},
        }),
        steps: Vec::new(),
        models: Vec::new(),
    };
    // ^ Whether to go on: a launch stops at its first failure.
    let add = |report: &mut Report, step: Step| {
        report.ok &= step.state != "fail";
        report.steps.push(step);
        full || report.ok
    };
    let file = endpoint.key_file.display();
    let key = key_of(&endpoint.key_file);
    let key_step = match &key {
        None => step(
            "key file",
            "fail",
            format!("the key file {file} is missing or empty"),
            Some(format!(
                "put the server's API key in {file} (mode 600), or set LOCAL_MODEL_KEY_FILE"
            )),
        ),
        Some(_) => {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&endpoint.key_file)
                .map_or(0o600, |meta| meta.permissions().mode() & 0o777);
            match mode {
                0o600 => step("key file", "ok", format!("{file}, mode 600"), None),
                _ => step(
                    "key file",
                    "warn",
                    format!("{file} has mode {mode:o}, not 600"),
                    Some(format!("chmod 600 {file}")),
                ),
            }
        }
    };
    if !add(&mut report, key_step) {
        return report;
    }
    let up = get_ok(url, "/health", None);
    let health = match &up {
        Ok(_) => step("/health", "ok", format!("{url}/health answers 200"), None),
        Err(why) => step(
            "/health",
            "fail",
            why.clone(),
            Some(format!(
                "start the model server at {url} (wsx starts none), or set LOCAL_MODEL_URL"
            )),
        ),
    };
    if !add(&mut report, health) {
        return report;
    }
    let listing = key
        .as_deref()
        .map(|key| get_ok(url, "/v1/models", Some(key)));
    let models = match &listing {
        None => step("/v1/models", "skip", "needs the key file", None),
        Some(Err(why)) => step(
            "/v1/models",
            "fail",
            why.clone(),
            Some("check that the key file holds the server's key".into()),
        ),
        Some(Ok(body)) => {
            report.models = model_ids(body);
            match report.models.contains(id) {
                true => step("/v1/models", "ok", format!("lists model {id}"), None),
                false => {
                    let fix = match report.models.is_empty() {
                        true => "the server lists no model: load one".to_string(),
                        false => format!(
                            "the server lists {}; LOCAL_MODEL_ID picks one of them",
                            report.models.join(", ")
                        ),
                    };
                    step(
                        "/v1/models",
                        "fail",
                        format!("/v1/models does not list model {id}"),
                        Some(fix),
                    )
                }
            }
        }
    };
    if !add(&mut report, models) || !full {
        return report;
    }
    if up.is_ok() {
        let open = match get(url, "/v1/models", None) {
            Ok((401, _)) => step("without the key", "ok", "/v1/models answers 401", None),
            Ok((status, _)) => step(
                "without the key",
                "warn",
                format!("/v1/models answers {status} without the key"),
                Some("start the server with the API key (--api-key-file)".into()),
            ),
            Err(why) => step("without the key", "warn", why, None),
        };
        add(&mut report, open);
    }
    // ^ llama-server's `/props` says the context a request may use; another server may not have it.
    // ^ The body is cut at 64 KiB (the chat template follows the settings), so it is not parsed
    // whole: the first `"n_ctx":` is the context.
    let ctx = key
        .as_deref()
        .and_then(|key| get_ok(url, "/props", Some(key)).ok())
        .and_then(|body| {
            let digits = body.split("\"n_ctx\":").nth(1)?;
            let digits: String = digits.chars().take_while(char::is_ascii_digit).collect();
            digits.parse::<u64>().ok()
        });
    if let Some(ctx) = ctx {
        let wanted = 32768;
        let state = if ctx >= wanted { "ok" } else { "warn" };
        let fix = (ctx < wanted)
            .then(|| format!("start the server with a context of at least {wanted} (--ctx-size)"));
        add(
            &mut report,
            step("context window", state, format!("{ctx} tokens"), fix),
        );
    }
    let pi = match pi_on_path() {
        Some(pi) => step("Pi", "ok", format!("{} is on PATH", pi.display()), None),
        None => step(
            "Pi",
            "fail",
            "pi is not on PATH",
            Some("install Pi and put it on PATH: the floor runs through it".into()),
        ),
    };
    add(&mut report, pi);
    let own = wsx_core::task::local::models_json_url(&wsx_core::task::local::pi_dir(), PROVIDER);
    if let Some(own) = own {
        add(&mut report, step("own provider", "warn", format!("your models.json has {PROVIDER} at {own}: it wins over the floor"), Some(format!("wsx does not check it; remove {PROVIDER} from models.json to use the settings above"))));
    }
    report
}

/// The command's report on the floor's endpoint.
pub fn report() -> Report {
    check(&endpoint(), true)
}

/// Whether the endpoint answers; else the first check that failed, with the URL.
fn answers(endpoint: &Endpoint) -> Result<(), String> {
    let report = check(endpoint, false);
    match report.steps.iter().find(|step| step.state == "fail") {
        Some(step) => Err(format!(
            "the local model does not answer at {}: {}",
            endpoint.url, step.detail
        )),
        None => Ok(()),
    }
}

/// `answers` for the floor's endpoint, remembered briefly: a limit's hold asks on every tick.
/// The one gate of every launch on the floor (`add_provider`) and of the stand-in (`choice`).
fn gate() -> Result<(), String> {
    type Seen = Option<(String, Instant, Result<(), String>)>;
    static LAST: Mutex<Seen> = Mutex::new(None);
    // ^ A test shortens the memory so it can take the endpoint down and up.
    let keep = std::env::var("WSX_TEST_FLOOR_CACHE_SECS")
        .ok()
        .and_then(|secs| secs.parse().ok())
        .map_or(CACHE, Duration::from_secs);
    let endpoint = endpoint();
    let key = format!("{} {}", endpoint.url, endpoint.id);
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((seen, at, result)) = &*last {
        if *seen == key && at.elapsed() < keep {
            return result.clone();
        }
    }
    let result = answers(&endpoint);
    *last = Some((key, Instant::now(), result.clone()));
    result
}

/// The floor, when its endpoint answers and its account has no limit or failed sign-in on
/// record. ref: docs/tasks.md "Agents"
pub fn choice(now_ms: u64) -> Option<Choice> {
    let entry = wsx_core::task::local::floor_entry();
    let (adapter, model) = (entry.adapter?, entry.model?);
    if agent::blocked_until(&agent::account(&adapter, &model), now_ms).is_some() || gate().is_err()
    {
        return None;
    }
    Some(Choice {
        name: entry.name,
        adapter,
        model,
    })
}

/// Why no floor answers, for the line that says Claude is waited for.
pub fn down_note() -> String {
    match gate() {
        Err(why) => format!("no stand-in answers; {why}"),
        Ok(()) => {
            "no stand-in answers; the local model is held by a limit or a failed sign-in".into()
        }
    }
}

/// Give a launch's `models.json` the floor's provider when `model` is the floor's and the file
/// lacks one by that name: an owner's own `llama-wsx` wins. The file is the launch's copy,
/// mode 600, gone with the launch. It fails with the reason when the endpoint does not answer.
/// ref: docs/local-model.md
pub fn add_provider(models_json: &Path, model: &str) -> Result<()> {
    let Some(id) = model.strip_prefix(&format!("{PROVIDER}/")) else {
        return Ok(());
    };
    let mut file = match std::fs::read_to_string(models_json) {
        Ok(text) => serde_json::from_str::<Value>(&text)
            .with_context(|| format!("{} is not JSON", models_json.display()))?,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => json!({}),
        Err(error) => return Err(error).context("cannot read Pi's models.json"),
    };
    let providers = file
        .as_object_mut()
        .context("models.json is not an object")?
        .entry("providers")
        .or_insert_with(|| json!({}))
        .as_object_mut()
        .context("models.json providers is not an object")?;
    if providers.contains_key(PROVIDER) {
        return Ok(());
    }
    // ^ Only a provider wsx supplies is asked: an owner's own `llama-wsx` points where they say.
    gate().map_err(anyhow::Error::msg)?;
    let endpoint = endpoint();
    let key = key_of(&endpoint.key_file).context("the local model's key file is missing")?;
    providers.insert(
        PROVIDER.into(),
        json!({
            "baseUrl": format!("{}/v1", endpoint.url),
            "api": "openai-completions",
            "apiKey": key,
            "models": [{
                "id": id, "name": "Local model (wsx floor)", "reasoning": false,
                "input": ["text"], "contextWindow": 32768, "maxTokens": 2048,
                "compat": { "supportsStore": false, "maxTokensField": "max_tokens" }
            }]
        }),
    );
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(models_json)
        .with_context(|| format!("cannot write {}", models_json.display()))?;
    out.write_all(file.to_string().as_bytes())
        .context("cannot write Pi's models.json")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    /// The path of the request on `stream`, read to the end of its head: a server that closes
    /// with request bytes unread resets the connection.
    fn request_path(stream: &TcpStream) -> String {
        let mut lines = BufReader::new(stream).lines().map_while(Result::ok);
        let path = lines
            .next()
            .and_then(|line| line.split_whitespace().nth(1).map(str::to_string));
        lines.find(|line| line.is_empty());
        path.unwrap_or_default()
    }

    /// A loopback endpoint: per path, `Some(reply)` is written, `None` is never answered.
    fn serve(routes: &'static [(&'static str, Option<&'static str>)]) -> String {
        serve_after(routes, "", Duration::ZERO)
    }

    /// `serve`, where the reply on `slow` comes after `delay` (a model server's cold list).
    fn serve_after(
        routes: &'static [(&'static str, Option<&'static str>)],
        slow: &'static str,
        delay: Duration,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let mut held = Vec::new();
            for stream in listener.incoming().flatten() {
                let path = request_path(&stream);
                match routes.iter().find(|(route, _)| *route == path) {
                    Some((_, Some(reply))) => {
                        if path == slow {
                            std::thread::sleep(delay);
                        }
                        let _ = (&stream).write_all(reply.as_bytes());
                    }
                    Some((_, None)) => held.push(stream),
                    None => {
                        let _ = (&stream).write_all(b"HTTP/1.0 404 Not Found\r\n\r\n");
                    }
                }
            }
        });
        url
    }

    const OK: &str = "HTTP/1.0 200 OK\r\n\r\n{}";
    const LISTED: &str = "HTTP/1.0 200 OK\r\n\r\n{\"data\":[{\"id\":\"m\"}]}";
    const DOWN: &str = "HTTP/1.0 503 Service Unavailable\r\n\r\n";

    #[test]
    fn answers_names_the_check_that_failed() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let key_file = dir.join("key");
        std::fs::write(&key_file, "secret\n").unwrap();
        let on = |url: String, key_file: &Path| Endpoint {
            url,
            key_file: key_file.into(),
            id: "m".into(),
        };
        let why = |endpoint: &Endpoint| answers(endpoint).unwrap_err();
        let up = serve(&[("/health", Some(OK)), ("/v1/models", Some(LISTED))]);
        assert_eq!(answers(&on(up, &key_file)), Ok(()));
        // ^ A cold list (3.5 s here, 3.26 s measured on a real serve) is slow, not down.
        let slow = serve_after(
            &[("/health", Some(OK)), ("/v1/models", Some(LISTED))],
            "/v1/models",
            Duration::from_millis(3500),
        );
        assert_eq!(answers(&on(slow, &key_file)), Ok(()));
        let url = serve(&[("/health", Some(OK)), ("/v1/models", Some(LISTED))]);
        let said = why(&on(url.clone(), &dir.join("none")));
        assert!(said.contains("key file") && said.contains(&url), "{said}");
        let said = why(&on(serve(&[("/health", Some(DOWN))]), &key_file));
        assert!(said.ends_with("/health gave status 503"), "{said}");
        let said = why(&on(serve(&[("/health", None)]), &key_file));
        assert!(said.ends_with("/health gave no answer in 10 s"), "{said}");
        let url = serve(&[("/health", Some(OK)), ("/v1/models", None)]);
        let said = why(&on(url.clone(), &key_file));
        assert_eq!(
            said,
            format!("the local model does not answer at {url}: /v1/models gave no answer in 10 s")
        );
        let said = why(&on(
            serve(&[("/health", Some(OK)), ("/v1/models", Some(OK))]),
            &key_file,
        ));
        assert!(said.ends_with("/v1/models does not list model m"), "{said}");
        let closed = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", closed.local_addr().unwrap());
        drop(closed);
        let said = why(&on(url, &key_file));
        assert!(said.contains("/health could not be reached"), "{said}");
    }
}
