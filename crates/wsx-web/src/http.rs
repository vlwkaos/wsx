//! Routes, request checks and response headers. See docs/web-client.md "Security".
//! ^ Every route is mounted twice: at the site base and at the root, because
//! `tailscale serve --set-path` may strip the prefix before forwarding.
use crate::{
    assets,
    chat::{self, Fault, Outcome},
    devices::Device,
    events::{DaemonState, Empty, Message, ServerEvent},
    push::{Choices, SubscriptionInput},
    routes::Table,
    sandbox::{read_bounded, SandboxError, MAX_TEXT_BYTES},
    site::{Capability, Panel},
    tasks::Scope,
    terminal, views, App,
};
use axum::{
    body::{Body, Bytes},
    extract::{ws::WebSocketUpgrade, FromRequestParts, Path as UrlPath, Query, Request, State},
    http::{header, request::Parts, HeaderMap, HeaderValue, Method, StatusCode},
    middleware::{self, Next},
    response::{
        sse::{Event, Sse},
        IntoResponse, Response,
    },
    routing::get,
    Json, Router,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{
    collections::HashMap,
    convert::Infallible,
    io::{Read, Seek, SeekFrom},
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio_stream::{wrappers::ReceiverStream, StreamExt};
use ts_rs::TS;
use wsx_core::config::reminder::{owner_reminder_hours, set_owner_reminder};
use wsx_core::media_store::{shows_inline, MediaError};
use wsx_core::runtime::{Request as Daemon, Response as DaemonResponse};
use wsx_core::task::chat_host::{Quote, Thread};

const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' blob:; \
media-src 'self'; font-src 'self'; connect-src 'self'; manifest-src 'self'; worker-src 'self'; frame-src 'self'; base-uri 'self'; \
form-action 'none'; frame-ancestors 'none'";
const MAX_STREAMS_PER_DEVICE: usize = 4;
/// A quiet event stream sends `ping` this often; it also keeps proxies from closing it.
const PING: Duration = Duration::from_secs(10);

type Shared = Arc<App>;

pub(crate) fn routes() -> Table {
    Table::new()
        .other("/", get(index))
        .other("/manifest.webmanifest", get(manifest))
        .other("/sw.js", get(service_worker))
        .other("/theme/{file}", get(theme_file))
        .other("/assets/{name}", get(asset))
        .other("/assets/{build}/{name}", get(built_asset))
        .other("/media/{file}", get(media_get))
        .other("/view/{token}/{*path}", get(view_get))
        .post("/api/pair", pair)
        .post("/api/pair/code", pair_code)
        .get("/api/session", session)
        .post("/api/logout", logout)
        .other("/api/events", get(events))
        .post("/api/presence", presence)
        .post("/api/tap-trace", tap_trace)
        .post("/api/sessions", session_start)
        .delete("/api/sessions/{session}", session_remove)
        .post("/api/projects", project_add)
        .get("/api/projects/suggest", project_suggest)
        .delete("/api/projects/{project}", project_remove)
        .post("/api/projects/{project}/shell", project_shell)
        .get("/api/worktrees/{worktree}", worktree_loss)
        .delete("/api/worktrees/{worktree}", worktree_remove)
        .get("/api/machine", machine)
        .get("/api/projects/{project}/panels", project_panels)
        .get("/api/projects/{project}/panels/{name}", project_panel)
        .get("/api/chat/{session}/timeline", timeline)
        .post("/api/chat/{session}/send", send)
        .get("/api/chat/{session}/commands", commands)
        .post("/api/chat/{session}/cancel", cancel)
        .post("/api/chat/{session}/answer", answer)
        .delete("/api/chat/{session}/queue/{id}", queue_edit)
        .post("/api/chat/{session}/queue/{id}/retry", queue_edit)
        .post("/api/chat/{session}/queue/{id}/steer", queue_steer)
        .get("/api/tasks", tasks_all)
        .get("/api/tasks/usage", tasks_usage)
        .get("/api/tasks/agents", tasks_agents)
        .post("/api/tasks/{project}/chats", tasks_chat_new)
        .post("/api/tasks/{project}/chats/{name}/close", tasks_chat_close)
        .post(
            "/api/tasks/{project}/chats/{name}/rename",
            tasks_chat_rename,
        )
        .post(
            "/api/tasks/{project}/chats/{name}/dismiss",
            tasks_chat_dismiss,
        )
        .post(
            "/api/tasks/{project}/chats/{name}/copy/{action}",
            tasks_chat_copy,
        )
        .post(
            "/api/tasks/{project}/chats/{name}/folder",
            tasks_chat_folder,
        )
        .get("/api/tasks/{project}", tasks_overview)
        .get("/api/tasks/{project}/chat", tasks_chat)
        .get("/api/tasks/{project}/chat/host", tasks_chat_host)
        .get("/api/tasks/{project}/chat/changes", tasks_chat_changes)
        .get("/api/tasks/{project}/skills", tasks_skills)
        .get("/api/tasks/{project}/mentions", tasks_mentions)
        .get("/api/tasks/{project}/routines", tasks_routines)
        .post(
            "/api/tasks/{project}/routines/{name}/{action}",
            tasks_routine_act,
        )
        .get("/api/tasks/{project}/media", tasks_media)
        .get("/api/tasks/{project}/deploy", tasks_deploy)
        .post("/api/tasks/{project}/say", tasks_say)
        .get("/api/tasks/{project}/t/{task}", task_detail)
        .post("/api/tasks/{project}/t/{task}/{action}", task_act)
        .post(
            "/api/tasks/{project}/approvals/{id}/{decision}",
            task_decide,
        )
        .post("/api/tasks/{project}/asks/{id}/dismiss", task_dismiss)
        .post("/api/tasks/{project}/threads/{key}/read", task_thread_read)
        .other(
            "/api/tasks/{project}/t/{task}/pictures/{file}",
            get(task_picture),
        )
        .put("/api/media", media_put)
        .get("/api/media/{hash}", media_state)
        .get("/api/files", files_list)
        // A text file is at most 1 MiB and a write carries the old and the new text.
        .get("/api/file", file_read)
        .other("/api/file/raw", get(file_raw))
        .put_limited("/api/file", 3 * 1024 * 1024, file_write)
        .get("/api/file/page", file_page)
        .other("/api/file/image", get(file_image))
        .other("/api/terminal/{session}/ws", get(terminal_socket))
        .get("/api/push", push_get)
        .post("/api/push", push_set)
        .delete("/api/push", push_delete)
        .post("/api/push/mute", push_mute)
        .get("/api/push/reminders", push_reminder)
        .put("/api/push/reminders", push_reminder_set)
        .get("/api/secrets", secrets_list)
        .post("/api/secrets", secrets_save)
        .post("/api/secrets/challenge", secrets_challenge)
        .post("/api/secrets/reveal", secrets_reveal)
        .post("/api/secrets/passkey", secrets_passkey)
}

pub fn router(app: Shared) -> Router {
    let routes = || {
        routes()
            .into_router()
            .layer(middleware::from_fn_with_state(app.clone(), guard))
            .with_state(app.clone())
    };
    let router = Router::new().merge(routes());
    if app.site.base.is_empty() {
        router
    } else {
        // `nest` serves "<base>" but not "<base>/", which is the page's canonical URL.
        router.nest(&app.site.base, routes()).merge(
            Router::new()
                .route(&app.site.scope(), get(index))
                .layer(middleware::from_fn_with_state(app.clone(), guard))
                .with_state(app.clone()),
        )
    }
}

impl IntoResponse for Fault {
    fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.0).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        let mut response = (
            status,
            Json(json!({ "error": { "code": self.1, "message": self.2 } })),
        )
            .into_response();
        // ^ One token of the budget comes back in 0.25 s (`Paired`): the page waits the hint, then asks again.
        if status == StatusCode::TOO_MANY_REQUESTS {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, header::HeaderValue::from_static("1"));
        }
        response
    }
}

/// Exact Host and Origin checks, then the fixed response headers.
async fn guard(State(app): State<Shared>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let text = |name: header::HeaderName| headers.get(name).and_then(|value| value.to_str().ok());
    let path = request.uri().path();
    let refusal = if text(header::HOST) != Some(app.site.public.host.as_str()) {
        Some(Fault::new(
            421,
            "wrong_host",
            "this server answers one public host only",
        ))
    } else if text(header::ORIGIN).is_some_and(|origin| origin != app.site.public.origin) {
        Some(Fault::new(
            403,
            "wrong_origin",
            "cross-origin requests are refused",
        ))
    } else if !matches!(*request.method(), Method::GET | Method::HEAD)
        && text(header::ORIGIN).is_none()
    {
        Some(Fault::new(
            403,
            "wrong_origin",
            "state-changing requests need an Origin",
        ))
    } else if (path.starts_with("/api/") || path.starts_with("/media/"))
        && headers
            .get("sec-fetch-site")
            .is_some_and(|site| site != "same-origin")
    {
        Some(Fault::new(
            403,
            "wrong_origin",
            "cross-site requests are refused",
        ))
    } else {
        None
    };
    let api = path.starts_with("/api/");
    // ^ A page view sets its own policy: framed by the site, loaded by an opaque origin.
    let view = path.starts_with("/view/");
    let mut response = match refusal {
        Some(fault) => fault.into_response(),
        None => next.run(request).await,
    };
    let headers = response.headers_mut();
    for (name, value) in [
        ("content-security-policy", CSP),
        ("x-content-type-options", "nosniff"),
        ("x-frame-options", "DENY"),
        ("referrer-policy", "no-referrer"),
        ("cross-origin-opener-policy", "same-origin"),
        ("cross-origin-resource-policy", "same-origin"),
    ] {
        if !view || matches!(name, "x-content-type-options" | "referrer-policy") {
            headers.insert(name, HeaderValue::from_static(value));
        }
    }
    if view && !headers.contains_key(header::CONTENT_SECURITY_POLICY) {
        headers.insert(
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static("sandbox; default-src 'none'; frame-ancestors 'none'"),
        );
    }
    if api {
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

/// Token bucket per key. A device key limits one device; "pair" limits guessing.
pub struct Limiter(Mutex<HashMap<String, (f64, Instant)>>);

impl Limiter {
    pub fn new() -> Self {
        Self(Mutex::new(HashMap::new()))
    }
    fn allow(&self, key: &str, burst: f64, per_minute: f64) -> bool {
        let mut buckets = crate::locked(&self.0);
        let now = Instant::now();
        let (tokens, seen) = buckets.entry(key.to_owned()).or_insert((burst, now));
        *tokens =
            (*tokens + now.duration_since(*seen).as_secs_f64() * per_minute / 60.0).min(burst);
        *seen = now;
        if *tokens < 1.0 {
            return false;
        }
        *tokens -= 1.0;
        true
    }
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

pub(crate) fn authenticate(app: &App, headers: &HeaderMap) -> Outcome<Device> {
    let unpaired = || Fault::new(401, "unpaired", "this device is not paired");
    let credential = cookie(headers, &app.site.cookie_name()).ok_or_else(unpaired)?;
    app.devices
        .authenticate(credential)
        .map_err(|error| Fault::new(500, "device_store", format!("{error:#}")))?
        .ok_or_else(unpaired)
}

/// Extractor: a paired device that is inside its request budget.
struct Paired(Device);

impl FromRequestParts<Shared> for Paired {
    type Rejection = Fault;
    async fn from_request_parts(parts: &mut Parts, app: &Shared) -> Outcome<Self> {
        let device = blocking(|| authenticate(app, &parts.headers))?;
        if !app.limiter.allow(&device.id, 120.0, 240.0) {
            return Err(Fault::new(
                429,
                "rate_limited",
                "too many requests from this device",
            ));
        }
        Ok(Self(device))
    }
}

fn need(app: &App, panel: Panel) -> Outcome<()> {
    app.site
        .shows(panel)
        .then_some(())
        .ok_or_else(|| Fault::forbidden("this panel"))
}

fn allow(app: &App, capability: Capability, what: &str) -> Outcome<()> {
    app.site
        .allows(capability)
        .then_some(())
        .ok_or_else(|| Fault::forbidden(what))
}

/// Daemon and file calls are short blocking I/O on a multi-thread runtime.
pub(crate) fn blocking<T>(work: impl FnOnce() -> T) -> T {
    tokio::task::block_in_place(work)
}

fn typed(content_type: &'static str, body: impl Into<Body>) -> Response {
    (
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, "no-cache"),
        ],
        body.into(),
    )
        .into_response()
}

async fn index(State(app): State<Shared>) -> Response {
    typed("text/html; charset=utf-8", app.assets.index.clone())
}
async fn manifest(State(app): State<Shared>) -> Response {
    typed("application/manifest+json", app.assets.manifest.clone())
}
async fn service_worker(State(app): State<Shared>) -> Response {
    typed(
        "text/javascript; charset=utf-8",
        app.assets.service_worker.clone(),
    )
}
/// Theme stylesheet, fonts and icons. The name is the content hash, so the
/// response never changes and may be cached for good.
async fn theme_file(State(app): State<Shared>, UrlPath(file): UrlPath<String>) -> Response {
    match app.site.theme.files.iter().find(|entry| entry.name == file) {
        Some(entry) => (
            [
                (header::CONTENT_TYPE, entry.content_type),
                (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
            ],
            entry.bytes.clone(),
        )
            .into_response(),
        None => Fault::not_found().into_response(),
    }
}
/// `assets/<name>`: what a page of a build before the build path asks for.
async fn asset(UrlPath(name): UrlPath<String>, headers: HeaderMap) -> Response {
    let Some(asset) = assets::find(&name) else {
        return Fault::not_found().into_response();
    };
    if !asset.pinned {
        return typed(asset.content_type, asset.body);
    }
    immutable(asset, &headers)
}

/// `assets/<build>/<name>`: the files of this build, which never change under that path,
/// and the pinned files under any build. An open page of an older build gets 404 for a
/// module it loads late: its "New version" control reloads it (docs/web-client.md "Build").
async fn built_asset(
    State(app): State<Shared>,
    UrlPath((build, name)): UrlPath<(String, String)>,
    headers: HeaderMap,
) -> Response {
    match assets::find(&name) {
        Some(asset) if asset.pinned || build == app.assets.build => immutable(asset, &headers),
        Some(_) => {
            Fault::new(404, "old_build", "this page is an older version; reload it").into_response()
        }
        None => Fault::not_found().into_response(),
    }
}

fn immutable(asset: assets::Asset, headers: &HeaderMap) -> Response {
    let accepts_gzip = headers
        .get(header::ACCEPT_ENCODING)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| {
            value
                .split(',')
                .any(|coding| coding.trim().starts_with("gzip"))
        });
    // ^ Stored compressed only (the diagram library): every browser that runs the page accepts gzip.
    if asset.gzip && !accepts_gzip {
        return Fault::new(
            406,
            "gzip_required",
            "this file is served gzip-compressed only",
        )
        .into_response();
    }
    // ^ A page and its modules go through a phone's link: the text is sent compressed where the browser accepts it.
    let packed = accepts_gzip.then(|| asset.packed()).flatten();
    let varies = asset.compressible();
    let mut response = (
        [
            (header::CONTENT_TYPE, asset.content_type),
            (header::CACHE_CONTROL, "public, max-age=31536000, immutable"),
        ],
        packed.unwrap_or(asset.body),
    )
        .into_response();
    if varies {
        response
            .headers_mut()
            .insert(header::VARY, HeaderValue::from_static("accept-encoding"));
    }
    if asset.gzip || packed.is_some() {
        response
            .headers_mut()
            .insert(header::CONTENT_ENCODING, HeaderValue::from_static("gzip"));
    }
    response
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PairInput {
    code: String,
    #[serde(default)]
    name: String,
}

/// `POST /api/pair/code`.
#[derive(Serialize, TS)]
struct PairCode {
    code: String,
    expires_in_seconds: u64,
    url: String,
}

/// An acknowledged action with nothing to report.
#[derive(Serialize, TS)]
pub struct Done {
    ok: bool,
}

impl Done {
    pub fn ok() -> Self {
        Self { ok: true }
    }
}

/// `DELETE api/sessions/<id>`.
#[derive(Serialize, TS)]
struct SessionRemoved {
    removed: u64,
}

/// `POST api/sessions` and `api/projects/<id>/shell`: the session that was started.
#[derive(Serialize, TS)]
struct Started {
    session_id: u64,
}

/// `POST /api/pair` and `/api/logout`: whether this device is paired after the call.
#[derive(Serialize, TS)]
struct PairState {
    paired: bool,
}

async fn pair(
    State(app): State<Shared>,
    Json(input): Json<PairInput>,
) -> Outcome<([(header::HeaderName, String); 1], Json<PairState>)> {
    // The proxy hides the client address, so guessing is limited for the whole site.
    if !app.limiter.allow("pair", 5.0, 5.0) {
        return Err(Fault::new(
            429,
            "rate_limited",
            "too many pairing attempts; wait a minute",
        ));
    }
    let credential = blocking(|| app.devices.redeem(&input.code, &input.name))
        .map_err(|error| Fault::new(409, "pairing_refused", format!("{error:#}")))?
        .ok_or_else(|| Fault::new(403, "wrong_code", "the code is wrong or expired"))?;
    let cookie = format!(
        "{}={credential}; Path={}; HttpOnly; SameSite=Strict; Max-Age=31536000{}",
        app.site.cookie_name(),
        app.site.scope(),
        if app.site.public.secure {
            "; Secure"
        } else {
            ""
        }
    );
    Ok((
        [(header::SET_COOKIE, cookie)],
        Json(PairState { paired: true }),
    ))
}

/// A paired device makes the code for the next one (docs/web-client.md "Pairing"). The site
/// grants `terminal_input`, which already gives a full shell, so a new device adds no power.
/// The page puts the code in a link's fragment, which no request carries.
async fn pair_code(State(app): State<Shared>, Paired(device): Paired) -> Outcome<Json<PairCode>> {
    allow(&app, Capability::TerminalInput, "pairing a new device")?;
    if !app.limiter.allow(&format!("code:{}", device.id), 5.0, 0.5) {
        return Err(Fault::new(
            429,
            "rate_limited",
            "too many pairing codes from this device; wait a few minutes",
        ));
    }
    let code = blocking(|| app.devices.create_pairing())
        .map_err(|error| Fault::new(409, "pairing_refused", format!("{error:#}")))?;
    Ok(Json(PairCode {
        code,
        expires_in_seconds: crate::devices::PAIRING_SECONDS,
        url: format!("{}{}", app.site.public.origin, app.site.scope()),
    }))
}

async fn logout(
    State(app): State<Shared>,
    Paired(device): Paired,
) -> Outcome<([(header::HeaderName, String); 1], Json<PairState>)> {
    blocking(|| app.devices.revoke(&device.id))
        .map_err(|error| Fault::new(500, "device_store", format!("{error:#}")))?;
    if let Some(push) = &app.push {
        push.unsubscribe(&device.id);
    }
    // ^ Its passkey goes with it (docs/secrets.md "Web"); a wsxd that does not answer keeps it.
    let _ = blocking(|| {
        secret::request(
            &app.client,
            secret::Action::PasskeyRemove {
                device: app.site.passkey_device(&device.id),
            },
        )
    });
    let cookie = format!(
        "{}=; Path={}; HttpOnly; SameSite=Strict; Max-Age=0",
        app.site.cookie_name(),
        app.site.scope()
    );
    Ok((
        [(header::SET_COOKIE, cookie)],
        Json(PairState { paired: false }),
    ))
}

/// `GET /api/session`: the site's grant, this device and the running build.
#[derive(Serialize, TS)]
struct SessionInfo {
    site: SiteInfo,
    device: DeviceInfo,
    build: BuildInfo,
    upgrade_failed: Option<String>,
}

#[derive(Serialize, TS)]
struct SiteInfo {
    id: String,
    name: String,
    panels: Vec<Panel>,
    capabilities: Vec<Capability>,
    max_file_bytes: u64,
    terminal: TerminalInfo,
    manage_projects: bool,
}

#[derive(Serialize, TS)]
struct TerminalInfo {
    ligatures: bool,
}

#[derive(Serialize, TS)]
struct DeviceInfo {
    id: String,
    name: String,
}

#[derive(Serialize, TS)]
struct BuildInfo {
    version: &'static str,
    commit: Option<&'static str>,
    id: String,
    started_unix: u64,
}

async fn session(State(app): State<Shared>, Paired(device): Paired) -> Outcome<Json<SessionInfo>> {
    Ok(Json(SessionInfo {
        site: SiteInfo {
            id: app.site.id.clone(),
            name: app.site.name.clone(),
            panels: app.site.panels.clone(),
            capabilities: app.site.capabilities.clone(),
            max_file_bytes: app.site.media.max_file_bytes,
            terminal: TerminalInfo {
                ligatures: app.site.terminal_ligatures,
            },
            manage_projects: app.site.manages_projects(),
        },
        device: DeviceInfo {
            id: device.id,
            name: device.name,
        },
        build: BuildInfo {
            version: env!("CARGO_PKG_VERSION"),
            commit: assets::COMMIT,
            id: app.assets.build.clone(),
            started_unix: app.started_unix,
        },
        upgrade_failed: crate::locked(&app.upgrade_failed).clone(),
    }))
}

/// One of a device's long-lived connections of one kind: event streams or terminals.
pub(crate) struct OpenStream {
    serial: u64,
    page: Option<String>,
    /// Told when a newer event stream of the device takes this one's place.
    ended: Arc<tokio::sync::Notify>,
}

struct StreamSlot {
    app: Shared,
    key: String,
    serial: u64,
    ended: Arc<tokio::sync::Notify>,
}
impl StreamSlot {
    /// A terminal past the device's limit is refused.
    fn take(app: &Shared, key: String) -> Outcome<Self> {
        let mut streams = crate::locked(&app.streams);
        let open = streams.entry(key.clone()).or_default();
        if open.len() >= MAX_STREAMS_PER_DEVICE {
            return Err(Fault::new(
                429,
                "too_many_streams",
                "too many open terminals on this device",
            ));
        }
        Ok(Self::open(app, open, key, None))
    }

    /// An event stream ends the device's older stream of the same page and, past the limit,
    /// its oldest one: a phone that changed networks or slept leaves streams that look open
    /// to the server for minutes (docs/web-client.md "Limits").
    fn take_newest(app: &Shared, key: String, page: Option<&str>) -> Self {
        let mut streams = crate::locked(&app.streams);
        let open = streams.entry(key.clone()).or_default();
        open.retain(|stream| {
            let same = page.is_some() && stream.page.as_deref() == page;
            if same {
                stream.ended.notify_one();
            }
            !same
        });
        while open.len() >= MAX_STREAMS_PER_DEVICE {
            open.remove(0).ended.notify_one();
        }
        Self::open(app, open, key, page)
    }

    /// Adds the stream to the device's list `open`, under the same lock as the limit's check.
    fn open(app: &Shared, open: &mut Vec<OpenStream>, key: String, page: Option<&str>) -> Self {
        static SERIAL: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let serial = SERIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let ended = Arc::new(tokio::sync::Notify::new());
        open.push(OpenStream {
            serial,
            page: page.map(str::to_owned),
            ended: ended.clone(),
        });
        Self {
            app: app.clone(),
            key,
            serial,
            ended,
        }
    }
}
impl Drop for StreamSlot {
    fn drop(&mut self) {
        let mut streams = crate::locked(&self.app.streams);
        if let Some(open) = streams.get_mut(&self.key) {
            open.retain(|stream| stream.serial != self.serial);
        }
    }
}

/// `page`: an id the page chose for itself, so it can say which project it shows.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EventsQuery {
    page: Option<String>,
}

fn page_id(id: &str) -> Outcome<()> {
    let valid = (8..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_');
    valid.then_some(()).ok_or_else(|| {
        Fault::new(
            400,
            "invalid_page",
            "a page id is 8-64 of a-z, A-Z, 0-9, - and _",
        )
    })
}

/// A page's open stream. The page and what it shows are forgotten with its last stream.
struct PageSlot(Shared, String);
impl PageSlot {
    fn take(app: &Shared, id: String, device: &str) -> Outcome<Self> {
        let mut pages = crate::locked(&app.pages);
        let page = pages.entry(id.clone()).or_insert_with(|| crate::Page {
            device: device.to_string(),
            streams: 0,
            places: Vec::new(),
        });
        // ^ One device cannot speak for another device's page.
        if page.device != device {
            return Err(Fault::new(
                409,
                "invalid_page",
                "this page id belongs to another device",
            ));
        }
        page.streams += 1;
        Ok(Self(app.clone(), id))
    }
}
impl Drop for PageSlot {
    fn drop(&mut self) {
        let mut pages = crate::locked(&self.0.pages);
        if let Some(page) = pages.get_mut(&self.1) {
            page.streams = page.streams.saturating_sub(1);
            if page.streams == 0 {
                pages.remove(&self.1);
            }
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PresenceInput {
    page: String,
    /// The links of what the page shows while it is visible: a chat or one thread, by each
    /// form a push names it with.
    places: Vec<String>,
}

/// The most links one page names, and the longest one it can be.
const PLACES: usize = 4;
const PLACE_BYTES: usize = 128;

/// What an open page shows, so a push for that place skips its device.
async fn presence(
    State(app): State<Shared>,
    Paired(device): Paired,
    Json(input): Json<PresenceInput>,
) -> Outcome<Json<Done>> {
    page_id(&input.page)?;
    let mut pages = crate::locked(&app.pages);
    let page = pages
        .get_mut(&input.page)
        .filter(|page| page.device == device.id)
        .ok_or_else(|| Fault::new(404, "unknown_page", "this page has no open event stream"))?;
    let links = input.places.into_iter();
    page.places = links
        .filter(|link| link.len() <= PLACE_BYTES)
        .take(PLACES)
        .collect();
    Ok(Json(Done { ok: true }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TraceInput {
    from: String,
    step: String,
    detail: serde_json::Value,
}

/// The longest the tap log grows, and the longest one step can be.
const TRACE_LOG_BYTES: u64 = 256 * 1024;
const TRACE_STEP_BYTES: usize = 2048;

/// One step of a tapped notification, from the worker or the page, appended to `tap-trace.log`
/// in the state folder. Off (404) unless the site file sets `trace_taps`.
async fn tap_trace(
    State(app): State<Shared>,
    Paired(device): Paired,
    Json(input): Json<TraceInput>,
) -> Outcome<Json<Done>> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    if !app.site.trace_taps {
        return Err(Fault::new(404, "not_found", "the tap trace is off"));
    }
    let unix_ms = wsx_core::task::now_unix_ms();
    let line = json!({
        "unix_ms": unix_ms, "device": device.id, "from": input.from, "step": input.step,
        "detail": input.detail,
    })
    .to_string();
    let path = app.site.state_dir.join("tap-trace.log");
    let small = std::fs::metadata(&path).map_or(true, |meta| meta.len() < TRACE_LOG_BYTES);
    if small && line.len() <= TRACE_STEP_BYTES {
        let mut log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .mode(0o600)
            .open(&path)
            .map_err(|error| Fault::new(500, "trace_log", error.to_string()))?;
        writeln!(log, "{line}").map_err(|error| Fault::new(500, "trace_log", error.to_string()))?;
    }
    Ok(Json(Done { ok: true }))
}

/// The page's one event stream. It ends when the device is revoked.
async fn events(
    State(app): State<Shared>,
    Paired(device): Paired,
    Query(query): Query<EventsQuery>,
    headers: HeaderMap,
) -> Outcome<Response> {
    let page = match query.page.clone() {
        Some(id) => {
            page_id(&id)?;
            Some(PageSlot::take(&app, id, &device.id)?)
        }
        None => None,
    };
    // The slot is released when the stream task ends, however it ends.
    let slot = StreamSlot::take_newest(&app, device.id, query.page.as_deref());
    let mut source = app.events.subscribe();
    let first = crate::locked(&app.workspace).clone();
    let (sender, receiver) = tokio::sync::mpsc::channel::<Result<Event, Infallible>>(64);
    tokio::spawn(async move {
        let _page = page;
        let app = &slot.app;
        let event =
            |message: Message| Ok(Event::default().event(&*message.event).data(&*message.data));
        if sender
            .send(event(first.unwrap_or_else(|| {
                ServerEvent::Daemon(DaemonState::stopped()).into()
            })))
            .await
            .is_err()
        {
            return;
        }
        loop {
            let next = tokio::select! {
                // The page went away: free its stream slot now, not at the next event.
                _ = sender.closed() => return,
                // A newer stream of the device took this one's place.
                _ = slot.ended.notified() => return,
                next = tokio::time::timeout(PING, source.recv()) => next,
            };
            // Revocation is checked on every event and at least every ping.
            if blocking(|| authenticate(app, &headers)).is_err() {
                let _ = sender
                    .send(event(ServerEvent::Revoked(Empty {}).into()))
                    .await;
                return;
            }
            let message = match next {
                // ^ A named event, not a comment: the page sees it, so a stream that says
                // nothing for longer is dead (docs/web-client.md "Event stream").
                Err(_) => ServerEvent::Ping(Empty {}).into(),
                Ok(Ok(message)) => message,
                // The page missed events: tell it to reload its state.
                Ok(Err(tokio::sync::broadcast::error::RecvError::Lagged(_))) => {
                    ServerEvent::Resync(Empty {}).into()
                }
                Ok(Err(_)) => return,
            };
            if sender.send(event(message)).await.is_err() {
                return;
            }
        }
    });
    Ok(Sse::new(ReceiverStream::new(receiver)).into_response())
}

/// Closes a session the site reaches, as `wsx session delete` does (docs/web-client.md
/// "Screens"). A device that may start sessions may remove them. A task's
/// worker and the lead belong to their host and close with it.
async fn session_remove(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(session): UrlPath<u64>,
) -> Outcome<Json<SessionRemoved>> {
    need(&app, Panel::Chat)?;
    allow(&app, Capability::SessionStart, "removing a session")?;
    blocking(|| {
        let snapshot = chat::snapshot(&app.client)?;
        let target = chat::target(&snapshot, &app.site.access, session)?;
        let provider = target
            .pane
            .agent
            .as_ref()
            .map(|agent| agent.provider.as_str());
        // ^ `task-<n>`, a chat's `task-<name>` and the owner's `task-<n>-hand` (docs/tasks.md "By hand").
        if wsx_core::task::session_news::is_task_session(target.label, provider) {
            return Err(Fault::new(
                409,
                "task_session",
                "this session belongs to a task; close the task instead",
            ));
        }
        let revision = snapshot
            .sessions
            .iter()
            .find(|candidate| candidate.id == target.session_id)
            .map(|candidate| candidate.revision)
            .ok_or_else(Fault::not_found)?;
        match chat::call(
            &app.client,
            &Daemon::SessionClose {
                session_id: target.session_id,
                expected_revision: revision,
            },
        )? {
            DaemonResponse::Ack { .. } => Ok(Json(SessionRemoved { removed: session })),
            _ => Err(Fault::protocol("unexpected close response")),
        }
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct StartInput {
    project: u64,
    /// A worktree of that project; the main checkout when absent.
    #[serde(default)]
    worktree: Option<u64>,
    #[serde(default)]
    label: String,
    /// A plain shell for the terminal panel, instead of the site's agent.
    #[serde(default)]
    shell: bool,
}

/// Each session start spawns a process: three a second, a burst of six, per device.
fn start_budget(app: &App, device: &Device) -> Outcome<()> {
    if app.limiter.allow(&format!("start:{}", device.id), 3.0, 6.0) {
        return Ok(());
    }
    Err(Fault::new(
        429,
        "rate_limited",
        "too many new sessions; wait a moment",
    ))
}

async fn session_start(
    State(app): State<Shared>,
    Paired(device): Paired,
    Json(input): Json<StartInput>,
) -> Outcome<Json<Started>> {
    need(&app, Panel::Chat)?;
    allow(&app, Capability::SessionStart, "starting a session")?;
    // ^ A shell is only of use where the page can type into it.
    if input.shell {
        allow(&app, Capability::TerminalInput, "starting a shell")?;
    }
    blocking(|| {
        let snapshot = chat::snapshot(&app.client)?;
        let project = chat::project(&snapshot, &app.site.access, input.project)?;
        let worktrees = || {
            snapshot
                .worktrees
                .iter()
                .filter(|worktree| worktree.project_id == project.id)
        };
        let worktree = match input.worktree {
            Some(id) => worktrees().find(|worktree| worktree.id.0 == id),
            None => worktrees()
                .find(|worktree| worktree.path == project.path)
                .or_else(|| worktrees().next()),
        }
        .ok_or_else(Fault::not_found)?;
        // Each start spawns a process on the host.
        start_budget(&app, &device)?;
        // ^ The agent runs under the account of the project's profile (docs/configuration.md "Profiles").
        let config = crate::site::config_or_fault()?;
        // ^ Every session is a login shell; the agent is typed into it, so the pane outlives
        // the agent: chat can resume it, and the terminal can start another (docs/web-client.md).
        let command = wsx_core::ops::with_account(&config, &project.path, Vec::new())
            .map_err(|error| Fault::new(409, "profile_unavailable", format!("{error:#}")))?;
        let initial_input = (!input.shell).then(|| chat::shell_words(&app.site.agent_command));
        let label: String = input
            .label
            .chars()
            .filter(|character| !character.is_control())
            .take(40)
            .collect();
        match chat::call(
            &app.client,
            &Daemon::SessionCreate {
                worktree_id: worktree.id,
                label: match label.trim() {
                    "" if input.shell => "shell".into(),
                    "" => "chat".into(),
                    label => label.into(),
                },
                command,
                initial_input,
                rows: 40,
                cols: 120,
                ends_with_program: false,
            },
        )? {
            DaemonResponse::Created { id, .. } => Ok(Json(Started { session_id: id })),
            _ => Err(Fault::protocol("unexpected create response")),
        }
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ProjectInput {
    path: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SuggestQuery {
    #[serde(default)]
    q: String,
}

/// The Add project sheet's list for what the owner typed (docs/web-client.md "Projects").
async fn project_suggest(
    State(app): State<Shared>,
    Paired(_): Paired,
    Query(query): Query<SuggestQuery>,
) -> Outcome<Json<crate::projects::Suggestions>> {
    blocking(|| crate::projects::suggest(&app, &query.q).map(Json))
}

/// Registers a git repository of the host as `p` does in the TUI (docs/web-client.md "Projects").
async fn project_add(
    State(app): State<Shared>,
    Paired(_): Paired,
    Json(input): Json<ProjectInput>,
) -> Outcome<Json<crate::projects::ProjectAdded>> {
    blocking(|| crate::projects::add(&app, &input.path).map(Json))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RemoveQuery {
    /// Close the project's sessions too (`?halt=true`); by default they keep running.
    #[serde(default)]
    halt: bool,
}

/// Unregisters a project from wsx only; its folder, worktrees and branches stay.
async fn project_remove(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(project): UrlPath<u64>,
    Query(query): Query<RemoveQuery>,
) -> Outcome<Json<crate::projects::ProjectRemoved>> {
    blocking(|| crate::projects::remove(&app, project, query.halt).map(Json))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WorktreeQuery {
    /// The page named the loss and the owner accepted it (`?confirm=true`).
    #[serde(default)]
    confirm: bool,
}

/// Deleting a worktree removes files, so a site needs both starting sessions and writing files
/// (docs/web-client.md "Sessions").
fn may_delete_worktree(app: &App) -> Outcome<()> {
    need(app, Panel::Chat)?;
    allow(app, Capability::SessionStart, "deleting a worktree")?;
    allow(app, Capability::FilesWrite, "deleting a worktree")
}

/// What deleting a worktree closes and loses.
async fn worktree_loss(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(worktree): UrlPath<u64>,
) -> Outcome<Json<crate::projects::WorktreeLoss>> {
    may_delete_worktree(&app)?;
    blocking(|| crate::projects::worktree_loss(&app, worktree).map(Json))
}

async fn worktree_remove(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(worktree): UrlPath<u64>,
    Query(query): Query<WorktreeQuery>,
) -> Outcome<Json<crate::projects::WorktreeRemoved>> {
    may_delete_worktree(&app)?;
    blocking(|| crate::projects::worktree_remove(&app, worktree, query.confirm).map(Json))
}

/// The project's shell in its main checkout, the one the TUI's `S` opens: the live one, else a
/// new one (`wsx_core::ops::project_shell`, docs/web-client-tasks.md "Project screen").
async fn project_shell(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath(project): UrlPath<u64>,
) -> Outcome<Json<Started>> {
    need(&app, Panel::Terminal)?;
    allow(&app, Capability::SessionStart, "starting a session")?;
    allow(&app, Capability::TerminalInput, "starting a shell")?;
    blocking(|| {
        let path = chat::project_path(&app, project)?;
        // ^ Every call counts against the start limit, also one that opens a live shell.
        start_budget(&app, &device)?;
        let config = crate::site::config_or_fault()?;
        let session = wsx_core::ops::project_shell(&app.client, &config, &path)
            .map_err(|error| Fault::new(409, "shell_unavailable", format!("{error:#}")))?;
        Ok(Json(Started {
            session_id: session.0,
        }))
    })
}

async fn machine(
    State(app): State<Shared>,
    Paired(_): Paired,
    Query(query): Query<crate::panels::GetQuery>,
) -> Outcome<Json<wsx_core::panel::PanelView>> {
    crate::panels::machine(&app, query).map(Json)
}

async fn project_panels(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(project): UrlPath<u64>,
) -> Outcome<Json<crate::panels::PanelList>> {
    crate::panels::list(&app, project).map(Json)
}

async fn project_panel(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath((project, name)): UrlPath<(u64, String)>,
    Query(query): Query<crate::panels::GetQuery>,
) -> Outcome<Json<wsx_core::panel::PanelView>> {
    crate::panels::get(&app, project, name, query).map(Json)
}

/// `from` and `at`: the id and time of an item the page has. The answer then starts at
/// that item when it is still there (docs/web-client-chat.md "Timeline").
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct TimelineQuery {
    from: Option<String>,
    at: Option<u64>,
}

async fn timeline(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(session): UrlPath<u64>,
    Query(query): Query<TimelineQuery>,
) -> Outcome<Json<chat::Timeline>> {
    need(&app, Panel::Chat)?;
    let from = query.from.zip(query.at);
    blocking(|| {
        app.chat
            .timeline(
                &app,
                session,
                from.as_ref().map(|(id, at)| (id.as_str(), *at)),
            )
            .map(Json)
    })
}

async fn commands(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(session): UrlPath<u64>,
) -> Outcome<Json<chat::Commands>> {
    need(&app, Panel::Chat)?;
    blocking(|| app.chat.commands(&app.client, &app.site, session).map(Json))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SendInput {
    text: String,
    #[serde(default)]
    attachments: Vec<String>,
}

async fn send(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath(session): UrlPath<u64>,
    Json(input): Json<SendInput>,
) -> Outcome<Json<chat::Submitted>> {
    need(&app, Panel::Chat)?;
    act_budget(&app, &device)?;
    blocking(|| {
        app.chat
            .submit(&app, session, &input.text, &input.attachments)
            .map(Json)
    })
}

/// `DELETE .../queue/<id>` removes a queued message; `POST .../queue/<id>/retry` sends it
/// again. The method tells them apart: the two routes share this handler.
async fn queue_edit(
    State(app): State<Shared>,
    Paired(_): Paired,
    method: Method,
    UrlPath((session, id)): UrlPath<(u64, u64)>,
) -> Outcome<Json<chat::Queue>> {
    need(&app, Panel::Chat)?;
    let retry = method == Method::POST;
    blocking(|| app.chat.edit_queue(&app, session, id, retry).map(Json))
}

// The same budget as messages: a steer is typed into the agent.
async fn queue_steer(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath((session, id)): UrlPath<(u64, u64)>,
) -> Outcome<Json<chat::Queue>> {
    need(&app, Panel::Chat)?;
    act_budget(&app, &device)?;
    blocking(|| app.chat.steer(&app, session, id).map(Json))
}

async fn cancel(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(session): UrlPath<u64>,
) -> Outcome<Json<chat::ExchangeView>> {
    need(&app, Panel::Chat)?;
    blocking(|| app.chat.cancel(&app.client, &app.site, session).map(Json))
}

async fn answer(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath(session): UrlPath<u64>,
    Json(input): Json<crate::question::Answer>,
) -> Outcome<Json<crate::question::Sent>> {
    need(&app, Panel::Chat)?;
    // The same budget as messages: an answer is also typed into the agent.
    act_budget(&app, &device)?;
    blocking(|| app.chat.answer(&app, session, &input).map(Json))
}

/// Task routes need the chat panel and `task_view`; actions also `task_act`.
fn tasks_allowed(app: &App, act: bool) -> Outcome<()> {
    need(app, Panel::Chat)?;
    allow(app, Capability::TaskView, "tasks")?;
    if act {
        allow(app, Capability::TaskAct, "acting on tasks")?;
    }
    Ok(())
}

/// Task actions share the message budget: each one reaches an agent or runs a command.
fn act_budget(app: &App, device: &Device) -> Outcome<()> {
    if app
        .limiter
        .allow(&format!("send:{}", device.id), 10.0, 20.0)
    {
        Ok(())
    } else {
        Err(Fault::new(
            429,
            "rate_limited",
            "too many messages; wait a moment",
        ))
    }
}

/// Run `work` on the project's scope: the short blocking call of a task route.
fn with_scope<T>(app: &App, project: u64, work: impl FnOnce(&Scope) -> Outcome<T>) -> Outcome<T> {
    blocking(|| work(&crate::tasks::scope(app, project)?))
}

/// `with_scope` for a call that may take minutes (a landing, a hand): `work` runs off
/// the runtime workers, after the scope is found.
async fn with_scope_long<T: Send + 'static>(
    app: &App,
    project: u64,
    work: impl FnOnce(Scope) -> Outcome<T> + Send + 'static,
) -> Outcome<T> {
    let scope = blocking(|| crate::tasks::scope(app, project))?;
    tokio::task::spawn_blocking(move || work(scope))
        .await
        .map_err(|_| Fault::new(500, "task_action", "the action stopped unexpectedly"))?
}

async fn tasks_all(
    State(app): State<Shared>,
    Paired(_): Paired,
) -> Outcome<Json<Vec<crate::tasks::Overview>>> {
    tasks_allowed(&app, false)?;
    blocking(|| crate::tasks::overviews(&app).map(Json))
}

async fn tasks_agents(
    State(app): State<Shared>,
    Paired(_): Paired,
) -> Outcome<Json<crate::tasks::ChatAgents>> {
    tasks_allowed(&app, false)?;
    Ok(Json(crate::tasks::chat_agents()))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChatInput {
    name: String,
    agent: Option<String>,
    #[serde(default)]
    private: bool,
}

async fn tasks_chat_close(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath((project, name)): UrlPath<(u64, String)>,
) -> Outcome<Json<crate::tasks::ChatClosed>> {
    tasks_allowed(&app, true)?;
    act_budget(&app, &device)?;
    with_scope(&app, project, |scope| {
        crate::tasks::close_chat(&app, scope, &name)
    })
    .map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct CopyInput {
    /// The `seal` of the changes the owner was shown; apply needs it.
    seal: Option<String>,
}

async fn tasks_chat_copy(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath((project, name, action)): UrlPath<(u64, String, String)>,
    Json(input): Json<CopyInput>,
) -> Outcome<Json<crate::tasks::CopyActed>> {
    tasks_allowed(&app, true)?;
    act_budget(&app, &device)?;
    with_scope(&app, project, |scope| {
        crate::tasks::copy_act(&app, scope, &name, &action, input.seal.as_deref())
    })
    .map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameInput {
    title: Option<String>,
    lead: Option<String>,
}

async fn tasks_chat_rename(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath((project, name)): UrlPath<(u64, String)>,
    Json(input): Json<RenameInput>,
) -> Outcome<Json<crate::tasks::ChatRenamed>> {
    tasks_allowed(&app, true)?;
    act_budget(&app, &device)?;
    with_scope(&app, project, |scope| {
        crate::tasks::rename_chat(scope, &name, input.title.as_deref(), input.lead.as_deref())
    })
    .map(Json)
}

async fn tasks_chat_dismiss(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath((project, name)): UrlPath<(u64, String)>,
) -> Outcome<Json<crate::tasks::ChatDismissed>> {
    tasks_allowed(&app, true)?;
    act_budget(&app, &device)?;
    with_scope(&app, project, |scope| {
        crate::tasks::dismiss_chat(scope, &name)
    })
    .map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FolderInput {
    folder: Option<String>,
}

async fn tasks_chat_folder(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath((project, name)): UrlPath<(u64, String)>,
    Json(input): Json<FolderInput>,
) -> Outcome<Json<crate::tasks::ChatFiled>> {
    tasks_allowed(&app, true)?;
    act_budget(&app, &device)?;
    with_scope(&app, project, |scope| {
        crate::tasks::set_chat_folder(scope, &name, input.folder.as_deref())
    })
    .map(Json)
}

async fn tasks_chat_new(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath(project): UrlPath<u64>,
    Json(input): Json<ChatInput>,
) -> Outcome<Json<crate::tasks::ChatMade>> {
    tasks_allowed(&app, true)?;
    act_budget(&app, &device)?;
    with_scope(&app, project, |scope| {
        crate::tasks::new_chat(scope, &input.name, input.agent.as_deref(), input.private)
    })
    .map(Json)
}

async fn tasks_usage(
    State(app): State<Shared>,
    Paired(_): Paired,
    Query(filter): Query<wsx_core::task::usage::Filter>,
) -> Outcome<Json<wsx_core::task::usage::AllReport>> {
    tasks_allowed(&app, false)?;
    blocking(|| crate::tasks::usage_all(&app, &filter).map(Json))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MediaQuery {
    task: Option<u32>,
    /// `image` or `video`.
    kind: Option<String>,
    /// The previous page's `next`.
    before: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct DeployQuery {
    commit: String,
    since: Option<String>,
    at: Option<u64>,
}

/// What a deploy's end note opens onto (docs/web-client.md "Deploy note").
async fn tasks_deploy(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(project): UrlPath<u64>,
    Query(query): Query<DeployQuery>,
) -> Outcome<Json<wsx_core::task::copy::DeployView>> {
    tasks_allowed(&app, false)?;
    with_scope(&app, project, move |scope| {
        crate::tasks::deploy_view(
            scope,
            &query.commit,
            query.since.as_deref(),
            query.at.unwrap_or(0),
        )
    })
    .map(Json)
}

/// One page of the project's media archive (docs/tasks.md "Media").
async fn tasks_media(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(project): UrlPath<u64>,
    Query(query): Query<MediaQuery>,
) -> Outcome<Json<crate::tasks::MediaPage>> {
    tasks_allowed(&app, false)?;
    let kind = match query.kind.as_deref() {
        None => None,
        Some(word) => Some(
            wsx_core::task::media::Kind::parse(word)
                .ok_or_else(|| Fault::new(400, "bad_kind", "kind is image or video"))?,
        ),
    };
    let filter = wsx_core::task::media::Filter {
        task: query.task,
        kind,
        before: query.before,
        with_uploads: true,
    };
    let shared = app.clone();
    with_scope(&app, project, move |scope| {
        crate::tasks::media(&shared, scope, &filter)
    })
    .map(Json)
}

async fn tasks_overview(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(project): UrlPath<u64>,
    Query(query): Query<ChatQuery>,
) -> Outcome<Json<crate::tasks::Overview>> {
    tasks_allowed(&app, false)?;
    let shared = app.clone();
    with_scope(&app, project, move |scope| {
        crate::tasks::chat_overview(&shared, scope, query.chat.as_deref())
    })
    .map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AfterQuery {
    after: Option<u64>,
    /// Another chat instead of the lead's (docs/tasks.md "Chats").
    chat: Option<String>,
    /// The chat from the oldest entry that shows these words, for a find
    /// (docs/web-client-chat.md "Find").
    find: Option<String>,
    /// The chat around this message id, for a tap on a quote (docs/web-client-chat.md).
    around: Option<u64>,
}

async fn tasks_chat(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(project): UrlPath<u64>,
    Query(query): Query<AfterQuery>,
) -> Outcome<Json<crate::tasks::ChatPage>> {
    tasks_allowed(&app, false)?;
    blocking(|| {
        let scopes = crate::tasks::scopes(&crate::chat::snapshot(&app.client)?, &app.site.access);
        let scope = scopes
            .iter()
            .find(|scope| scope.project == project)
            .ok_or_else(Fault::not_found)?;
        crate::tasks::chat(
            scope,
            query.chat.as_deref(),
            (query.after, query.find.as_deref(), query.around),
            &app.media,
            &|text| {
                // ^ Pictures and videos of the main checkout and of open tasks that a message shows.
                let root = app
                    .site
                    .allows(Capability::MediaDownload)
                    .then(|| app.root(&scope.path).ok())
                    .flatten();
                let copy = |task| crate::tasks::open_working_copy(scope, task);
                root.map(|root| app.chat.granted_files(text, &root, &copy, &app.media))
                    .unwrap_or_default()
            },
        )
        .map(Json)
    })
}

/// The chat's host and its copy are reads of their own: the log's read waits on neither.
async fn tasks_chat_host(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(project): UrlPath<u64>,
    Query(query): Query<ChatQuery>,
) -> Outcome<Json<crate::tasks::ChatHost>> {
    tasks_allowed(&app, false)?;
    with_scope(&app, project, |scope| {
        crate::tasks::chat_host(scope, query.chat.as_deref())
    })
    .map(Json)
}

async fn tasks_chat_changes(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(project): UrlPath<u64>,
    Query(query): Query<ChatQuery>,
) -> Outcome<Json<crate::tasks::ChatCopy>> {
    tasks_allowed(&app, false)?;
    with_scope(&app, project, |scope| {
        crate::tasks::chat_changes(scope, query.chat.as_deref())
    })
    .map(Json)
}

async fn tasks_skills(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(project): UrlPath<u64>,
) -> Outcome<Json<crate::tasks::Skills>> {
    tasks_allowed(&app, true)?;
    with_scope(&app, project, |scope| Ok(crate::tasks::skills(scope))).map(Json)
}

async fn tasks_mentions(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(project): UrlPath<u64>,
    Query(query): Query<ChatQuery>,
) -> Outcome<Json<crate::tasks::Mentions>> {
    tasks_allowed(&app, true)?;
    with_scope(&app, project, |scope| {
        crate::tasks::mentions(&app, scope, query.chat.as_deref())
    })
    .map(Json)
}

async fn tasks_routines(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(project): UrlPath<u64>,
) -> Outcome<Json<crate::tasks::Routines>> {
    tasks_allowed(&app, false)?;
    with_scope(&app, project, |scope| Ok(crate::tasks::routines(scope))).map(Json)
}

async fn tasks_routine_act(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath((project, name, action)): UrlPath<(u64, String, String)>,
) -> Outcome<Json<crate::tasks::Routines>> {
    tasks_allowed(&app, true)?;
    act_budget(&app, &device)?;
    with_scope(&app, project, |scope| {
        crate::tasks::routine_act(scope, &name, &action)
    })
    .map(Json)
}

async fn task_detail(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath((project, task)): UrlPath<(u64, u32)>,
) -> Outcome<Json<crate::tasks::TaskDetail>> {
    tasks_allowed(&app, false)?;
    let can_act = app.site.allows(Capability::TaskAct);
    with_scope(&app, project, |scope| {
        crate::tasks::detail(scope, task, can_act)
    })
    .map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SayInput {
    text: String,
    /// Media hashes from `PUT /api/media`.
    #[serde(default)]
    attachments: Vec<String>,
    /// To this open chat instead of the lead.
    #[serde(default)]
    chat: Option<String>,
    /// What the text answers: a message by its id (a Reply) or a task's ask row.
    #[serde(default)]
    quote: Option<Quote>,
    /// The thread it was written in; none for the main chat.
    #[serde(default)]
    thread: Option<Thread>,
}

async fn tasks_say(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath(project): UrlPath<u64>,
    Json(input): Json<SayInput>,
) -> Outcome<Json<crate::tasks::SayAnswer>> {
    tasks_allowed(&app, true)?;
    act_budget(&app, &device)?;
    blocking(|| {
        let text =
            crate::chat::with_attachments(&app.site, &app.media, &input.text, &input.attachments)?;
        crate::tasks::say(
            &app,
            &crate::tasks::scope(&app, project)?,
            input.chat.as_deref(),
            &text,
            input.quote.clone(),
            input.thread,
        )
        .map(Json)
    })
}

/// The body of a task action; each action reads only its own fields.
#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct ActInput {
    text: Option<String>,
}

async fn task_act(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath((project, task, action)): UrlPath<(u64, u32, String)>,
    Json(input): Json<ActInput>,
) -> Outcome<Json<crate::tasks::ActAnswer>> {
    use wsx_core::task::HostRequest;
    tasks_allowed(&app, true)?;
    // ^ `close` is plain, and only of a ready task that changed nothing (`run_task`).
    if matches!(action.as_str(), "hand" | "handback" | "close") {
        act_budget(&app, &device)?;
        return with_scope_long(&app, project, move |scope| {
            crate::tasks::run_task(&scope, &action, task)
        })
        .await
        .map(Json);
    }
    let request = match action.as_str() {
        "land" => HostRequest::Land,
        "hold" => HostRequest::Hold {
            reason: Some(input.text.unwrap_or_else(|| "the owner holds it".into())),
            by: wsx_core::task::Actor::Owner,
        },
        "unhold" => HostRequest::Hold {
            reason: None,
            by: wsx_core::task::Actor::Owner,
        },
        _ => return Err(Fault::not_found()),
    };
    act_budget(&app, &device)?;
    // A landing may take minutes; it must not hold a runtime worker.
    with_scope_long(&app, project, move |scope| {
        crate::tasks::act(&scope, task, request)
    })
    .await
    .map(Json)
}

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields, default)]
struct DecideInput {
    note: Option<String>,
}

async fn task_decide(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath((project, id, decision)): UrlPath<(u64, String, String)>,
    Json(input): Json<DecideInput>,
) -> Outcome<(StatusCode, Json<crate::tasks::Decided>)> {
    tasks_allowed(&app, true)?;
    act_budget(&app, &device)?;
    blocking(|| {
        let scope = crate::tasks::scope(&app, project)?;
        match decision.as_str() {
            "approve" => Ok((
                StatusCode::ACCEPTED,
                Json(crate::tasks::approve(&app, scope, &id)?),
            )),
            "deny" => Ok((
                StatusCode::OK,
                Json(crate::tasks::deny(&scope, &id, input.note)?),
            )),
            _ => Err(Fault::not_found()),
        }
    })
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChatQuery {
    /// The items (or the overview) of this chat's tasks instead of the first chat's (docs/tasks.md "Chats").
    chat: Option<String>,
}

/// A picture kept with a task's look, `GET .../t/<task>/pictures/<file>`. One byte range is
/// answered 206, so iPhone Safari plays a video.
async fn task_picture(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath((project, task, file)): UrlPath<(u64, u32, String)>,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
) -> Outcome<Response> {
    capture_response(&app, project, task, &file, &query, &headers)
}

fn capture_response(
    app: &Shared,
    project: u64,
    task: u32,
    file: &str,
    query: &HashMap<String, String>,
    headers: &HeaderMap,
) -> Outcome<Response> {
    tasks_allowed(app, false)?;
    let (bytes, media, name) = with_scope(app, project, |scope| {
        crate::tasks::picture(scope, task, file)
    })?;
    let size = bytes.len() as u64;
    let range = match byte_range(headers, size) {
        Ok(range) => range,
        Err(refused) => return Ok(refused.into_response()),
    };
    let mut response = Response::builder()
        .status(if range.is_some() {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header(header::CONTENT_TYPE, media)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CACHE_CONTROL, "no-cache");
    // ^ `?download=1` asks for a saved copy; the plain URL stays inline for the viewer.
    if query.get("download").is_some_and(|value| value == "1") {
        response = response.header(header::CONTENT_DISPOSITION, attachment_disposition(&name));
    }
    let body = match range {
        Some((start, end)) => {
            response =
                response.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
            bytes[start as usize..=end as usize].to_vec()
        }
        None => bytes,
    };
    response
        .body(Body::from(body))
        .map_err(|_| Fault::new(500, "task_capture", "cannot build the response"))
}

/// `Content-Disposition: attachment` for a saved copy. The name has no quote or control
/// character (the media store's `clean_name`, task capture names). RFC 6266: an ASCII fallback plus the
/// exact UTF-8 name.
fn attachment_disposition(name: &str) -> String {
    let ascii: String = name
        .chars()
        .map(|c| if c.is_ascii() && c != '\\' { c } else { '_' })
        .collect();
    let exact: String = name
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect();
    format!("attachment; filename=\"{ascii}\"; filename*=UTF-8''{exact}")
}

/// A `Range` past the end of a file of this many bytes, answered with 416.
struct RangeRefused(u64);

impl IntoResponse for RangeRefused {
    fn into_response(self) -> Response {
        (
            StatusCode::RANGE_NOT_SATISFIABLE,
            [(header::CONTENT_RANGE, format!("bytes */{}", self.0))],
        )
            .into_response()
    }
}

/// One `bytes=a-b` or `bytes=a-` range (inclusive) of a file of `size` bytes, or none for the
/// whole file: several ranges, and any range of an empty file, are answered with the whole file.
fn byte_range(headers: &HeaderMap, size: u64) -> Result<Option<(u64, u64)>, RangeRefused> {
    if size == 0 {
        return Ok(None);
    }
    let Some((start, end)) = headers
        .get(header::RANGE)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.strip_prefix("bytes="))
        .filter(|value| !value.contains(','))
        .and_then(|value| value.split_once('-'))
        .and_then(|(start, end)| Some((start.parse::<u64>().ok()?, end.parse::<u64>().ok())))
    else {
        return Ok(None);
    };
    let end = end.unwrap_or(size - 1).min(size - 1);
    if start > end {
        return Err(RangeRefused(size));
    }
    Ok(Some((start, end)))
}

/// The owner dismisses an open question (docs/tasks.md "Chat host").
async fn task_dismiss(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath((project, id)): UrlPath<(u64, u64)>,
) -> Outcome<Json<Done>> {
    tasks_allowed(&app, true)?;
    act_budget(&app, &device)?;
    with_scope_long(&app, project, move |scope| {
        crate::tasks::dismiss(&scope, id)
    })
    .await
    .map(Json)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThreadReadInput {
    /// The chat the page shows; none is the main chat.
    chat: Option<String>,
}

/// The owner read a thread (docs/design/task-threads.md "Threads view").
async fn task_thread_read(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath((project, key)): UrlPath<(u64, String)>,
    Json(input): Json<ThreadReadInput>,
) -> Outcome<Json<Done>> {
    tasks_allowed(&app, true)?;
    act_budget(&app, &device)?;
    with_scope_long(&app, project, move |scope| {
        crate::tasks::read_thread(&scope, &key, input.chat.as_deref())
    })
    .await
    .map(Json)
}

fn media_fault(error: MediaError) -> Fault {
    match error {
        MediaError::TooLarge => {
            Fault::new(413, "too_large", "the file is larger than this site allows")
        }
        MediaError::UnsupportedType => {
            Fault::new(415, "unsupported_type", "this file type is not allowed")
        }
        MediaError::Io => Fault::new(500, "media_store", "the media store failed"),
    }
}

async fn media_put(
    State(app): State<Shared>,
    Paired(_): Paired,
    Query(query): Query<HashMap<String, String>>,
    body: Body,
) -> Outcome<Json<chat::Attachment>> {
    allow(&app, Capability::MediaUpload, "uploads")?;
    let mut upload = app.media.begin().map_err(media_fault)?;
    let mut stream = body.into_data_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|_| Fault::new(400, "upload_aborted", "the upload stopped"))?;
        if let Err(error) = blocking(|| upload.write(&chunk)) {
            // Read a bounded rest of the body so the client gets the answer, not a reset.
            let mut drained = 0;
            while let Some(Ok(rest)) = stream.next().await {
                drained += rest.len();
                if drained > 16 * 1024 * 1024 {
                    break;
                }
            }
            return Err(media_fault(error));
        }
    }
    let name = query.get("name").map_or("file", String::as_str);
    let entry = blocking(|| app.media.finish(upload, name)).map_err(media_fault)?;
    // ^ A PDF's copy takes under a second: the answer waits for it. A video's takes minutes:
    // the answer says `preparing` and the page asks `media_state` until it is done.
    let entry = match app
        .media
        .claim_prepare(&entry.hash, crate::compact::handles)
    {
        Some(claimed) if crate::compact::is_slow(&claimed.ext) => {
            let (app, hash, ext) = (app.clone(), claimed.hash.clone(), claimed.ext.clone());
            tokio::task::spawn_blocking(move || crate::compact::prepare(&app.media, &hash, &ext));
            claimed
        }
        Some(claimed) => {
            blocking(|| crate::compact::prepare(&app.media, &claimed.hash, &claimed.ext))
                .unwrap_or(claimed)
        }
        None => entry,
    };
    Ok(Json(chat::Attachment::from(entry)))
}

/// One stored file as the upload answered, to see whether its copy is ready.
async fn media_state(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(hash): UrlPath<String>,
) -> Outcome<Json<chat::Attachment>> {
    allow(&app, Capability::MediaUpload, "uploads")?;
    let entry = app.media.by_hash(&hash).ok_or_else(Fault::not_found)?;
    Ok(Json(chat::Attachment::from(entry)))
}

/// Immutable by construction: the URL names the content hash, and the cache
/// lifetime is the time the entry has left.
async fn media_get(
    State(app): State<Shared>,
    Paired(_): Paired,
    UrlPath(file): UrlPath<String>,
    headers: HeaderMap,
) -> Outcome<Response> {
    if !app.site.allows(Capability::MediaDownload) && !app.site.allows(Capability::MediaUpload) {
        return Err(Fault::forbidden("media"));
    }
    let (entry, remaining) = app.media.get(&file).ok_or_else(Fault::not_found)?;
    let source = std::fs::File::open(app.media.path(&entry)).map_err(|_| Fault::not_found())?;
    let disposition = if shows_inline(&entry.mime) {
        "inline".to_owned()
    } else {
        attachment_disposition(&entry.name)
    };
    let mut response = stream_file(source, entry.size, &entry.mime, &disposition, &headers)?;
    let held = response.headers_mut();
    if let Ok(value) = HeaderValue::from_str(&format!("private, max-age={remaining}, immutable")) {
        held.insert(header::CACHE_CONTROL, value);
    }
    if let Ok(value) = HeaderValue::from_str(&format!("\"{}\"", entry.hash)) {
        held.insert(header::ETAG, value);
    }
    Ok(response)
}

/// The `size` bytes of `source` as one response: all of them, or the one `Range` the request
/// asks (206), so iPhone Safari plays a sound or video and resumes a download. The reader
/// is a blocking task that sends 64 KiB pieces, so a slow client holds no thread of the server.
fn stream_file(
    mut source: std::fs::File,
    size: u64,
    mime: &str,
    disposition: &str,
    headers: &HeaderMap,
) -> Outcome<Response> {
    let range = match byte_range(headers, size) {
        Ok(range) => range,
        Err(refused) => return Ok(refused.into_response()),
    };
    let (start, len) = match range {
        Some((start, end)) => (start, end - start + 1),
        None => (0, size),
    };
    source
        .seek(SeekFrom::Start(start))
        .map_err(|_| Fault::not_found())?;
    let (sender, receiver) = tokio::sync::mpsc::channel::<std::io::Result<Bytes>>(4);
    tokio::task::spawn_blocking(move || {
        let mut left = len;
        let mut buffer = vec![0u8; 64 * 1024];
        while left > 0 {
            let want = left.min(buffer.len() as u64) as usize;
            match source.read(&mut buffer[..want]) {
                Ok(0) => break,
                Ok(read) => {
                    left -= read as u64;
                    if sender
                        .blocking_send(Ok(Bytes::copy_from_slice(&buffer[..read])))
                        .is_err()
                    {
                        break;
                    }
                }
                Err(error) => {
                    let _ = sender.blocking_send(Err(error));
                    break;
                }
            }
        }
    });
    let mut response = Response::builder()
        .status(if range.is_some() {
            StatusCode::PARTIAL_CONTENT
        } else {
            StatusCode::OK
        })
        .header(header::CONTENT_TYPE, mime)
        .header(header::CONTENT_LENGTH, len)
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    if let Some((start, end)) = range {
        response = response.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{size}"));
    }
    if let Ok(value) = HeaderValue::from_str(disposition) {
        response = response.header(header::CONTENT_DISPOSITION, value);
    }
    response
        .body(Body::from_stream(ReceiverStream::new(receiver)))
        .map_err(|_| Fault::new(500, "file_stream", "cannot build the response"))
}

fn sandbox_fault(error: SandboxError) -> Fault {
    match error {
        SandboxError::Forbidden => Fault::new(403, "path_refused", "this path is not allowed"),
        SandboxError::InvalidPath => Fault::new(
            400,
            "invalid_path",
            "use a relative path inside the project",
        ),
        SandboxError::NotFound => Fault::not_found(),
        SandboxError::TooLarge => Fault::new(413, "too_large", "the file is larger than 1 MiB"),
        SandboxError::Conflict => {
            Fault::new(409, "file_changed", "the file changed since you opened it")
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PathQuery {
    project: u64,
    #[serde(default)]
    path: String,
}

/// The type and disposition `file/raw` answers a file with, from its first bytes: a picture,
/// video or sound shows inline (unless `download`); everything else is saved under its name.
fn raw_type(head: &[u8], path: &str, download: bool) -> (&'static str, String) {
    let mime = wsx_core::media_store::sniff(head)
        .map(|(_, mime)| mime)
        .filter(|mime| shows_inline(mime))
        .unwrap_or("application/octet-stream");
    if download || !shows_inline(mime) {
        let name = Path::new(path)
            .file_name()
            .map_or_else(String::new, |name| {
                name.to_string_lossy()
                    .replace(|c: char| c.is_control() || c == '"', "_")
            });
        (mime, attachment_disposition(&name))
    } else {
        (mime, "inline".to_owned())
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawQuery {
    project: u64,
    path: String,
    /// `1` saves the file (`Content-Disposition: attachment`) even where the browser shows it.
    download: Option<u8>,
}

/// The pinned root of one granted project.
fn project_root(app: &App, project: u64) -> Outcome<Arc<crate::sandbox::Root>> {
    app.root(&chat::project_path(app, project)?)
        .map_err(|_| Fault::not_found())
}

/// `GET api/files`.
#[derive(Serialize, TS)]
struct FileList {
    path: String,
    entries: Vec<crate::sandbox::Entry>,
    truncated: bool,
}

/// `GET api/file`: the text of a file, or `binary` when it is not text or too long to show.
#[derive(Serialize, TS)]
#[serde(untagged)]
enum FileRead {
    Text {
        path: String,
        text: String,
    },
    /// A file the page does not show as text (not text, or over 1 MiB): its size, whether it is text
    /// that is only too long (`too_long`), and what its name says it is when the browser can show
    /// that (`file/raw`): a sound the page plays.
    Binary {
        path: String,
        binary: bool,
        size: u64,
        too_long: bool,
        kind: Option<wsx_core::task::media::Kind>,
    },
}

/// `PUT api/file`.
#[derive(Serialize, TS)]
struct FileSaved {
    saved: bool,
}

/// `GET api/file/page`: the token of the HTML page's frame (`/view/<token>/...`).
#[derive(Serialize, TS)]
struct PageToken {
    token: String,
}

async fn files_list(
    State(app): State<Shared>,
    Paired(_): Paired,
    Query(query): Query<PathQuery>,
) -> Outcome<Json<FileList>> {
    need(&app, Panel::Files)?;
    allow(&app, Capability::FilesRead, "reading files")?;
    let (entries, truncated) = blocking(|| {
        project_root(&app, query.project)?
            .list(Path::new(&query.path))
            .map_err(sandbox_fault)
    })?;
    Ok(Json(FileList {
        path: query.path,
        entries,
        truncated,
    }))
}

async fn file_read(
    State(app): State<Shared>,
    Paired(_): Paired,
    Query(query): Query<PathQuery>,
) -> Outcome<Json<FileRead>> {
    need(&app, Panel::Files)?;
    allow(&app, Capability::FilesRead, "reading files")?;
    let root = project_root(&app, query.project)?;
    blocking(|| read_for_page(&root, query.path).map(Json))
}

/// How much of a file over the text limit tells whether it is text.
const HEAD_BYTES: u64 = 64 * 1024;

/// What the Files page shows of a file: its text up to 1 MiB, else its size (never a refusal for
/// length: the page offers the file to save).
fn read_for_page(root: &crate::sandbox::Root, path: String) -> Outcome<FileRead> {
    use std::io::Read as _;
    let file = root.open_file(Path::new(&path)).map_err(sandbox_fault)?;
    let size = file.metadata().map_or(0, |metadata| metadata.len());
    let binary = |path: String, too_long| FileRead::Binary {
        kind: wsx_core::task::media::Kind::of(&path),
        path,
        binary: true,
        size,
        too_long,
    };
    let bytes = match read_bounded(file, MAX_TEXT_BYTES) {
        Ok(bytes) => bytes,
        Err(SandboxError::TooLarge) => {
            // ^ Over the limit: text that is only too long, or a file that is not text at all.
            let mut head = Vec::new();
            let head_read = root
                .open_file(Path::new(&path))
                .map_err(sandbox_fault)?
                .take(HEAD_BYTES)
                .read_to_end(&mut head);
            let text = head_read.is_ok()
                && !head.contains(&0)
                && std::str::from_utf8(&head)
                    .map_or_else(|error| error.error_len().is_none(), |_| true);
            return Ok(binary(path, text));
        }
        Err(error) => return Err(sandbox_fault(error)),
    };
    let text = String::from_utf8(bytes)
        .ok()
        .filter(|text| !text.contains('\0'));
    Ok(match text {
        Some(text) => FileRead::Text { path, text },
        None => binary(path, false),
    })
}

/// `GET api/file/raw`: the file's own bytes, by `Range` (docs/web-client.md "Files"). The type is
/// the bytes' (`sniff`), never the name's: a picture, video or sound shows in the browser, any
/// other file, and every file with `download=1`, is saved.
async fn file_raw(
    State(app): State<Shared>,
    Paired(_): Paired,
    Query(query): Query<RawQuery>,
    headers: HeaderMap,
) -> Outcome<Response> {
    need(&app, Panel::Files)?;
    allow(&app, Capability::FilesRead, "reading files")?;
    let (mut file, size, head) = blocking(|| {
        let file = project_root(&app, query.project)?
            .open_file(Path::new(&query.path))
            .map_err(sandbox_fault)?;
        let size = file.metadata().map_or(0, |metadata| metadata.len());
        let mut head = Vec::new();
        (&file)
            .take(32)
            .read_to_end(&mut head)
            .map_err(|_| Fault::new(403, "path_refused", "this path is not allowed"))?;
        Ok::<_, Fault>((file, size, head))
    })?;
    file.seek(SeekFrom::Start(0))
        .map_err(|_| Fault::not_found())?;
    let (mime, disposition) = raw_type(&head, &query.path, query.download == Some(1));
    let mut response = stream_file(file, size, mime, &disposition, &headers)?;
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        HeaderValue::from_static("private, no-cache"),
    );
    Ok(response)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct WriteInput {
    project: u64,
    path: String,
    original: String,
    content: String,
}

async fn file_write(
    State(app): State<Shared>,
    Paired(_): Paired,
    Json(input): Json<WriteInput>,
) -> Outcome<Json<FileSaved>> {
    need(&app, Panel::Files)?;
    allow(&app, Capability::FilesWrite, "editing files")?;
    blocking(|| {
        project_root(&app, input.project)?
            .write_text(Path::new(&input.path), &input.original, &input.content)
            .map_err(sandbox_fault)
    })?;
    Ok(Json(FileSaved { saved: true }))
}

/// A token that shows an HTML file of the project in a sandboxed frame: `view/<token>/<name>`.
async fn file_page(
    State(app): State<Shared>,
    Paired(device): Paired,
    Query(query): Query<PathQuery>,
) -> Outcome<Json<PageToken>> {
    need(&app, Panel::Files)?;
    allow(&app, Capability::FilesRead, "reading files")?;
    let path = Path::new(&query.path);
    if !views::is_page(path) {
        return Err(Fault::new(
            400,
            "not_a_page",
            "only an .html or .htm file opens as a page",
        ));
    }
    blocking(|| {
        project_root(&app, query.project)?
            .open_file(path)
            .map_err(sandbox_fault)
    })?;
    let folder = path.parent().unwrap_or(Path::new(""));
    let token = app
        .views
        .mint(&device.id, query.project, folder)
        .map_err(|error| Fault::new(500, "randomness", format!("{error:#}")))?;
    Ok(Json(PageToken { token }))
}

/// A picture of a project file for a panel card (docs/panels.md "Cards"): the files path's rule
/// (`files_read`, the pinned root, no symbolic link), the card picture types (jpg, jpeg, png,
/// webp, gif; never svg, which runs script under the app's origin), the bytes of that type by
/// content signature, and at most 2 MiB.
async fn file_image(
    State(app): State<Shared>,
    Paired(_): Paired,
    Query(query): Query<PathQuery>,
) -> Outcome<Response> {
    need(&app, Panel::Files)?;
    allow(&app, Capability::FilesRead, "reading files")?;
    let path = Path::new(&query.path);
    let kind = match path
        .extension()
        .and_then(|ext| ext.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("png") => "image/png",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        _ => {
            return Err(Fault::new(
                400,
                "not_an_image",
                "only a jpg, png, webp or gif file opens as an image",
            ))
        }
    };
    let bytes = blocking(|| {
        project_root(&app, query.project)?
            .read(path, wsx_core::panel::MAX_IMAGE_BYTES)
            .map_err(sandbox_fault)
    })?;
    if wsx_core::media_store::sniff(&bytes).map(|(_, mime)| mime) != Some(kind) {
        return Err(Fault::new(
            415,
            "not_an_image",
            "the file is not the picture its name says",
        ));
    }
    Ok((
        [
            (header::CONTENT_TYPE, kind),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        ],
        bytes,
    )
        .into_response())
}

/// One file of a page's folder. The token is the only right: the frame sends no cookie.
async fn view_get(
    State(app): State<Shared>,
    UrlPath((token, path)): UrlPath<(String, String)>,
) -> Response {
    let refused = |status: u16, text: &'static str| {
        let status = StatusCode::from_u16(status).unwrap_or(StatusCode::NOT_FOUND);
        (
            status,
            [
                (header::CONTENT_TYPE, "text/plain; charset=utf-8"),
                (header::CACHE_CONTROL, "no-store"),
                (
                    header::CONTENT_SECURITY_POLICY,
                    "sandbox; default-src 'none'",
                ),
            ],
            text,
        )
            .into_response()
    };
    let expired = "This view expired. Open the file again.";
    let Some(view) = app.views.get(&token) else {
        return refused(404, expired);
    };
    if !app
        .limiter
        .allow(&format!("view:{}", view.device), 300.0, 600.0)
    {
        return refused(429, "Too many requests. Wait a minute.");
    }
    let relative = view.folder.join(&path);
    let Some(kind) = views::content_type(&relative) else {
        return refused(404, "Not found.");
    };
    // ^ The device and the grant are checked on each file: a revoked device or a project
    // that left the grant stops its open views at once.
    let paired = blocking(|| app.devices.list())
        .is_ok_and(|devices| devices.iter().any(|device| device.id == view.device));
    if !paired || !app.site.shows(Panel::Files) || !app.site.allows(Capability::FilesRead) {
        return refused(404, expired);
    }
    let Ok(root) = blocking(|| project_root(&app, view.project)) else {
        return refused(404, expired);
    };
    let bytes = match blocking(|| root.read(&relative, views::MAX_BYTES)) {
        Ok(bytes) => bytes,
        Err(SandboxError::InvalidPath) => {
            return refused(400, "Use a path inside the page's folder.")
        }
        Err(SandboxError::TooLarge) => return refused(413, "The file is larger than 16 MiB."),
        Err(SandboxError::NotFound) => return refused(404, "Not found."),
        Err(_) => return refused(403, "This path is not allowed."),
    };
    let prefix = format!(
        "{}{}view/{token}/",
        app.site.public.origin,
        app.site.scope()
    );
    let policy = views::policy(&app.site.public.origin, &prefix);
    let Ok(policy) = HeaderValue::from_str(&policy) else {
        return refused(500, "Cannot build the page policy.");
    };
    (
        [
            (header::CONTENT_TYPE, HeaderValue::from_static(kind)),
            (header::CACHE_CONTROL, HeaderValue::from_static("no-store")),
            (header::CONTENT_SECURITY_POLICY, policy),
            // ^ The frame's opaque origin is cross-origin to the site; the token guards the file.
            (
                header::HeaderName::from_static("cross-origin-resource-policy"),
                HeaderValue::from_static("cross-origin"),
            ),
        ],
        bytes,
    )
        .into_response()
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AttachQuery {
    #[serde(default)]
    takeover: bool,
    #[serde(default)]
    rows: u16,
    #[serde(default)]
    cols: u16,
    /// Chosen by the page, stable while it stays open.
    #[serde(default)]
    client: String,
}

/// A live terminal on one session (docs/web-client-terminal.md).
/// ^ A WebSocket upgrade is not covered by CORS and may carry no Origin that the
/// guard would refuse, so the exact Origin is required here.
async fn terminal_socket(
    State(app): State<Shared>,
    Paired(device): Paired,
    UrlPath(session): UrlPath<u64>,
    Query(query): Query<AttachQuery>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Outcome<Response> {
    let origin = headers
        .get(header::ORIGIN)
        .and_then(|value| value.to_str().ok());
    if origin != Some(app.site.public.origin.as_str()) {
        return Err(Fault::new(
            403,
            "wrong_origin",
            "a terminal connection needs this site's Origin",
        ));
    }
    need(&app, Panel::Terminal)?;
    allow(&app, Capability::TerminalView, "viewing the terminal")?;
    // Without terminal_input a device only watches: it cannot type, resize the
    // pane, or take the terminal from another controller.
    let input = app.site.allows(Capability::TerminalInput);
    if query.takeover && !input {
        return Err(Fault::forbidden("taking control of the terminal"));
    }
    let (pane_id, raw_stream) = blocking(|| {
        let snapshot = chat::snapshot(&app.client)?;
        let pane_id = chat::target(&snapshot, &app.site.access, session)?.pane.id;
        Ok((pane_id, snapshot.capabilities.raw_terminal_stream))
    })?;
    let slot = StreamSlot::take(&app, format!("terminal:{}", device.id))?;
    if query.client.len() > 32 || !query.client.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err(Fault::new(400, "invalid_client", "client must be digits"));
    }
    let attach = terminal::Attach {
        pane_id,
        client_id: terminal::client_id(&device.id, &query.client),
        takeover: query.takeover,
        size: (input && query.rows > 0 && query.cols > 0).then_some((query.rows, query.cols)),
        input,
        raw_stream,
    };
    Ok(upgrade
        .max_message_size(4 * terminal::MAX_INPUT_BYTES)
        .on_upgrade(move |socket| async move {
            let _slot = slot;
            terminal::bridge(app, socket, attach, headers).await;
        }))
}

/// This device's switches and muted sessions (docs/web-client.md "Notifications").
fn push_view(push: &crate::push::Push, device: &str) -> PushView {
    let subscription = push.device(device);
    PushView {
        public_key: push.public_key().to_owned(),
        choices: subscription
            .as_ref()
            .map(|subscription| subscription.choices.clone())
            .unwrap_or_default(),
        muted: subscription
            .map(|subscription| subscription.muted)
            .unwrap_or_default(),
    }
}

/// `GET`, `POST` and `DELETE api/push` and `POST api/push/mute`.
#[derive(Serialize, TS)]
struct PushView {
    public_key: String,
    choices: Choices,
    muted: Vec<u64>,
}

/// `GET` and `PUT api/push/reminders`: the owner's reminder in hours, 0 off.
#[derive(Serialize, TS)]
struct Reminder {
    hours: u64,
}

async fn push_get(State(app): State<Shared>, Paired(device): Paired) -> Outcome<Json<PushView>> {
    allow(&app, Capability::Push, "notifications")?;
    let push = app
        .push
        .as_ref()
        .ok_or_else(|| Fault::forbidden("notifications"))?;
    Ok(Json(push_view(push, &device.id)))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PushInput {
    subscription: SubscriptionInput,
    choices: Choices,
}

async fn push_set(
    State(app): State<Shared>,
    Paired(device): Paired,
    Json(input): Json<PushInput>,
) -> Outcome<Json<PushView>> {
    allow(&app, Capability::Push, "notifications")?;
    if input.choices.manager {
        allow(&app, Capability::TaskView, "chat notifications")?;
    }
    let push = app
        .push
        .as_ref()
        .ok_or_else(|| Fault::forbidden("notifications"))?;
    blocking(|| push.subscribe(&device.id, input.subscription, input.choices))
        .map_err(|error| Fault::new(400, "invalid_subscription", format!("{error:#}")))?;
    Ok(Json(push_view(push, &device.id)))
}

async fn push_delete(State(app): State<Shared>, Paired(device): Paired) -> Outcome<Json<PushView>> {
    allow(&app, Capability::Push, "notifications")?;
    let push = app
        .push
        .as_ref()
        .ok_or_else(|| Fault::forbidden("notifications"))?;
    blocking(|| push.unsubscribe(&device.id));
    Ok(Json(push_view(push, &device.id)))
}

/// The owner's reminder, in hours: 0 is off (`wsx_core::config::reminder`).
async fn push_reminder(State(app): State<Shared>, Paired(_): Paired) -> Outcome<Json<Reminder>> {
    allow(&app, Capability::Push, "notifications")?;
    allow(&app, Capability::TaskView, "chat notifications")?;
    let hours = blocking(owner_reminder_hours).map_err(config_fault)?;
    Ok(Json(Reminder { hours }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReminderInput {
    hours: u64,
}

/// Set it; the owner's config file is written, so a device needs `task_act` too.
async fn push_reminder_set(
    State(app): State<Shared>,
    Paired(_): Paired,
    Json(input): Json<ReminderInput>,
) -> Outcome<Json<Reminder>> {
    allow(&app, Capability::Push, "notifications")?;
    allow(&app, Capability::TaskAct, "changing the reminder")?;
    blocking(|| set_owner_reminder(input.hours)).map_err(config_fault)?;
    Ok(Json(Reminder { hours: input.hours }))
}

fn config_fault(message: String) -> Fault {
    Fault::new(400, "reminder", message)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MuteInput {
    session: u64,
    muted: bool,
}

/// Mute or unmute one granted session for this device's "An agent needs me".
async fn push_mute(
    State(app): State<Shared>,
    Paired(device): Paired,
    Json(input): Json<MuteInput>,
) -> Outcome<Json<PushView>> {
    allow(&app, Capability::Push, "notifications")?;
    let push = app
        .push
        .as_ref()
        .ok_or_else(|| Fault::forbidden("notifications"))?;
    // ^ An unmute of a session that is gone is allowed; a mute names a granted session.
    if input.muted {
        let snapshot = blocking(|| crate::chat::snapshot(&app.client))?;
        crate::chat::target(&snapshot, &app.site.access, input.session)?;
    }
    blocking(|| push.mute(&device.id, input.session, input.muted)).ok_or_else(|| {
        Fault::new(
            409,
            "notifications_off",
            "this device has no notifications to mute",
        )
    })?;
    Ok(Json(push_view(push, &device.id)))
}

// ---- Secrets: names for `secrets_read`, each value and each Save behind the device's passkey,
// which wsxd checks itself. No body is logged; a Save's is wiped once parsed. ref: docs/secrets.md "Web"

use wsx_core::secret::{self, Action as SecretAction, Response as SecretAnswer};

fn secret_device(app: &App, device: &Device) -> secret::Device {
    secret::Device {
        id: app.site.passkey_device(&device.id),
        name: device.name.clone(),
        origin: app.site.public.origin.clone(),
    }
}

fn secret_call(app: &App, action: SecretAction) -> Outcome<SecretAnswer> {
    blocking(|| secret::request(&app.client, action)).map_err(|error| {
        let (status, code) = match error.kind {
            secret::ErrorKind::Invalid => (400, "invalid"),
            secret::ErrorKind::NotFound => (404, "not_found"),
            secret::ErrorKind::Refused => (403, "refused"),
            secret::ErrorKind::ConfirmRequired => (401, "confirm_required"),
            secret::ErrorKind::ConfirmFailed => (401, "confirm_failed"),
            secret::ErrorKind::Unavailable => (503, "unavailable"),
        };
        Fault::new(status, code, error.message)
    })
}

/// The names: either secrets capability. A value needs `secrets_read`, a change `secrets_write`.
fn allow_names(app: &App) -> Outcome<()> {
    match app.site.allows(Capability::SecretsWrite) {
        true => Ok(()),
        false => allow(app, Capability::SecretsRead, "secrets"),
    }
}

fn unexpected() -> Fault {
    Fault::new(502, "unexpected", "wsxd answered something else")
}

/// The lists this site reaches, by id: Global only on a site that reaches every project (a
/// value there goes to all of them), and each project the site grants.
fn reached_lists(app: &App) -> Outcome<Vec<(String, String)>> {
    let grant = app.site.access.grant();
    let mut lists: Vec<(String, String)> = crate::site::config_or_fault()?
        .projects
        .iter()
        .filter(|project| grant.grants(&project.path))
        .map(|project| {
            (
                wsx_core::task::store::project_id(&project.name, &project.path),
                project.name.clone(),
            )
        })
        .collect();
    if matches!(grant, crate::site::Grant::All) {
        lists.insert(0, (secret::GLOBAL.into(), "Global".into()));
    }
    Ok(lists)
}

fn secret_list_reached(app: &App, list: &str) -> Outcome<()> {
    reached_lists(app)?
        .iter()
        .any(|(id, _)| id == list)
        .then_some(())
        .ok_or_else(Fault::not_found)
}

/// A JSON body with values in it: parsed, then the received bytes wiped.
fn secret_body<T: serde::de::DeserializeOwned>(body: Bytes) -> Outcome<T> {
    let parsed = serde_json::from_slice(&body)
        .map_err(|_| Fault::new(400, "invalid", "the body is not this request's JSON"));
    if let Ok(mut bytes) = body.try_into_mut() {
        zeroize::Zeroize::zeroize(&mut bytes[..]);
    }
    parsed
}

/// `GET api/secrets`: the names (never values) of the lists this site reaches.
#[derive(Serialize, TS)]
struct SecretsList {
    lists: Vec<secret::ListView>,
    projects: Vec<SecretProject>,
    recent: Vec<secret::AuditLine>,
    passkey: bool,
    write: bool,
    hide_after: u64,
}

#[derive(Serialize, TS)]
struct SecretProject {
    id: String,
    name: String,
}

/// `POST api/secrets/challenge`.
#[derive(Serialize, TS)]
struct SecretChallenge {
    challenge: String,
    credential_id: String,
    rp_id: String,
}

/// `POST api/secrets/reveal`.
#[derive(Serialize, TS)]
struct SecretValue {
    name: String,
    value: String,
}

/// `POST api/secrets`.
#[derive(Serialize, TS)]
struct SecretSaved {
    list: String,
    saved: Vec<secret::Saved>,
    unix_ms: u64,
}

async fn secrets_list(
    State(app): State<Shared>,
    Paired(device): Paired,
) -> Outcome<Json<SecretsList>> {
    allow_names(&app)?;
    let SecretAnswer::Lists {
        lists,
        audit,
        passkeys,
    } = secret_call(&app, SecretAction::List { log: false })?
    else {
        return Err(unexpected());
    };
    let reached = reached_lists(&app)?;
    let reaches = |list: &str| reached.iter().any(|(id, _)| id == list);
    let global = reaches(secret::GLOBAL);
    let lists: Vec<_> = lists
        .into_iter()
        .filter(|list| reaches(&list.list))
        .map(|mut list| {
            // ^ That Global holds a name is Global's, which this site may not reach.
            if !global {
                list.names
                    .iter_mut()
                    .for_each(|name| name.overrides = false);
            }
            list
        })
        .collect();
    let projects: Vec<SecretProject> = reached
        .iter()
        .filter(|(id, _)| id != secret::GLOBAL)
        .map(|(id, name)| SecretProject {
            id: id.clone(),
            name: name.clone(),
        })
        .collect();
    // ^ A passkey's line (no list) names a device of any site: only for a site that reaches all.
    let recent: Vec<_> = audit
        .into_iter()
        .filter(|line| {
            if line.list.is_empty() {
                global
            } else {
                reaches(&line.list)
            }
        })
        .collect();
    Ok(Json(SecretsList {
        lists,
        projects,
        recent,
        passkey: passkeys.contains(&app.site.passkey_device(&device.id)),
        write: app.site.allows(Capability::SecretsWrite),
        hide_after: app.site.hide_after,
    }))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ChallengeBody {
    purpose: secret::Purpose,
    /// A Save's list, which this site must reach.
    #[serde(default)]
    list: Option<String>,
}

async fn secrets_challenge(
    State(app): State<Shared>,
    Paired(device): Paired,
    Json(body): Json<ChallengeBody>,
) -> Outcome<Json<SecretChallenge>> {
    match &body.purpose {
        secret::Purpose::Reveal { list, .. } => {
            allow(&app, Capability::SecretsRead, "showing secrets")?;
            secret_list_reached(&app, list)?;
        }
        secret::Purpose::Save { .. } => {
            allow(&app, Capability::SecretsWrite, "changing secrets")?;
            secret_list_reached(&app, body.list.as_deref().unwrap_or_default())?;
        }
    }
    match secret_call(
        &app,
        SecretAction::Challenge {
            device: secret_device(&app, &device),
            purpose: body.purpose,
        },
    )? {
        SecretAnswer::Challenge {
            challenge,
            credential_id,
            rp_id,
        } => Ok(Json(SecretChallenge {
            challenge,
            credential_id,
            rp_id,
        })),
        _ => Err(Fault::new(
            502,
            "unexpected",
            "wsxd answered something else",
        )),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RevealBody {
    list: String,
    name: String,
    #[serde(default)]
    copy: bool,
    #[serde(default)]
    assertion: Option<secret::Assertion>,
}

async fn secrets_reveal(
    State(app): State<Shared>,
    Paired(device): Paired,
    Json(body): Json<RevealBody>,
) -> Outcome<Json<SecretValue>> {
    allow(&app, Capability::SecretsRead, "showing secrets")?;
    secret_list_reached(&app, &body.list)?;
    match secret_call(
        &app,
        SecretAction::Reveal {
            list: body.list,
            name: body.name,
            copy: body.copy,
            device: secret_device(&app, &device),
            assertion: body.assertion,
        },
    )? {
        SecretAnswer::Value { name, value } => Ok(Json(SecretValue {
            name,
            value: value.to_string(),
        })),
        _ => Err(Fault::new(
            502,
            "unexpected",
            "wsxd answered something else",
        )),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct SaveBody {
    list: String,
    #[serde(default)]
    changes: Vec<secret::Change>,
    #[serde(default)]
    sessions: Option<bool>,
    #[serde(default)]
    assertion: Option<secret::Assertion>,
}

async fn secrets_save(
    State(app): State<Shared>,
    Paired(device): Paired,
    body: Bytes,
) -> Outcome<Json<SecretSaved>> {
    allow(&app, Capability::SecretsWrite, "changing secrets")?;
    let body: SaveBody = secret_body(body)?;
    secret_list_reached(&app, &body.list)?;
    match secret_call(
        &app,
        SecretAction::Set {
            list: body.list,
            changes: body.changes,
            sessions: body.sessions,
            device: Some(secret_device(&app, &device)),
            assertion: body.assertion,
        },
    )? {
        SecretAnswer::Saved {
            list,
            saved,
            unix_ms,
        } => Ok(Json(SecretSaved {
            list,
            saved,
            unix_ms,
        })),
        _ => Err(Fault::new(
            502,
            "unexpected",
            "wsxd answered something else",
        )),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PasskeyBody {
    code: String,
    registration: secret::Registration,
}

async fn secrets_passkey(
    State(app): State<Shared>,
    Paired(device): Paired,
    Json(body): Json<PasskeyBody>,
) -> Outcome<Json<Done>> {
    allow_names(&app)?;
    secret_call(
        &app,
        SecretAction::PasskeyRegister {
            code: body.code,
            device: secret_device(&app, &device),
            registration: body.registration,
        },
    )?;
    Ok(Json(Done { ok: true }))
}

#[cfg(test)]
mod asset_headers {
    use super::*;

    async fn served(name: &str, accept: Option<&'static str>) -> (Response, usize) {
        let mut headers = HeaderMap::new();
        if let Some(accept) = accept {
            headers.insert(header::ACCEPT_ENCODING, HeaderValue::from_static(accept));
        }
        let response = immutable(assets::find(name).unwrap(), &headers);
        let (parts, body) = response.into_parts();
        let size = axum::body::to_bytes(body, usize::MAX).await.unwrap().len();
        (Response::from_parts(parts, Body::empty()), size)
    }

    /// A phone gets the module compressed and cached for good; a client that does not accept gzip gets
    /// the file as written, and both answers say they depend on the request.
    #[tokio::test]
    async fn a_module_goes_out_gzip_when_the_browser_accepts_it() {
        let (plain, whole) = served("home.js", Some("br")).await;
        assert!(plain.headers().get(header::CONTENT_ENCODING).is_none());
        assert_eq!(plain.headers()[header::VARY], "accept-encoding");
        let (packed, small) = served("home.js", Some("gzip, deflate, br")).await;
        assert_eq!(packed.headers()[header::CONTENT_ENCODING], "gzip");
        assert_eq!(packed.headers()[header::VARY], "accept-encoding");
        assert_eq!(
            packed.headers()[header::CACHE_CONTROL],
            "public, max-age=31536000, immutable"
        );
        assert!(small * 2 < whole, "{small} of {whole} bytes");
    }

    /// The diagram library is stored compressed only, and a client without gzip is refused.
    #[tokio::test]
    async fn the_diagram_library_still_needs_gzip() {
        let (refused, _) = served("mermaid-11.17.2.js", None).await;
        assert_eq!(refused.status(), 406);
        let (sent, _) = served("mermaid-11.17.2.js", Some("gzip")).await;
        assert_eq!(sent.headers()[header::CONTENT_ENCODING], "gzip");
    }

    /// A font is already compressed: it is sent as it is and does not vary.
    #[tokio::test]
    async fn a_font_is_not_compressed_again() {
        let (font, _) = served("JetBrainsMono-2.304-Bold.woff2", Some("gzip")).await;
        assert!(font.headers().get(header::CONTENT_ENCODING).is_none());
        assert!(font.headers().get(header::VARY).is_none());
    }
}

#[cfg(test)]
mod saved_files {
    use super::*;
    use std::io::Write;
    use wsx_core::task::media::Kind;

    fn project(files: &[(&str, Vec<u8>)]) -> (tempfile::TempDir, crate::sandbox::Root) {
        let dir = tempfile::tempdir().unwrap();
        for (name, bytes) in files {
            std::fs::File::create(dir.path().join(name))
                .unwrap()
                .write_all(bytes)
                .unwrap();
        }
        let root = crate::sandbox::Root::pin(dir.path()).unwrap();
        (dir, root)
    }

    fn wav(size: usize) -> Vec<u8> {
        let mut bytes = b"RIFF\0\0\0\0WAVEfmt ".to_vec();
        bytes.resize(size, 7);
        bytes
    }

    async fn answer(
        path: &std::path::Path,
        range: Option<&str>,
        mime: &str,
    ) -> (Response, Vec<u8>) {
        let mut headers = HeaderMap::new();
        if let Some(range) = range {
            headers.insert(header::RANGE, HeaderValue::from_str(range).unwrap());
        }
        let file = std::fs::File::open(path).unwrap();
        let size = file.metadata().unwrap().len();
        let response = stream_file(file, size, mime, "inline", &headers).unwrap();
        let (parts, body) = response.into_parts();
        let body = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        (Response::from_parts(parts, Body::empty()), body.to_vec())
    }

    /// A sound is played by byte ranges: one range answers 206 with its bytes and `Content-Range`,
    /// one past the end 416.
    #[tokio::test]
    async fn a_range_of_a_sound_answers_206_and_a_range_past_its_end_416() {
        let bytes = wav(5000);
        let (dir, _) = project(&[("take.wav", bytes.clone())]);
        let path = dir.path().join("take.wav");
        let (whole, body) = answer(&path, None, "audio/wav").await;
        assert_eq!((whole.status(), body.len()), (StatusCode::OK, 5000));
        assert_eq!(whole.headers()[header::ACCEPT_RANGES], "bytes");
        let (part, body) = answer(&path, Some("bytes=100-199"), "audio/wav").await;
        assert_eq!(part.status(), StatusCode::PARTIAL_CONTENT);
        assert_eq!(part.headers()[header::CONTENT_RANGE], "bytes 100-199/5000");
        assert_eq!(body, bytes[100..200]);
        let (open, body) = answer(&path, Some("bytes=4900-"), "audio/wav").await;
        assert_eq!(
            open.headers()[header::CONTENT_RANGE],
            "bytes 4900-4999/5000"
        );
        assert_eq!(body.len(), 100);
        let (past, _) = answer(&path, Some("bytes=9000-"), "audio/wav").await;
        assert_eq!(past.status(), StatusCode::RANGE_NOT_SATISFIABLE);
    }

    /// A file over 1 MiB that is not text, and a text one, are offered to save with their size:
    /// no refusal for length. A sound is marked so the page plays it.
    #[test]
    fn a_large_or_binary_file_answers_its_size_not_a_refusal() {
        let (_dir, root) = project(&[
            ("big.zip", vec![0u8; 3 * 1024 * 1024]),
            ("log.txt", vec![b'a'; 2 * 1024 * 1024]),
            ("session.wav", wav(2 * 1024 * 1024)),
            ("small.txt", b"hello".to_vec()),
        ]);
        let read = |name: &str| read_for_page(&root, name.to_string()).unwrap();
        let shown = |name: &str| match read(name) {
            FileRead::Binary {
                size,
                kind,
                too_long,
                ..
            } => Some((size, kind, too_long)),
            FileRead::Text { .. } => None,
        };
        // ^ `too_long`: text over the limit, told from a file that is not text at all.
        assert_eq!(shown("big.zip"), Some((3 * 1024 * 1024, None, false)));
        assert_eq!(shown("log.txt"), Some((2 * 1024 * 1024, None, true)));
        assert_eq!(
            shown("session.wav"),
            Some((2 * 1024 * 1024, Some(Kind::Audio), false))
        );
        assert_eq!(shown("small.txt"), None);
        assert!(matches!(read("small.txt"), FileRead::Text { text, .. } if text == "hello"));
    }

    /// The bytes decide the type: a sound shows inline unless `download` asks to save it, and a
    /// file of any other type, whatever its name, is saved under its name.
    #[test]
    fn the_raw_file_shows_only_what_its_bytes_say_and_otherwise_saves() {
        let (mime, how) = raw_type(&wav(64), "audio/take.wav", false);
        assert_eq!((mime, how.as_str()), ("audio/wav", "inline"));
        let (mime, how) = raw_type(&wav(64), "audio/take.wav", true);
        assert_eq!(mime, "audio/wav");
        assert!(
            how.starts_with("attachment; filename=\"take.wav\""),
            "{how}"
        );
        for (head, name) in [
            (&b"<script>alert(1)</script>"[..], "a.html"),
            (b"PK\x03\x04", "dist/pack.zip"),
            (b"<svg onload=x>", "x.svg"),
            (b"PK", "a\nb\".zip"),
        ] {
            let (mime, how) = raw_type(head, name, false);
            assert_eq!(mime, "application/octet-stream", "{name}");
            assert!(how.starts_with("attachment;"), "{name}: {how}");
            assert!(HeaderValue::from_str(&how).is_ok(), "{name}: {how}");
        }
    }
}
