//! One bounded process runner and one process-group stop for every crate.
//! `run_bounded` runs a command in its own process group, reads its output without letting
//! it grow past a bound, and on a timeout stops the whole group and keeps what was read.
//! `terminate_group` is the one stop: the git runner, panels, the web server's shell lines
//! and compact copies, the terminal, routines, previews and review providers all use it.
//! `scan`, `owned` and `stop` are the stop by executable path or owner mark, for the processes
//! that left every group; `stale` (a task's end) and a check run's end are their callers.
//! `spawn_detached` starts a wsxd: its own session, its own macOS TCC responsible process.

use std::{
    ffi::{CString, OsStr},
    io::{self, Read},
    os::unix::{ffi::OsStrExt, process::CommandExt, process::ExitStatusExt},
    path::{Path, PathBuf},
    process::{Command, ExitStatus, Stdio},
    sync::{mpsc, Arc, Mutex},
    time::{Duration, Instant},
};

/// ^ Once the process has ended, its output streams get this long to close. A process that
/// left the group (a daemon a test run started) can hold them open for hours; then the output
/// read so far is the result, and the reader thread ends with that process.
const STREAM_GRACE: Duration = Duration::from_secs(2);
/// How long `terminate_group` waits after SIGKILL for the group to be gone.
const KILL_WAIT: Duration = Duration::from_secs(2);
/// How long a stop of an agent, a tool tree or a process outside any copy waits after SIGTERM.
pub const STOP_GRACE: Duration = Duration::from_secs(5);

/// A process `spawn_detached` started: the few `std::process::Child` calls its owners use.
pub struct Detached {
    pid: libc::pid_t,
    status: Option<ExitStatus>,
}

impl Detached {
    pub fn id(&self) -> u32 {
        self.pid as u32
    }

    pub fn try_wait(&mut self) -> io::Result<Option<ExitStatus>> {
        self.reap(libc::WNOHANG)
    }

    pub fn wait(&mut self) -> io::Result<ExitStatus> {
        Ok(self.reap(0)?.expect("a blocking wait returns a status"))
    }

    pub fn kill(&mut self) -> io::Result<()> {
        if self.status.is_some() || unsafe { libc::kill(self.pid, libc::SIGKILL) } == 0 {
            return Ok(());
        }
        Err(io::Error::last_os_error())
    }

    fn reap(&mut self, flags: libc::c_int) -> io::Result<Option<ExitStatus>> {
        if self.status.is_some() {
            return Ok(self.status);
        }
        loop {
            let mut raw = 0;
            match unsafe { libc::waitpid(self.pid, &mut raw, flags) } {
                0 => return Ok(None),
                -1 if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted => {}
                -1 => return Err(io::Error::last_os_error()),
                _ => {
                    self.status = Some(ExitStatus::from_raw(raw));
                    return Ok(self.status);
                }
            }
        }
    }
}

#[cfg(target_os = "macos")]
const POSIX_SPAWN_SETSID: libc::c_short = 0x0400;
#[cfg(not(target_os = "macos"))]
use libc::POSIX_SPAWN_SETSID;

#[cfg(target_os = "macos")]
extern "C" {
    // libsystem: the call Terminal and other launchers use. Without it a process stays charged
    // to the process that started it for macOS privacy grants (TCC), so a wsxd that an SSH login
    // started kept that login as its responsible process, and every agent under it lost the
    // removable-volume and other file grants of its owner.
    fn responsibility_spawnattrs_setdisclaim(
        attr: *mut libc::posix_spawnattr_t,
        disclaim: libc::c_int,
    ) -> libc::c_int;
}

fn spawn_error(code: libc::c_int) -> io::Result<()> {
    match code {
        0 => Ok(()),
        code => Err(io::Error::from_raw_os_error(code)),
    }
}

/// Starts `program` (looked up on `PATH`) as the daemon the caller leaves running: its own
/// session, SIGHUP blocked until it installs its own policy (crates/wsx-daemon `server.rs`),
/// SIGPIPE back at its default, stdin and stdout on /dev/null, stderr on /dev/null or the
/// caller's, and its own macOS responsible process (see `responsibility_spawnattrs_setdisclaim`).
/// Std `Command` cannot set that attribute, so this is `posix_spawn`.
pub fn spawn_detached(
    program: &Path,
    args: &[&OsStr],
    env_remove: &[&str],
    inherit_stderr: bool,
) -> io::Result<Detached> {
    let cstring = |value: &[u8]| {
        CString::new(value).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))
    };
    let argv = std::iter::once(program.as_os_str())
        .chain(args.iter().copied())
        .map(|arg| cstring(arg.as_bytes()))
        .collect::<io::Result<Vec<_>>>()?;
    let envp = std::env::vars_os()
        .filter(|(key, _)| !env_remove.iter().any(|name| OsStr::new(name) == key))
        .map(|(key, value)| {
            let mut pair = key.as_bytes().to_vec();
            pair.push(b'=');
            pair.extend_from_slice(value.as_bytes());
            cstring(&pair)
        })
        .collect::<io::Result<Vec<_>>>()?;
    let pointers = |values: &[CString]| {
        values
            .iter()
            .map(|value| value.as_ptr())
            .chain(std::iter::once(std::ptr::null()))
            .collect::<Vec<_>>()
    };
    let (argv_ptrs, envp_ptrs) = (pointers(&argv), pointers(&envp));
    let program = cstring(program.as_os_str().as_bytes())?;
    let null = c"/dev/null";

    // SAFETY: every posix_spawn object is initialized before use and destroyed on every path;
    // the argument and environment arrays outlive the call.
    unsafe {
        let mut mask = std::mem::zeroed::<libc::sigset_t>();
        libc::pthread_sigmask(libc::SIG_BLOCK, std::ptr::null(), &mut mask);
        libc::sigaddset(&mut mask, libc::SIGHUP);
        let mut default = std::mem::zeroed::<libc::sigset_t>();
        libc::sigemptyset(&mut default);
        libc::sigaddset(&mut default, libc::SIGPIPE);

        let mut attr = std::mem::zeroed::<libc::posix_spawnattr_t>();
        spawn_error(libc::posix_spawnattr_init(&mut attr))?;
        let mut actions = std::mem::zeroed::<libc::posix_spawn_file_actions_t>();
        if let Err(error) = spawn_error(libc::posix_spawn_file_actions_init(&mut actions)) {
            libc::posix_spawnattr_destroy(&mut attr);
            return Err(error);
        }
        let mut pid = 0;
        let result = (|| {
            spawn_error(libc::posix_spawnattr_setflags(
                &mut attr,
                POSIX_SPAWN_SETSID
                    | libc::POSIX_SPAWN_SETSIGMASK as libc::c_short
                    | libc::POSIX_SPAWN_SETSIGDEF as libc::c_short,
            ))?;
            spawn_error(libc::posix_spawnattr_setsigmask(&mut attr, &mask))?;
            spawn_error(libc::posix_spawnattr_setsigdefault(&mut attr, &default))?;
            #[cfg(target_os = "macos")]
            spawn_error(responsibility_spawnattrs_setdisclaim(&mut attr, 1))?;
            for (fd, flags) in [
                (0, libc::O_RDONLY),
                (1, libc::O_WRONLY),
                (2, libc::O_WRONLY),
            ] {
                if fd != 2 || !inherit_stderr {
                    spawn_error(libc::posix_spawn_file_actions_addopen(
                        &mut actions,
                        fd,
                        null.as_ptr(),
                        flags,
                        0,
                    ))?;
                }
            }
            spawn_error(libc::posix_spawnp(
                &mut pid,
                program.as_ptr(),
                &actions,
                &attr,
                argv_ptrs.as_ptr().cast(),
                envp_ptrs.as_ptr().cast(),
            ))
        })();
        libc::posix_spawn_file_actions_destroy(&mut actions);
        libc::posix_spawnattr_destroy(&mut attr);
        result?;
        Ok(Detached { pid, status: None })
    }
}

/// What a stream may hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bound {
    Unlimited,
    /// More than this many bytes is an error, and the pipe closes.
    Limit(usize),
    /// Read everything; keep the last this many bytes.
    Tail(usize),
}

/// Where the standard error goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stderr {
    /// Its own pipe, read with this bound.
    Own(Bound),
    /// Into the standard output's pipe, in order.
    Merge,
    Null,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub timeout: Duration,
    pub stdout: Bound,
    pub stderr: Stderr,
    /// When the streams stay open after the process ended, stop what it left in its group.
    /// Off, the output read so far is the result and the leftovers run on.
    pub reap: bool,
}

#[derive(Debug)]
pub struct Run {
    /// After a timeout: the status of the killed process.
    pub status: ExitStatus,
    pub timed_out: bool,
    /// From the start to the end of the process, not of the streams.
    pub elapsed: Duration,
    /// All of it, or the part read before a timeout.
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    /// Bytes a `Tail` bound dropped from the start of each stream.
    pub stdout_cut: usize,
    pub stderr_cut: usize,
}

/// Run `cmd` in its own process group with its output piped, for at most `options.timeout`.
/// Standard input is the caller's. A timeout is not an error: `timed_out` is set and the
/// output is what was read. A stream over its `Limit` is an error unless the run timed out.
pub fn run_bounded(cmd: &mut Command, options: &Options) -> io::Result<Run> {
    // ! own process group so a signal to the group does not hit the parent
    cmd.process_group(0).stdout(Stdio::piped());
    let mut merged = None;
    match options.stderr {
        Stderr::Own(_) => {
            cmd.stderr(Stdio::piped());
        }
        Stderr::Null => {
            cmd.stderr(Stdio::null());
        }
        Stderr::Merge => {
            let (reader, writer) = io::pipe()?;
            cmd.stdout(writer.try_clone()?).stderr(writer);
            merged = Some(reader);
        }
    }
    let started = Instant::now();
    let mut child = cmd.spawn()?;
    if merged.is_some() {
        // ^ `cmd` holds the pipe's write end until its stdio changes; the reader sees the end
        // of the stream only when no process and no `Command` holds it.
        cmd.stdout(Stdio::null()).stderr(Stdio::null());
    }
    let group = child.id() as libc::pid_t;
    let out: Option<Box<dyn Read + Send>> = match merged {
        Some(reader) => Some(Box::new(reader)),
        None => child.stdout.take().map(|pipe| Box::new(pipe) as _),
    };
    let mut stdout = Stream::read(out, options.stdout);
    let mut stderr = match options.stderr {
        Stderr::Own(bound) => Stream::read(child.stderr.take(), bound),
        _ => Stream::read(None::<io::Empty>, Bound::Unlimited),
    };

    let mut timed_out = false;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() >= options.timeout {
            // Kill the entire group: git + ssh + credential helpers, ffmpeg + whisper
            signal_group(group, libc::SIGKILL);
            timed_out = true;
            break child.wait()?;
        }
        std::thread::sleep(Duration::from_millis(5));
    };
    let elapsed = started.elapsed();
    let deadline = Instant::now() + STREAM_GRACE;
    let closed = stdout.settle(deadline) & stderr.settle(deadline);
    if !closed && options.reap {
        signal_group(group, libc::SIGKILL);
        let deadline = Instant::now() + STREAM_GRACE;
        stdout.settle(deadline);
        stderr.settle(deadline);
    }
    let (stdout, stdout_cut) = stdout.take(timed_out)?;
    let (stderr, stderr_cut) = stderr.take(timed_out)?;
    Ok(Run {
        status,
        timed_out,
        elapsed,
        stdout,
        stderr,
        stdout_cut,
        stderr_cut,
    })
}

#[derive(Default)]
struct Kept {
    bytes: Vec<u8>,
    dropped: usize,
}

/// One output stream, read in its own thread into a buffer the caller can take at any time.
struct Stream {
    kept: Arc<Mutex<Kept>>,
    done: Option<mpsc::Receiver<io::Result<()>>>,
    error: Option<io::Error>,
    bound: Bound,
}

impl Stream {
    fn read<R: Read + Send + 'static>(reader: Option<R>, bound: Bound) -> Self {
        let kept = Arc::new(Mutex::new(Kept::default()));
        let done = reader.map(|reader| {
            let (sent, done) = mpsc::channel();
            let shared = kept.clone();
            std::thread::spawn(move || {
                let _ = sent.send(read_bounded(reader, bound, &shared));
            });
            done
        });
        Self {
            kept,
            done,
            error: None,
            bound,
        }
    }

    /// Wait for the stream to close until `deadline`; whether it did.
    fn settle(&mut self, deadline: Instant) -> bool {
        let Some(done) = &self.done else { return true };
        match done.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(result) => self.error = result.err(),
            Err(mpsc::RecvTimeoutError::Timeout) => return false,
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                self.error = Some(io::Error::other("subprocess output reader panicked"));
            }
        }
        self.done = None;
        true
    }

    /// The bytes read and how many a `Tail` dropped. The read's error is the result unless
    /// `ignore_error`.
    fn take(self, ignore_error: bool) -> io::Result<(Vec<u8>, usize)> {
        if let Some(error) = self.error.filter(|_| !ignore_error) {
            return Err(error);
        }
        let mut kept = std::mem::take(
            &mut *self
                .kept
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        if let Bound::Tail(keep) = self.bound {
            let extra = kept.bytes.len().saturating_sub(keep);
            kept.bytes.drain(..extra);
            kept.dropped += extra;
        }
        Ok((kept.bytes, kept.dropped))
    }
}

fn read_bounded<R: Read>(mut reader: R, bound: Bound, kept: &Mutex<Kept>) -> io::Result<()> {
    let mut chunk = [0u8; 8192];
    loop {
        let read = match reader.read(&mut chunk) {
            Ok(0) => return Ok(()),
            Ok(read) => read,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        let mut kept = kept
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        kept.bytes.extend_from_slice(&chunk[..read]);
        match bound {
            Bound::Limit(limit) if kept.bytes.len() > limit => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "subprocess output exceeded byte limit",
                ));
            }
            Bound::Tail(keep) if kept.bytes.len() > 2 * keep => {
                let excess = kept.bytes.len() - keep;
                kept.bytes.drain(..excess);
                kept.dropped += excess;
            }
            _ => {}
        }
    }
}

/// A group worth signalling: not the caller's own and not init's.
fn signalable(pgid: libc::pid_t) -> bool {
    // SAFETY: getpgrp has no arguments and cannot fail.
    pgid > 1 && pgid != unsafe { libc::getpgrp() }
}

/// Send `signal` to the process group `pgid`. A group that is the caller's own, or init's,
/// gets none.
pub fn signal_group(pgid: libc::pid_t, signal: libc::c_int) {
    if signalable(pgid) {
        // SAFETY: a signal to a process group by number; failure means the group is gone.
        unsafe { libc::kill(-pgid, signal) };
    }
}

/// SIGTERM the group, give it `grace` to end, then SIGKILL what is left and wait up to 2 s
/// for it to go. A zero `grace` sends SIGKILL only. A child of the caller that led the
/// group is reaped while it waits: do not `wait` for it afterwards.
pub fn terminate_group(pgid: libc::pid_t, grace: Duration) {
    if !signalable(pgid) {
        return;
    }
    if !grace.is_zero() {
        signal_group(pgid, libc::SIGTERM);
        if wait_gone(pgid, grace) {
            return;
        }
    }
    signal_group(pgid, libc::SIGKILL);
    if !grace.is_zero() {
        wait_gone(pgid, KILL_WAIT);
    }
}

/// Whether the group has no process left within `limit`.
fn wait_gone(pgid: libc::pid_t, limit: Duration) -> bool {
    wait_until(limit, || {
        // ^ A child of this process is a zombie until reaped, and a zombie keeps its group.
        // SAFETY: waitpid with WNOHANG and no status pointer touches no memory.
        unsafe { libc::waitpid(-pgid, std::ptr::null_mut(), libc::WNOHANG) };
        !group_exists(pgid)
    })
}

/// Poll `gone` every 20 ms until it holds or `limit` passes.
fn wait_until(limit: Duration, mut gone: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;
    loop {
        if gone() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn group_exists(pgid: libc::pid_t) -> bool {
    // SAFETY: signal 0 only checks that the group exists.
    let alive = unsafe { libc::kill(-pgid, 0) } == 0;
    alive || io::Error::last_os_error().raw_os_error() != Some(libc::ESRCH)
}

/// The process has ended: reaped when it is a child of this process, else not found.
fn pid_gone(pid: libc::pid_t) -> bool {
    // SAFETY: waitpid with WNOHANG and no status pointer touches no memory; a pid that is not
    // a child answers ECHILD.
    unsafe { libc::waitpid(pid, std::ptr::null_mut(), libc::WNOHANG) };
    // SAFETY: signal 0 only checks that the process exists.
    let alive = unsafe { libc::kill(pid, 0) } == 0;
    !alive && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH)
}

/// The pids of every process now running.
pub fn pids() -> Vec<libc::pid_t> {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: a null buffer asks only for the count.
        let count = unsafe { libc::proc_listallpids(std::ptr::null_mut(), 0) }.max(0) as usize;
        let mut pids: Vec<libc::pid_t> = vec![0; count + 64];
        let bytes = (pids.len() * std::mem::size_of::<libc::pid_t>()) as libc::c_int;
        // SAFETY: the buffer holds `bytes` bytes.
        let listed = unsafe { libc::proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
        pids.truncate(listed.max(0) as usize);
        pids
    }
    #[cfg(not(target_os = "macos"))]
    {
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
            .collect()
    }
}

/// Reads `KERN_PROCARGS2`: argc, the exec path, NUL padding, the arguments, then the
/// environment, each NUL-ended. One buffer serves every process.
#[cfg(target_os = "macos")]
pub struct ProcArgs(Vec<u8>);

#[cfg(target_os = "macos")]
impl Default for ProcArgs {
    fn default() -> Self {
        let mut mib = [libc::CTL_KERN, libc::KERN_ARGMAX];
        let mut value: libc::c_int = 0;
        let mut size = std::mem::size_of::<libc::c_int>();
        // SAFETY: KERN_ARGMAX is one int.
        let read = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                2,
                (&mut value as *mut libc::c_int).cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        Self(vec![
            0;
            if read == 0 && value > 0 {
                value as usize
            } else {
                1 << 20
            }
        ])
    }
}

#[cfg(target_os = "macos")]
impl ProcArgs {
    /// The process's raw arguments block; none for another user's process or one that ended.
    pub fn read(&mut self, pid: libc::pid_t) -> Option<&[u8]> {
        let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid];
        let mut size = self.0.len();
        // SAFETY: the buffer holds `size` bytes, and sysctl writes at most that and sets `size`.
        let read = unsafe {
            libc::sysctl(
                mib.as_mut_ptr(),
                3,
                self.0.as_mut_ptr().cast(),
                &mut size,
                std::ptr::null_mut(),
                0,
            )
        };
        (read == 0).then(|| &self.0[..size])
    }

    /// The process's `OWNER_ENV` value; none when it has none or its environment is withheld.
    fn mark(&mut self, pid: libc::pid_t) -> Option<String> {
        let (_, env) = self.read(pid).and_then(split_block)?;
        owner_mark(env)
    }

    /// The executable's path. `proc_pidpath` is the resolved path of a running file; it fails
    /// once the file is removed, so the exec path the process was started with answers then,
    /// when it is absolute (a relative one cannot be placed).
    pub(crate) fn executable(&mut self, pid: libc::pid_t) -> Option<PathBuf> {
        let mut buffer = [0u8; 4096];
        // SAFETY: the buffer holds 4096 bytes.
        let length = unsafe { libc::proc_pidpath(pid, buffer.as_mut_ptr().cast(), 4096) };
        if length > 0 {
            return Some(path_of(&buffer[..length as usize]));
        }
        let args = self.read(pid)?;
        let exec = args.get(4..)?.split(|byte| *byte == 0).next()?;
        let path = path_of(exec);
        path.is_absolute().then_some(path)
    }
}

/// The process's current folder; none for another user's process or one that ended.
#[cfg(target_os = "macos")]
pub fn cwd(pid: libc::pid_t) -> Option<PathBuf> {
    // SAFETY: a zeroed proc_vnodepathinfo is plain data.
    let mut vnodes: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as i32;
    // SAFETY: `vnodes` holds `size` bytes, which proc_pidinfo fills at most.
    let read = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&mut vnodes as *mut libc::proc_vnodepathinfo).cast(),
            size,
        )
    };
    (read == size).then(|| {
        // SAFETY: the kernel ends the path with a NUL within the 1024 bytes.
        let path = unsafe { std::ffi::CStr::from_ptr(vnodes.pvi_cdir.vip_path.as_ptr().cast()) };
        PathBuf::from(path.to_string_lossy().into_owned())
    })
}

#[cfg(not(target_os = "macos"))]
pub fn cwd(pid: libc::pid_t) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

/// The wsxd argument of a resumable session's supervisor, which no search here finds.
/// ref: crates/wsx-daemon/src/lib.rs `RESUME_SUPERVISOR_ARG`
#[cfg(target_os = "macos")]
const RESUME_SUPERVISOR_ARG: &[u8] = b"__wsx_resume_supervisor";

#[cfg(target_os = "macos")]
type Block<'a> = (Vec<&'a [u8]>, Vec<&'a [u8]>);

/// The arguments (`argv[0]` first) and the environment of a `KERN_PROCARGS2` block. The
/// kernel withholds the environment of Apple system binaries (`/bin/sleep`, `/bin/zsh`): it
/// reads as empty, so a mark in it is not found there (`Tree` follows parent pids too).
#[cfg(target_os = "macos")]
fn split_block(block: &[u8]) -> Option<Block<'_>> {
    // ^ argc, the exec path, NUL padding, the arguments, then the environment.
    let (argc, rest) = block.split_first_chunk::<4>()?;
    let argc = i32::from_ne_bytes(*argc).max(0) as usize;
    let mut strings = rest
        .split(|byte| *byte == 0)
        .filter(|text| !text.is_empty());
    let _path = strings.next();
    let args: Vec<&[u8]> = strings.by_ref().take(argc).collect();
    Some((args, strings.collect()))
}

/// The processes, other than this one and a wsxd session supervisor, whose arguments
/// (`argv[0]` first) and environment `pick` accepts. Another user's process does not answer
/// `KERN_PROCARGS2`; on Linux none is found.
#[cfg(target_os = "macos")]
pub fn find(pick: impl Fn(&[&[u8]], &[&[u8]]) -> bool) -> Vec<libc::pid_t> {
    let me = std::process::id() as libc::pid_t;
    let mut reader = ProcArgs::default();
    pids()
        .into_iter()
        .filter(|pid| *pid > 1 && *pid != me)
        .filter(|pid| {
            reader
                .read(*pid)
                .and_then(split_block)
                .is_some_and(|(args, env)| {
                    !args.contains(&RESUME_SUPERVISOR_ARG) && pick(&args, &env)
                })
        })
        .collect()
}

#[cfg(not(target_os = "macos"))]
pub fn find(_pick: impl Fn(&[&[u8]], &[&[u8]]) -> bool) -> Vec<libc::pid_t> {
    Vec::new()
}

/// A process's parent and its start time, which tells it from a newer process with its pid.
/// None when it is gone, or on Linux.
pub fn born(pid: libc::pid_t) -> Option<(libc::pid_t, (u64, u64))> {
    #[cfg(target_os = "macos")]
    {
        // SAFETY: a zeroed proc_bsdinfo is valid, and proc_pidinfo writes at most its size.
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        let read = unsafe {
            libc::proc_pidinfo(
                pid,
                libc::PROC_PIDTBSDINFO,
                0,
                (&mut info as *mut libc::proc_bsdinfo).cast(),
                size,
            )
        };
        (read == size).then_some((
            info.pbi_ppid as libc::pid_t,
            (info.pbi_start_tvsec, info.pbi_start_tvusec),
        ))
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        None
    }
}

/// Whether the process is a wsxd session supervisor, which no stop touches.
fn supervisor(_pid: libc::pid_t) -> bool {
    #[cfg(target_os = "macos")]
    {
        let mut reader = ProcArgs::default();
        reader
            .read(_pid)
            .and_then(split_block)
            .is_some_and(|(args, _)| args.contains(&RESUME_SUPERVISOR_ARG))
    }
    #[cfg(not(target_os = "macos"))]
    false
}

/// A set of processes to stop together: the roots, what `pick` accepts, and every process
/// descended from either. It is taken before the first signal, because an agent that ends
/// leaves its children to init, and it follows parent pids because the environment of an
/// Apple system binary cannot be read. Each member keeps its start time, so a signal never
/// reaches a newer process that took its pid. A process whose parent ended before the set was
/// taken, and whose environment is not readable, is not in it.
pub struct Tree(Vec<(libc::pid_t, (u64, u64))>);

impl Tree {
    pub fn find(roots: &[libc::pid_t], pick: impl Fn(&[&[u8]], &[&[u8]]) -> bool) -> Self {
        let me = std::process::id() as libc::pid_t;
        let table: Vec<_> = pids()
            .into_iter()
            .filter(|pid| *pid > 1 && *pid != me)
            .filter_map(|pid| born(pid).map(|(parent, start)| (pid, parent, start)))
            .collect();
        let mut found = roots.to_vec();
        for pid in find(pick) {
            if !found.contains(&pid) {
                found.push(pid);
            }
        }
        let mut next = 0;
        while let Some(&parent) = found.get(next) {
            next += 1;
            for (pid, of, _) in &table {
                if *of == parent && !found.contains(pid) && !supervisor(*pid) {
                    found.push(*pid);
                }
            }
        }
        Self(
            table
                .iter()
                .filter(|(pid, ..)| found.contains(pid))
                .map(|(pid, _, start)| (*pid, *start))
                .collect(),
        )
    }

    /// Send `signal` to each member that is still the process it was.
    pub fn signal(&self, signal: libc::c_int) {
        for (pid, start) in &self.0 {
            if born(*pid).is_some_and(|(_, now)| now == *start) {
                // SAFETY: a plain signal to a process of the set, checked a moment ago.
                unsafe { libc::kill(*pid, signal) };
            }
        }
    }

    /// Every member has ended (a child of the caller is reaped), or its pid is a newer process.
    fn gone(&self) -> bool {
        self.0.iter().all(|(pid, start)| {
            // SAFETY: waitpid with WNOHANG and no status pointer touches no memory.
            match unsafe { libc::waitpid(*pid, std::ptr::null_mut(), libc::WNOHANG) } {
                // ^ The caller's child is gone only once reaped: while it exits, `born` already
                // finds no process, and a member counted gone then stayed a zombie of the caller
                // (the reap test under load, 4 of 30 runs, 2026-11-23).
                reaped if reaped == *pid => true,
                0 => false,
                // ^ Not the caller's child (ECHILD): its own parent reaps it.
                _ => pid_gone(*pid) || born(*pid).is_none_or(|(_, now)| now != *start),
            }
        })
    }
}

/// SIGTERM to each process of the `Tree` of `pick`, `grace` for all to go, then SIGKILL to
/// those left.
pub fn stop_found(pick: impl Fn(&[&[u8]], &[&[u8]]) -> bool, grace: Duration) {
    let tree = Tree::find(&[], pick);
    tree.signal(libc::SIGTERM);
    if !wait_until(grace, || tree.gone()) {
        tree.signal(libc::SIGKILL);
        wait_until(KILL_WAIT, || tree.gone());
    }
}

// ^ A tuple struct, so `ProcArgs::default()` is a call on both targets (a unit struct makes clippy
// say `default_constructed_unit_structs` on Linux).
#[cfg(not(target_os = "macos"))]
#[derive(Default)]
struct ProcArgs(());

#[cfg(not(target_os = "macos"))]
impl ProcArgs {
    /// `/proc/<pid>/exe`; a removed file reads `<path> (deleted)`.
    fn executable(&mut self, pid: libc::pid_t) -> Option<PathBuf> {
        let link = std::fs::read_link(format!("/proc/{pid}/exe")).ok()?;
        let text = link.to_str()?;
        Some(PathBuf::from(
            text.strip_suffix(" (deleted)").unwrap_or(text),
        ))
    }

    /// `/proc/<pid>/environ`'s `OWNER_ENV` value.
    fn mark(&mut self, pid: libc::pid_t) -> Option<String> {
        let environ = std::fs::read(format!("/proc/{pid}/environ")).ok()?;
        owner_mark(environ.split(|byte| *byte == 0))
    }
}

#[cfg(target_os = "macos")]
fn path_of(bytes: &[u8]) -> PathBuf {
    PathBuf::from(<std::ffi::OsStr as std::os::unix::ffi::OsStrExt>::from_bytes(bytes))
}

/// A process `under` found, with the executable that placed it under a root.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Stopped {
    pub pid: libc::pid_t,
    pub path: PathBuf,
}

/// What was stopped, for a log line: the first five as `pid N path`.
pub fn stopped_words(stopped: &[Stopped]) -> String {
    let mut words: Vec<String> = stopped
        .iter()
        .take(5)
        .map(|one| format!("pid {} {}", one.pid, one.path.display()))
        .collect();
    if stopped.len() > 5 {
        words.push(format!("and {} more", stopped.len() - 5));
    }
    words.join(", ")
}

/// A root as the system may report a path below it: as given, and with its nearest existing
/// parent resolved (`/tmp` is `/private/tmp`; the folder itself may be gone).
pub(crate) fn root_forms(root: &Path) -> Vec<PathBuf> {
    let mut rest = Vec::new();
    let mut head = root;
    let resolved = loop {
        if let Ok(real) = head.canonicalize() {
            break Some(rest.iter().rev().fold(real, |path, name| path.join(name)));
        }
        match (head.parent(), head.file_name()) {
            (Some(parent), Some(name)) => {
                rest.push(name);
                head = parent;
            }
            _ => break None,
        }
    };
    let mut forms = vec![root.to_path_buf()];
    forms.extend(resolved.filter(|path| path != root));
    // ^ macOS names `/var`, `/tmp` and `/etc` also as `/private/...`: a process may hold either
    // form (Chrome's profile under `$TMPDIR` reads `/var/folders/...`).
    let aliases: Vec<PathBuf> = forms
        .iter()
        .filter_map(|form| match form.strip_prefix("/private") {
            Ok(rest)
                if ["var", "tmp", "etc"]
                    .iter()
                    .any(|top| rest.starts_with(top)) =>
            {
                Some(Path::new("/").join(rest))
            }
            Ok(_) => None,
            Err(_) => ["var", "tmp", "etc"]
                .iter()
                .any(|top| form.starts_with(Path::new("/").join(top)))
                .then(|| Path::new("/private").join(form.strip_prefix("/").unwrap_or(form))),
        })
        .collect();
    for alias in aliases {
        if !forms.contains(&alias) {
            forms.push(alias);
        }
    }
    forms
}

/// The environment variable that marks a process as a task's: `task:<project-id>:<n>`, and a
/// check run's `task:<project-id>:<n>:check:<k>`. Every child that keeps its environment carries
/// it, so the end of the task or of the run finds them. Not `WSX_`: task hosts and test fixtures
/// clear those. ref: docs/tasks.md "Close"
pub const OWNER_ENV: &str = "wsx_owner";

/// The `OWNER_ENV` value among a process's environment variables.
fn owner_mark<'a>(env: impl IntoIterator<Item = &'a [u8]>) -> Option<String> {
    let prefix = format!("{OWNER_ENV}=");
    env.into_iter().find_map(|variable| {
        let value = variable.strip_prefix(prefix.as_bytes())?;
        Some(String::from_utf8_lossy(value).into_owned())
    })
}

/// Whether `mark` (an `OWNER_ENV` value) is `owner`'s or one of its runs'.
pub fn owned_by(mark: &str, owner: &str) -> bool {
    mark.strip_prefix(owner)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with(':'))
}

/// A process of this user, other than the caller, that the caller may signal: its executable,
/// its current folder, and its `OWNER_ENV` mark when its environment can be read (an Apple
/// system binary's cannot).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub pid: libc::pid_t,
    pub path: PathBuf,
    pub cwd: Option<PathBuf>,
    pub mark: Option<String>,
}

/// Every process `Seen` now, read once for all the questions of one pass.
pub fn scan() -> Vec<Seen> {
    let me = std::process::id() as libc::pid_t;
    let mut reader = ProcArgs::default();
    pids()
        .into_iter()
        .filter(|pid| *pid > 1 && *pid != me)
        .filter_map(|pid| {
            let path = reader.executable(pid)?;
            // SAFETY: signal 0 only checks that this user may signal the process.
            if unsafe { libc::kill(pid, 0) } != 0 {
                return None;
            }
            let mark = reader.mark(pid);
            Some(Seen {
                pid,
                path,
                cwd: cwd(pid),
                mark,
            })
        })
        .collect()
}

/// The roots as the system may report a path below them (`root_forms`); a root that is not
/// absolute or has fewer than three parts is left out (an empty one would match every process).
pub fn root_set(roots: &[PathBuf]) -> Vec<PathBuf> {
    roots
        .iter()
        .filter(|root| root.is_absolute() && root.components().count() >= 3)
        .flat_map(|root| root_forms(root))
        .collect()
}

/// The processes whose executable lies under one of `roots` (`root_set`) or whose mark is
/// `owner`'s (`owned_by`). It finds what left every process group and cleared its environment,
/// which `terminate_group` and the agent's mark do not, and what a run left that keeps its
/// environment, whatever binary it runs.
pub fn owned(seen: &[Seen], roots: &[PathBuf], owner: Option<&str>) -> Vec<Stopped> {
    seen.iter()
        .filter(|one| {
            roots.iter().any(|root| one.path.starts_with(root))
                || owner.is_some_and(|owner| {
                    one.mark
                        .as_deref()
                        .is_some_and(|mark| owned_by(mark, owner))
                })
        })
        .map(|one| Stopped {
            pid: one.pid,
            path: one.path.clone(),
        })
        .collect()
}

/// The processes that hold the folders `roots` (`root_set`): their current folder or their
/// executable lies under one. Nothing is removed under them, and nothing stops them.
pub fn holding(seen: &[Seen], roots: &[PathBuf]) -> Vec<Stopped> {
    seen.iter()
        .filter(|one| {
            roots.iter().any(|root| {
                one.path.starts_with(root)
                    || one.cwd.as_ref().is_some_and(|cwd| cwd.starts_with(root))
            })
        })
        .map(|one| Stopped {
            pid: one.pid,
            path: one.path.clone(),
        })
        .collect()
}

/// The processes of this user, other than the caller, whose executable lies under one of
/// `roots` and that this user may signal (`owned` without a mark).
pub fn under(roots: &[PathBuf]) -> Vec<Stopped> {
    let roots = root_set(roots);
    if roots.is_empty() {
        return Vec::new();
    }
    owned(&scan(), &roots, None)
}

/// Stop what `under` found: SIGTERM, `grace` to end, SIGKILL, then wait for each to go (a
/// child of the caller is reaped).
pub fn stop(found: &[Stopped], grace: Duration) {
    if found.is_empty() {
        return;
    }
    let mut reader = ProcArgs::default();
    let send = |signal: libc::c_int, reader: &mut ProcArgs| {
        for stopped in found {
            // ^ The path is read again before SIGKILL: the pid may be a newer process by now.
            if signal == libc::SIGKILL
                && reader.executable(stopped.pid).as_ref() != Some(&stopped.path)
            {
                continue;
            }
            // SAFETY: a plain signal to a process that lay under the root a moment ago.
            unsafe { libc::kill(stopped.pid, signal) };
        }
    };
    let all_gone = || found.iter().all(|stopped| pid_gone(stopped.pid));
    if !grace.is_zero() {
        send(libc::SIGTERM, &mut reader);
        if wait_until(grace, all_gone) {
            return;
        }
    }
    send(libc::SIGKILL, &mut reader);
    if !grace.is_zero() {
        wait_until(KILL_WAIT, all_gone);
    }
}

/// Where this process runs, for `wsx daemon adopt` (docs/design/boot-without-login.md): a dead
/// launchd bootstrap is `Broken`, the desktop login's audit session `Aqua`, anything else
/// (a boot LaunchDaemon, an SSH login) `Headless`.
#[cfg(target_os = "macos")]
pub fn launch_context() -> crate::runtime::LaunchContext {
    use crate::runtime::LaunchContext;
    extern "C" {
        static bootstrap_port: libc::mach_port_t;
        static mach_task_self_: libc::mach_port_t;
        fn bootstrap_look_up(
            port: libc::mach_port_t,
            name: *const libc::c_char,
            service: *mut libc::mach_port_t,
        ) -> libc::kern_return_t;
        fn mach_port_deallocate(task: libc::mach_port_t, name: libc::mach_port_t) -> libc::c_int;
        fn getaudit_addr(info: *mut u64, length: libc::c_int) -> libc::c_int;
    }
    // ^ The notification center answers in every live launchd domain; the 2026-12-16 failure
    // lost it with sysmond, opendirectoryd and logd.
    let mut service: libc::mach_port_t = 0;
    let name = c"com.apple.system.notification_center";
    // SAFETY: `bootstrap_port` is libSystem's per-process port; the call writes one port name.
    if unsafe { bootstrap_look_up(bootstrap_port, name.as_ptr(), &mut service) } != 0 {
        return LaunchContext::Broken;
    }
    // SAFETY: the lookup gave this task a send right it no longer needs.
    unsafe { mach_port_deallocate(mach_task_self_, service) };
    // ^ `auditinfo_addr_t` is 48 bytes with the 64-bit `ai_flags` last;
    // AU_SESSION_FLAG_HAS_GRAPHIC_ACCESS (0x10) marks the desktop login's session.
    let mut info = [0u64; 6];
    // SAFETY: the kernel writes at most the 48 bytes given.
    if unsafe { getaudit_addr(info.as_mut_ptr(), 48) } == 0 && info[5] & 0x10 != 0 {
        return LaunchContext::Aqua;
    }
    LaunchContext::Headless
}

#[cfg(not(target_os = "macos"))]
pub fn launch_context() -> crate::runtime::LaunchContext {
    crate::runtime::LaunchContext::Headless
}
