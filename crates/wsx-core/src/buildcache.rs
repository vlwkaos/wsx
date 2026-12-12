//! The build cache layer: one `sccache` server for the machine, which wsxd starts and keeps,
//! and the environment that makes every build wsx runs use it. A missing `sccache` leaves the
//! layer off and changes nothing. ref: docs/design/sccache/README.md, docs/tasks.md "Build output"

use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The server's port: wsx's own, so an `sccache` the owner runs by hand is left alone.
pub const PORT: u16 = 4339;
/// What the cache keeps on disk; sccache evicts the least recently used past it.
const CACHE_SIZE: &str = "10G";
const CHECK_EVERY: Duration = Duration::from_secs(20);
const START_TIMEOUT: Duration = Duration::from_secs(30);

static STOPPING: AtomicBool = AtomicBool::new(false);
/// This process started the running server, so it stops it.
static STARTED: AtomicBool = AtomicBool::new(false);
static THREAD: Mutex<Option<JoinHandle<()>>> = Mutex::new(None);

/// What the layer is on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// `sccache` is not installed, or this is not the default wsx home.
    Off(String),
    /// A `RUSTC_WRAPPER` that is not the layer's is set: the owner's choice stands.
    Overridden(String),
    /// The server does not answer on `PORT`.
    Down,
    /// Another program holds `PORT`: a build through `sccache` there would fail.
    Busy,
    Up,
}

impl Status {
    pub fn line(&self) -> String {
        match self {
            Status::Off(why) => format!("Build cache: off ({why})"),
            Status::Overridden(wrapper) => {
                format!("Build cache: off (RUSTC_WRAPPER is {wrapper:?})")
            }
            Status::Down => format!("Build cache: sccache server not answering on port {PORT}"),
            Status::Busy => format!("Build cache: off (port {PORT} is held by another program)"),
            Status::Up => format!("Build cache: sccache on port {PORT}, up to {CACHE_SIZE}"),
        }
    }
}

/// `sccache` on `PATH`, else where cargo and Homebrew put it (wsxd may start with a short PATH).
fn find_sccache() -> Option<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&path).collect();
    if let Some(home) = dirs::home_dir() {
        dirs.push(home.join(".cargo/bin"));
    }
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    dirs.into_iter()
        .map(|dir| dir.join("sccache"))
        .find(|candidate| candidate.is_file())
}

/// `sccache` and its cache folder when the layer applies here. Only the default wsx home has
/// it: a test's or a `scripts/dev.sh` wsxd must not start or stop the machine's server.
fn layer() -> Result<(PathBuf, PathBuf), Status> {
    if crate::folders::root().is_some() {
        return Err(Status::Off("WSX_HOME is set".into()));
    }
    let path = find_sccache().ok_or_else(|| Status::Off("sccache is not installed".into()))?;
    let dir = crate::folders::cache_dir()
        .ok_or_else(|| Status::Off("no cache folder".into()))?
        .join("sccache");
    match std::env::var("RUSTC_WRAPPER") {
        Ok(wrapper) if Path::new(&wrapper) != path => Err(Status::Overridden(wrapper)),
        Err(std::env::VarError::NotUnicode(_)) => Err(Status::Overridden(String::new())),
        _ => Ok((path, dir)),
    }
}

fn client_vars(path: &Path, dir: &Path) -> [(&'static str, String); 5] {
    let path = path.to_string_lossy().into_owned();
    [
        ("RUSTC_WRAPPER", path.clone()),
        ("SCCACHE_SERVER_PORT", PORT.to_string()),
        ("SCCACHE_DIR", dir.to_string_lossy().into_owned()),
        ("CMAKE_C_COMPILER_LAUNCHER", path.clone()),
        ("CMAKE_CXX_COMPILER_LAUNCHER", path),
    ]
}

/// Set the layer's variables on this process, before it starts a thread: every session,
/// task host, check, deploy and agent it starts then builds through the cache. A variable the
/// owner has set stays (`RUSTC_WRAPPER=` set empty turns the layer off).
pub fn export() {
    if let Ok((path, dir)) = layer() {
        // ^ A build through `sccache` fails when another program holds the port, so then the
        // layer stays off. Nothing answering is fine: a client starts the server itself.
        if answers() && !serves(&path, &dir) {
            return;
        }
        for (name, value) in client_vars(&path, &dir) {
            if std::env::var_os(name).is_none() {
                std::env::set_var(name, value);
            }
        }
    }
}

pub fn status() -> Status {
    match layer() {
        Err(status) => status,
        Ok(_) if !answers() => Status::Down,
        Ok((path, dir)) if serves(&path, &dir) => Status::Up,
        Ok(_) => Status::Busy,
    }
}

/// Whatever answers on `PORT` is an `sccache` server.
fn serves(path: &Path, dir: &Path) -> bool {
    server_command(path, dir, "--show-stats")
        .status()
        .is_ok_and(|status| status.success())
}

fn answers() -> bool {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, PORT));
    TcpStream::connect_timeout(&address, Duration::from_millis(500)).is_ok()
}

/// The server's own command: it never exits when idle and keeps one cache folder and size.
fn server_command(path: &Path, dir: &Path, argument: &str) -> Command {
    let mut command = Command::new(path);
    command
        .arg(argument)
        .env("SCCACHE_SERVER_PORT", PORT.to_string())
        .env("SCCACHE_DIR", dir)
        .env("SCCACHE_CACHE_SIZE", CACHE_SIZE)
        .env("SCCACHE_IDLE_TIMEOUT", "0")
        .env_remove(crate::process::OWNER_ENV)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}

/// Start the server when nothing answers: in a session of its own, so no task's process group
/// or leftover sweep reaches it. False when it could not.
fn ensure(path: &Path, dir: &Path) -> bool {
    if answers() {
        return true;
    }
    let _ = std::fs::create_dir_all(dir);
    let mut command = server_command(path, dir, "--start-server");
    // SAFETY: setsid is async-signal-safe and touches no memory of this process.
    unsafe {
        command.pre_exec(|| {
            libc::setsid();
            Ok(())
        });
    }
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let deadline = Instant::now() + START_TIMEOUT;
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                let up = status.success() || answers();
                STARTED.fetch_or(up, Ordering::AcqRel);
                return up;
            }
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(200)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return false;
            }
        }
    }
}

/// Keep the server up while wsxd runs: start it, then look every `CHECK_EVERY` and start it
/// again when it died. Nothing when the layer is off.
pub fn start() {
    let Ok((path, dir)) = layer() else {
        return;
    };
    STOPPING.store(false, Ordering::Release);
    let handle = std::thread::spawn(move || {
        while !STOPPING.load(Ordering::Acquire) {
            ensure(&path, &dir);
            let until = Instant::now() + CHECK_EVERY;
            while Instant::now() < until && !STOPPING.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    });
    *THREAD.lock().unwrap_or_else(|e| e.into_inner()) = Some(handle);
}

/// End the check. `final_stop`: also stop the server this process started, as on a stop; a
/// live handoff leaves it to its successor, which finds it answering.
pub fn stop(final_stop: bool) {
    STOPPING.store(true, Ordering::Release);
    if let Some(handle) = THREAD.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = handle.join();
    }
    if final_stop && STARTED.swap(false, Ordering::AcqRel) {
        if let Ok((path, dir)) = layer() {
            let _ = server_command(&path, &dir, "--stop-server").status();
        }
    }
}
