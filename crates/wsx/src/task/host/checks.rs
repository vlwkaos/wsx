//! The check run a task host answers a worker with (`wsx project check`, docs/tasks.md "Checks"): the
//! environment a check runs in, its run, the answer and the retry prompts, and the worker's `wsx
//! project run`. Split from `host.rs`, whose loop asks for them.

use super::*;

/// A tree id and the check results that ran on it, by check index.
pub(in crate::task) type StoredChecks = (String, BTreeMap<usize, CheckResult>);
/// The event of a finished `check-run`: the worker's answer, and the results to keep when the
/// tree did not change. `kept` is what the tree already had and what ran.
pub(in crate::task) fn check_run_event(
    picked: &[(usize, String)],
    (tree, stored, to_run): KeptChecks,
    working_copy: &Path,
    results: Vec<CheckResult>,
) -> Event {
    let ran: BTreeMap<usize, CheckResult> = to_run
        .iter()
        .map(|(index, _)| *index)
        .zip(results.iter().cloned())
        .collect();
    let response = check_run_response(picked, &stored, &ran);
    // ^ A tree that changed during the run, a timeout or a full disk is not stored.
    let unchanged =
        tree.filter(|tree| copy::clean_tree(working_copy).ok().flatten().as_ref() == Some(tree));
    let ran = ran
        .into_iter()
        .filter(|(_, check)| {
            check.exit.is_some() && check.exit != Some(TEMPFAIL) && !check.output.contains(NO_SPACE)
        })
        .collect();
    Event::CheckRunDone(results, response, unchanged.map(|tree| (tree, ran)))
}

pub(in crate::task) type KeptChecks = (
    Option<String>,
    BTreeMap<usize, CheckResult>,
    Vec<(usize, String)>,
);

/// What a temporary failure (exit 75) tells the worker: nothing was kept for it.
pub(in crate::task) fn tempfail_note(check: &CheckResult) -> &'static str {
    match check.exit == Some(TEMPFAIL) {
        true => " (a temporary failure, not kept: the next check-run runs it again)",
        false => "",
    }
}

/// The answer to a worker's `check-run`: each picked check and how it ended (the output of a
/// failed one), exit 0 when all passed: from `ran`, or `stored` from an earlier run.
pub(in crate::task) fn check_run_response(
    picked: &[(usize, String)],
    stored: &BTreeMap<usize, CheckResult>,
    ran: &BTreeMap<usize, CheckResult>,
) -> broker::Response {
    let result = |index| ran.get(index).or_else(|| stored.get(index));
    let mut stdout = String::new();
    for (index, _) in picked {
        let Some(check) = result(index) else {
            continue;
        };
        let ended = match (check.timed_out, check.exit) {
            (true, _) => "timed out".to_string(),
            (false, Some(code)) => format!("exit {code}{}", tempfail_note(check)),
            (false, None) => "no exit code".to_string(),
        };
        let note = if ran.contains_key(index) {
            ""
        } else {
            " (stored: it ran on this tree before)"
        };
        stdout.push_str(&format!(
            "check {} `{}`: {ended}{note}\n",
            index + 1,
            check.command
        ));
        if check.exit != Some(0) {
            stdout.push_str(&check.output);
            if !check.output.ends_with('\n') {
                stdout.push('\n');
            }
        }
    }
    let passed = picked
        .iter()
        .all(|(index, _)| result(index).is_some_and(|check| check.exit == Some(0)));
    broker::Response {
        stdout,
        stderr: String::new(),
        code: if passed { 0 } else { 1 },
    }
}

pub(in crate::task) fn queued_response() -> broker::Response {
    broker::Response {
        stdout: format!("queued for the machine's check slot: {CHECK_RUN_QUEUED}"),
        stderr: String::new(),
        code: 0,
    }
}

/// Checks a worker's `check-run` runs without the slot: one plain command that only formats
/// or compiles, so no timing test meets the load of another task's checks.
pub(in crate::task) fn light(command: &str) -> bool {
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
pub(in crate::task) fn clean_env(process: &mut std::process::Command) {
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
pub(in crate::task) const CHECK_ENV: [&str; 19] = [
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
pub(in crate::task) fn kept_env() -> Vec<(String, String)> {
    let dropped = dropped_env().unwrap_or_else(|_| wsx_env());
    std::env::vars()
        .filter(|(name, _)| !dropped.iter().any(|drop| drop == name))
        .collect()
}

/// `WSX_*` but `WSX_HOME`, and every stored secret's name: a check gets no secret, also when
/// this host was started from a session that has the project's values (docs/secrets.md
/// "Who gets a value").
pub(in crate::task) fn dropped_env() -> Result<Vec<String>, String> {
    let mut names = wsx_env();
    let stored =
        wsx_core::secret::stored_names(&wsx_core::runtime::Client::local()).map_err(|error| {
            format!("wsxd cannot name the stored secrets this host may hold: {error}")
        })?;
    names.extend(stored);
    Ok(names)
}

pub(in crate::task) fn wsx_env() -> Vec<String> {
    std::env::vars_os()
        .map(|(name, _)| name.to_string_lossy().into_owned())
        .filter(|name| name.starts_with("WSX_") && name != wsx_core::folders::WSX_HOME_ENV)
        .collect()
}

/// The mark of one check run of `owner` (`process::OWNER_ENV`): `<owner>:check:<pid>-<n>`.
pub(in crate::task) fn run_mark(owner: &str) -> String {
    static RUNS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let run = RUNS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{owner}:check:{}-{run}", std::process::id())
}

/// `env`: `tasks.env`, as the worker's commands have it. Every process of the run carries
/// `mark` (`run_mark`), and what is still running when the shell ends (a test's daemon, a
/// scenario's driver) is stopped then: a check leaves nothing behind.
/// ref: docs/tasks.md "Config", "Close"
pub(in crate::task) fn run_check(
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
pub(in crate::task) fn log_tail(log: &Path) -> std::io::Result<String> {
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
pub(in crate::task) fn output_text(output: &std::process::Output) -> String {
    joined([&output.stdout, &output.stderr].map(|bytes| String::from_utf8_lossy(bytes).into()))
}

/// `parts` with trailing whitespace trimmed, the empty ones left out, one per line.
pub(in crate::task) fn joined(parts: [String; 2]) -> String {
    let parts: Vec<&str> = parts
        .iter()
        .map(|part| part.trim_end())
        .filter(|part| !part.is_empty())
        .collect();
    parts.join("\n")
}

/// The failed checks for the worker: each command, how it ended and the end of its output.
pub(in crate::task) fn check_retry_request(failed: &[&CheckResult], attempt: u32) -> String {
    let mut text = format!(
        "The checks failed after your result (automatic retry {attempt} of {MAX_CHECK_RETRIES}). \
         Fix the cause, commit, and return your result again."
    );
    for check in failed {
        let ended = if check.timed_out {
            "timed out".to_string()
        } else {
            check
                .exit
                .map_or("ended without an exit code".into(), |code| {
                    format!("exit {code}{}", tempfail_note(check))
                })
        };
        let output = check.output.trim_end();
        let mut start = output.len().saturating_sub(CHECK_TAIL_BYTES);
        while !output.is_char_boundary(start) {
            start += 1;
        }
        text.push_str(&format!(
            "\n\n`{}`: {ended}\n```\n{}\n```",
            check.command,
            &output[start..]
        ));
    }
    text
}

/// The first prompt of the conversation after a rotation. The task as asked comes first, then
/// the turn and the messages since, then the notes: the newest instruction wins where they
/// differ. `step` is (index, count, step) and only for a turn that was a step's.
pub(in crate::task) fn rotation_prompt(
    tokens: u64,
    asked: Option<&str>,
    step: Option<(usize, usize, &WorkflowStep)>,
    waiting: &str,
    pending: Vec<String>,
    notes: &str,
) -> String {
    let mut text = vec![format!(
        "You continue a task whose earlier conversation reached {}k tokens of context and \
         was closed. Its working copy and commits are as that conversation left them; see \
         them with git status, git log and git diff. Load the project knowledge you need \
         again (the recall or seek skill when you have it), and read only the parts of \
         files you need.",
        tokens / 1000
    )];
    if let Some(asked) = asked {
        text.push(format!("The task as it was asked:\n{asked}"));
    }
    text.push(
        "What follows came after: where it differs from the task as asked or from the notes, \
         the newest instruction wins."
            .into(),
    );
    if let Some((index, count, step)) = step.filter(|(_, _, step)| !waiting.contains(&step.prompt))
    {
        text.push(format!(
            "You are in step {} of {count}, {}: {}",
            index + 1,
            step.name,
            step.prompt
        ));
    }
    text.push(waiting.to_string());
    text.extend(pending);
    text.push(notes.to_string());
    text.join("\n\n")
}

/// A worker's `wsx project run`: the CLI records the request with this task as the asker
/// (`WORKER_ENV`), in the task's own project. ref: docs/tasks.md "Approved runs"
pub(in crate::task) fn ask_run(
    argv: &[String],
    copy: &Path,
    project: &str,
    task: u32,
) -> broker::Response {
    let names_project = argv[2..]
        .iter()
        .take_while(|word| *word != "--")
        .any(|word| word.starts_with("-p") || word.starts_with("--project"));
    if names_project {
        return broker::refused("a worker asks for a run in its own project only".into());
    }
    let exe = match std::env::current_exe() {
        Ok(exe) => exe,
        Err(error) => return broker::refused(format!("cannot find the wsx binary: {error}")),
    };
    // ^ `-p` goes before the run's own words: after `--` it would be part of the command.
    let output = std::process::Command::new(exe)
        .args(&argv[..2])
        .arg("-p")
        .arg(project)
        .args(&argv[2..])
        .current_dir(copy)
        .env(crate::task::cmd::run::WORKER_ENV, task.to_string())
        .env_remove(wsx_core::task::owner::ACTOR_ENV)
        .env_remove(broker::BROKER_ENV)
        .stdin(std::process::Stdio::null())
        .output();
    match output {
        Ok(output) => broker::Response {
            stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
            code: output.status.code().unwrap_or(1),
        },
        Err(error) => broker::refused(format!("cannot run wsx: {error}")),
    }
}

#[cfg(test)]
mod rotation_tests {
    use super::*;

    fn step() -> WorkflowStep {
        WorkflowStep {
            name: "review".into(),
            prompt: "Run the simplify skill".into(),
        }
    }

    // The studio-app #120 failure: a message after the result rotated and was told it was in the
    // last step, so the worker reviewed work that was never built.
    #[test]
    fn free_turn_names_no_step_and_step_turn_does() {
        let step = step();
        let free = rotation_prompt(
            210_000,
            Some("stop after mockups"),
            None,
            "Build it now",
            vec!["and add tests".into()],
            "NOTES",
        );
        assert!(!free.contains("You are in step"), "{free}");
        let at = |needle: &str| {
            free.find(needle)
                .unwrap_or_else(|| panic!("{needle}: {free}"))
        };
        assert!(at("stop after mockups") < at("Build it now"));
        assert!(at("Build it now") < at("and add tests"));
        assert!(at("and add tests") < at("NOTES"));
        assert!(free.contains("newest instruction wins"));
        let stepped = rotation_prompt(
            210_000,
            None,
            Some((2, 3, &step)),
            "continue",
            vec![],
            "NOTES",
        );
        assert!(stepped.contains("You are in step 3 of 3, review: Run the simplify skill"));
        let started = rotation_prompt(
            1000,
            None,
            Some((2, 3, &step)),
            "Run the simplify skill",
            vec![],
            "N",
        );
        assert!(!started.contains("You are in step"), "{started}");
    }
}
