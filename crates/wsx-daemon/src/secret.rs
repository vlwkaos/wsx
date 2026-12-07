//! The secret store inside wsxd, its only reader (docs/secrets.md): the Keychain item is read
//! once on a thread of its own and kept in memory; a change rewrites it in place. A value leaves
//! wsxd only in the environment of a process wsxd starts for a project, or in the answer to a
//! web reveal that passed the device's passkey.
use crate::{lock, secret_passkey as passkey, Daemon};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, OnceLock, Weak},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use wsx_core::runtime::{ApiError, PaneId};
use wsx_core::{
    process::{run_bounded, Bound, Options, Stderr},
    secret::{
        redact::{redact_tail, Redactor},
        save_digest, Action, Assertion, AuditAction, AuditLine, Device, Document, ErrorKind,
        ListView, NameView, Passkey, Purpose, Response, Saved, SecretError, Value,
        CHALLENGE_SECONDS, DOCUMENT_VERSION, GLOBAL, MAX_ITEM_BYTES, MAX_VALUE_BYTES,
        PASSKEY_CODE_SECONDS,
    },
};
use zeroize::Zeroizing;

/// Who speaks on this connection: set once after its hello (`server::serve_client`), read by
/// the requests it sends. A process wsxd starts with no peer (a restore) gets no value.
#[derive(Debug, Clone)]
pub(crate) struct Peer {
    pid: i32,
    sandboxed: bool,
    actor: Option<String>,
}

thread_local! {
    static PEER: RefCell<Option<Peer>> = const { RefCell::new(None) };
}

impl Peer {
    /// The peer of `stream`. A sandboxed peer counts only when wsxd itself runs outside a
    /// sandbox; inside one (a test in a task's boundary) all its peers share it.
    pub(crate) fn of(stream: &std::os::unix::net::UnixStream, actor: Option<String>) -> Self {
        let pid = wsx_core::runtime::peer_pid(stream).unwrap_or(-1);
        Self {
            pid,
            sandboxed: !self_sandboxed() && (pid <= 0 || sandboxed(pid)),
            actor,
        }
    }

    pub(crate) fn enter(self) {
        PEER.with(|peer| *peer.borrow_mut() = Some(self));
    }

    /// Why this peer gets no value and makes no change: none for the owner.
    fn refusal(&self) -> Option<String> {
        if self.sandboxed {
            Some(format!("sandboxed pid {}", self.pid))
        } else {
            self.actor.as_ref().map(|actor| format!("agent {actor}"))
        }
    }
}

fn current_peer() -> Option<Peer> {
    PEER.with(|peer| peer.borrow().clone())
}

/// Whether Seatbelt confines `pid`.
#[cfg(target_os = "macos")]
fn sandboxed(pid: i32) -> bool {
    extern "C" {
        fn sandbox_check(
            pid: libc::pid_t,
            operation: *const libc::c_char,
            kind: libc::c_int,
            ...
        ) -> libc::c_int;
    }
    // SAFETY: no operation and SANDBOX_FILTER_NONE: asks only whether `pid` is sandboxed.
    unsafe { sandbox_check(pid, std::ptr::null(), 0) != 0 }
}

#[cfg(not(target_os = "macos"))]
fn sandboxed(_pid: i32) -> bool {
    false
}

pub(crate) fn self_sandboxed() -> bool {
    static SELF: OnceLock<bool> = OnceLock::new();
    *SELF.get_or_init(|| sandboxed(std::process::id() as i32))
}

enum Loaded {
    Loading,
    Ready(Document),
    /// The item exists but cannot be read: wsxd never writes over it.
    Unreadable(String),
}

struct Store {
    loaded: Mutex<Loaded>,
    ready: Condvar,
    challenges: Mutex<Vec<Pending>>,
    codes: Mutex<Vec<(Zeroizing<String>, Instant)>>,
}

struct Pending {
    challenge: String,
    device: String,
    purpose: Purpose,
    expires: Instant,
}

static DAEMON: OnceLock<Weak<Daemon>> = OnceLock::new();

fn store() -> &'static Store {
    static STORE: OnceLock<Store> = OnceLock::new();
    STORE.get_or_init(|| {
        // ^ Read off every caller's path: after a rebuild the Keychain asks the owner first.
        std::thread::spawn(|| {
            let loaded = load();
            let store = store();
            *lock(&store.loaded) = loaded;
            store.ready.notify_all();
        });
        Store {
            loaded: Mutex::new(Loaded::Loading),
            ready: Condvar::new(),
            challenges: Mutex::new(Vec::new()),
            codes: Mutex::new(Vec::new()),
        }
    })
}

/// Start reading the store as wsxd starts.
pub(crate) fn start(daemon: &Arc<Daemon>) {
    let _ = DAEMON.set(Arc::downgrade(daemon));
    store();
}

fn load() -> Loaded {
    match backend::read() {
        Ok(None) => Loaded::Ready(Document::new()),
        Ok(Some(bytes)) => match serde_json::from_slice::<Document>(&bytes) {
            Ok(document) if document.version == DOCUMENT_VERSION => Loaded::Ready(document),
            Ok(document) => Loaded::Unreadable(format!(
                "the Keychain item '{}' holds store version {}; this wsxd reads {DOCUMENT_VERSION}",
                wsx_core::secret::SERVICE,
                document.version
            )),
            Err(_) => Loaded::Unreadable(format!(
                "the Keychain item '{}' does not hold a secret store",
                wsx_core::secret::SERVICE
            )),
        },
        Err(error) => Loaded::Unreadable(error.to_string()),
    }
}

#[cfg(not(test))]
mod backend {
    pub(super) use crate::secret_keychain::{read, write};
}

#[cfg(test)]
mod backend {
    use std::sync::Mutex;
    use zeroize::Zeroizing;
    pub(super) static ITEM: Mutex<Option<Vec<u8>>> = Mutex::new(None);
    pub(super) fn read() -> std::io::Result<Option<Zeroizing<Vec<u8>>>> {
        Ok(ITEM.lock().unwrap().clone().map(Zeroizing::new))
    }
    pub(super) fn write(bytes: &[u8]) -> std::io::Result<()> {
        *ITEM.lock().unwrap() = Some(bytes.to_vec());
        Ok(())
    }
}

/// Run `change` on the document once it is read; with `save`, a document it changed is
/// written back whole, and kept only when the write succeeds.
fn with_document<T>(
    save: bool,
    change: impl FnOnce(&mut Document) -> Result<T, SecretError>,
) -> Result<T, SecretError> {
    let store = store();
    let mut loaded = lock(&store.loaded);
    while matches!(*loaded, Loaded::Loading) {
        loaded = store
            .ready
            .wait(loaded)
            .unwrap_or_else(|poisoned| poisoned.into_inner());
    }
    let document = match &mut *loaded {
        Loaded::Ready(document) => document,
        Loaded::Unreadable(reason) => {
            return Err(SecretError::new(ErrorKind::Unavailable, reason.clone()))
        }
        Loaded::Loading => unreachable!("waited above"),
    };
    if !save {
        return change(document);
    }
    let mut copy = document.clone();
    let result = change(&mut copy)?;
    let bytes = Zeroizing::new(
        serde_json::to_vec(&copy)
            .map_err(|error| SecretError::new(ErrorKind::Unavailable, error.to_string()))?,
    );
    if bytes.len() > MAX_ITEM_BYTES {
        return Err(SecretError::new(
            ErrorKind::Invalid,
            format!("the store would hold more than {MAX_ITEM_BYTES} bytes"),
        ));
    }
    backend::write(&bytes)
        .map_err(|error| SecretError::new(ErrorKind::Unavailable, error.to_string()))?;
    *document = copy;
    Ok(result)
}

/// The projects of this wsx: id, name and folder; wsxd's, and the registry's it has not
/// synchronized yet.
fn projects() -> Vec<(String, String, PathBuf)> {
    let mut known: Vec<(String, String, PathBuf)> = Vec::new();
    if let Some(daemon) = DAEMON.get().and_then(Weak::upgrade) {
        let state = lock(&daemon.state);
        known.extend(state.persisted.projects.iter().map(|project| {
            (
                wsx_core::task::store::project_id(&project.name, &project.path),
                project.name.clone(),
                project.path.clone(),
            )
        }));
    }
    if let Ok((config, _)) = wsx_core::config::global::GlobalConfig::load() {
        for project in config.projects {
            let id = wsx_core::task::store::project_id(&project.name, &project.path);
            if !known.iter().any(|(known, _, _)| *known == id) {
                known.push((id, project.name, project.path));
            }
        }
    }
    known
}

/// The list of the project at `path`, or of the project a worktree at `path` belongs to:
/// wsxd's projects, else the registry (a wsxd no client has synchronized yet).
fn list_of(path: &Path) -> Option<String> {
    let path = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    known_list(&path).or_else(|| {
        let (config, _) = wsx_core::config::global::GlobalConfig::load().ok()?;
        let project = config
            .projects
            .iter()
            .find(|project| project.path == path)?;
        Some(wsx_core::task::store::project_id(
            &project.name,
            &project.path,
        ))
    })
}

/// `known` and the canonical `path` name one folder, also through a symlink.
fn same_path(known: &Path, path: &Path) -> bool {
    known == path || known.canonicalize().is_ok_and(|known| known == path)
}

fn known_list(path: &Path) -> Option<String> {
    let daemon = DAEMON.get().and_then(Weak::upgrade)?;
    let state = lock(&daemon.state);
    let persisted = &state.persisted;
    let project = persisted
        .projects
        .iter()
        .find(|project| same_path(&project.path, path))
        .or_else(|| {
            let worktree = persisted
                .worktrees
                .iter()
                .find(|worktree| same_path(&worktree.path, path))?;
            persisted
                .projects
                .iter()
                .find(|project| project.id == worktree.project_id)
        })?;
    Some(wsx_core::task::store::project_id(
        &project.name,
        &project.path,
    ))
}

/// Global's values and the project's at `path`, for a routine, a panel or a deploy. None
/// when the store cannot be read: the command runs as it did before the store.
pub(crate) fn project_env(path: &Path) -> Vec<(String, Value)> {
    let list = list_of(path);
    with_document(false, |document| Ok(document.env(list.as_deref()))).unwrap_or_else(|error| {
        eprintln!("wsxd secrets: {error}");
        Vec::new()
    })
}

/// The values of a new session in the worktree at `cwd`: only when the owner asked for it on
/// this connection and the project's switch is on. Never waits for the store.
pub(crate) fn session_env(cwd: &Path) -> Vec<(String, String)> {
    let Some(peer) = current_peer() else {
        return Vec::new();
    };
    if peer.refusal().is_some() {
        return Vec::new();
    }
    let Some(list) = list_of(cwd) else {
        return Vec::new();
    };
    // ^ Never waits for the item's first read (a Keychain prompt after a rebuild).
    match &*lock(&store().loaded) {
        Loaded::Ready(document) if document.sessions(&list) => document
            .env(Some(&list))
            .into_iter()
            .map(|(name, value)| (name, value.to_string()))
            .collect(),
        _ => Vec::new(),
    }
}

/// A sandboxed peer, or one acting for an agent, neither types into nor reads a pane of a
/// project whose new sessions get its values (docs/secrets.md "The model").
pub(crate) fn guard_panes(daemon: &Daemon, panes: &[PaneId]) -> Result<(), ApiError> {
    let Some(who) = current_peer().and_then(|peer| peer.refusal()) else {
        return Ok(());
    };
    let lists: Vec<String> = {
        let state = lock(&daemon.state);
        let persisted = &state.persisted;
        panes
            .iter()
            .filter_map(|pane| {
                let session = persisted
                    .panes
                    .iter()
                    .find(|known| known.pane.id == *pane)?
                    .pane
                    .session_id;
                let worktree = persisted
                    .sessions
                    .iter()
                    .find(|known| known.id == session)?
                    .worktree_id;
                let project = persisted
                    .worktrees
                    .iter()
                    .find(|known| known.id == worktree)?
                    .project_id;
                let project = persisted
                    .projects
                    .iter()
                    .find(|known| known.id == project)?;
                Some(wsx_core::task::store::project_id(
                    &project.name,
                    &project.path,
                ))
            })
            .collect()
    };
    match &*lock(&store().loaded) {
        Loaded::Ready(document) if lists.iter().any(|list| document.sessions(list)) => {
            Err(ApiError::new(
                "secret_refused",
                format!(
                    "a {who} neither types into nor reads a session that has a project's secrets"
                ),
            ))
        }
        _ => Ok(()),
    }
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64)
}

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    for chunk in bytes.chunks_mut(256) {
        // SAFETY: getentropy fills at most 256 bytes of `chunk`.
        let status = unsafe { libc::getentropy(chunk.as_mut_ptr().cast(), chunk.len()) };
        assert_eq!(status, 0, "no system randomness");
    }
    bytes
}

fn error(kind: ErrorKind, message: impl Into<String>) -> SecretError {
    SecretError::new(kind, message)
}

fn line(action: AuditAction, list: &str, name: &str, by: &str) -> AuditLine {
    AuditLine {
        unix_ms: now_ms(),
        action,
        list: list.into(),
        name: name.into(),
        by: by.into(),
    }
}

pub(crate) fn handle(action: Action) -> Response {
    match handle_inner(action) {
        Ok(response) => response,
        Err(error) => Response::Error(error),
    }
}

fn handle_inner(action: Action) -> Result<Response, SecretError> {
    let peer = current_peer().ok_or_else(|| error(ErrorKind::Refused, "no peer"))?;
    match action {
        Action::List { log } => list(log),
        Action::Set {
            list,
            changes,
            sessions,
            device,
            assertion,
        } => set(&peer, list, changes, sessions, device, assertion),
        Action::Reveal {
            list,
            name,
            copy,
            device,
            assertion,
        } => {
            refuse(&peer, &list, &name)?;
            let purpose = Purpose::Reveal {
                list: list.clone(),
                name: name.clone(),
            };
            with_document(true, |document| {
                let by = confirm(document, &device, assertion.as_ref(), &purpose)?;
                let value = document
                    .values(&list)
                    .and_then(|values| values.get(&name))
                    .cloned()
                    .ok_or_else(|| error(ErrorKind::NotFound, format!("no {name} in {list}")))?;
                let action = if copy {
                    AuditAction::Copy
                } else {
                    AuditAction::Show
                };
                document.audit(line(action, &list, &name, &by));
                Ok(Response::Value { name, value })
            })
        }
        Action::Challenge { device, purpose } => with_document(false, |document| {
            let key = document
                .passkeys
                .iter()
                .find(|key| key.device == device.id)
                .ok_or_else(|| error(ErrorKind::ConfirmRequired, "this device has no passkey"))?;
            let challenge = passkey::encode(&random::<32>());
            let mut pending = lock(&store().challenges);
            // ^ One challenge per device at a time: a new one replaces the one before.
            pending
                .retain(|pending| pending.expires > Instant::now() && pending.device != device.id);
            pending.push(Pending {
                challenge: challenge.clone(),
                device: device.id,
                purpose,
                expires: Instant::now() + Duration::from_secs(CHALLENGE_SECONDS),
            });
            Ok(Response::Challenge {
                challenge,
                credential_id: key.credential_id.clone(),
                rp_id: key.rp_id.clone(),
            })
        }),
        Action::PasskeyCode => {
            refuse(&peer, "", "passkey code")?;
            const LETTERS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
            let code: String = random::<10>()
                .iter()
                .map(|byte| LETTERS[*byte as usize % LETTERS.len()] as char)
                .collect();
            let mut codes = lock(&store().codes);
            codes.retain(|(_, expires)| *expires > Instant::now());
            codes.push((
                Zeroizing::new(code.clone()),
                Instant::now() + Duration::from_secs(PASSKEY_CODE_SECONDS),
            ));
            Ok(Response::Code {
                code,
                expires_unix_ms: now_ms() + PASSKEY_CODE_SECONDS * 1000,
            })
        }
        Action::PasskeyRegister {
            code,
            device,
            registration,
        } => {
            refuse(&peer, "", &device.name)?;
            {
                let mut codes = lock(&store().codes);
                let before = codes.len();
                codes.retain(|(known, expires)| {
                    *expires > Instant::now() && known.as_str() != code.trim()
                });
                if codes.len() == before {
                    return Err(error(
                        ErrorKind::ConfirmFailed,
                        "the code is unknown, used or expired: run `wsx web pair --passkey` again",
                    ));
                }
            }
            let (public_key, counter) = passkey::register(
                &registration,
                &passkey::encode(code.trim().as_bytes()),
                &device.origin,
            )
            .map_err(|reason| error(ErrorKind::ConfirmFailed, reason))?;
            let rp_id = passkey::rp_id(&device.origin).unwrap_or_default();
            with_document(true, |document| {
                document.passkeys.retain(|key| key.device != device.id);
                document.passkeys.push(Passkey {
                    device: device.id.clone(),
                    device_name: device.name.clone(),
                    credential_id: registration.credential_id.clone(),
                    public_key,
                    counter,
                    rp_id,
                    origin: device.origin.clone(),
                    unix_ms: now_ms(),
                });
                document.audit(line(
                    AuditAction::Passkey,
                    "",
                    &device.name,
                    &format!("web:{}", device.name),
                ));
                Ok(Response::Done)
            })
        }
        Action::PasskeyRemove { device } => {
            refuse(&peer, "", &device)?;
            with_document(true, |document| {
                let Some(key) = document
                    .passkeys
                    .iter()
                    .position(|key| key.device == device)
                else {
                    return Ok(Response::Done);
                };
                let key = document.passkeys.remove(key);
                document.audit(line(AuditAction::Passkey, "", &key.device_name, "cli"));
                Ok(Response::Done)
            })
        }
        Action::Run {
            project,
            argv,
            cwd,
            env,
            timeout_ms,
            tail_bytes,
        } => run(&peer, &project, &argv, &cwd, &env, timeout_ms, tail_bytes),
    }
}

/// A peer that gets no value and makes no change; its attempt is an audit line.
fn refuse(peer: &Peer, list: &str, name: &str) -> Result<(), SecretError> {
    let Some(who) = peer.refusal() else {
        return Ok(());
    };
    let _ = with_document(true, |document| {
        document.audit(line(AuditAction::Refused, list, name, &who));
        Ok(())
    });
    Err(error(
        ErrorKind::Refused,
        format!("wsxd takes no secret change and gives no value to a {who}"),
    ))
}

/// Spend the challenge `assertion` answers and check it; `by` of the audit line after it.
fn confirm(
    document: &mut Document,
    device: &Device,
    assertion: Option<&Assertion>,
    purpose: &Purpose,
) -> Result<String, SecretError> {
    let assertion = assertion.ok_or_else(|| {
        error(
            ErrorKind::ConfirmRequired,
            "confirm with this device's passkey",
        )
    })?;
    let challenge = passkey::challenge_of(assertion)
        .ok_or_else(|| error(ErrorKind::ConfirmFailed, "the assertion has no challenge"))?;
    let spent = {
        let mut pending = lock(&store().challenges);
        let at = pending
            .iter()
            .position(|pending| pending.challenge == challenge);
        at.map(|at| pending.remove(at))
    };
    let Some(spent) = spent.filter(|spent| {
        spent.expires > Instant::now() && spent.device == device.id && spent.purpose == *purpose
    }) else {
        return Err(error(
            ErrorKind::ConfirmFailed,
            "the challenge is unknown, used, expired or for another action",
        ));
    };
    let key = document
        .passkeys
        .iter_mut()
        .find(|key| key.device == device.id)
        .ok_or_else(|| error(ErrorKind::ConfirmRequired, "this device has no passkey"))?;
    key.counter = passkey::verify(key, assertion, &spent.challenge)
        .map_err(|reason| error(ErrorKind::ConfirmFailed, reason))?;
    Ok(format!("web:{}", key.device_name))
}

fn list(log: bool) -> Result<Response, SecretError> {
    let projects = projects();
    with_document(false, |document| {
        let mut lists = vec![ListView {
            list: GLOBAL.into(),
            project: None,
            path: None,
            sessions: None,
            names: document
                .global
                .keys()
                .map(|name| NameView {
                    name: name.clone(),
                    overrides: false,
                })
                .collect(),
        }];
        let mut named: Vec<ListView> = document
            .projects
            .iter()
            .map(|(id, list)| {
                let known = projects.iter().find(|(known, _, _)| known == id);
                ListView {
                    list: id.clone(),
                    project: Some(known.map_or_else(|| id.clone(), |(_, name, _)| name.clone())),
                    path: known.map(|(_, _, path)| path.clone()),
                    sessions: Some(list.sessions),
                    names: list
                        .values
                        .keys()
                        .map(|name| NameView {
                            name: name.clone(),
                            overrides: document.global.contains_key(name),
                        })
                        .collect(),
                }
            })
            .collect();
        named.sort_by(|a, b| a.project.cmp(&b.project));
        lists.extend(named);
        let keep = if log { document.audit.len() } else { 3 };
        let audit = document.audit[document.audit.len().saturating_sub(keep)..].to_vec();
        Ok(Response::Lists {
            lists,
            audit,
            passkeys: document
                .passkeys
                .iter()
                .map(|key| key.device.clone())
                .collect(),
        })
    })
}

fn set(
    peer: &Peer,
    list: String,
    changes: Vec<wsx_core::secret::Change>,
    sessions: Option<bool>,
    device: Option<Device>,
    assertion: Option<Assertion>,
) -> Result<Response, SecretError> {
    let first = changes
        .first()
        .map_or("sessions", |change| change.name.as_str());
    refuse(peer, &list, first)?;
    if list != GLOBAL && !projects().iter().any(|(id, _, _)| *id == list) {
        return Err(error(
            ErrorKind::NotFound,
            format!("{list} is no project of this wsx"),
        ));
    }
    if list == GLOBAL && sessions.is_some() {
        return Err(error(
            ErrorKind::Invalid,
            "the sessions switch is a project's",
        ));
    }
    if changes.is_empty() && sessions.is_none() {
        return Err(error(ErrorKind::Invalid, "nothing to save"));
    }
    for change in &changes {
        if !wsx_core::secret::valid_name(&change.name) {
            return Err(error(
                ErrorKind::Invalid,
                format!(
                    "{:?} is not a NAME ([A-Z_][A-Z0-9_]*, at most 64)",
                    change.name
                ),
            ));
        }
        match (&change.value, change.remove) {
            (None, true) => {}
            (Some(value), false) if !value.is_empty() && value.len() <= MAX_VALUE_BYTES => {}
            (Some(_), false) => {
                return Err(error(
                    ErrorKind::Invalid,
                    format!("{}: a value is 1 to {MAX_VALUE_BYTES} bytes", change.name),
                ))
            }
            _ => {
                return Err(error(
                    ErrorKind::Invalid,
                    format!("{}: a change has a value or removes", change.name),
                ))
            }
        }
    }
    let purpose = Purpose::Save {
        digest: save_digest(&list, &changes, sessions),
    };
    with_document(true, |document| {
        let by = match &device {
            Some(device) => confirm(document, device, assertion.as_ref(), &purpose)?,
            None => "cli".into(),
        };
        let mut saved = Vec::new();
        let values = if list == GLOBAL {
            &mut document.global
        } else {
            &mut document.projects.entry(list.clone()).or_default().values
        };
        for change in &changes {
            let action = if change.remove {
                if values.remove(&change.name).is_none() {
                    return Err(error(
                        ErrorKind::NotFound,
                        format!("no {} in {list}", change.name),
                    ));
                }
                AuditAction::Remove
            } else {
                let value = change.value.clone().expect("checked above");
                match values.insert(change.name.clone(), value) {
                    Some(_) => AuditAction::Replace,
                    None => AuditAction::Set,
                }
            };
            saved.push(Saved {
                name: change.name.clone(),
                action,
            });
        }
        if let Some(on) = sessions {
            document.projects.entry(list.clone()).or_default().sessions = on;
            saved.push(Saved {
                name: if on { "on" } else { "off" }.into(),
                action: AuditAction::Sessions,
            });
        }
        // ^ A project list with no value and the switch off is no list.
        document
            .projects
            .retain(|_, project| project.sessions || !project.values.is_empty());
        for entry in &saved {
            document.audit(line(entry.action, &list, &entry.name, &by));
        }
        Ok(Response::Saved {
            list: list.clone(),
            saved,
            unix_ms: now_ms(),
        })
    })
}

/// A deploy or release: run with the project's values (none for a sandboxed peer), and answer
/// with its exit and the redacted end of its output.
fn run(
    peer: &Peer,
    project: &Path,
    argv: &[String],
    cwd: &Path,
    env: &[(String, String)],
    timeout_ms: u64,
    tail_bytes: usize,
) -> Result<Response, SecretError> {
    let Some((program, args)) = argv.split_first() else {
        return Err(error(ErrorKind::Invalid, "a run needs a command"));
    };
    if list_of(project).is_none() {
        return Err(error(
            ErrorKind::NotFound,
            format!("{} is no project of this wsx", project.display()),
        ));
    }
    // ^ Deploys and releases get values whoever asks (they run landed code behind the
    // owner's approvals); a sandboxed peer could name any command, so it gets none.
    let values = if peer.sandboxed {
        Vec::new()
    } else {
        project_env(project)
    };
    let redactor = Redactor::new(&values);
    // ^ The answer must fit one wsxd response.
    let tail_bytes = tail_bytes.min(wsx_core::runtime::MAX_RESPONSE_BYTES / 4);
    let mut command = std::process::Command::new(program);
    command
        .args(args)
        .current_dir(cwd)
        .env_clear()
        .envs(env.iter().map(|(name, value)| (name, value)))
        .envs(values.iter().map(|(name, value)| (name.as_str(), &**value)))
        .stdin(std::process::Stdio::null());
    let ran = run_bounded(
        &mut command,
        &Options {
            timeout: Duration::from_millis(timeout_ms),
            stdout: Bound::Tail(tail_bytes + redactor.holdback()),
            stderr: Stderr::Merge,
            reap: true,
        },
    )
    .map_err(|error| {
        SecretError::new(ErrorKind::Invalid, format!("cannot run {program}: {error}"))
    })?;
    let output = redact_tail(&redactor, &ran.stdout, tail_bytes);
    Ok(Response::Ran {
        exit: (!ran.timed_out).then(|| ran.status.code()).flatten(),
        timed_out: ran.timed_out,
        output: String::from_utf8_lossy(&output).trim_end().to_string(),
    })
}

#[cfg(test)]
mod tests;
