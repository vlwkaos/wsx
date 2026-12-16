#[cfg(unix)]
use serde::{Deserialize, Serialize};
#[cfg(unix)]
use std::{
    io::{self, Read, Write},
    os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd},
    os::unix::net::{UnixListener, UnixStream},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

#[cfg(unix)]
use wsx_core::process::{spawn_detached, Detached};
#[cfg(unix)]
const HANDOFF_VERSION: u32 = 1;
#[cfg(unix)]
const HANDOFF_TIMEOUT: Duration = Duration::from_secs(30);
#[cfg(unix)]
const OWNED_POLL: Duration = Duration::from_millis(100);
#[cfg(unix)]
pub(super) use wsx_core::runtime::MAX_HANDOFF_PANES;
#[cfg(unix)]
const MAX_MANIFEST_BYTES: usize = 64 * 1024 * 1024;

#[cfg(unix)]
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct PaneHandoff {
    pub state: wsx_terminal::TerminalHandoffState,
    #[serde(default)]
    pub runtime_generation: Option<String>,
    /// The pane's process holds secret values (docs/secrets.md "The model").
    #[serde(default)]
    pub secrets: bool,
}

#[cfg(unix)]
#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Manifest {
    version: u32,
    source_version: String,
    source_protocol: u32,
    expected_version: String,
    expected_protocol: u32,
    expected_daemon_revision: u32,
    pub persisted: super::Persisted,
    pub panes: Vec<PaneHandoff>,
    /// Panes whose program exited: their screen, sent without a PTY. A successor that does
    /// not know this field keeps their records without a screen.
    #[serde(default)]
    pub exited_panes: Vec<PaneHandoff>,
}

#[cfg(unix)]
pub(super) struct Received {
    pub manifest: Manifest,
    pub singleton_lock: OwnedFd,
    pub pane_fds: Vec<OwnedFd>,
    pub stream: UnixStream,
}

#[cfg(unix)]
pub(super) fn manifest(
    persisted: super::Persisted,
    panes: Vec<PaneHandoff>,
    exited_panes: Vec<PaneHandoff>,
    expected_version: String,
    expected_protocol: u32,
    expected_daemon_revision: u32,
) -> Manifest {
    Manifest {
        version: HANDOFF_VERSION,
        source_version: super::WSX_VERSION.into(),
        source_protocol: super::PROTOCOL_VERSION,
        expected_version,
        expected_protocol,
        expected_daemon_revision,
        persisted,
        panes,
        exited_panes,
    }
}

/// The handoff socket beside the primary one, or in the task store's short folder.
#[cfg(unix)]
pub(super) fn socket_path(primary_socket: &Path, nonce: u64) -> io::Result<PathBuf> {
    wsx_core::runtime::handoff_socket_path(primary_socket, nonce)
}

/// The socket a caller-started successor connects to (`wsx daemon adopt`): one
/// `handoff_socket_path` could have made, never another file the caller names.
#[cfg(unix)]
pub(super) fn caller_socket_path(primary_socket: &Path, path: &Path) -> io::Result<PathBuf> {
    let named = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| name.strip_prefix("h-"))
        .and_then(|name| name.strip_suffix(".sock"))
        .is_some_and(|nonce| !nonce.is_empty() && nonce.bytes().all(|b| b.is_ascii_hexdigit()));
    let folder = path.parent();
    let beside = primary_socket.parent();
    let short = wsx_core::task::store::socket_dir();
    if named && folder.is_some() && (folder == beside || folder == Some(short.as_path())) {
        return Ok(path.to_path_buf());
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "the caller's handoff socket is not a wsx handoff socket",
    ))
}

/// The successor: a child this daemon started, or a peer the caller started (`wsx daemon
/// adopt`), known by its pid once it connects.
#[cfg(unix)]
pub(super) enum Successor {
    Child(Detached),
    Peer(Option<libc::pid_t>),
}

#[cfg(unix)]
impl Successor {
    /// How it ended, once it has.
    fn exited(&mut self) -> Option<String> {
        match self {
            Self::Child(child) => child
                .try_wait()
                .ok()
                .flatten()
                .map(|status| status.to_string()),
            // SAFETY: signal 0 only checks that the process exists.
            Self::Peer(Some(pid)) => (unsafe { libc::kill(*pid, 0) } != 0
                && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH))
            .then(|| format!("pid {pid} is gone")),
            Self::Peer(None) => None,
        }
    }
}

#[cfg(unix)]
pub(super) fn bind(path: &Path) -> io::Result<UnixListener> {
    let _ = std::fs::remove_file(path);
    let listener = UnixListener::bind(path)?;
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o600))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

#[cfg(unix)]
pub(super) fn spawn_import(executable: &Path, socket: &Path, token: &str) -> io::Result<Detached> {
    // ^ The successor is its own macOS responsible process too: the old wsxd's own charge
    // (an SSH login) must not carry over to the sessions it takes. ref: docs/daemon-live-upgrade.md
    let args = [
        super::HANDOFF_IMPORT_ARG.as_ref(),
        socket.as_os_str(),
        token.as_ref(),
    ];
    spawn_detached(executable, &args, &[], true).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("spawn handoff wsxd {}: {error}", executable.display()),
        )
    })
}

#[cfg(unix)]
pub(super) fn accept_and_send(
    listener: UnixListener,
    child: &mut Successor,
    path: &Path,
    token: &str,
    manifest: &Manifest,
    singleton_lock: RawFd,
    pane_fds: &[RawFd],
) -> io::Result<UnixStream> {
    let deadline = Instant::now() + HANDOFF_TIMEOUT;
    let (mut stream, _) = loop {
        match listener.accept() {
            Ok(value) => break value,
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                // ^ A successor that cannot start ends the wait at once and says how it ended.
                if let Some(status) = child.exited() {
                    return Err(io::Error::other(format!(
                        "the new wsxd exited before it took the handoff ({status})"
                    )));
                }
                if Instant::now() >= deadline {
                    return Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "timed out waiting for handoff successor",
                    ));
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error),
        }
    };
    stream.set_nonblocking(false)?;
    let peer = validate_peer_owner(&stream)?;
    stream.set_read_timeout(Some(HANDOFF_TIMEOUT))?;
    stream.set_write_timeout(Some(HANDOFF_TIMEOUT))?;
    if read_line(&mut stream)?.trim_end() != token {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "handoff token mismatch",
        ));
    }
    // ^ Only the peer that presented the token is the successor `cleanup_child` may stop.
    if let Successor::Peer(pid @ None) = child {
        *pid = peer;
    }
    let encoded = serde_json::to_vec(manifest).map_err(io::Error::other)?;
    if encoded.len() > MAX_MANIFEST_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "handoff manifest exceeds limit",
        ));
    }
    stream.write_all(&(encoded.len() as u64).to_be_bytes())?;
    stream.write_all(&encoded)?;
    stream.flush()?;
    if read_line(&mut stream)?.trim_end() != "validated" {
        return Err(io::Error::other("handoff successor rejected manifest"));
    }
    let mut fds = Vec::with_capacity(pane_fds.len() + 1);
    fds.push(singleton_lock);
    fds.extend_from_slice(pane_fds);
    send_fds(&stream, &fds)?;
    if read_line(&mut stream)?.trim_end() != "restored" {
        return Err(io::Error::other(
            "handoff successor did not restore runtimes",
        ));
    }
    let _ = std::fs::remove_file(path);
    Ok(stream)
}

#[cfg(unix)]
pub(super) fn receive(path: &Path, token: &str) -> io::Result<Received> {
    // ^ A successor the caller started (`wsx daemon adopt`) may run before the daemon listens.
    let deadline = Instant::now() + HANDOFF_TIMEOUT;
    let mut stream = loop {
        match UnixStream::connect(path) {
            Ok(stream) => break stream,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::ConnectionRefused
                ) && Instant::now() < deadline =>
            {
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(error) => return Err(error),
        }
    };
    stream.set_nonblocking(false)?;
    validate_peer_owner(&stream)?;
    stream.set_read_timeout(Some(HANDOFF_TIMEOUT))?;
    stream.set_write_timeout(Some(HANDOFF_TIMEOUT))?;
    stream.write_all(token.as_bytes())?;
    stream.write_all(b"\n")?;
    stream.flush()?;
    let mut size = [0u8; 8];
    stream.read_exact(&mut size)?;
    let size = u64::from_be_bytes(size) as usize;
    if size == 0 || size > MAX_MANIFEST_BYTES {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid handoff manifest size",
        ));
    }
    let mut encoded = vec![0u8; size];
    stream.read_exact(&mut encoded)?;
    let manifest: Manifest = serde_json::from_slice(&encoded).map_err(io::Error::other)?;
    validate_manifest(&manifest)?;
    stream.write_all(b"validated\n")?;
    stream.flush()?;
    let mut fds = receive_fds(&stream, manifest.panes.len() + 1)?;
    let singleton_lock = fds.remove(0);
    Ok(Received {
        manifest,
        singleton_lock,
        pane_fds: fds,
        stream,
    })
}

#[cfg(unix)]
fn validate_manifest(manifest: &Manifest) -> io::Result<()> {
    if manifest.version != HANDOFF_VERSION
        || manifest.expected_protocol != super::PROTOCOL_VERSION
        || manifest.expected_daemon_revision != super::DAEMON_REVISION
        || manifest.expected_version != super::WSX_VERSION
        || manifest.panes.len() > MAX_HANDOFF_PANES
    {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "handoff manifest is incompatible with this wsxd",
        ));
    }
    Ok(())
}

#[cfg(unix)]
pub(super) fn report_restored(stream: &mut UnixStream) -> io::Result<()> {
    stream.write_all(b"restored\n")?;
    stream.flush()
}

#[cfg(unix)]
pub(super) fn request_publish(stream: &mut UnixStream) -> io::Result<()> {
    stream.write_all(b"publish\n")?;
    stream.flush()
}

#[cfg(unix)]
pub(super) fn wait_publish(stream: &mut UnixStream) -> io::Result<()> {
    expect_line(stream, "publish", HANDOFF_TIMEOUT)
}

#[cfg(unix)]
pub(super) fn report_ready(stream: &mut UnixStream) -> io::Result<()> {
    stream.write_all(b"ready\n")?;
    stream.flush()
}

#[cfg(unix)]
pub(super) fn wait_ready(stream: &mut UnixStream) -> io::Result<()> {
    expect_line(stream, "ready", HANDOFF_TIMEOUT)
}

#[cfg(unix)]
pub(super) fn commit(stream: &mut UnixStream) -> io::Result<()> {
    stream.write_all(b"commit\n")?;
    stream.flush()
}

#[cfg(unix)]
pub(super) fn wait_commit(stream: &mut UnixStream) -> io::Result<()> {
    expect_line(stream, "commit", HANDOFF_TIMEOUT)
}

#[cfg(unix)]
pub(super) fn report_owned(stream: &mut UnixStream) -> io::Result<()> {
    stream.write_all(b"owned\n")?;
    stream.flush()
}

// ^ docs/daemon-live-upgrade.md "A successor that dies": a successful commit write is the
// ownership boundary, and a missing `owned` alone is ambiguous: rolling back while the
// successor lives would make two PTY readers. A successor that exited is certainly not
// reading, so only then is the source told to take its sessions back (an error here).
#[cfg(unix)]
pub(super) fn wait_owned(stream: &mut UnixStream, child: &mut Successor) -> io::Result<()> {
    let exited = |child: &mut Successor| child.exited();
    let died = |status: String| {
        io::Error::other(format!(
            "the new wsxd exited before it took the sessions ({status})"
        ))
    };
    let deadline = Instant::now() + HANDOFF_TIMEOUT;
    stream.set_read_timeout(Some(OWNED_POLL))?;
    loop {
        match read_line(stream) {
            Ok(_) => return Ok(()),
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) => {}
            // The stream closed: give a successor that died the time to be reaped.
            Err(_) => {
                let grace = Instant::now() + Duration::from_secs(1);
                while Instant::now() < grace {
                    if let Some(status) = exited(child) {
                        return Err(died(status));
                    }
                    std::thread::sleep(Duration::from_millis(20));
                }
                return Ok(());
            }
        }
        if let Some(status) = exited(child) {
            return Err(died(status));
        }
        if Instant::now() >= deadline {
            return Ok(());
        }
    }
}

#[cfg(unix)]
fn expect_line(stream: &mut UnixStream, expected: &str, timeout: Duration) -> io::Result<()> {
    stream.set_read_timeout(Some(timeout))?;
    let value = read_line(stream)?;
    if value.trim_end() == expected {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "expected handoff {expected}, received {}",
            value.trim_end()
        )))
    }
}

#[cfg(unix)]
pub(super) fn cleanup_child(child: &mut Successor) {
    match child {
        Successor::Child(child) => {
            if child.try_wait().ok().flatten().is_none() {
                let _ = child.kill();
            }
            let _ = child.wait();
        }
        // ^ Its parent, the caller, reaps it.
        // SAFETY: a signal to the peer that presented this handoff's token.
        Successor::Peer(Some(pid)) => unsafe {
            libc::kill(*pid, libc::SIGKILL);
        },
        Successor::Peer(None) => {}
    }
}

#[cfg(unix)]
fn read_line(stream: &mut UnixStream) -> io::Result<String> {
    let mut bytes = Vec::new();
    let mut byte = [0u8; 1];
    while bytes.len() <= 4096 {
        if stream.read(&mut byte)? == 0 {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "handoff stream closed",
            ));
        }
        bytes.push(byte[0]);
        if byte[0] == b'\n' {
            return String::from_utf8(bytes)
                .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error));
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "handoff control line exceeds limit",
    ))
}

#[cfg(target_os = "macos")]
#[repr(C)]
#[derive(Clone, Copy)]
struct AuditToken {
    value: [u32; 8],
}

#[cfg(target_os = "macos")]
#[link(name = "bsm")]
extern "C" {
    fn audit_token_to_euid(token: AuditToken) -> libc::uid_t;
    fn audit_token_to_pid(token: AuditToken) -> libc::pid_t;
}

/// The peer's pid, once it is proven to be this user's.
#[cfg(target_os = "macos")]
fn validate_peer_owner(stream: &UnixStream) -> io::Result<Option<libc::pid_t>> {
    let mut token = AuditToken { value: [0; 8] };
    let mut length = std::mem::size_of::<AuditToken>() as libc::socklen_t;
    let result = unsafe {
        libc::getsockopt(
            stream.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERTOKEN,
            (&mut token as *mut AuditToken).cast(),
            &mut length,
        )
    };
    if result != 0 {
        return Err(io::Error::last_os_error());
    }
    if length as usize != std::mem::size_of::<AuditToken>()
        || unsafe { audit_token_to_euid(token) } != unsafe { libc::geteuid() }
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "handoff peer belongs to another user",
        ));
    }
    Ok(Some(unsafe { audit_token_to_pid(token) }))
}

#[cfg(not(target_os = "macos"))]
fn validate_peer_owner(_stream: &UnixStream) -> io::Result<Option<libc::pid_t>> {
    Ok(None)
}

#[cfg(unix)]
fn send_fds(stream: &UnixStream, fds: &[RawFd]) -> io::Result<()> {
    if fds.is_empty() || fds.len() > MAX_HANDOFF_PANES + 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid handoff descriptor count",
        ));
    }
    let byte = [b'F'];
    let iov = [libc::iovec {
        iov_base: byte.as_ptr() as *mut libc::c_void,
        iov_len: 1,
    }];
    let bytes = std::mem::size_of_val(fds);
    let mut control = vec![0u8; unsafe { libc::CMSG_SPACE(bytes as u32) as usize }];
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = iov.as_ptr() as *mut libc::iovec;
    message.msg_iovlen = 1;
    message.msg_control = control.as_mut_ptr().cast();
    message.msg_controllen = control.len() as _;
    unsafe {
        let header = libc::CMSG_FIRSTHDR(&message);
        if header.is_null() {
            return Err(io::Error::other(
                "handoff control message allocation failed",
            ));
        }
        (*header).cmsg_level = libc::SOL_SOCKET;
        (*header).cmsg_type = libc::SCM_RIGHTS;
        (*header).cmsg_len = libc::CMSG_LEN(bytes as u32) as _;
        std::ptr::copy_nonoverlapping(fds.as_ptr().cast::<u8>(), libc::CMSG_DATA(header), bytes);
        if libc::sendmsg(stream.as_raw_fd(), &message, 0) < 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(())
}

#[cfg(unix)]
fn receive_fds(stream: &UnixStream, expected: usize) -> io::Result<Vec<OwnedFd>> {
    if expected == 0 || expected > MAX_HANDOFF_PANES + 1 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid expected handoff descriptor count",
        ));
    }
    let mut byte = [0u8; 1];
    let mut iov = [libc::iovec {
        iov_base: byte.as_mut_ptr().cast(),
        iov_len: 1,
    }];
    let bytes = expected * std::mem::size_of::<RawFd>();
    let mut control = vec![0u8; unsafe { libc::CMSG_SPACE(bytes as u32) as usize }];
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = iov.as_mut_ptr();
    message.msg_iovlen = 1;
    message.msg_control = control.as_mut_ptr().cast();
    message.msg_controllen = control.len() as _;
    let read = unsafe { libc::recvmsg(stream.as_raw_fd(), &mut message, 0) };
    if read < 0 {
        return Err(io::Error::last_os_error());
    }
    if message.msg_flags & libc::MSG_CTRUNC != 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "handoff descriptor message was truncated",
        ));
    }
    let mut result = Vec::new();
    unsafe {
        let header = libc::CMSG_FIRSTHDR(&message);
        if header.is_null()
            || (*header).cmsg_level != libc::SOL_SOCKET
            || (*header).cmsg_type != libc::SCM_RIGHTS
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "handoff descriptor message is missing",
            ));
        }
        let data_len = (*header).cmsg_len as usize - libc::CMSG_LEN(0) as usize;
        let count = data_len / std::mem::size_of::<RawFd>();
        let data = libc::CMSG_DATA(header).cast::<RawFd>();
        for index in 0..count {
            result.push(OwnedFd::from_raw_fd(*data.add(index)));
        }
    }
    if result.len() != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "expected {expected} handoff descriptors, got {}",
                result.len()
            ),
        ));
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manifest_for(
        source_version: &str,
        expected_version: &str,
        source_protocol: u32,
    ) -> Manifest {
        Manifest {
            version: HANDOFF_VERSION,
            source_version: source_version.into(),
            source_protocol,
            expected_version: expected_version.into(),
            expected_protocol: super::super::PROTOCOL_VERSION,
            expected_daemon_revision: super::super::DAEMON_REVISION,
            persisted: super::super::Persisted::default(),
            panes: Vec::new(),
            exited_panes: Vec::new(),
        }
    }

    #[test]
    fn successor_accepts_only_its_own_version() {
        assert!(validate_manifest(&manifest_for(
            super::super::WSX_VERSION,
            super::super::WSX_VERSION,
            super::super::PROTOCOL_VERSION,
        ))
        .is_ok());

        // ^ A protocol-15 source once authorized its successor under its own version.
        for protocol in [14, 15, 16] {
            assert!(validate_manifest(&manifest_for("0.25.0", "0.25.0", protocol)).is_err());
        }
    }

    // docs/daemon-live-upgrade.md "Adopt": the daemon binds only a handoff socket name in a
    // handoff socket folder, never another file a caller names.
    #[test]
    fn a_caller_names_only_a_handoff_socket() {
        let primary = Path::new("/tmp/wsx-test/d.sock");
        let short = wsx_core::task::store::socket_dir();
        for good in [
            Path::new("/tmp/wsx-test/h-1f.sock"),
            &short.join("h-ab.sock"),
        ] {
            assert_eq!(caller_socket_path(primary, good).unwrap(), good);
        }
        for bad in [
            "/tmp/wsx-test/d.sock",
            "/tmp/wsx-test/h-.sock",
            "/tmp/wsx-test/h-xyz.sock",
            "/tmp/other/h-1f.sock",
            "/tmp/wsx-test/sub/h-1f.sock",
        ] {
            assert!(
                caller_socket_path(primary, Path::new(bad)).is_err(),
                "{bad}"
            );
        }
    }
}
