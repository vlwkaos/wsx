//! The secret store's contract: one document that wsxd alone reads and writes, the requests a
//! client sends through wsxd's socket ([`request`]) and their answers. No answer but
//! [`Response::Value`], to a reveal that passed a passkey check, carries a value.
//! ref: docs/secrets.md

pub mod dotenv;
pub mod redact;

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::PathBuf};
pub use zeroize::Zeroizing;

/// A value: wiped from memory when it is dropped, and never printed by `{:?}`.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Value(Zeroizing<String>);

impl Value {
    pub fn new(value: Zeroizing<String>) -> Self {
        Self(value)
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Self(Zeroizing::new(value))
    }
}

impl std::ops::Deref for Value {
    type Target = str;
    fn deref(&self) -> &str {
        &self.0
    }
}

impl std::fmt::Debug for Value {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("‹value›")
    }
}

/// The Keychain item's service; its account is this wsx's state folder ([`account`]).
pub const SERVICE: &str = "wsx secrets";
/// The list every project reads; any other list is a project id (`crate::task::store::project_id`).
pub const GLOBAL: &str = "global";
pub const MAX_NAME_BYTES: usize = 64;
pub const MAX_VALUE_BYTES: usize = 64 * 1024;
pub const MAX_ITEM_BYTES: usize = 512 * 1024;
/// A value shorter than this is not redacted (`set` warns).
pub const MIN_REDACT_BYTES: usize = 8;
pub const MAX_AUDIT_LINES: usize = 200;
pub const CHALLENGE_SECONDS: u64 = 60;
pub const PASSKEY_CODE_SECONDS: u64 = 300;
/// A throwaway keychain file instead of the login keychain (tests; docs/secrets.md "Proof").
pub const KEYCHAIN_ENV: &str = "WSX_SECRET_KEYCHAIN";
pub const DOCUMENT_VERSION: u32 = 1;
/// What wsx tells an agent that adds or edits a routine: every routine gets its project's
/// values, and this text is the guard (docs/secrets.md "The model").
pub const ROUTINE_GUARD: &str = "A routine may use a secret only by its name, as an environment variable in its command (`$GITHUB_TOKEN`). Never read, print, store, encode or send a secret's value, and never write a routine whose purpose is to expose one.";
/// The rules' line for every chat (docs/secrets.md "Agents").
pub const VALUE_RULE: &str = "A secret's value is never yours: name it, ask the owner to set it, or use a project command that has it.";

/// The Keychain item's account: this wsx's state folder, so a separate wsx has its own store.
pub fn account() -> String {
    crate::folders::state_dir().to_string_lossy().into_owned()
}

/// `[A-Z_][A-Z0-9_]{0,63}`.
pub fn valid_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    matches!(bytes.next(), Some(b'A'..=b'Z' | b'_'))
        && name.len() <= MAX_NAME_BYTES
        && bytes.all(|byte| matches!(byte, b'A'..=b'Z' | b'0'..=b'9' | b'_'))
}

/// The whole store: the one Keychain item's data.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    pub version: u32,
    #[serde(default)]
    pub global: BTreeMap<String, Value>,
    #[serde(default)]
    pub projects: BTreeMap<String, ProjectList>,
    #[serde(default)]
    pub passkeys: Vec<Passkey>,
    #[serde(default)]
    pub audit: Vec<AuditLine>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProjectList {
    /// The project's switch "My new sessions get these".
    #[serde(default)]
    pub sessions: bool,
    #[serde(default)]
    pub values: BTreeMap<String, Value>,
}

/// One web device's passkey. `public_key`: the SEC1 point, base64url.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Passkey {
    pub device: String,
    pub device_name: String,
    pub credential_id: String,
    pub public_key: String,
    pub counter: u32,
    pub rp_id: String,
    pub origin: String,
    pub unix_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum AuditAction {
    Set,
    Replace,
    Remove,
    Show,
    Copy,
    Sessions,
    /// A write wsxd refused: a sandboxed peer, or one acting for an agent.
    Refused,
    Passkey,
}

/// One audit line: never a value. `by`: `cli`, `web:<device name>`, or who was refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct AuditLine {
    pub unix_ms: u64,
    pub action: AuditAction,
    pub list: String,
    pub name: String,
    pub by: String,
}

impl Document {
    pub fn new() -> Self {
        Self {
            version: DOCUMENT_VERSION,
            ..Self::default()
        }
    }

    pub fn values(&self, list: &str) -> Option<&BTreeMap<String, Value>> {
        if list == GLOBAL {
            Some(&self.global)
        } else {
            self.projects.get(list).map(|project| &project.values)
        }
    }

    /// Global's values, then the project's over them.
    pub fn env(&self, project: Option<&str>) -> Vec<(String, Value)> {
        let mut env: BTreeMap<&str, &Value> = self
            .global
            .iter()
            .map(|(name, value)| (name.as_str(), value))
            .collect();
        if let Some(list) = project.and_then(|id| self.projects.get(id)) {
            env.extend(
                list.values
                    .iter()
                    .map(|(name, value)| (name.as_str(), value)),
            );
        }
        env.into_iter()
            .map(|(name, value)| (name.to_string(), value.clone()))
            .collect()
    }

    pub fn sessions(&self, project: &str) -> bool {
        self.projects.get(project).is_some_and(|list| list.sessions)
    }

    /// Keep `line`. A refusal repeated from the same peer moves the last one's time instead,
    /// and refusals go first when the audit is full, so a sandboxed peer cannot push the
    /// owner's own lines out.
    pub fn audit(&mut self, line: AuditLine) {
        if line.action == AuditAction::Refused {
            if let Some(last) = self.audit.iter_mut().rev().find(|known| {
                known.action == AuditAction::Refused
                    && known.by == line.by
                    && known.list == line.list
                    && known.name == line.name
            }) {
                last.unix_ms = line.unix_ms;
                return;
            }
        }
        self.audit.push(line);
        while self.audit.len() > MAX_AUDIT_LINES {
            let oldest = self
                .audit
                .iter()
                .position(|known| known.action == AuditAction::Refused)
                .unwrap_or(0);
            self.audit.remove(oldest);
        }
    }
}

/// A WebAuthn assertion, as the page got it (base64url fields).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Assertion {
    pub credential_id: String,
    pub client_data_json: String,
    pub authenticator_data: String,
    pub signature: String,
}

/// A WebAuthn registration: `public_key` is `getPublicKey()` (SPKI DER), base64url.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Registration {
    pub credential_id: String,
    pub client_data_json: String,
    pub authenticator_data: String,
    pub public_key: String,
}

/// The web device a request comes through; wsxd checks its assertion against its passkey.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// The site's public origin, which the passkey was made for.
    pub origin: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Change {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<Value>,
    #[serde(default)]
    pub remove: bool,
}

/// What one challenge may confirm: it is spent by that action only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Purpose {
    Reveal {
        list: String,
        name: String,
    },
    /// `digest`: [`save_digest`] of the Save's list, changes and switch.
    Save {
        digest: String,
    },
}

/// The hex SHA-256 a Save's challenge is bound to: the list, each change (name, its value's
/// hash or `remove`) and the switch, so an assertion confirms these changes only.
pub fn save_digest(list: &str, changes: &[Change], sessions: Option<bool>) -> String {
    use sha2::{Digest, Sha256};
    let mut hash = Sha256::new();
    hash.update(list.as_bytes());
    for change in changes {
        hash.update([0]);
        hash.update(change.name.as_bytes());
        match (&change.value, change.remove) {
            (_, true) => hash.update(b"\0remove"),
            (Some(value), false) => hash.update(Sha256::digest(value.as_bytes())),
            (None, false) => hash.update(b"\0none"),
        }
    }
    hash.update(match sessions {
        None => &b"\0-"[..],
        Some(true) => b"\0on",
        Some(false) => b"\0off",
    });
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub enum Action {
    /// Every list's names; `log`: the whole audit, else the last three lines.
    List {
        #[serde(default)]
        log: bool,
    },
    /// Set, replace and remove names of one list, and a project's switch: all or none.
    /// `device`: a web Save, which needs `assertion`.
    Set {
        list: String,
        changes: Vec<Change>,
        #[serde(default)]
        sessions: Option<bool>,
        #[serde(default)]
        device: Option<Device>,
        #[serde(default)]
        assertion: Option<Assertion>,
    },
    /// One value, for a web device whose passkey confirmed this reveal.
    Reveal {
        list: String,
        name: String,
        #[serde(default)]
        copy: bool,
        device: Device,
        assertion: Option<Assertion>,
    },
    Challenge {
        device: Device,
        purpose: Purpose,
    },
    /// A one-use code for a device's passkey registration (`wsx web pair --passkey`).
    PasskeyCode,
    PasskeyRegister {
        code: String,
        device: Device,
        registration: Registration,
    },
    PasskeyRemove {
        device: String,
    },
    /// Start a project's deploy or release command with its values, through a supervisor in
    /// its own process group that outlives wsxd (a deploy may restart it); the answer is
    /// `Started`, and the run's folder gets its redacted output and `result.json`.
    Run {
        project: PathBuf,
        argv: Vec<String>,
        cwd: PathBuf,
        #[serde(default)]
        env: Vec<(String, String)>,
        timeout_ms: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ListView {
    /// `global` or a project id.
    pub list: String,
    /// The project's name and folder; none for Global.
    #[serde(default)]
    pub project: Option<String>,
    #[serde(default)]
    pub path: Option<PathBuf>,
    /// A project's switch; none for Global.
    #[serde(default)]
    pub sessions: Option<bool>,
    pub names: Vec<NameView>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct NameView {
    pub name: String,
    /// A project's name that Global has too.
    #[serde(default)]
    pub overrides: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Saved {
    pub name: String,
    pub action: AuditAction,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum Response {
    Lists {
        lists: Vec<ListView>,
        audit: Vec<AuditLine>,
        /// The web devices that have a passkey.
        passkeys: Vec<String>,
    },
    Saved {
        list: String,
        saved: Vec<Saved>,
        unix_ms: u64,
    },
    Value {
        name: String,
        value: Value,
    },
    Challenge {
        challenge: String,
        credential_id: String,
        rp_id: String,
    },
    Code {
        code: String,
        expires_unix_ms: u64,
    },
    Done,
    /// A `Run` started: its folder holds `stdout.log` (stdout and stderr, redacted) and, when
    /// it ends, `result.json` (`RunResult`); `pid` is its supervisor's.
    Started {
        dir: PathBuf,
        pid: u32,
    },
    Error(SecretError),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorKind {
    Invalid,
    NotFound,
    /// A sandboxed peer, or one acting for an agent.
    Refused,
    /// The action needs a passkey check and has none.
    ConfirmRequired,
    /// The assertion did not hold: signature, challenge, origin, flags or counter.
    ConfirmFailed,
    /// The Keychain item exists but cannot be read, or there is no store on this system.
    Unavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretError {
    pub kind: ErrorKind,
    pub message: String,
}

impl SecretError {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }
}

impl std::fmt::Display for SecretError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.message)
    }
}

impl std::error::Error for SecretError {}

/// Send `action` to wsxd.
pub fn request(client: &crate::runtime::Client, action: Action) -> Result<Response, SecretError> {
    match client.call(&crate::runtime::Request::Secret { action }) {
        Ok(crate::runtime::Response::Secret(Response::Error(error))) => Err(error),
        Ok(crate::runtime::Response::Secret(response)) => Ok(response),
        Ok(crate::runtime::Response::Error(error)) => Err(SecretError::new(
            ErrorKind::Unavailable,
            format!(
                "wsxd has no secret store ({}); run `wsx daemon restart`",
                error.message
            ),
        )),
        Ok(other) => Err(SecretError::new(
            ErrorKind::Unavailable,
            format!("unexpected wsxd answer: {other:?}"),
        )),
        Err(error) => Err(SecretError::new(
            ErrorKind::Unavailable,
            format!("wsxd at {}: {error}", client.socket().display()),
        )),
    }
}

/// Every stored name, for a process that must not carry one (a check). Empty when no wsxd
/// runs (no socket, or none listens) or it has no store: sessions end with their wsxd, so no
/// process inherited a value from it. Any other failure (the store still loading behind a Keychain prompt, or
/// unreadable) is an error: the caller may hold values it cannot name.
pub fn stored_names(client: &crate::runtime::Client) -> Result<Vec<String>, SecretError> {
    let action = Action::List { log: false };
    match client.call(&crate::runtime::Request::Secret { action }) {
        Ok(crate::runtime::Response::Secret(Response::Lists { lists, .. })) => Ok(lists
            .into_iter()
            .flat_map(|list| list.names.into_iter().map(|name| name.name))
            .collect()),
        Err(error)
            if matches!(
                error.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            Ok(Vec::new())
        }
        // ^ A wsxd from before the store does not know the request: it gave no value.
        Ok(crate::runtime::Response::Error(error)) if error.code == "invalid_json" => {
            Ok(Vec::new())
        }
        Ok(crate::runtime::Response::Secret(Response::Error(error))) => Err(error),
        Ok(other) => Err(SecretError::new(
            ErrorKind::Unavailable,
            format!("unexpected wsxd answer: {other:?}"),
        )),
        Err(error) => Err(SecretError::new(
            ErrorKind::Unavailable,
            format!("wsxd at {}: {error}", client.socket().display()),
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// No wsxd: no process inherited a value, so a check drops none. A wsxd that cannot be
    /// asked (here a socket path that is no socket) is an error: the check keeps an allow list.
    #[test]
    fn stored_names_are_empty_only_when_no_wsxd_runs() {
        let _tmp_dir = tempfile::tempdir().unwrap();
        let dir = _tmp_dir.path().to_path_buf();
        let missing = crate::runtime::Client::new(dir.join("none.sock"));
        assert_eq!(
            stored_names(&missing).expect("no wsxd"),
            Vec::<String>::new()
        );
        std::fs::write(dir.join("file.sock"), b"").expect("a file");
        let broken = crate::runtime::Client::new(dir.join("file.sock"));
        assert!(stored_names(&broken).is_err());
    }
}
