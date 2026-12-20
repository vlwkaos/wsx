//! Shared check execution helpers for remaining project commands (`wsx project commit`,
//! deploy and routine maintenance).

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;
use wsx_core::git::output_with_timeout_tail;
use wsx_core::task::store;
use wsx_core::task::CheckResult;

pub(super) const CHECK_OUTPUT_BYTES: usize = 8 * 1024;

pub(super) fn light(command: &str) -> bool {
    const LIGHT: [&str; 3] = ["cargo fmt", "cargo build", "cargo check"];
    let plain = !command.contains(['&', '|', ';', '\n', '`', '$', '(', '<', '>']);
    let words: Vec<&str> = command.split_whitespace().take(2).collect();
    plain
        && LIGHT
            .iter()
            .any(|light| light.split(' ').eq(words.iter().copied()))
}

/// A project command's environment: no `WSX_*` variable from the caller, so its tests act as
/// the owner, not as the worker or lead that started it. Checks and deploys share it. `WSX_HOME`
/// stays: it names which wsx this is, not who acts (docs/daemon-discovery.md "Folders").
/// When wsxd cannot name the stored secrets (the store is still loading behind a Keychain
/// prompt, or unreadable), the check gets only `CHECK_ENV` of this host's environment: it may
/// hold values it cannot name.
pub(super) fn clean_env(process: &mut std::process::Command) {
    match dropped_env() {
        Ok(names) => {
            for name in names {
                process.env_remove(name);
            }
        }
        Err(_) => {
            process.env_clear().envs(
                std::env::vars().filter(|(name, _)| {
                    CHECK_ENV.contains(&name.as_str()) || name.starts_with("LC_")
                }),
            );
        }
    }
}

/// What a check keeps of its host's environment when the stored names are unknown.
const CHECK_ENV: [&str; 19] = [
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "SHELL",
    "TMPDIR",
    "TERM",
    "LANG",
    "TZ",
    "SSH_AUTH_SOCK",
    wsx_core::folders::WSX_HOME_ENV,
    "XDG_CONFIG_HOME",
    "XDG_STATE_HOME",
    "XDG_CACHE_HOME",
    "XDG_DATA_HOME",
    "CARGO_HOME",
    "CARGO_TARGET_DIR",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
];

/// This process's environment without what `clean_env` drops, for a command wsxd starts. A
/// deploy gets the project's values anyway, so stored names wsxd cannot list stay.
pub(super) fn kept_env() -> Vec<(String, String)> {
    let dropped = dropped_env().unwrap_or_else(|_| wsx_env());
    std::env::vars()
        .filter(|(name, _)| !dropped.iter().any(|drop| drop == name))
        .collect()
}

/// `WSX_*` but `WSX_HOME`, and every stored secret's name: a check gets no secret, also when
/// this host was started from a session that has the project's values (docs/secrets.md
/// "Who gets a value").
fn dropped_env() -> Result<Vec<String>, String> {
    let mut names = wsx_env();
    let stored =
        wsx_core::secret::stored_names(&wsx_core::runtime::Client::local()).map_err(|error| {
            format!("wsxd cannot name the stored secrets this host may hold: {error}")
        })?;
    names.extend(stored);
    Ok(names)
}

fn wsx_env() -> Vec<String> {
    std::env::vars_os()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .filter(|name| name.starts_with("WSX_") && name != wsx_core::folders::WSX_HOME_ENV)
        .collect()
}

/// The mark of one check run of `owner` (`process::OWNER_ENV`): `<owner>:check:<pid>-<n>`.
pub(super) fn run_mark(owner: &str) -> String {
    static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{owner}:check:{}-{run}", std::process::id())
}

/// `env`: `tasks.env`, as the worker's commands have it. Every process of the run carries
/// `mark` (`run_mark`), and what is still running when the shell ends (a test's daemon, a
/// scenario's driver) is stopped then: a check leaves nothing behind.
/// ref: docs/tasks.md "Config", "Close"
pub(super) fn run_check(
    working_copy: &Path,
    command: &str,
    env: &BTreeMap<String, String>,
    mark: &str,
    timeout: Duration,
    log: &Path,
) -> CheckResult {
    // ^ The shell sends the whole output to `log`, in the order it was written; the result
    // keeps its end, so a check-run's answer stays small however much a check prints.
    let quoted = log.to_string_lossy().replace('\'', "'\\''");
    let mut process = std::process::Command::new("/bin/sh");
    process
        .args(["-c", &format!("exec >'{quoted}' 2>&1\n{command}")])
        .current_dir(working_copy)
        .stdin(std::process::Stdio::null());
    clean_env(&mut process);
    process.envs(env).env(wsx_core::process::OWNER_ENV, mark);
    // ^ The pipes get only what the shell says before its redirection, such as a log it
    // cannot open; then no earlier run's log stands in for this one.
    let _ = std::fs::remove_file(log);
    let started = std::time::Instant::now();
    let (exit, timed_out, said) =
        match output_with_timeout_tail(&mut process, timeout, CHECK_OUTPUT_BYTES) {
            Ok(output) => (output.status.code(), false, output_text(&output)),
            Err(error) => (
                None,
                error.kind() == std::io::ErrorKind::TimedOut,
                error.to_string(),
            ),
        };
    let left = wsx_core::process::owned(&wsx_core::process::scan(), &[], Some(mark));
    wsx_core::process::stop(&left, wsx_core::process::STOP_GRACE);
    CheckResult {
        command: command.into(),
        exit,
        timed_out,
        output: joined([log_tail(log).unwrap_or_default(), said]),
        ms: started.elapsed().as_millis() as u64,
        queued_ms: 0,
        stored: false,
    }
}

/// The last `CHECK_OUTPUT_BYTES` of a check's log: a long output (a test run) ends with its
/// failures and summary. A cut log is named first, so the reader can open the whole of it.
fn log_tail(log: &Path) -> std::io::Result<String> {
    let mut file = std::fs::File::open(log)?;
    let (bytes, cut) = store::read_tail_bytes(&mut file, CHECK_OUTPUT_BYTES as u64)?;
    let text = String::from_utf8_lossy(&bytes).into_owned();
    if cut == 0 {
        return Ok(text);
    }
    Ok(format!(
        "[the first {cut} bytes are cut; the whole output is in {}]\n{text}",
        log.display()
    ))
}

/// A command's output as one text: stdout, then stderr.
pub(super) fn output_text(output: &std::process::Output) -> String {
    joined([&output.stdout, &output.stderr].map(|bytes| String::from_utf8_lossy(bytes).into()))
}

/// `parts` with trailing whitespace trimmed, the empty ones left out, one per line.
fn joined(parts: [String; 2]) -> String {
    let parts: Vec<&str> = parts
        .iter()
        .map(|part| part.trim_end())
        .filter(|part| !part.is_empty())
        .collect();
    parts.join("\n")
}
