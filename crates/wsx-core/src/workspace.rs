//! Shared workspace primitives for the unified workstream store and surviving project tools:
//! time, stable project identity, socket folders, bounded reads, locks and text/glob helpers.

use anyhow::{anyhow, bail, Context, Result};
use sha2::{Digest, Sha256};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

/// Environment variable marking an agent command's actor; preserved for owner-action guards.
pub const ACTOR_ENV: &str = "WSX_TASK_ACTOR";

/// Whether this process was launched as an old chat/task agent actor (kept for owner guards).
pub fn acting_as_chat() -> bool {
    std::env::var_os(ACTOR_ENV).is_some_and(|value| !value.is_empty())
}

/// Decode percent escapes in a message link address.
fn decoded(path: &str) -> Option<String> {
    if path.is_empty() || path.contains(char::is_whitespace) {
        return None;
    }
    let (mut bytes, mut at) = (Vec::new(), path.bytes());
    while let Some(byte) = at.next() {
        if byte != b'%' {
            bytes.push(byte);
            continue;
        }
        let hex = [at.next()?, at.next()?];
        bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
    }
    String::from_utf8(bytes).ok()
}
fn linked<T: PartialEq>(text: &str, read: impl Fn(&str) -> Option<T>) -> Vec<T> {
    let mut found: Vec<T> = Vec::new();
    let mut rest = text;
    while let Some(open) = rest.find("](") {
        rest = &rest[open + 2..];
        let Some(end) = rest.find(')') else { break };
        if let Some(item) = read(&rest[..end]) {
            if !found.contains(&item) {
                found.push(item);
            }
        }
        rest = &rest[end + 1..];
    }
    found
}
/// Every decoded `files/<path>` link or image in a message, in order, once each.
pub fn linked_files(text: &str) -> Vec<String> {
    linked(text, |href| decoded(href.strip_prefix("files/")?))
}
/// Every decoded `task/<n>/<path>` link or image in a message, in order, once each.
pub fn linked_task_files(text: &str) -> Vec<(u32, String)> {
    linked(text, |href| {
        let (number, path) = href.strip_prefix("task/")?.split_once('/')?;
        let number = number.parse().ok().filter(|_| !number.starts_with('0'))?;
        Some((number, decoded(path)?))
    })
}

/// Current unix time in milliseconds.
pub fn now_unix_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0)
}

/// `<name-slug>-<8 hex of sha256(path)>`: readable, unique per project path, and stable across
/// the legacy and unified stores.
pub fn project_id(name: &str, path: &Path) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect::<String>()
        .chars()
        .take(40)
        .collect::<String>()
        .trim_matches('-')
        .to_string();
    let digest = Sha256::digest(path.as_os_str().as_encoded_bytes());
    let hash: String = digest[..4].iter().map(|b| format!("{b:02x}")).collect();
    if slug.is_empty() {
        hash
    } else {
        format!("{slug}-{hash}")
    }
}

/// Validate a project id before it names a folder or file.
pub fn validate_project_id(value: &str) -> Result<()> {
    let valid = !value.is_empty()
        && value.len() <= 64
        && !value.starts_with('-')
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if valid {
        Ok(())
    } else {
        bail!("invalid project ID {value:?}: use 1..64 of a-z, 0-9 and -")
    }
}

/// The owner-only folder of host sockets: `<TMPDIR>/wsx-<uid>`, or `/tmp/wsx-<uid>` when
/// `TMPDIR` is too long for a socket name.
pub fn socket_dir() -> PathBuf {
    // SAFETY: geteuid has no preconditions.
    let uid = unsafe { libc::geteuid() };
    let name = format!("wsx-{uid}");
    let base = std::env::temp_dir();
    if base.is_absolute() && base.as_os_str().len() <= 64 {
        base.join(name)
    } else {
        PathBuf::from("/tmp").join(name)
    }
}

/// Create or verify the owner-only folder holding a socket.
pub fn prepare_socket_dir(socket: &Path) -> Result<()> {
    let dir = socket
        .parent()
        .ok_or_else(|| anyhow!("socket {} has no folder", socket.display()))?;
    fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
    fs::set_permissions(dir, fs::Permissions::from_mode(0o700))?;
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

use std::os::unix::fs::MetadataExt;

/// The unified store's root: `$state/workstreams`.
pub fn workstreams_root() -> PathBuf {
    crate::runtime::state_dir().join("workstreams")
}

/// Unified-store runtime state for surviving project tools (deploy/approval records, locks,
/// stopped marker): `workstreams/runtime/`. The legacy `tasks/` folder is migration input only.
pub fn project_runtime_root() -> PathBuf {
    workstreams_root().join("runtime")
}

/// Unified-store data folder for memory and skill records: `workstreams/data/<project-id>/`.
/// This is deliberately under the unified store, never the legacy `tasks/` layout.
pub fn project_data_dir(project_id: &str) -> Result<PathBuf> {
    validate_project_id(project_id)?;
    Ok(workstreams_root().join("data").join(project_id))
}

/// Load one project from the migrated unified store; `None` when it has no state file yet.
pub fn load_workstream(project_id: &str) -> Result<Option<crate::workstream::ProjectState>> {
    let store = crate::workstream::Store::open_existing(crate::runtime::state_dir())?;
    store
        .load(project_id)
        .with_context(|| format!("cannot load project {project_id}"))
}

/// Whether proposal `number` exists in the project's unified store.
pub fn proposal_exists(project_id: &str, number: u32) -> Result<bool> {
    Ok(load_workstream(project_id)?.is_some_and(|state| state.proposal(number as u64).is_some()))
}

/// Whether proposal `number` has landed in the project's unified store.
pub fn proposal_landed(project_id: &str, number: u32) -> Result<bool> {
    Ok(load_workstream(project_id)?.is_some_and(|state| {
        state
            .proposal(number as u64)
            .is_some_and(|proposal| proposal.state == crate::workstream::ProposalState::Landed)
    }))
}

/// A task/proposal number as typed: decimal, optional `t`, at most u32.
pub fn parse_task_number(value: &str) -> Result<u32> {
    let value = value.strip_prefix('t').unwrap_or(value);
    match value.parse::<u32>() {
        Ok(n) if n > 0 && value.bytes().all(|b| b.is_ascii_digit()) => Ok(n),
        _ => bail!("invalid number {value:?}: use a number such as 3 or t3"),
    }
}

/// First line, at most `chars` characters in all.
pub fn clip(text: &str, chars: usize) -> String {
    let line = text.lines().next().unwrap_or_default();
    match line.chars().count() <= chars {
        true => line.to_string(),
        false if chars == 0 => String::new(),
        false => {
            let cut: String = line.chars().take(chars - 1).collect();
            format!("{}…", cut.trim_end())
        }
    }
}

/// First non-empty line, cut to 160 characters.
pub fn first_line(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    match line.chars().count() > 160 {
        true => format!("{}…", line.chars().take(159).collect::<String>()),
        false => line.to_string(),
    }
}

/// The longest line treated as progress when a tool call follows it.
pub const LINE_CHARS: usize = 200;

/// Whether an agent reply says nothing to the owner (`-` or empty text).
pub fn says_nothing(text: &str) -> bool {
    matches!(text.trim(), "" | "-")
}

/// Whether a short single-line text block is progress before a tool call.
pub fn progress_line(text: &str) -> bool {
    let text = text.trim();
    !text.contains('\n')
        && text.chars().count() <= LINE_CHARS
        && !text.contains("> message ")
        && !text.contains("> task ")
        && text != "> main"
}

/// UTC date `YYYY-MM-DD` for unix ms.
pub fn day_of(unix_ms: u64) -> String {
    let days = (unix_ms / 86_400_000) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let of_era = days - era * 146_097;
    let of_year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_day = of_era - (365 * of_year + of_year / 4 - of_year / 100);
    let shifted = (5 * of_day + 2) / 153;
    let day = of_day - (153 * shifted + 2) / 5 + 1;
    let month = if shifted < 10 {
        shifted + 3
    } else {
        shifted - 9
    };
    let year = of_year + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// Whether two paths or globs can meet.
pub fn meet(a: &str, b: &str) -> bool {
    const WILD: [char; 3] = ['*', '?', '['];
    let under = |path: &str, dir: &str| {
        path == dir
            || path
                .strip_prefix(dir)
                .is_some_and(|rest| rest.starts_with('/'))
    };
    let matches = |glob: &str, path: &str| {
        let options = glob::MatchOptions {
            require_literal_separator: true,
            ..Default::default()
        };
        let head = &glob[..glob.find(WILD).unwrap_or(glob.len())];
        glob::Pattern::new(glob).is_ok_and(|pattern| {
            std::iter::successors(Some(path), |path| path.rsplit_once('/').map(|(dir, _)| dir))
                .any(|path| pattern.matches_with(path, options))
        }) || under(head.trim_end_matches('/'), path)
    };
    match (a.contains(WILD), b.contains(WILD)) {
        (false, false) => under(a, b) || under(b, a),
        (true, false) => matches(a, b),
        (false, true) => matches(b, a),
        (true, true) => {
            let (head_a, head_b) = (&a[..a.find(WILD).unwrap()], &b[..b.find(WILD).unwrap()]);
            let (tail_a, tail_b) = (
                &a[a.rfind(WILD).unwrap() + 1..],
                &b[b.rfind(WILD).unwrap() + 1..],
            );
            (head_a.starts_with(head_b) || head_b.starts_with(head_a))
                && (tail_a.ends_with(tail_b) || tail_b.ends_with(tail_a))
        }
    }
}

pub fn is_zero(value: &u64) -> bool {
    *value == 0
}

/// Open a regular file without following links and take an exclusive advisory lock.
pub fn open_locked(path: &Path, options: &mut OpenOptions) -> Result<File> {
    let file = options
        .custom_flags(libc::O_NOFOLLOW)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("cannot open {}", path.display()))?;
    crate::fs_util::flock(file.as_raw_fd(), false)
        .with_context(|| format!("cannot lock {}", path.display()))?;
    Ok(file)
}

/// Read a bounded file, or `None` when it does not exist.
pub fn read_bounded_if_exists(path: &Path, limit: u64) -> Result<Option<Vec<u8>>> {
    match fs::read(path) {
        Ok(bytes) => {
            if bytes.len() as u64 > limit {
                bail!("{} exceeds {limit} bytes", path.display());
            }
            Ok(Some(bytes))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error).with_context(|| format!("cannot read {}", path.display())),
    }
}

/// The last `limit` bytes of `file`, and how many bytes came before them.
pub fn read_tail_bytes(file: &mut File, limit: u64) -> std::io::Result<(Vec<u8>, u64)> {
    use std::io::{Seek, SeekFrom};
    let start = file.metadata()?.len().saturating_sub(limit);
    file.seek(SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    Read::take(&mut *file, limit).read_to_end(&mut bytes)?;
    Ok((bytes, start))
}

/// Atomically replace a private note file.
pub fn write_note(path: &Path, text: &str) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("cannot create {}", parent.display()))?;
    }
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&tmp)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    drop(file);
    fs::rename(&tmp, path).with_context(|| format!("cannot replace {}", path.display()))?;
    Ok(())
}

/// Atomically replace a private store file with explicit bytes, bypassing the retired legacy
/// saved-format rows.
pub fn replace_private_file(path: &Path, bytes: &[u8]) -> Result<()> {
    crate::fs_util::write_atomic(
        path,
        bytes,
        crate::fs_util::AtomicWrite::replace().mode(0o600),
    )
    .with_context(|| format!("cannot write {}", path.display()))
}

/// Keep the read import used by bounded helpers on all targets.
#[allow(dead_code)]
pub(crate) fn read_to_end(mut file: File) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)?;
    Ok(bytes)
}
