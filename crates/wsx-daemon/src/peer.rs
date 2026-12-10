//! Who speaks on this connection, as the kernel tells it: what it may do with secrets
//! (docs/secrets.md) and with wsxd and its sessions (docs/daemon-live-upgrade.md "Who may stop
//! or replace wsxd").
use crate::{lock, Daemon};
use std::{cell::RefCell, os::unix::net::UnixStream, sync::OnceLock};
use wsx_core::runtime::{ApiError, PaneId, Request};

/// A sandbox, named by the first process in it: its pid and start time, which no process in it
/// can choose.
pub(crate) type Sandbox = (i32, (u64, u64));

/// Set once after the connection's hello (`server::serve_client`), read by the requests it
/// sends. A process wsxd starts with no peer (a restore) gets no secret value.
#[derive(Debug, Clone)]
pub(crate) struct Peer {
    pub(crate) pid: i32,
    pub(crate) sandboxed: bool,
    pub(crate) actor: Option<String>,
    /// Of a sandboxed peer. None when it cannot be told: then it owns no pane.
    pub(crate) sandbox: Option<Sandbox>,
}

thread_local! {
    static PEER: RefCell<Option<Peer>> = const { RefCell::new(None) };
}

impl Peer {
    /// The peer of `stream`. A sandboxed peer counts only when wsxd itself runs outside a
    /// sandbox; inside one (a test in a task's boundary) all its peers share it.
    pub(crate) fn of(stream: &UnixStream, actor: Option<String>) -> Self {
        let pid = wsx_core::runtime::peer_pid(stream).unwrap_or(-1);
        let sandboxed = !self_sandboxed() && (pid <= 0 || sandboxed(pid));
        Self {
            pid,
            sandboxed,
            actor,
            sandbox: sandboxed.then(|| sandbox_of(pid)).flatten(),
        }
    }

    #[cfg(test)]
    pub(crate) fn acting_for(actor: &str) -> Self {
        Self {
            pid: 1,
            sandboxed: false,
            actor: Some(actor.into()),
            sandbox: None,
        }
    }

    pub(crate) fn enter(self) {
        PEER.with(|peer| *peer.borrow_mut() = Some(self));
    }

    /// Why this peer gets no value and makes no change: none for the owner.
    pub(crate) fn refusal(&self) -> Option<String> {
        if self.sandboxed {
            Some(format!("sandboxed pid {}", self.pid))
        } else {
            self.actor.as_ref().map(|actor| format!("agent {actor}"))
        }
    }
}

pub(crate) fn current() -> Option<Peer> {
    PEER.with(|peer| peer.borrow().clone())
}

/// The sandbox of the peer that asks, to record as the creator of what it starts.
pub(crate) fn sandbox() -> Option<Sandbox> {
    current().and_then(|peer| peer.sandbox)
}

/// A sandboxed peer stops and replaces no wsxd, and closes only what its own sandbox created.
/// Every other request answers it as any peer. The caller holds the mutation lock.
pub(crate) fn guard(daemon: &Daemon, request: &Request) -> Result<(), ApiError> {
    let Some(peer) = current().filter(|peer| peer.sandboxed) else {
        return Ok(());
    };
    let refused = |what: &str| {
        Err(ApiError::new(
            "sandboxed_peer",
            format!("a sandboxed process (pid {}) {what}", peer.pid),
        ))
    };
    let closes: Vec<PaneId> = match request {
        Request::Shutdown | Request::PrepareHandoff { .. } => {
            return refused("cannot stop or replace wsxd: run this outside the sandbox")
        }
        Request::SessionClose { session_id, .. } => lock(&daemon.state)
            .persisted
            .panes
            .iter()
            .filter(|saved| saved.pane.session_id == *session_id)
            .map(|saved| saved.pane.id)
            .collect(),
        Request::PaneClose { pane_id, .. } => vec![*pane_id],
        _ => return Ok(()),
    };
    let state = lock(&daemon.state);
    let own = |pane: &PaneId| {
        peer.sandbox
            .is_some_and(|sandbox| state.sandbox_panes.get(pane) == Some(&sandbox))
    };
    if closes.iter().all(own) {
        Ok(())
    } else {
        refused("closes only the sessions and panes it created")
    }
}

/// The first process of the sandbox `pid` runs in: its highest ancestor that is still confined.
fn sandbox_of(pid: i32) -> Option<Sandbox> {
    let (mut parent, started) = wsx_core::process::born(pid)?;
    let mut first = (pid, started);
    while parent > 1 && sandboxed(parent) {
        let Some((next, started)) = wsx_core::process::born(parent) else {
            break;
        };
        first = (parent, started);
        parent = next;
    }
    Some(first)
}

/// Whether Seatbelt confines `pid`.
#[cfg(target_os = "macos")]
fn sandboxed(pid: i32) -> bool {
    extern "C" {
        fn sandbox_check(
            pid: libc::pid_t,
            operation: *const libc::c_char,
            kind: libc::c_int,
            ...
        ) -> libc::c_int;
    }
    // SAFETY: no operation and SANDBOX_FILTER_NONE: asks only whether `pid` is sandboxed.
    unsafe { sandbox_check(pid, std::ptr::null(), 0) != 0 }
}

#[cfg(not(target_os = "macos"))]
fn sandboxed(_pid: i32) -> bool {
    false
}

pub(crate) fn self_sandboxed() -> bool {
    static SELF: OnceLock<bool> = OnceLock::new();
    *SELF.get_or_init(|| sandboxed(std::process::id() as i32))
}
