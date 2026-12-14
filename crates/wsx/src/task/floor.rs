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

/// Whether `/health` answers and `/v1/models`, with the key, lists the model; else the first
/// check that failed, with the URL.
fn answers(endpoint: &Endpoint) -> Result<(), String> {
    let url = &endpoint.url;
    let checks = || {
        let key = key_of(&endpoint.key_file).ok_or_else(|| {
            format!(
                "the key file {} is missing or empty",
                endpoint.key_file.display()
            )
        })?;
        get_ok(url, "/health", None)?;
        let body = get_ok(url, "/v1/models", Some(&key))?;
        let listed = serde_json::from_str::<Value>(&body)
            .ok()
            .is_some_and(|models| {
                models
                    .get("data")
                    .and_then(Value::as_array)
                    .is_some_and(|data| {
                        data.iter().any(|model| {
                            model.get("id").and_then(Value::as_str) == Some(&endpoint.id)
                        })
                    })
            });
        listed
            .then_some(())
            .ok_or_else(|| format!("/v1/models does not list model {}", endpoint.id))
    };
    checks().map_err(|why| format!("the local model does not answer at {url}: {why}"))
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
