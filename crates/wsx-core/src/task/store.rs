//! Files of one task under `$XDG_STATE_HOME/wsx/tasks/<project-id>/<n>/`.
//! ref: docs/tasks.md "Store"

use super::{now_unix_ms, text, LogEntry, LogEvent, MessageKind, TaskRecord, TaskState, WaitOn};
use crate::config::global::is_agent_name;
use crate::model::workspace::OwnerReminderConfig;
use anyhow::{anyhow, bail, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs::{self, DirBuilder, File, OpenOptions};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

const MAX_RECORD_BYTES: u64 = 64 * 1024;
const MAX_LOG_LINE_BYTES: usize = 160 * 1024;
/// Past this size only non-progress events are appended.
const MAX_LOG_BYTES: u64 = 8 * 1024 * 1024;
/// Hard stop, so a stream of steers cannot fill the disk either.
const MAX_LOG_HARD_BYTES: u64 = 16 * 1024 * 1024;
/// `TaskDir::last_event` looks at this much of the log's end before it reads all of it.
const LOG_TAIL_SCAN_BYTES: u64 = 512 * 1024;
const MAX_PROJECT_ID_BYTES: usize = 64;
pub const RECORD_FILE: &str = "task.json";
pub const LOG_FILE: &str = "log.jsonl";
pub const RESULT_FILE: &str = "result.json";
pub const REPORT_FILE: &str = "report.md";
/// The newest look of the round the host has not posted yet (`pictures::Held`).
pub const HELD_LOOK_FILE: &str = "held-look.json";
/// The logical name of a task host's socket; the socket itself is in `socket_dir()`.
const SOCKET_FILE: &str = "host.sock";
const COUNTER_FILE: &str = "next";

pub use crate::runtime::state_dir;

pub(super) fn tasks_root() -> PathBuf {
    state_dir().join("tasks")
}

/// The owner-only folder of host sockets: `<TMPDIR>/wsx-<uid>`, or `/tmp/wsx-<uid>` when
/// `TMPDIR` is too long for a socket name. A host and its callers must share `TMPDIR`.
/// ^ `sun_path` holds 104 bytes on macOS, and a socket in the store passed that with a
/// long `XDG_STATE_HOME` or project name. ref: docs/tasks.md "Store"
pub fn socket_dir() -> PathBuf {
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    let name = format!("wsx-{uid}");
    let base = std::env::temp_dir();
    // ^ Room for "/wsx-<uid>/t-<16 hex>.sock" within 103 bytes.
    if base.is_absolute() && base.as_os_str().len() <= 64 {
        base.join(name)
    } else {
        PathBuf::from("/tmp").join(name)
    }
}

/// A host's socket: `<socket_dir>/<kind>-<16 hex of sha256(logical path)>.sock`. Every
/// process that names the same store path names the same socket, and the path is at most
/// about 90 bytes.
fn socket_for(kind: char, logical: &Path) -> PathBuf {
    let digest = Sha256::digest(logical.as_os_str().as_encoded_bytes());
    let hash: String = digest[..8].iter().map(|b| format!("{b:02x}")).collect();
    socket_dir().join(format!("{kind}-{hash}.sock"))
}

/// Create the socket folder owner-only, or check one that exists: a real folder of this
/// user that no one else can enter. A host calls it before it binds.
pub fn prepare_socket_dir(socket: &Path) -> Result<()> {
    let dir = socket
        .parent()
        .ok_or_else(|| anyhow!("socket {} has no folder", socket.display()))?;
    create_private_dir(dir)?;
    let metadata = fs::symlink_metadata(dir)?;
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    if metadata.uid() != uid || metadata.mode() & 0o077 != 0 {
        bail!(
            "{} must belong to this user and be closed to others (chmod 700)",
            dir.display()
        );
    }
    Ok(())
}

/// `<name-slug>-<8 hex of sha256(path)>`: readable, and unique per project path.
pub fn project_id(name: &str, path: &Path) -> String {
    let slug = id_slug(name);
    let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());
    let hash: String = digest[..4].iter().map(|b| format!("{b:02x}")).collect();
    if slug.is_empty() {
        hash
    } else {
        format!("{slug}-{hash}")
    }
}

/// The name part of a project id: lowercase letters and digits, `-` between, at most 40.
fn id_slug(name: &str) -> String {
    let mut slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    slug.truncate(40);
    slug.trim_matches('-').to_string()
}

pub(super) fn validate_project_id(value: &str) -> Result<()> {
    let valid = !value.is_empty()
        && value.len() <= MAX_PROJECT_ID_BYTES
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if valid {
        Ok(())
    } else {
        bail!("invalid task project ID {value:?}: use 1..{MAX_PROJECT_ID_BYTES} of a-z, 0-9 and -")
    }
}

/// A task number as typed: decimal, 1 or more, at most u32.
pub fn parse_task_number(value: &str) -> Result<u32> {
    let value = value.strip_prefix('t').unwrap_or(value);
    match value.parse::<u32>() {
        Ok(n) if n > 0 && value.bytes().all(|b| b.is_ascii_digit()) => Ok(n),
        _ => bail!("invalid task number {value:?}: use a number such as 3 or t3"),
    }
}

pub(super) fn create_private_dir(path: &Path) -> Result<()> {
    match DirBuilder::new().mode(0o700).create(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => require_real_dir(path),
        Err(error) => Err(error).with_context(|| format!("cannot create {}", path.display())),
    }
}

fn require_real_dir(path: &Path) -> Result<()> {
    let metadata =
        fs::symlink_metadata(path).with_context(|| format!("cannot read {}", path.display()))?;
    if !metadata.file_type().is_dir() {
        bail!("{} is not a directory (a link is refused)", path.display());
    }
    Ok(())
}

pub(crate) fn project_dir(project_id: &str) -> Result<PathBuf> {
    validate_project_id(project_id)?;
    let dir = tasks_root().join(project_id);
    Ok(dir)
}

/// Create `tasks/<project-id>/` and its parents, each owner-only.
pub(super) fn ensure_project_dir(project_id: &str) -> Result<PathBuf> {
    let root = tasks_root();
    if let Some(wsx) = root.parent() {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(wsx)
            .with_context(|| format!("cannot create {}", wsx.display()))?;
    }
    create_private_dir(&root)?;
    let dir = project_dir(project_id)?;
    create_private_dir(&dir)?;
    Ok(dir)
}

pub(crate) fn open_nofollow(path: &Path, options: &mut OpenOptions) -> Result<File> {
    options
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("cannot open {}", path.display()))
}

/// `open_nofollow`, then an exclusive lock that holds until the file closes.
pub(crate) fn open_locked(path: &Path, options: &mut OpenOptions) -> Result<File> {
    let file = open_nofollow(path, options)?;
    crate::fs_util::flock(file.as_raw_fd(), false)
        .with_context(|| format!("cannot lock {}", path.display()))?;
    Ok(file)
}

/// `open_nofollow` for reading; `None` when `path` does not exist (a dangling link counts as
/// missing). Any other failure is an error.
pub(super) fn open_if_exists(path: &Path) -> Result<Option<File>> {
    match open_nofollow(path, OpenOptions::new().read(true)) {
        Ok(file) => Ok(Some(file)),
        Err(error) => {
            // ^ Decide from the open's own error: a second look at the path can see a file
            // that a rename created after the open failed.
            let missing = match error.downcast_ref::<std::io::Error>() {
                Some(io) if io.kind() == std::io::ErrorKind::NotFound => true,
                // O_NOFOLLOW on a link gives ELOOP: only a dangling link counts as missing.
                Some(io) if io.raw_os_error() == Some(libc::ELOOP) => {
                    path.symlink_metadata().is_ok_and(|m| m.is_symlink()) && !path.exists()
                }
                _ => false,
            };
            if missing {
                Ok(None)
            } else {
                Err(error)
            }
        }
    }
}

pub(super) fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>> {
    read_open_bounded(
        open_nofollow(path, OpenOptions::new().read(true))?,
        path,
        limit,
    )
}

/// `read_bounded`, or `None` when `path` does not exist.
pub(crate) fn read_bounded_if_exists(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    open_if_exists(path)?
        .map(|file| read_open_bounded(file, path, limit))
        .transpose()
}

fn read_open_bounded(file: File, path: &Path, limit: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .with_context(|| format!("cannot read {}", path.display()))?;
    if bytes.len() as u64 > limit {
        bail!("{} is larger than {limit} bytes", path.display());
    }
    Ok(bytes)
}

/// With `WSX_TRACE_READ_LOG` set, one stderr line per whole-log read: a scenario counts them
/// to prove a reader does not parse a whole log it does not need.
fn trace_read_log(path: &Path) {
    if std::env::var_os("WSX_TRACE_READ_LOG").is_some() {
        eprintln!("wsx-trace read_log {}", path.display());
    }
}

/// The last `limit` bytes of `file`, and how many bytes came before them. When that count
/// is not 0 the first line of the bytes may be cut (see `after_cut_line`).
pub fn read_tail_bytes(file: &mut File, limit: u64) -> std::io::Result<(Vec<u8>, u64)> {
    let start = file.metadata()?.len().saturating_sub(limit);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    Read::take(&mut *file, limit).read_to_end(&mut bytes)?;
    Ok((bytes, start))
}

/// The bytes of `read_tail_bytes` without the first line when the read started inside the
/// file, since that line may be cut.
fn after_cut_line(bytes: &[u8], skipped: u64) -> &[u8] {
    if skipped == 0 {
        return bytes;
    }
    match bytes.iter().position(|byte| *byte == b'\n') {
        Some(end) => &bytes[end + 1..],
        None => &[],
    }
}

/// The lines of `paths` (oldest file first) from their end, as `parse` reads them, in reading
/// order: the last `first` bytes, then four times as many until `enough` holds for them, the
/// files are read whole or `limit` bytes are read. Each step reads and parses only the bytes
/// before the last step's. Lines `parse` refuses are skipped. The one backward read of the
/// task logs: a view needs a log's end, not all of it (docs/tasks.md "Log window").
fn read_back<T>(
    paths: &[PathBuf],
    first: u64,
    limit: u64,
    parse: impl Fn(&[u8]) -> Option<T>,
    enough: impl Fn(&[T]) -> bool,
) -> Result<Vec<T>> {
    // ^ Newest file first: its handle, where its read part starts, and the start of the line
    // cut there, which the next step completes.
    let mut files: Vec<(&PathBuf, File, u64, Vec<u8>)> = Vec::new();
    for path in paths.iter().rev() {
        if let Some(file) = open_if_exists(path)? {
            let len = file
                .metadata()
                .with_context(|| format!("cannot read {}", path.display()))?
                .len();
            files.push((path, file, len, Vec::new()));
        }
    }
    let (mut entries, mut read, mut want) = (Vec::new(), 0u64, first.min(limit));
    for (path, file, start, cut) in &mut files {
        while *start > 0 {
            if read >= want {
                if read >= limit || enough(&entries) {
                    return Ok(entries);
                }
                want = want.saturating_mul(4).min(limit);
            }
            let from = start.saturating_sub(want - read);
            file.seek(SeekFrom::Start(from))
                .with_context(|| format!("cannot read {}", path.display()))?;
            let mut bytes = Vec::new();
            Read::take(&mut *file, *start - from)
                .read_to_end(&mut bytes)
                .with_context(|| format!("cannot read {}", path.display()))?;
            read += *start - from;
            *start = from;
            bytes.append(cut);
            let whole = match from {
                0 => &bytes[..],
                _ => match bytes.iter().position(|byte| *byte == b'\n') {
                    Some(end) => {
                        *cut = bytes[..end].to_vec();
                        &bytes[end + 1..]
                    }
                    None => {
                        *cut = bytes;
                        continue;
                    }
                },
            };
            let mut older: Vec<T> = whole
                .split(|byte| *byte == b'\n')
                .filter_map(&parse)
                .collect();
            older.append(&mut entries);
            entries = older;
        }
    }
    Ok(entries)
}

pub(super) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    crate::fs_util::write_atomic(
        path,
        bytes,
        crate::fs_util::AtomicWrite::replace().mode(0o600),
    )
    .with_context(|| format!("cannot write {}", path.display()))
}

/// How long a posted key stays on file: the longest window of any caller, an owner reminder's
/// `tasks.ownerReminder.everyHours`.
const POST_KEY_KEEP_SECS: u64 = OwnerReminderConfig::MAX_HOURS * 3600;

/// Run `post` unless a post with the same `key` was kept in the last `window_secs` of this
/// project: false then, and nothing runs. The time of a kept post is saved in
/// `post-keys.json` of the project's folder after `post` succeeded, so a dropped post never
/// renews the window; keys past `POST_KEY_KEEP_SECS` are dropped from the file. A file that cannot be
/// read counts as empty. ref: docs/tasks.md "Routines"
pub fn post_once(
    project_id: &str,
    key: &str,
    now_secs: u64,
    window_secs: u64,
    post: impl FnOnce() -> Result<()>,
) -> Result<bool> {
    let path = ensure_project_dir(project_id)?.join("post-keys.json");
    let mut keys: std::collections::BTreeMap<String, u64> = fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    if keys
        .get(key)
        .is_some_and(|last| now_secs.saturating_sub(*last) < window_secs)
    {
        return Ok(false);
    }
    post()?;
    keys.retain(|_, last| now_secs.saturating_sub(*last) < POST_KEY_KEEP_SECS);
    keys.insert(key.to_string(), now_secs);
    write_atomic(&path, &serde_json::to_vec(&keys)?)?;
    Ok(true)
}

/// Replace a note of the lead's notes folder.
pub fn write_note(path: &Path, text: &str) -> Result<()> {
    write_atomic(path, text.as_bytes())
}

/// `tasks/agents/<account><suffix>`, one account's file (`claude`, `pi-anthropic`), shared by
/// every host on this machine. ref: docs/tasks.md "Agents"
fn account_file(account: &str, suffix: &str) -> Result<PathBuf> {
    if !is_agent_name(account) {
        bail!("no account {account}");
    }
    Ok(tasks_root()
        .join("agents")
        .join(format!("{account}{suffix}")))
}

/// Add a turn's cost to `account`'s spend of the day that starts at `day_ms`, and return that
/// day's total. One file per account holds only the current day. Two hosts writing at once can
/// lose one turn's cost, which a daily budget can bear. ref: docs/tasks.md "Agents"
pub fn add_spend(account: &str, day_ms: u64, micro_usd: u64) -> Result<u64> {
    let path = account_file(account, ".spend.json")?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    let spent = read_bounded_if_exists(&path, 4096)?
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .filter(|record| record["day_ms"].as_u64() == Some(day_ms))
        .and_then(|record| record["micro_usd"].as_u64())
        .unwrap_or(0)
        .saturating_add(micro_usd);
    write_atomic(
        &path,
        serde_json::json!({ "day_ms": day_ms, "micro_usd": spent })
            .to_string()
            .as_bytes(),
    )?;
    Ok(spent)
}

/// The largest `rate_limit_info` kept; a bigger one is not Claude's and is not written.
const RATE_LIMIT_BYTES: u64 = 16 * 1024;
/// A rate limit record this old is stale past every window Claude reports, and is removed.
const RATE_LIMIT_KEEP_MS: u64 = 8 * 24 * 3_600_000;

/// Keep `account`'s newest `rate_limit_info` as the agent sent it, with when it came: one file
/// per account, rewritten. ref: docs/tasks.md "Usage"
pub fn note_rate_limit(account: &str, info: &serde_json::Value, now_ms: u64) -> Result<()> {
    let path = account_file(account, ".rate.json")?;
    let bytes = serde_json::json!({ "unix_ms": now_ms, "info": info }).to_string();
    if !info.is_object() || bytes.len() as u64 > RATE_LIMIT_BYTES {
        bail!("no rate limit info");
    }
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    write_atomic(&path, bytes.as_bytes())
}

/// `account`'s newest rate limit record (`{unix_ms, info}`). One older than 8 days is removed.
pub fn rate_limit(account: &str, now_ms: u64) -> Option<serde_json::Value> {
    let path = account_file(account, ".rate.json").ok()?;
    let bytes = read_bounded_if_exists(&path, RATE_LIMIT_BYTES + 64).ok()??;
    let record = serde_json::from_slice::<serde_json::Value>(&bytes).ok()?;
    if record["unix_ms"].as_u64()? + RATE_LIMIT_KEEP_MS < now_ms {
        let _ = fs::remove_file(&path);
        return None;
    }
    Some(record)
}

/// A backoff that starts within this time after the last limit ended continues its row: a
/// limit with no reset time that keeps coming back becomes one long limit.
/// ref: docs/tasks.md "Agents"
const LIMIT_ROW_GAP_MS: u64 = 15 * 60_000;

/// An account's limit on record: refused since `since_ms`, until `until_ms` (unix ms). A limit
/// the provider reported also names the `window` it came from (Claude's `rateLimitType`, as
/// `five_hour`) and the `model` of the turn it refused, which a probe asks with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountLimit {
    pub since_ms: u64,
    pub until_ms: u64,
    pub window: Option<String>,
    pub model: Option<String>,
}

/// Where a provider reported a limit: its window and the model of the refused turn.
#[derive(Debug, Clone, Copy)]
pub struct LimitSource<'a> {
    pub window: &'a str,
    pub model: &'a str,
}

fn read_limit(account: &str) -> Option<AccountLimit> {
    let bytes = read_bounded_if_exists(&account_file(account, ".json").ok()?, 4096).ok()??;
    let record = serde_json::from_slice::<serde_json::Value>(&bytes).ok()?;
    let until_ms = record["until_ms"].as_u64()?;
    let text = |name: &str| record[name].as_str().map(str::to_string);
    Some(AccountLimit {
        since_ms: record["since_ms"].as_u64().unwrap_or(until_ms),
        until_ms,
        window: text("window"),
        model: text("model"),
    })
}

/// Record that `account` refuses turns until `until_ms`, as of `now_ms`, with where the provider
/// reported it (None for a limit wsx made: a budget, a backoff, a stand-in's retry). A limit that
/// `continues` the last one (a backoff with no reset time, or the same wait again) keeps its
/// start when it follows within the row gap.
pub fn mark_limited(
    account: &str,
    until_ms: u64,
    now_ms: u64,
    continues: bool,
    source: Option<LimitSource>,
) -> Result<()> {
    let path = account_file(account, ".json")?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    let since_ms = continues
        .then(|| read_limit(account))
        .flatten()
        .filter(|last| last.until_ms.saturating_add(LIMIT_ROW_GAP_MS) >= now_ms)
        .map_or(now_ms, |last| last.since_ms.min(now_ms));
    let mut record = serde_json::json!({ "since_ms": since_ms, "until_ms": until_ms });
    if let Some(source) = source {
        record["window"] = source.window.into();
        record["model"] = source.model.into();
    }
    write_atomic(&path, record.to_string().as_bytes())
}

/// `account`'s recorded limit, if it still holds at `now_ms`. An unreadable record counts as
/// none: the agent's own answer decides then.
pub fn account_limit(account: &str, now_ms: u64) -> Option<AccountLimit> {
    read_limit(account).filter(|limit| limit.until_ms > now_ms)
}

/// `account` takes turns again before its recorded reset (the owner used a reset, or the
/// provider lifted it): the record goes, so every waiting host resumes at its next look.
/// ref: docs/tasks.md "Agents"
pub fn clear_limit(account: &str) {
    if let Ok(path) = account_file(account, ".json") {
        let _ = fs::remove_file(path);
    }
}

/// Claim `account`'s next probe at `now_ms`: false while another host probed within
/// `every_ms`, so one host on the machine asks the provider, not each one.
pub fn claim_probe(account: &str, now_ms: u64, every_ms: u64) -> bool {
    let Ok(path) = account_file(account, ".probe.json") else {
        return false;
    };
    let last = read_bounded_if_exists(&path, 4096)
        .ok()
        .flatten()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .and_then(|record| record["unix_ms"].as_u64());
    if last.is_some_and(|last| last.saturating_add(every_ms) > now_ms) {
        return false;
    }
    if let Some(dir) = path.parent() {
        if fs::create_dir_all(dir).is_err() {
            return false;
        }
    }
    write_atomic(
        &path,
        serde_json::json!({ "unix_ms": now_ms })
            .to_string()
            .as_bytes(),
    )
    .is_ok()
}

/// When `account`'s recorded limit ends, if it is still ahead of `now_ms`.
pub fn limited_until(account: &str, now_ms: u64) -> Option<u64> {
    account_limit(account, now_ms).map(|limit| limit.until_ms)
}

/// How long a failed sign-in on record keeps other hosts from trying the account: the owner's
/// new sign-in is checked again after it. ref: docs/tasks.md "Agents"
const SIGN_IN_RETRY_MS: u64 = 5 * 60_000;

/// When a failed sign-in is tried again, for every host (the task hosts and the lead
/// host): `SIGN_IN_RETRY_MS`, or the seconds in `WSX_TEST_SIGN_IN_RETRY_SECS`: for the task scenario
/// only, which would otherwise wait 5 minutes to see the return home.
pub fn sign_in_retry_ms() -> u64 {
    std::env::var("WSX_TEST_SIGN_IN_RETRY_SECS")
        .ok()
        .and_then(|secs| secs.parse::<u64>().ok())
        .map_or(SIGN_IN_RETRY_MS, |secs| secs * 1000)
}

/// A failed sign-in on record (`<account>.auth.json`): one failure, from the first turn it
/// refused to the first that succeeds. ref: docs/tasks.md "Agents"
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
struct SignIn {
    since_ms: u64,
    /// When the hosts try the account again.
    until_ms: u64,
    /// The sign-in is the owner's to fix: no refresh got a turn through.
    refused: bool,
    /// When a refresh outside the boundary last went through.
    refreshed_ms: Option<u64>,
}

impl SignIn {
    /// The refresh that went through within the retry period: another one now would not help.
    fn recent_refresh(&self, now_ms: u64) -> Option<u64> {
        self.refreshed_ms
            .filter(|at| at.saturating_add(sign_in_retry_ms()) > now_ms)
    }
}

fn read_sign_in(account: &str) -> Option<SignIn> {
    let bytes = read_bounded_if_exists(&account_file(account, ".auth.json").ok()?, 4096).ok()??;
    serde_json::from_slice(&bytes).ok()
}

fn write_sign_in(account: &str, record: SignIn) -> Result<()> {
    let path = account_file(account, ".auth.json")?;
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    }
    write_atomic(&path, &serde_json::to_vec(&record)?)
}

/// Record that `account`'s sign-in failed at `now_ms`: every host on this machine skips the
/// account until `sign_in_retry_ms` has passed, with no call to learn it. A failed retry keeps
/// the first failure's `since_ms`. A turn that fails after its wait ended, by a refresh or by
/// the retry time, makes the sign-in the owner's to fix.
pub fn mark_sign_in_failed(account: &str, now_ms: u64) -> Result<()> {
    let old = read_sign_in(account);
    let refreshed_ms = old.and_then(|old| old.recent_refresh(now_ms));
    let retry_failed = old.is_some_and(|old| old.refused || old.until_ms <= now_ms);
    write_sign_in(
        account,
        SignIn {
            since_ms: old.map_or(now_ms, |old| old.since_ms.min(now_ms)),
            until_ms: now_ms + sign_in_retry_ms(),
            refused: refreshed_ms.is_some() || retry_failed,
            refreshed_ms,
        },
    )
}

/// Whether a refresh outside the boundary may help `account`'s failed sign-in now: one is on
/// record, and none went through within the retry period.
pub fn sign_in_refresh_due(account: &str, now_ms: u64) -> bool {
    read_sign_in(account).is_some_and(|record| record.recent_refresh(now_ms).is_none())
}

/// A refresh outside the boundary answered. One that went through ends the wait, and the record
/// stays until a turn succeeds; a failed one leaves the sign-in to the owner. Right after one
/// that went through, no answer changes the record.
pub fn note_sign_in_refresh(account: &str, went_through: bool, now_ms: u64) -> Result<()> {
    let Some(mut record) = read_sign_in(account) else {
        return Ok(());
    };
    if record.recent_refresh(now_ms).is_some() || (!went_through && record.refused) {
        return Ok(());
    }
    if went_through {
        record.refused = false;
        record.until_ms = now_ms;
        record.refreshed_ms = Some(now_ms);
    } else {
        record.refused = true;
        record.until_ms = now_ms + sign_in_retry_ms();
    }
    write_sign_in(account, record)
}

/// When `account`'s failed sign-in began, once it is the owner's to fix: at once, but for
/// Claude's, which a host first tries to refresh itself.
pub fn sign_in_asks_owner(account: &str) -> Option<u64> {
    read_sign_in(account)
        .filter(|record| account != "claude" || record.refused)
        .map(|record| record.since_ms)
}

/// Whose limit and credit a turn runs on: Claude's account, or a Pi provider's
/// (`anthropic/claude-opus-5-5` is `pi-anthropic`). Agents on one account share a limit; a local
/// model through Pi does not share one with a paid provider. ref: docs/tasks.md "Agents"
pub fn account(adapter: &str, model: &str) -> String {
    match model.split_once('/') {
        Some((provider, _)) if adapter != "claude" => format!("{adapter}-{provider}"),
        _ => adapter.to_string(),
    }
}

/// When `account` may be tried again, while its failed sign-in is on record.
pub fn sign_in_failed_until(account: &str, now_ms: u64) -> Option<u64> {
    let until_ms = read_sign_in(account)?.until_ms;
    (until_ms > now_ms).then_some(until_ms)
}

/// A turn on `account` went through: its failed sign-in on record, if any, is over.
pub fn clear_sign_in_failed(account: &str) {
    if let Ok(path) = account_file(account, ".auth.json") {
        let _ = fs::remove_file(path);
    }
}

/// One task's folder. Every path inside it is fixed; no caller-given name reaches the disk.
#[derive(Debug, Clone)]
pub struct TaskDir {
    pub project_id: String,
    pub id: u32,
    pub path: PathBuf,
}

impl TaskDir {
    pub fn open(project_id: &str, id: u32) -> Result<Self> {
        let path = project_dir(project_id)?.join(id.to_string());
        require_real_dir(&path)
            .map_err(|_| anyhow!("task t{id} does not exist in {project_id}"))?;
        Ok(Self {
            project_id: project_id.into(),
            id,
            path,
        })
    }

    /// Take the next number for the project. A number is never reused, also
    /// when the task that took it failed to start and was removed.
    pub fn allocate(project_id: &str) -> Result<Self> {
        let dir = ensure_project_dir(project_id)?;
        let counter_path = dir.join(COUNTER_FILE);
        let mut counter = open_locked(
            &counter_path,
            OpenOptions::new().read(true).write(true).create(true),
        )?;
        let mut text = String::new();
        (&counter).take(32).read_to_string(&mut text)?;
        let mut next = match text.trim() {
            "" => 1,
            value => value
                .parse::<u32>()
                .ok()
                .filter(|n| *n > 0)
                .with_context(|| format!("{} is not a task number", counter_path.display()))?,
        };
        // ^ A folder left by an older counter still wins: mkdir must create a new one.
        loop {
            let path = dir.join(next.to_string());
            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => {
                    let following = next.checked_add(1).context("task numbers are used up")?;
                    counter.set_len(0)?;
                    std::io::Seek::rewind(&mut counter)?;
                    counter.write_all(following.to_string().as_bytes())?;
                    counter.sync_all()?;
                    return Ok(Self {
                        project_id: project_id.into(),
                        id: next,
                        path,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                    next = next.checked_add(1).context("task numbers are used up")?;
                }
                Err(error) => {
                    return Err(error).with_context(|| format!("cannot create {}", path.display()))
                }
            }
        }
    }

    pub fn file(&self, name: &str) -> PathBuf {
        self.path.join(name)
    }

    pub fn read_record(&self) -> Result<TaskRecord> {
        let bytes = read_bounded(&self.file(RECORD_FILE), MAX_RECORD_BYTES)?;
        let record: TaskRecord = crate::saved::tolerant(
            &bytes,
            &self.file(RECORD_FILE),
            &["id", "project_id", "state", "revision"],
        )?;
        if record.id != self.id || record.project_id != self.project_id {
            bail!("{} names another task", self.file(RECORD_FILE).display());
        }
        Ok(record)
    }

    /// A wait on the owner that an older host recorded as the first line of the
    /// worker's summary gets the whole summary again, taken from the newest `result` event. A
    /// reason that is not that first line (a stop, a disk wait) or already whole stays.
    /// Returns whether `record` changed.
    pub fn restore_question(&self, record: &mut TaskRecord) -> bool {
        let Some(waiting) = record
            .waiting
            .as_mut()
            .filter(|waiting| waiting.on == WaitOn::Owner && record.state == TaskState::Waiting)
        else {
            return false;
        };
        let newest = self.last_event(|event| match event {
            LogEvent::Result { summary, .. } => Some(summary.clone()),
            _ => None,
        });
        let Ok(Some(summary)) = newest else {
            return false;
        };
        let whole = text::question(&summary);
        if whole == waiting.reason || waiting.reason != text::first_line(&summary) {
            return false;
        }
        waiting.reason = whole;
        true
    }

    pub fn write_record(&self, record: &TaskRecord) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(record)?;
        if bytes.len() as u64 > MAX_RECORD_BYTES {
            bail!("task record is larger than {MAX_RECORD_BYTES} bytes");
        }
        super::task_saved::RECORD.write(&self.file(RECORD_FILE), &bytes)
    }

    /// Append one event. Returns false when a progress event was dropped
    /// because the log is full.
    pub fn append(&self, event: LogEvent) -> Result<bool> {
        let path = self.file(LOG_FILE);
        let mut file = open_nofollow(&path, OpenOptions::new().append(true).create(true))?;
        let size = file.metadata()?.len();
        if size >= MAX_LOG_HARD_BYTES || (event.is_progress() && size >= MAX_LOG_BYTES) {
            if event.is_progress() {
                return Ok(false);
            }
            bail!("{} is full ({MAX_LOG_HARD_BYTES} bytes)", path.display());
        }
        let mut line = serde_json::to_vec(&LogEntry {
            unix_ms: now_unix_ms(),
            event,
        })?;
        if line.len() > MAX_LOG_LINE_BYTES {
            bail!("log event is larger than {MAX_LOG_LINE_BYTES} bytes");
        }
        line.push(b'\n');
        file.write_all(&line)
            .with_context(|| format!("cannot append to {}", path.display()))?;
        Ok(true)
    }

    pub fn read_log(&self) -> Result<Vec<LogEntry>> {
        let path = self.file(LOG_FILE);
        trace_read_log(&path);
        let Some(file) = open_if_exists(&path)? else {
            return Ok(Vec::new());
        };
        let mut entries = Vec::new();
        for (index, line) in BufReader::new(file.take(MAX_LOG_HARD_BYTES + 1))
            .split(b'\n')
            .enumerate()
        {
            let line = line.with_context(|| format!("cannot read {}", path.display()))?;
            if line.len() > MAX_LOG_LINE_BYTES {
                bail!("{} line {} is too long", path.display(), index + 1);
            }
            if line.is_empty() {
                continue;
            }
            // ^ A line cut by a crash mid-write is the last one; skip it rather than fail.
            match serde_json::from_slice(&line) {
                Ok(entry) => entries.push(entry),
                Err(_) => continue,
            }
        }
        Ok(entries)
    }

    /// The entries in the last `bytes` of the log (`read_back`); a line cut at the start is
    /// skipped.
    pub fn read_log_tail(&self, bytes: u64) -> Result<Vec<LogEntry>> {
        read_back(
            &[self.file(LOG_FILE)],
            bytes,
            bytes,
            |line| serde_json::from_slice(line).ok(),
            |_| true,
        )
    }

    /// The events of the lines `wanted` accepts from byte `from` on, each with the offset after
    /// its line. A last line without `\n` is still being written: it is left for the next read.
    /// ref: docs/tasks.md "Search"
    pub fn read_log_since(
        &self,
        from: u64,
        wanted: impl Fn(&[u8]) -> bool,
    ) -> Result<Vec<(u64, LogEntry)>> {
        let path = self.file(LOG_FILE);
        let Some(mut file) = open_if_exists(&path)? else {
            return Ok(Vec::new());
        };
        if file.metadata()?.len() <= from {
            return Ok(Vec::new());
        }
        file.seek(SeekFrom::Start(from))?;
        let mut reader = BufReader::new(file.take(MAX_LOG_HARD_BYTES));
        let (mut at, mut line, mut found) = (from, Vec::new(), Vec::new());
        loop {
            line.clear();
            let read = reader
                .read_until(b'\n', &mut line)
                .with_context(|| format!("cannot read {}", path.display()))?;
            if read == 0 || line.last() != Some(&b'\n') {
                return Ok(found);
            }
            at += read as u64;
            if line.len() <= MAX_LOG_LINE_BYTES && wanted(&line) {
                if let Ok(entry) = serde_json::from_slice(&line) {
                    found.push((at, entry));
                }
            }
        }
    }

    /// What `pick` makes of the newest event it accepts, scanning the log from its end: the
    /// last `LOG_TAIL_SCAN_BYTES` first, more only when they hold no hit (`read_back`). Gives
    /// the answer of `read_log().iter().rev().find_map(..)` without a full parse per call.
    pub fn last_event<T>(&self, pick: impl Fn(&LogEvent) -> Option<T>) -> Result<Option<T>> {
        self.last_entry(|entry| pick(&entry.event))
    }

    /// `last_event` with the whole entry, for its time.
    pub fn last_entry<T>(&self, pick: impl Fn(&LogEntry) -> Option<T>) -> Result<Option<T>> {
        let newest = |entries: &[LogEntry]| entries.iter().rev().find_map(&pick);
        let entries = read_back(
            &[self.file(LOG_FILE)],
            LOG_TAIL_SCAN_BYTES,
            MAX_LOG_HARD_BYTES + 1,
            |line| serde_json::from_slice(line).ok(),
            |entries| newest(entries).is_some(),
        )?;
        Ok(newest(&entries))
    }

    /// The original prompt, read from the start of the log only.
    pub fn prompt(&self) -> Result<Option<String>> {
        let file = open_nofollow(&self.file(LOG_FILE), OpenOptions::new().read(true))?;
        let reader = BufReader::new(file.take(2 * MAX_LOG_LINE_BYTES as u64));
        for line in reader.split(b'\n').take(2) {
            let entry: LogEntry = match serde_json::from_slice(&line?) {
                Ok(entry) => entry,
                Err(_) => continue,
            };
            if let LogEvent::Message { text, .. } = entry.event {
                return Ok(Some(text));
            }
        }
        Ok(None)
    }

    /// The texts of every `add` in the log, oldest first: what a task that has not started
    /// carries into its first turn, after the prompt.
    pub fn adds(&self) -> Result<Vec<String>> {
        Ok(self
            .read_log()?
            .into_iter()
            .filter_map(|entry| match entry.event {
                LogEvent::Message {
                    mode: MessageKind::Add,
                    text,
                } => Some(text),
                _ => None,
            })
            .collect())
    }

    /// A small file of the task's folder that is not a saved format of its own (a report, a note).
    pub fn write_file(&self, name: &str, bytes: &[u8]) -> Result<()> {
        write_atomic(&self.file(name), bytes)
    }

    /// `result.json`, through its row.
    pub fn write_result(&self, bytes: &[u8]) -> Result<()> {
        super::task_saved::RESULT.write(&self.file(RESULT_FILE), bytes)
    }

    /// `held-look.json`, through its row.
    pub fn write_held_look(&self, bytes: &[u8]) -> Result<()> {
        super::task_saved::HELD_LOOK.write(&self.file(HELD_LOOK_FILE), bytes)
    }

    pub fn read_file(&self, name: &str, limit: u64) -> Result<Option<Vec<u8>>> {
        read_bounded_if_exists(&self.file(name), limit)
    }

    pub fn socket_path(&self) -> PathBuf {
        socket_for('t', &self.file(SOCKET_FILE))
    }

    /// The socket on which the task host runs the worker's `wsx task check-run`.
    pub fn broker_path(&self) -> PathBuf {
        socket_for('w', &self.file("broker.sock"))
    }

    /// The lock of the task's end (`stale::end_task`): one end at a time. With `wait` false,
    /// none when another end holds it.
    pub fn lock_end(&self, wait: bool) -> Result<Option<File>> {
        let path = self.file("end.lock");
        let file = open_nofollow(&path, OpenOptions::new().write(true).create(true))?;
        let locked = crate::fs_util::flock(file.as_raw_fd(), !wait)
            .with_context(|| format!("cannot lock {}", path.display()))?;
        Ok(locked.then_some(file))
    }

    /// Remove the folder of a task that never started.
    pub fn remove(self) -> Result<()> {
        fs::remove_dir_all(&self.path)
            .with_context(|| format!("cannot remove {}", self.path.display()))
    }
}

const DEPLOYS_FILE: &str = "deploys.jsonl";
const DEPLOYS_OLD_FILE: &str = "deploys.1.jsonl";
/// Deploy records are read from the end of the file only.
const MAX_DEPLOYS_READ_BYTES: u64 = 1024 * 1024;
/// The deploy file rolls over to `deploys.1.jsonl` past this size; one old file is kept,
/// and `read_deploys` reads across both.
const MAX_DEPLOYS_BYTES: u64 = 4 * 1024 * 1024;

const DEPLOY_LOCK_FILE: &str = "deploy.lock";
const RUNNING_DEPLOY_FILE: &str = "deploying.json";
const FOLLOW_UP_LOG_FILE: &str = "follow-up.log";
const MAX_FOLLOW_UP_LOG_BYTES: u64 = 4 * 1024 * 1024;

/// The output of what a land starts by itself (a deploy, the close of the task), appended;
/// emptied first once it passes 4 MiB. ref: docs/tasks.md "Deploy and release"
pub fn follow_up_log(project_id: &str) -> Result<File> {
    let path = follow_up_log_path(project_id)?;
    let file = open_nofollow(&path, OpenOptions::new().append(true).create(true))?;
    if file.metadata()?.len() > MAX_FOLLOW_UP_LOG_BYTES {
        file.set_len(0)?;
    }
    Ok(file)
}

pub fn follow_up_log_path(project_id: &str) -> Result<PathBuf> {
    Ok(ensure_project_dir(project_id)?.join(FOLLOW_UP_LOG_FILE))
}

/// Held while a deploy or release of the project runs, so they run one at a time.
pub fn lock_deploys(project_id: &str) -> Result<File> {
    let path = ensure_project_dir(project_id)?.join(DEPLOY_LOCK_FILE);
    open_locked(&path, OpenOptions::new().write(true).create(true))
}

/// Held by a start of the host on `socket` until that host answers, so starts that come at once
/// run one at a time and the later ones find it answering. It lies beside the socket: a caller
/// takes it only when the host does not answer. ref: docs/tasks.md "Chat host"
pub fn lock_start(socket: &Path) -> Result<File> {
    prepare_socket_dir(socket)?;
    open_locked(
        &socket.with_extension("lock"),
        OpenOptions::new().write(true).create(true),
    )
}

/// The project's push lock, waited for: approved pushes of one project run one at a time and
/// each reads origin's tip under it. ref: docs/tasks.md "Push"
pub fn lock_pushes(project_id: &str) -> Result<File> {
    let path = ensure_project_dir(project_id)?.join("push.lock");
    open_locked(&path, OpenOptions::new().write(true).create(true))
}

/// `lock_deploys` without waiting: `None` while another deploy or release runs.
pub fn try_lock_deploys(project_id: &str) -> Result<Option<File>> {
    let path = ensure_project_dir(project_id)?.join(DEPLOY_LOCK_FILE);
    let file = open_nofollow(&path, OpenOptions::new().write(true).create(true))?;
    let locked = crate::fs_util::flock(file.as_raw_fd(), true)
        .with_context(|| format!("cannot lock {}", path.display()))?;
    Ok(locked.then_some(file))
}

/// The deploy lock a detached run was started with, as descriptor `fd`: refused unless `fd`
/// is the project's `deploy.lock` and holds its lock. ref: docs/tasks.md "Deploy and release"
pub fn adopt_deploy_lock(project_id: &str, fd: i32) -> Result<File> {
    let path = project_dir(project_id)?.join(DEPLOY_LOCK_FILE);
    let expected =
        fs::symlink_metadata(&path).with_context(|| format!("cannot read {}", path.display()))?;
    // SAFETY: fstat only writes the zeroed struct it is given.
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(fd, &mut stat) } != 0
        || stat.st_dev as u64 != expected.dev()
        || stat.st_ino as u64 != expected.ino()
    {
        bail!("descriptor {fd} is not {}", path.display());
    }
    // ^ The descriptor that holds the lock locks again at once; another one would wait.
    if !crate::fs_util::flock(fd, true)
        .with_context(|| format!("cannot lock {}", path.display()))?
    {
        bail!(
            "descriptor {fd} does not hold the lock of {}",
            path.display()
        );
    }
    // ^ Not handed on again: a wsxd this run starts would hold the lock after the run ends.
    // SAFETY: fcntl only sets a flag of the open descriptor fstat checked above.
    if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } != 0 {
        bail!("cannot keep descriptor {fd} to this process");
    }
    // SAFETY: `fd` is open (fstat passed) and this process owns it from here on.
    Ok(unsafe { <File as std::os::unix::io::FromRawFd>::from_raw_fd(fd) })
}

/// Record that this process runs a deploy or release of `commit` now, until `end_deploy`.
pub fn begin_deploy(project_id: &str, kind: super::DeployKind, commit: &str) -> Result<()> {
    let pid = std::process::id();
    let running = super::RunningDeploy {
        kind,
        commit: commit.to_string(),
        pid,
        process_started_ms: process_started_ms(pid).context("cannot read this process's start")?,
        since_unix_ms: super::now_unix_ms(),
    };
    let path = ensure_project_dir(project_id)?.join(RUNNING_DEPLOY_FILE);
    write_atomic(&path, &serde_json::to_vec(&running)?)
}

fn process_started_ms(pid: u32) -> Option<u64> {
    let (_, started) = crate::runtime::process_identity(i32::try_from(pid).ok()?).ok()?;
    u64::try_from(started).ok()
}

pub fn end_deploy(project_id: &str) -> Result<()> {
    let path = project_dir(project_id)?.join(RUNNING_DEPLOY_FILE);
    fs::remove_file(&path).with_context(|| format!("cannot remove {}", path.display()))
}

/// The deploy or release that runs now. A record whose process is gone is no run: one that
/// was killed leaves its file behind.
pub fn running_deploy(project_id: &str) -> Option<super::RunningDeploy> {
    let path = project_dir(project_id).ok()?.join(RUNNING_DEPLOY_FILE);
    let bytes = read_bounded_if_exists(&path, 4096).ok()??;
    let running: super::RunningDeploy = serde_json::from_slice(&bytes).ok()?;
    (process_started_ms(running.pid)? == running.process_started_ms).then_some(running)
}

/// Append one deploy or release record to `tasks/<project-id>/deploys.jsonl`.
pub fn append_deploy(project_id: &str, record: &super::DeployRecord) -> Result<()> {
    let dir = ensure_project_dir(project_id)?;
    let path = dir.join(DEPLOYS_FILE);
    if fs::symlink_metadata(&path).is_ok_and(|meta| meta.len() > MAX_DEPLOYS_BYTES) {
        fs::rename(&path, dir.join(DEPLOYS_OLD_FILE))
            .with_context(|| format!("cannot roll over {}", path.display()))?;
    }
    let mut line = serde_json::to_vec(record)?;
    line.push(b'\n');
    open_nofollow(&path, OpenOptions::new().append(true).create(true))?
        .write_all(&line)
        .with_context(|| format!("cannot append to {}", path.display()))
}

/// The project's deploy and release records, oldest first, from the last MiB of the
/// records: the end of the current file, and when that is shorter, the end of the old one.
pub fn read_deploys(project_id: &str) -> Result<Vec<super::DeployRecord>> {
    let dir = project_dir(project_id)?;
    let mut records = Vec::new();
    let mut room = MAX_DEPLOYS_READ_BYTES;
    for name in [DEPLOYS_FILE, DEPLOYS_OLD_FILE] {
        let Some(mut file) = open_if_exists(&dir.join(name))? else {
            continue;
        };
        let (bytes, skipped) = read_tail_bytes(&mut file, room)?;
        let found: Vec<super::DeployRecord> = after_cut_line(&bytes, skipped)
            .split(|byte| *byte == b'\n')
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect();
        records.splice(0..0, found);
        // ^ The old file only fills what the current one left of the MiB.
        room = room.saturating_sub(bytes.len() as u64);
        if skipped > 0 || room == 0 {
            break;
        }
    }
    Ok(records)
}

/// The ids of the projects that have a folder in the store (the same folder also holds the agents',
/// the chats' and the private copies' records; `task_numbers` finds no task in those).
pub(super) fn project_ids() -> Vec<String> {
    let entries = fs::read_dir(tasks_root()).into_iter().flatten().flatten();
    let dirs = entries.filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()));
    dirs.filter_map(|entry| entry.file_name().into_string().ok())
        .collect()
}

/// All task numbers of a project, ascending.
pub fn task_numbers(project_id: &str) -> Result<Vec<u32>> {
    let dir = project_dir(project_id)?;
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(error).with_context(|| format!("cannot list {}", dir.display())),
    };
    let mut numbers: Vec<u32> = entries
        .filter_map(|entry| entry.ok())
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .filter(|n| *n > 0)
        .collect();
    numbers.sort_unstable();
    Ok(numbers)
}

pub(super) const MANAGER_LOG: &str = "log.jsonl";
pub(super) const MANAGER_STATE: &str = "state.json";
const MANAGER_SOCKET: &str = "manager.sock";
/// The lead log rolls over to `log.<n>.jsonl` past this size (n counts up from 1, the oldest);
/// every old file is kept, so a quote reaches a message of any age. ref: docs/tasks.md "Log window"
const MAX_MANAGER_LOG_BYTES: u64 = 8 * 1024 * 1024;
const MAX_MANAGER_STATE_BYTES: u64 = 256 * 1024;

/// What a file of a chat's folder holds (`ChatDir::files`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum ChatFileKind {
    /// `log.jsonl` and its rolled files: `ChatEntry` lines.
    Log,
    /// `state.json`: `ChatState`.
    State,
    /// `chat.json`: the chat's agent, repos and title.
    Config,
    /// `turn.json`: the agent turn's record.
    Turn,
}

impl ChatFileKind {
    /// The most bytes a reader takes of such a file, the one its owner's reader keeps.
    pub(super) fn limit(self) -> u64 {
        match self {
            // ^ A line past the roll size ends the file, so a whole one is a little over it.
            Self::Log => 2 * MAX_MANAGER_LOG_BYTES,
            Self::State | Self::Turn => MAX_MANAGER_STATE_BYTES,
            Self::Config => 4096,
        }
    }
}

/// A chat's folder, `tasks/chats/<name>/` (docs/tasks.md "Chats"). `project_id` is the repo the
/// chat runs in, the first of its `chat.json` `repos`.
#[derive(Debug, Clone)]
pub struct ChatDir {
    pub project_id: String,
    pub path: PathBuf,
    /// The chat's name, its id.
    pub chat: String,
}

pub(super) const CHATS_DIR: &str = "chats";

/// The host's socket and its agent's broker socket of a chat folder.
pub(super) fn sockets_of(folder: &Path) -> (PathBuf, PathBuf) {
    (
        socket_for('m', &folder.join(MANAGER_SOCKET)),
        socket_for('b', &folder.join("broker.sock")),
    )
}
const MAIN_FILE: &str = "home.json";
const REPO_STATE: &str = "repo.json";
const REPO_SOCKET: &str = "repo.sock";

/// `tasks/chats/`, which holds one folder per chat of the machine, open or closed.
pub fn chats_root() -> PathBuf {
    tasks_root().join(CHATS_DIR)
}

/// The name of the repo's main chat, from `tasks/<project-id>/home.json` (the file keeps its old
/// name): the owner's choice (`chats::set_main`), which hears what no open chat owns and what
/// another project's chats and routines address to the repo. ref: docs/tasks.md "Chats"
pub fn main_chat(project_id: &str) -> Option<String> {
    let bytes = read_bounded_if_exists(&project_dir(project_id).ok()?.join(MAIN_FILE), 4096)
        .ok()
        .flatten()?;
    serde_json::from_slice::<serde_json::Value>(&bytes)
        .ok()?
        .get("chat")?
        .as_str()
        .map(str::to_string)
}

/// The socket of the repo's service, `repo-host`.
pub fn repo_socket(project_id: &str) -> Result<PathBuf> {
    Ok(socket_for('r', &project_dir(project_id)?.join(REPO_SOCKET)))
}

/// What the repo service saved, or none before its first start. ref: docs/tasks.md "Chats"
pub fn read_repo_state(project_id: &str) -> Result<Option<super::chat_host::RepoState>> {
    let path = project_dir(project_id)?.join(REPO_STATE);
    match read_bounded_if_exists(&path, MAX_MANAGER_STATE_BYTES)? {
        Some(bytes) => serde_json::from_slice(&bytes)
            .map(Some)
            .with_context(|| format!("cannot parse {}", path.display())),
        None => Ok(None),
    }
}

/// When `repo.json` was last written (unix ms), or 0 before the first start.
pub fn repo_state_saved_ms(project_id: &str) -> u64 {
    project_dir(project_id)
        .ok()
        .and_then(|dir| fs::metadata(dir.join(REPO_STATE)).ok()?.modified().ok())
        .and_then(crate::fs_util::unix_ms)
        .unwrap_or(0)
}

pub fn write_repo_state(project_id: &str, state: &super::chat_host::RepoState) -> Result<()> {
    write_atomic(
        &ensure_project_dir(project_id)?.join(REPO_STATE),
        &serde_json::to_vec_pretty(state)?,
    )
}

pub fn set_main_chat(project_id: &str, chat: &str) -> Result<()> {
    write_atomic(
        &ensure_project_dir(project_id)?.join(MAIN_FILE),
        &serde_json::to_vec(&serde_json::json!({ "chat": chat }))?,
    )
}

const STOPPED_FILE: &str = "stopped.json";

/// The owner stopped the project (`wsx project stop`): while `stopped.json` is there, a chat of it
/// takes a turn only for an owner message, and no agent opens, adds to or lands a task. The
/// owner's next message in any of its chats, or `stop --off`, ends it. ref: docs/tasks.md "Stop all"
pub fn project_stopped(project_id: &str) -> bool {
    project_dir(project_id).is_ok_and(|dir| dir.join(STOPPED_FILE).exists())
}

pub fn set_project_stopped(project_id: &str, stopped: bool) -> Result<()> {
    if stopped {
        let since = serde_json::json!({ "since_ms": super::now_unix_ms() });
        return write_atomic(
            &ensure_project_dir(project_id)?.join(STOPPED_FILE),
            &serde_json::to_vec(&since)?,
        );
    }
    match fs::remove_file(project_dir(project_id)?.join(STOPPED_FILE)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(error).context("cannot end the project's stop")
        }
        _ => Ok(()),
    }
}

/// The repo has no main chat after this.
pub fn clear_main_chat(project_id: &str) -> Result<()> {
    match fs::remove_file(project_dir(project_id)?.join(MAIN_FILE)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(error).context("cannot clear the main chat")
        }
        _ => Ok(()),
    }
}

impl ChatDir {
    /// Open the chat's folder in `project_id`, creating it owner-only when it is missing. A new
    /// folder gets its `chat.json` with that repo.
    pub fn open_as(project_id: &str, chat: &str) -> Result<Self> {
        ensure_project_dir(project_id)?;
        create_private_dir(&chats_root())?;
        let path = chats_root().join(super::chats::checked_name(chat)?);
        create_private_dir(&path)?;
        let dir = Self {
            project_id: project_id.into(),
            path,
            chat: chat.into(),
        };
        super::chats::ensure_file(&dir)?;
        Ok(dir)
    }

    /// The repo's main chat when its folder exists; a reader never creates it.
    pub fn main(project_id: &str) -> Result<Option<Self>> {
        match main_chat(project_id) {
            Some(chat) => Self::existing(&chat),
            None => Ok(None),
        }
    }

    /// The chat's folder when it exists; a reader never creates it. Its repo is the first of
    /// its `chat.json` `repos`.
    pub fn existing(chat: &str) -> Result<Option<Self>> {
        let path = chats_root().join(super::chats::checked_name(chat)?);
        if require_real_dir(&path).is_err() {
            return Ok(None);
        }
        let dir = Self {
            project_id: String::new(),
            path,
            chat: chat.into(),
        };
        Ok(super::chats::repos(&dir)
            .into_iter()
            .next()
            .map(|project_id| Self { project_id, ..dir }))
    }

    /// The chat `chat` of the repo, or its main chat when none is named.
    pub fn existing_in(project_id: &str, chat: Option<&str>) -> Result<Option<Self>> {
        match chat {
            None => Self::main(project_id),
            Some(chat) => Self::existing(chat),
        }
    }

    /// The name the owner reads and the session label's end.
    pub fn name(&self) -> &str {
        &self.chat
    }

    /// Whether this is its repo's main chat.
    pub fn is_main(&self) -> bool {
        main_chat(&self.project_id).as_deref() == Some(self.chat.as_str())
    }

    /// The arguments after the program of this chat's host.
    pub fn host_args(&self) -> Vec<String> {
        ["task", "chat-host", self.chat.as_str()]
            .map(String::from)
            .into()
    }

    /// The chat's name, unless it is the repo's main chat: that is the repo's lead, and
    /// the views name it so.
    pub fn named(&self) -> Option<&str> {
        (!self.is_main()).then_some(self.chat.as_str())
    }

    pub fn socket_path(&self) -> PathBuf {
        sockets_of(&self.path).0
    }

    /// The socket on which the chat host runs the lead agent's `wsx task` commands.
    /// ref: docs/tasks.md "Permissions"
    pub fn broker_path(&self) -> PathBuf {
        sockets_of(&self.path).1
    }

    /// `notes/` of the chat's folder, the chat's notes and decisions; created owner-only.
    pub fn notes(&self) -> Result<PathBuf> {
        let path = self.path.join("notes");
        create_private_dir(&path)?;
        Ok(path)
    }

    pub fn append(&self, event: super::chat_host::ChatEvent) -> Result<()> {
        self.append_all(vec![event])
    }

    /// Held while the log is appended to or rewritten (`chat_migrate`).
    pub(super) fn lock_log(&self) -> Result<File> {
        open_locked(
            &self.path.join("log.lock"),
            OpenOptions::new().write(true).create(true),
        )
    }

    /// Append `events` in one write: the entries of one reply are there together or not at all.
    pub fn append_all(&self, events: Vec<super::chat_host::ChatEvent>) -> Result<()> {
        let _lock = self.lock_log()?;
        let path = self.path.join(MANAGER_LOG);
        if fs::symlink_metadata(&path).is_ok_and(|meta| meta.len() > MAX_MANAGER_LOG_BYTES) {
            let next = self.old_logs().last().map_or(1, |(n, _)| n + 1);
            fs::rename(&path, self.path.join(format!("log.{next}.jsonl")))
                .with_context(|| format!("cannot roll over {}", path.display()))?;
        }
        let unix_ms = now_unix_ms();
        let mut lines = Vec::new();
        for event in events {
            let line = serde_json::to_vec(&super::chat_host::ChatEntry { unix_ms, event })?;
            if line.len() > MAX_LOG_LINE_BYTES {
                bail!("manager log entry is larger than {MAX_LOG_LINE_BYTES} bytes");
            }
            lines.extend(line);
            lines.push(b'\n');
        }
        open_nofollow(&path, OpenOptions::new().append(true).create(true))?
            .write_all(&lines)
            .with_context(|| format!("cannot append to {}", path.display()))
    }

    /// The rolled files `log.<n>.jsonl`, oldest first.
    fn old_logs(&self) -> Vec<(u32, PathBuf)> {
        let mut files: Vec<(u32, PathBuf)> = fs::read_dir(&self.path)
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let n = name
                    .to_str()?
                    .strip_prefix("log.")?
                    .strip_suffix(".jsonl")?;
                Some((n.parse().ok()?, entry.path()))
            })
            .collect();
        files.sort();
        files
    }

    /// The one list of the files of this chat's folder that a reader or a migration may find,
    /// each with what it holds. A migration walks it with a `match` on the kind and no wildcard,
    /// so a new kind of file is a compile error until each migration has said what it does with
    /// it. The logs are in reading order. A file may be missing.
    pub(super) fn files(&self) -> Vec<(PathBuf, ChatFileKind)> {
        let mut files: Vec<_> = self
            .old_logs()
            .into_iter()
            .map(|(_, path)| (path, ChatFileKind::Log))
            .collect();
        files.push((self.path.join(MANAGER_LOG), ChatFileKind::Log));
        files.push((self.state_file(), ChatFileKind::State));
        files.push((
            self.path.join(super::chats::CHAT_FILE),
            ChatFileKind::Config,
        ));
        files.push((self.path.join(super::stall::TURN_FILE), ChatFileKind::Turn));
        files
    }

    /// Every log file, in reading order.
    pub(super) fn all_log_files(&self) -> Vec<PathBuf> {
        self.files()
            .into_iter()
            .filter_map(|(path, kind)| (kind == ChatFileKind::Log).then_some(path))
            .collect()
    }

    /// The newest rolled file and the current one, in reading order: what the whole-log readers
    /// (`read_log`, the usage totals) see. Older files are for `read_around`.
    pub fn log_files(&self) -> [PathBuf; 2] {
        let old = self.old_logs().pop().map(|(_, path)| path);
        [
            old.unwrap_or_else(|| self.path.join("log.1.jsonl")),
            self.path.join(MANAGER_LOG),
        ]
    }

    /// The old log, then the current one; unreadable lines are skipped.
    pub fn read_log(&self) -> Result<Vec<super::chat_host::ChatEntry>> {
        trace_read_log(&self.path);
        let mut entries = Vec::new();
        for path in self.log_files() {
            let Some(bytes) =
                read_bounded_if_exists(&path, MAX_MANAGER_LOG_BYTES + MAX_LOG_LINE_BYTES as u64)?
            else {
                continue;
            };
            entries.extend(
                bytes
                    .split(|byte| *byte == b'\n')
                    .filter_map(super::chat_host::ChatEntry::read),
            );
        }
        super::chat_host::apply_moves(&mut entries);
        Ok(entries)
    }

    /// The newest entries of the old log and the current one, in reading order: the last
    /// `first` bytes, more until `enough` holds for them (`read_back`). A chat needs the end of
    /// a log of up to 16 MiB, not all of it (docs/tasks.md "Log window").
    pub fn read_back(
        &self,
        first: u64,
        enough: impl Fn(&[super::chat_host::ChatEntry]) -> bool,
    ) -> Result<Vec<super::chat_host::ChatEntry>> {
        self.read_back_where(first, |_| true, enough)
    }

    /// `read_back` over every rolled file and the current one, not only the newest two: for a
    /// reader that needs one message of any age and stops once `enough` holds.
    pub fn read_around(
        &self,
        first: u64,
        enough: impl Fn(&[super::chat_host::ChatEntry]) -> bool,
    ) -> Result<Vec<super::chat_host::ChatEntry>> {
        self.read_all_where(first, |_| true, enough)
    }

    /// The log back to every message and reply of `ids`; all of it when one is not there.
    pub fn read_holding(
        &self,
        first: u64,
        ids: &[u64],
    ) -> Result<Vec<super::chat_host::ChatEntry>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        self.read_around(first, |log| {
            let held = |id: &u64| log.iter().any(|entry| entry.id() == Some(*id));
            ids.iter().all(held)
        })
    }

    /// `read_around` of only the lines `keep` accepts as bytes (the media list parses the
    /// few lines that name a file).
    pub fn read_all_where(
        &self,
        first: u64,
        keep: impl Fn(&[u8]) -> bool,
        enough: impl Fn(&[super::chat_host::ChatEntry]) -> bool,
    ) -> Result<Vec<super::chat_host::ChatEntry>> {
        let files = self.all_log_files();
        let mut entries = read_back(
            &files,
            first,
            u64::MAX,
            |line| match keep(line) {
                true => super::chat_host::ChatEntry::read(line),
                false => None,
            },
            enough,
        )?;
        super::chat_host::apply_moves(&mut entries);
        Ok(entries)
    }

    /// `read_back` of only the lines `keep` accepts as bytes: a reader that needs few kinds
    /// of entries parses only those.
    pub(crate) fn read_back_where(
        &self,
        first: u64,
        keep: impl Fn(&[u8]) -> bool,
        enough: impl Fn(&[super::chat_host::ChatEntry]) -> bool,
    ) -> Result<Vec<super::chat_host::ChatEntry>> {
        let mut entries = read_back(
            &self.log_files(),
            first,
            2 * (MAX_MANAGER_LOG_BYTES + MAX_LOG_LINE_BYTES as u64),
            |line| match keep(line) {
                true => super::chat_host::ChatEntry::read(line),
                false => None,
            },
            enough,
        )?;
        super::chat_host::apply_moves(&mut entries);
        Ok(entries)
    }

    /// The entries in the last `bytes` of the log, for a quick look at the latest ones.
    pub fn read_tail(&self, bytes: u64) -> Result<Vec<super::chat_host::ChatEntry>> {
        self.read_back(bytes, |_| true)
    }

    pub fn read_state(&self) -> Result<super::chat_host::ChatState> {
        let Some(bytes) = self.read_state_bytes()? else {
            return Ok(Default::default());
        };
        // ^ Its `next_id` stays strict: a lost one would give an id twice.
        crate::saved::tolerant(&bytes, &self.state_file(), &["next_id"])
    }

    /// `state.json` as written, none before a host's first write; the topics move reads it raw.
    pub(crate) fn read_state_bytes(&self) -> Result<Option<Vec<u8>>> {
        read_bounded_if_exists(&self.state_file(), MAX_MANAGER_STATE_BYTES)
    }

    pub(crate) fn state_file(&self) -> PathBuf {
        self.path.join(MANAGER_STATE)
    }

    pub fn write_state(&self, state: &super::chat_host::ChatState) -> Result<()> {
        super::chat_saved::STATE.write(&self.state_file(), &serde_json::to_vec_pretty(state)?)
    }
}

/// The chat whose folder holds `path`; none for any other file of the store.
pub fn chat_of(path: &Path) -> Option<&str> {
    let dir = path.parent()?;
    let name = dir.file_name()?;
    dir.parent()?
        .file_name()
        .is_some_and(|parent| parent == CHATS_DIR)
        .then(|| name.to_str())
        .flatten()
}

/// A reader of the lead's log (the chat, the search catch-up) reads this much of its end
/// first, more only when its window needs it (`read_back_where`, docs/tasks.md "Log window").
pub(crate) const FIRST_READ_BYTES: u64 = 256 * 1024;
/// Whether `needle` is in `haystack`: the test of a `read_back_where` filter.
pub(crate) fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|at| at == needle)
}

pub(super) const APPROVALS_FILE: &str = "approvals.jsonl";

/// The files a reader follows to see every change to a project's tasks, its chats'
/// conversations and its approvals. Missing ones are left out.
fn watched_files(project_id: &str) -> Result<Vec<PathBuf>> {
    let dir = project_dir(project_id)?;
    let mut files = vec![
        dir.join(APPROVALS_FILE),
        dir.join(MAIN_FILE),
        dir.join(DEPLOYS_FILE),
        dir.join(RUNNING_DEPLOY_FILE),
    ];
    for chat in super::chats::all(project_id) {
        files.extend([
            chat.path.join(MANAGER_LOG),
            chat.path.join(super::chats::CLOSED_FILE),
            chat.path.join(super::chats::CHAT_FILE),
            // ^ A dismissed row changes what Home lists (`chats_home::listed`), a folder where.
            chat.path.join(super::chats_home::DISMISSED_FILE),
            chat.path.join(super::chats_home::FOLDER_FILE),
        ]);
    }
    for id in task_numbers(project_id)? {
        let task = dir.join(id.to_string());
        // ^ The host writes the report after the log line that caused it.
        for name in [RECORD_FILE, LOG_FILE, RESULT_FILE, REPORT_FILE] {
            files.push(task.join(name));
        }
    }
    Ok(files)
}

/// Size and modification time of each file `watched_files` names that exists.
pub type Stamp = std::collections::HashMap<PathBuf, (u64, i64, i64)>;

/// The project's `Stamp`: a change in it means the ledger and the task views may differ.
pub fn stamp(project_id: &str) -> Stamp {
    watched_files(project_id)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|path| {
            let metadata = fs::metadata(&path).ok()?;
            Some((
                path,
                (metadata.len(), metadata.mtime(), metadata.mtime_nsec()),
            ))
        })
        .collect()
}

const MAX_APPROVALS_BYTES: u64 = 4 * 1024 * 1024;

/// Append an approval line under a lock on the file. A `Request` with an empty id gets
/// the next `a<n>`; the line as written is returned.
pub fn append_approval(
    project_id: &str,
    mut line: super::chat_host::ApprovalLine,
) -> Result<super::chat_host::ApprovalLine> {
    use super::chat_host::ApprovalLine;
    let path = ensure_project_dir(project_id)?.join(APPROVALS_FILE);
    let mut file = open_locked(
        &path,
        OpenOptions::new().read(true).append(true).create(true),
    )?;
    let size = file.metadata()?.len();
    if size > MAX_APPROVALS_BYTES {
        bail!("{} is full ({MAX_APPROVALS_BYTES} bytes)", path.display());
    }
    if let ApprovalLine::Request { id, .. } = &mut line {
        if id.is_empty() {
            let mut text = String::new();
            (&file).read_to_string(&mut text)?;
            // ^ After the highest id of any line, also one this wsx cannot parse (an action
            // it no longer has): counting parsed requests reused a decided id, which hid
            // the new request.
            let highest = text
                .lines()
                .filter_map(|line| serde_json::from_str::<serde_json::Value>(line).ok())
                .filter_map(|line| line["id"].as_str()?.strip_prefix('a')?.parse::<u64>().ok())
                .max()
                .unwrap_or(0);
            *id = format!("a{}", highest + 1);
        }
    }
    let mut bytes = serde_json::to_vec(&line)?;
    bytes.push(b'\n');
    file.write_all(&bytes)
        .with_context(|| format!("cannot append to {}", path.display()))?;
    Ok(line)
}

/// Where an approved run keeps what it printed: `runs/<id>.log` beside `approvals.jsonl`.
/// ref: docs/tasks.md "Approved runs"
pub fn run_log(project_id: &str, id: &str) -> Result<PathBuf> {
    let dir = ensure_project_dir(project_id)?.join("runs");
    fs::create_dir_all(&dir)?;
    Ok(dir.join(format!("{id}.log")))
}

pub fn read_approvals(project_id: &str) -> Result<Vec<super::chat_host::ApprovalLine>> {
    let path = project_dir(project_id)?.join(APPROVALS_FILE);
    let Some(bytes) =
        read_bounded_if_exists(&path, MAX_APPROVALS_BYTES + MAX_LOG_LINE_BYTES as u64)?
    else {
        return Ok(Vec::new());
    };
    Ok(bytes
        .split(|byte| *byte == b'\n')
        .filter_map(|line| serde_json::from_slice(line).ok())
        .collect())
}

/// Free space for unprivileged writes on the volume of `path`, in MiB.
/// `WSX_TEST_FREE_MB_FILE` is a test's: the MiB in that file, when it exists, stand for it.
pub fn free_mb(path: &Path) -> Option<u64> {
    let faked = std::env::var_os("WSX_TEST_FREE_MB_FILE")
        .and_then(|file| fs::read_to_string(file).ok())
        .and_then(|mb| mb.trim().parse().ok());
    if faked.is_some() {
        return faked;
    }
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    let mut stats = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `path` is a valid C string and `stats` is written before it is read.
    if unsafe { libc::statvfs(path.as_ptr(), stats.as_mut_ptr()) } != 0 {
        return None;
    }
    // SAFETY: statvfs returned 0, so it filled `stats`.
    let stats = unsafe { stats.assume_init() };
    // ^ `into`: the field types differ between platforms.
    #[allow(clippy::useless_conversion)]
    let (blocks, size): (u64, u64) = (stats.f_bavail.into(), stats.f_frsize.into());
    Some(blocks.saturating_mul(size) / (1024 * 1024))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    /// A test cannot hit the rename window itself: it sits between two syscalls in one
    /// thread. The decision now reads only the open's own error, so these cases cover it.
    #[test]
    fn open_if_exists_decides_from_the_open_error() {
        let _tmp_dir = tempfile::tempdir().unwrap();
        let dir = _tmp_dir.path().to_path_buf();
        let real = dir.join("real");
        fs::write(&real, "x").unwrap();
        symlink(dir.join("gone"), dir.join("dangling")).unwrap();
        symlink(&real, dir.join("live")).unwrap();

        assert!(open_if_exists(&dir.join("missing")).unwrap().is_none());
        assert!(open_if_exists(&dir.join("dangling")).unwrap().is_none());
        assert!(open_if_exists(&dir.join("live")).is_err());
        assert!(open_if_exists(&real).unwrap().is_some());
        assert!(open_if_exists(&real.join("below")).is_err());
    }
}
