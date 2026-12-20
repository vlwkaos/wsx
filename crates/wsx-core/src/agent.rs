//! Shared agent-adapter support kept after the legacy task/chat store was retired: adapter
//! launch environment, per-account limits/spend/sign-in records, turn usage and small text
//! formatting helpers used by the unified worker and lead hosts.

use crate::config::global::is_agent_name;
use crate::workspace::{project_runtime_root, read_bounded_if_exists, replace_private_file};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

/// The environment an agent process keeps from wsx's own: the account, the shell basics, and
/// the network and toolchain setup a proxy, CA files or toolchain need.
pub const AGENT_ENV: &[&str] = &[
    "HOME",
    "USER",
    "LOGNAME",
    "PATH",
    "SHELL",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "CLAUDE_CONFIG_DIR",
    "ANTHROPIC_API_KEY",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "NO_PROXY",
    "https_proxy",
    "http_proxy",
    "no_proxy",
    "NODE_EXTRA_CA_CERTS",
    "SSL_CERT_FILE",
    "CARGO_HOME",
    "RUSTUP_HOME",
];

/// Environment variable marking each process of one launched agent tree.
pub const TREE_ENV: &str = "WSX_AGENT_TREE";

fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}

/// What one turn cost, as the adapter reported it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(default)]
pub struct TurnUsage {
    pub duration_ms: u64,
    /// Token counts summed over every model call of the turn.
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_creation_tokens: u64,
    /// This turn's cost: the difference of `session_cost_micro_usd` from the previous turn.
    pub cost_micro_usd: u64,
    /// Claude's `total_cost_usd`: the process's running total, plus the session's earlier
    /// spend when the process resumed it.
    pub session_cost_micro_usd: u64,
    /// The context of the turn's last model call (input, cache read and cache write tokens).
    pub context_tokens: u64,
    /// The model of the turn's last model call.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub model: String,
    /// The adapter that ran the turn (`claude`, `pi`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub adapter: String,
    /// Main-conversation model calls in the turn (distinct `assistant` message ids).
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub calls: u32,
}

/// "45 min", "3 h 10 min", "2 d 4 h".
pub fn span(ms: u64) -> String {
    let minutes = ms / 60_000;
    match minutes {
        0 => "less than a minute".into(),
        1..60 => format!("{minutes} min"),
        60..1440 => format!("{} h {} min", minutes / 60, minutes % 60),
        _ => format!("{} d {} h", minutes / 1440, minutes % 1440 / 60),
    }
}

/// Micro-USD as USD with two decimals.
pub fn usd(micro: u64) -> String {
    format!("${:.2}", micro as f64 / 1_000_000.0)
}

const DAY_MS: u64 = 86_400_000;

/// The start of `now_ms`'s day in this machine's zone; 24 hours back when that cannot be told.
pub fn local_midnight_ms(now_ms: u64) -> u64 {
    let fallback = now_ms.saturating_sub(DAY_MS);
    let Some(mut tm) = i64::try_from(now_ms / 1000)
        .ok()
        .and_then(crate::routine::local::local_tm)
    else {
        return fallback;
    };
    (tm.tm_hour, tm.tm_min, tm.tm_sec) = (0, 0, 0);
    tm.tm_isdst = -1;
    // SAFETY: tm is a valid, filled struct.
    let midnight = unsafe { libc::mktime(&mut tm) };
    u64::try_from(midnight).map_or(fallback, |secs| secs * 1000)
}

fn account_root() -> PathBuf {
    project_runtime_root().join("agents")
}

/// `agents/<account><suffix>`, one account's file shared by every host on this machine.
fn account_file(account: &str, suffix: &str) -> Result<PathBuf> {
    if !is_agent_name(account) {
        bail!("no account {account}");
    }
    Ok(account_root().join(format!("{account}{suffix}")))
}

fn ensure_parent(path: &Path) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("cannot create {}", dir.display()))?;
        let _ = fs::set_permissions(dir, std::os::unix::fs::PermissionsExt::from_mode(0o700));
    }
    Ok(())
}

fn save_private(path: &Path, bytes: &[u8]) -> Result<()> {
    ensure_parent(path)?;
    replace_private_file(path, bytes)
}

/// Add a turn's cost to `account`'s spend of the day that starts at `day_ms`, and return that
/// day's total. One file per account holds only the current day.
pub fn add_spend(account: &str, day_ms: u64, micro_usd: u64) -> Result<u64> {
    let path = account_file(account, ".spend.json")?;
    let spent = read_bounded_if_exists(&path, 4096)?
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
        .filter(|record| record["day_ms"].as_u64() == Some(day_ms))
        .and_then(|record| record["micro_usd"].as_u64())
        .unwrap_or(0)
        .saturating_add(micro_usd);
    save_private(
        &path,
        serde_json::json!({ "day_ms": day_ms, "micro_usd": spent })
            .to_string()
            .as_bytes(),
    )?;
    Ok(spent)
}

const RATE_LIMIT_BYTES: u64 = 16 * 1024;
const RATE_LIMIT_KEEP_MS: u64 = 8 * 24 * 3_600_000;

/// Keep `account`'s newest `rate_limit_info` as the agent sent it.
pub fn note_rate_limit(account: &str, info: &serde_json::Value, now_ms: u64) -> Result<()> {
    let path = account_file(account, ".rate.json")?;
    let bytes = serde_json::json!({ "unix_ms": now_ms, "info": info }).to_string();
    if !info.is_object() || bytes.len() as u64 > RATE_LIMIT_BYTES {
        bail!("no rate limit info");
    }
    save_private(&path, bytes.as_bytes())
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

const LIMIT_ROW_GAP_MS: u64 = 15 * 60_000;

/// An account's limit on record: refused since `since_ms`, until `until_ms` (unix ms).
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

/// Record that `account` refuses turns until `until_ms`, as of `now_ms`.
pub fn mark_limited(
    account: &str,
    until_ms: u64,
    now_ms: u64,
    continues: bool,
    source: Option<LimitSource>,
) -> Result<()> {
    let path = account_file(account, ".json")?;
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
    save_private(&path, record.to_string().as_bytes())
}

/// `account`'s recorded limit, if it still holds at `now_ms`.
pub fn account_limit(account: &str, now_ms: u64) -> Option<AccountLimit> {
    read_limit(account).filter(|limit| limit.until_ms > now_ms)
}

/// `account` takes turns again before its recorded reset: the record goes.
pub fn clear_limit(account: &str) {
    if let Ok(path) = account_file(account, ".json") {
        let _ = fs::remove_file(path);
    }
}

/// Claim `account`'s next probe at `now_ms`: false while another host probed within `every_ms`.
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
    save_private(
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

const SIGN_IN_RETRY_MS: u64 = 5 * 60_000;

/// When a failed sign-in is tried again, for every host.
pub fn sign_in_retry_ms() -> u64 {
    std::env::var("WSX_TEST_SIGN_IN_RETRY_SECS")
        .ok()
        .and_then(|secs| secs.parse::<u64>().ok())
        .map_or(SIGN_IN_RETRY_MS, |secs| secs * 1000)
}

/// A failed sign-in on record (`<account>.auth.json`).
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
#[serde(default)]
struct SignIn {
    since_ms: u64,
    until_ms: u64,
    refused: bool,
    refreshed_ms: Option<u64>,
}

impl SignIn {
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
    save_private(&path, &serde_json::to_vec(&record)?)
}

/// Record that `account`'s sign-in failed at `now_ms`.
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

/// Whether a refresh outside the boundary may help `account`'s failed sign-in now.
pub fn sign_in_refresh_due(account: &str, now_ms: u64) -> bool {
    read_sign_in(account).is_some_and(|record| record.recent_refresh(now_ms).is_none())
}

/// A refresh outside the boundary answered.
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

/// When `account`'s failed sign-in began, once it is the owner's to fix.
pub fn sign_in_asks_owner(account: &str) -> Option<u64> {
    read_sign_in(account)
        .filter(|record| account != "claude" || record.refused)
        .map(|record| record.since_ms)
}

/// Whose limit and credit a turn runs on.
pub fn account(adapter: &str, model: &str) -> String {
    crate::provider::account(adapter, model)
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
