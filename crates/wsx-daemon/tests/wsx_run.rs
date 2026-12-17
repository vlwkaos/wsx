//! The Goose supervisor `wsx-run` against the Rust one (`wsxd __wsx_routine_run`): both read a
//! `RunSpec` on stdin and leave `result.json`, `stdout.log`, `stderr.log` and `pid` in the spec's
//! folder, and must leave the same ones for the same spec. `goose/build.sh` builds `wsx-run` with
//! the compiler pinned in `goose/goose.lock`. ref: docs/design/goose-rewrite.md "Step 1"

use serde_json::{json, Value};
use std::{
    fs,
    io::Write,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::OnceLock,
    thread,
    time::{Duration, Instant},
};

/// Values a project would hold, made up for these runs.
const TOKEN: &str = "ghp_scratchFAKE0123456789abcdef";
const SHORT: &str = "scratch-pw";
const INNER: &str = "scratchFAKE0123";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Who {
    Rust,
    Goose,
}

fn build(program: &str) -> PathBuf {
    let script = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../goose/build.sh");
    let output = Command::new(&script)
        .args([program, "--debug"])
        // ^ The checked build: overflow and narrowing trap too (docs/design/goose-rewrite.md).
        .output()
        .expect("run goose/build.sh");
    assert!(
        output.status.success(),
        "goose/build.sh {program}: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8(output.stdout).unwrap();
    PathBuf::from(text.lines().last().expect("build.sh prints the executable"))
}

fn wsx_run() -> &'static Path {
    static BUILT: OnceLock<PathBuf> = OnceLock::new();
    BUILT.get_or_init(|| build("wsx-run"))
}

fn command(who: Who) -> Command {
    match who {
        Who::Rust => {
            let mut command = Command::new(env!("CARGO_BIN_EXE_wsxd"));
            command.arg("__wsx_routine_run");
            command
        }
        Who::Goose => Command::new(wsx_run()),
    }
}

/// What a run left behind.
struct Left {
    code: Option<i32>,
    stderr: String,
    result: Option<Value>,
    stdout_log: Vec<u8>,
    stderr_log: Vec<u8>,
    pid: String,
}

fn spawn(who: Who, spec: &Value) -> std::process::Child {
    let mut child = command(who)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        // ^ Its own group, as wsxd starts it.
        .process_group(0)
        .spawn()
        .expect("start the supervisor");
    let mut stdin = child.stdin.take().unwrap();
    let bytes = serde_json::to_vec(spec).unwrap();
    // ^ A supervisor that refuses the spec closes stdin early.
    thread::spawn(move || {
        let _ = stdin.write_all(&bytes);
    });
    child
}

fn finish(child: std::process::Child, dir: &Path) -> Left {
    let output = child.wait_with_output().expect("the supervisor ends");
    let read = |name: &str| fs::read(dir.join(name)).unwrap_or_default();
    Left {
        code: output.status.code(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        result: fs::read(dir.join("result.json"))
            .ok()
            .map(|bytes| serde_json::from_slice(&bytes).expect("result.json is JSON")),
        stdout_log: read("stdout.log"),
        stderr_log: read("stderr.log"),
        pid: String::from_utf8_lossy(&read("pid")).into_owned(),
    }
}

fn spec(dir: &Path, argv: &[&str]) -> Value {
    json!({
        "argv": argv, "input": null, "payload": null, "dir": dir, "env": [], "deploy": null,
    })
}

fn sh(dir: &Path, script: &str) -> Value {
    spec(dir, &["/bin/sh", "-c", script])
}

fn dirs() -> (tempfile::TempDir, tempfile::TempDir) {
    // ^ Short paths: the folders are wsx's own run folders in miniature.
    (
        tempfile::tempdir_in("/tmp").unwrap(),
        tempfile::tempdir_in("/tmp").unwrap(),
    )
}

/// Run the spec `make` builds for each folder through both supervisors and require the same
/// files. Returns the Goose run.
fn same(make: impl Fn(&Path) -> Value) -> Left {
    let (rust_dir, goose_dir) = dirs();
    let rust = finish(spawn(Who::Rust, &make(rust_dir.path())), rust_dir.path());
    let goose = finish(spawn(Who::Goose, &make(goose_dir.path())), goose_dir.path());
    assert_eq!(
        rust.code, goose.code,
        "exit of the supervisor: {}",
        goose.stderr
    );
    let result = |left: &Left| {
        let mut result = left.result.clone().expect("a result.json");
        // ^ The second the run ended: the only field that may differ.
        result.as_object_mut().unwrap().remove("finished_epoch");
        result
    };
    assert_eq!(result(&rust), result(&goose), "result.json");
    for (name, rust_bytes, goose_bytes) in [
        ("stdout.log", &rust.stdout_log, &goose.stdout_log),
        ("stderr.log", &rust.stderr_log, &goose.stderr_log),
    ] {
        assert!(
            rust_bytes == goose_bytes,
            "{name} differs: Rust {} bytes, Goose {} bytes",
            rust_bytes.len(),
            goose_bytes.len()
        );
    }
    // ^ `<pid> <start in ms>` written before the command takes its own group.
    for left in [&rust, &goose] {
        let (pid, start) = left.pid.split_once(' ').expect("pid file has two fields");
        assert!(
            pid.parse::<i32>().is_ok() && start.parse::<u64>().is_ok(),
            "{:?}",
            left.pid
        );
    }
    goose
}

fn group_gone(pid: &str) -> bool {
    let pid: i32 = pid.split(' ').next().unwrap().parse().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        // SAFETY: signal 0 only checks that the group exists.
        let alive = unsafe { libc::kill(-pid, 0) } == 0;
        if !alive {
            return true;
        }
        if Instant::now() > deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_plain_run_leaves_the_same_result_logs_and_pid() {
    let left = same(|dir| sh(dir, "echo out; echo err >&2; exit 3"));
    assert_eq!(left.result.unwrap()["exit_code"], 3);
}

#[test]
fn a_prompt_on_stdin_and_the_event_payload_reach_the_command() {
    let left = same(|dir| {
        let mut run = sh(dir, "cat; echo \"[$WSX_EVENT_PAYLOAD]\"");
        run["input"] = json!("the prompt\n");
        run["payload"] = json!("{\"event\":\"pushed\"}");
        run
    });
    assert!(String::from_utf8_lossy(&left.stdout_log).contains("[{\"event\":\"pushed\"}]"));
}

#[test]
fn a_large_prompt_does_not_block_a_command_that_answers_while_it_reads() {
    // ^ The pipe holds 64 KiB: cat's output must be drained while the prompt is written.
    let left = same(|dir| {
        let mut run = sh(dir, "cat");
        run["input"] = json!("0123456789abcdef".repeat(65536));
        run
    });
    assert_eq!(left.stdout_log.len(), 1024 * 1024);
}

#[test]
fn a_command_that_never_reads_its_prompt_is_not_a_failure() {
    let left = same(|dir| {
        let mut run = sh(dir, "echo done");
        run["input"] = json!("x".repeat(512 * 1024));
        run
    });
    assert_eq!(left.result.unwrap()["exit_code"], 0);
}

#[test]
fn a_command_that_cannot_start_is_a_spawn_failure_with_the_same_message() {
    let left = same(|dir| spec(dir, &["/no/such/program", "arg"]));
    let result = left.result.unwrap();
    assert_eq!(result["spawn_failed"], true);
    assert!(result["final_output"]
        .as_str()
        .unwrap()
        .starts_with("/no/such/program: No such file or directory (os error 2)"));
}

#[test]
fn a_command_without_output_falls_back_to_its_stderr_and_trims_white_space() {
    same(|dir| sh(dir, "printf 'only stderr \\n\\n' >&2"));
    // ^ Unicode white space at the end (U+3000, U+00A0) goes too, as Rust's `trim_end` does.
    same(|dir| sh(dir, "printf 'text\\343\\200\\200\\302\\240 \\n'"));
}

#[test]
fn bytes_that_are_not_utf8_become_replacement_characters_as_in_rust() {
    // ^ Truncated, overlong, surrogate, out of range and a lone continuation byte.
    same(|dir| {
        sh(
            dir,
            "printf 'a\\377b\\300\\200c\\355\\240\\200d\\364\\220\\200\\200e\\200f\\342\\202g\\360\\237\\230'",
        )
    });
}

#[test]
fn json_in_the_result_is_escaped_as_rust_does() {
    same(|dir| {
        sh(
            dir,
            "printf 'q\"b\\\\ t\\t n\\n r\\r f\\f e\\033 \\007 end'; echo; echo caf\\\\303\\\\251",
        )
    });
}

#[test]
fn a_run_that_fills_its_output_bound_keeps_the_head_and_the_tail() {
    // ^ About 14.8 MB of numbers: more than the 8 MiB a log may hold.
    let left = same(|dir| sh(dir, "seq -f %.0f 1 2000000; seq -f %.0f 1 300000 >&2"));
    let log = String::from_utf8_lossy(&left.stdout_log).into_owned();
    assert!(log.starts_with("1\n2\n"));
    assert!(log.contains("[wsx: middle output cut]"));
    assert!(log.ends_with("1999999\n2000000\n"));
    assert!(left.stdout_log.len() <= 8 * 1024 * 1024);
}

fn with_secrets(mut run: Value) -> Value {
    run["env"] = json!([
        ["GITHUB_TOKEN", TOKEN],
        ["DB_PASSWORD", SHORT],
        ["INNER", INNER],
        ["TOO_SHORT", "short"],
    ]);
    run
}

#[test]
fn a_secret_in_the_output_is_redacted_in_both_logs_and_the_result() {
    let left = same(|dir| {
        with_secrets(sh(
            dir,
            "echo \"token $GITHUB_TOKEN and $DB_PASSWORD and $INNER and $TOO_SHORT\"; \
             echo \"err $GITHUB_TOKEN\" >&2",
        ))
    });
    let seen = String::from_utf8_lossy(&left.stdout_log).into_owned();
    assert!(seen.contains("\u{2039}GITHUB_TOKEN\u{203a}"), "{seen}");
    assert!(
        seen.contains("short"),
        "a value under 8 bytes is not a secret"
    );
    for value in [TOKEN, SHORT, INNER] {
        for text in [
            seen.clone(),
            String::from_utf8_lossy(&left.stderr_log).into_owned(),
            left.result.as_ref().unwrap().to_string(),
        ] {
            assert!(!text.contains(value), "{value} leaked: {text}");
        }
    }
}

#[test]
fn a_secret_split_across_two_reads_is_still_found() {
    let left = same(|dir| {
        with_secrets(sh(
            dir,
            "printf 'a ghp_scratch'; sleep 0.4; printf 'FAKE0123456789abcdef z\\n'; \
             printf 'scratch-' >&2; sleep 0.4; printf 'pw!\\n' >&2",
        ))
    });
    for log in [&left.stdout_log, &left.stderr_log] {
        let text = String::from_utf8_lossy(log);
        assert!(
            !text.contains("FAKE0123") && !text.contains("scratch-pw"),
            "{text}"
        );
    }
}

#[test]
fn a_secret_across_the_cut_of_a_long_output_is_not_left_in_part() {
    // ^ Redaction runs before the cut (docs/secrets.md "Redaction").
    let left = same(|dir| {
        with_secrets(sh(
            dir,
            "seq -f %.0f 1 1500000; echo \"$GITHUB_TOKEN\"; seq -f %.0f 1 30000; echo \"$GITHUB_TOKEN\"",
        ))
    });
    let text = String::from_utf8_lossy(&left.stdout_log).into_owned();
    assert!(!text.contains("FAKE0123"));
}

#[test]
fn a_command_ended_by_a_signal_has_no_exit_code() {
    let left = same(|dir| sh(dir, "echo begun; kill -9 $$"));
    assert_eq!(left.result.unwrap()["exit_code"], Value::Null);
}

#[test]
fn nothing_the_command_started_is_left_after_the_run() {
    let left = same(|dir| sh(dir, "sleep 60 & sleep 61 & echo started"));
    assert!(
        group_gone(&left.pid),
        "a process of the run's group is left"
    );
}

#[test]
fn a_cancel_by_the_pid_file_ends_the_group_and_the_run_still_writes_its_result() {
    // ^ What the scheduler's `cancel` does: SIGTERM the group `pid` names.
    for who in [Who::Rust, Who::Goose] {
        let dir = tempfile::tempdir_in("/tmp").unwrap();
        let child = spawn(
            who,
            &sh(dir.path(), "sleep 60 & sleep 61; echo unreachable"),
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        let pid = loop {
            let text = fs::read_to_string(dir.path().join("pid")).unwrap_or_default();
            if text.contains(' ') && text.split(' ').nth(1).is_some_and(|s| !s.is_empty()) {
                break text;
            }
            assert!(Instant::now() < deadline, "{who:?}: no pid file");
            thread::sleep(Duration::from_millis(20));
        };
        let group: i32 = pid.split(' ').next().unwrap().parse().unwrap();
        // ^ Let the command start its two children.
        thread::sleep(Duration::from_millis(300));
        wsx_core::process::terminate_group(group, Duration::from_secs(2));
        let left = finish(child, dir.path());
        let result = left.result.unwrap_or_else(|| panic!("{who:?}: no result"));
        assert_eq!(result["exit_code"], Value::Null, "{who:?}");
        assert_eq!(result["spawn_failed"], false, "{who:?}");
        assert!(group_gone(&pid), "{who:?}: the group is left");
    }
}

fn deploy(mut run: Value, cwd: &Path, timeout_ms: u64) -> Value {
    run["deploy"] = json!({
        "cwd": cwd,
        "env": [["PATH", "/usr/bin:/bin"], ["FROM_CALLER", "1"]],
        "timeout_ms": timeout_ms,
    });
    run
}

#[test]
fn a_deploy_has_its_own_folder_and_environment_and_one_ordered_stream() {
    let work = tempfile::tempdir_in("/tmp").unwrap();
    let cwd = work.path().canonicalize().unwrap();
    let left = same(|dir| {
        deploy(
            with_secrets(sh(
                dir,
                "pwd; echo a; echo b >&2; echo c; echo \"$FROM_CALLER $HOME-$GITHUB_TOKEN\"; env | sort | cut -d= -f1",
            )),
            &cwd,
            30_000,
        )
    });
    let log = String::from_utf8_lossy(&left.stdout_log).into_owned();
    assert!(
        log.contains(&format!("{}\na\nb\nc\n", cwd.display())),
        "{log}"
    );
    assert!(
        left.stderr_log.is_empty(),
        "a deploy's stderr is in stdout.log"
    );
    assert!(!log.contains("FAKE0123"));
}

#[test]
fn a_deploy_past_its_time_has_its_group_ended() {
    let work = tempfile::tempdir_in("/tmp").unwrap();
    let cwd = work.path().canonicalize().unwrap();
    let left = same(|dir| deploy(sh(dir, "echo begun; sleep 60 & sleep 61"), &cwd, 500));
    let result = left.result.unwrap();
    assert_eq!(result["timed_out"], true);
    assert_eq!(result["exit_code"], Value::Null);
    assert!(group_gone(&left.pid));
}

#[test]
fn a_spec_over_4_mib_or_without_a_command_ends_both_with_no_result() {
    for make in [
        (|dir: &Path| sh(dir, &"x".repeat(5 * 1024 * 1024))) as fn(&Path) -> Value,
        |dir: &Path| spec(dir, &[]),
    ] {
        let (rust_dir, goose_dir) = dirs();
        let rust = finish(spawn(Who::Rust, &make(rust_dir.path())), rust_dir.path());
        let goose = finish(spawn(Who::Goose, &make(goose_dir.path())), goose_dir.path());
        assert!(rust.result.is_none() && goose.result.is_none());
        assert_ne!(rust.code, Some(0));
        assert_ne!(goose.code, Some(0), "{}", goose.stderr);
    }
}

#[test]
fn a_trap_aborts_the_supervisor_with_a_message() {
    // ^ `goose/tests/trap.goose` indexes past a table: a bounds trap, which the checked (`--debug`)
    // build reports on stderr. That wsxd records such a run as `interrupted` is proved in
    // routine_wsxd_lifecycle.rs.
    let mut child = Command::new(build("trap"))
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"{}").unwrap();
    let output = child.wait_with_output().unwrap();
    assert_ne!(output.status.code(), Some(0));
    let message = String::from_utf8_lossy(&output.stderr);
    assert!(message.contains("goose runtime error"), "{message}");
}
