//! Who speaks on this connection, as the kernel tells it: what it may do with secrets
//! (docs/secrets.md) and with wsxd and its sessions (docs/daemon-live-upgrade.md "Who may stop
//! or replace wsxd").
use crate::{lock, Daemon};
use std::{cell::RefCell, ffi::CStr, os::unix::net::UnixStream, sync::OnceLock};
use wsx_core::runtime::{ApiError, PaneId, Request, AGENT_MARK};

/// A sandbox, named by the first process in it: its pid and start time, which no process in it
/// can choose.
pub(crate) type Sandbox = (i32, (u64, u64));

/// Set once after the connection's hello (`server::serve_client`), read by the requests it
/// sends. A process wsxd starts with no peer (a restore) gets no secret value.
#[derive(Debug, Clone)]
pub(crate) struct Peer {
    pub(crate) pid: i32,
    pub(crate) sandboxed: bool,
    /// A sandboxed peer under a wsx agent boundary, which wsxd serves nothing.
    pub(crate) agent: bool,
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
            agent: sandboxed && agent(pid),
            actor,
            sandbox: sandboxed.then(|| sandbox_of(pid)).flatten(),
        }
    }

    #[cfg(test)]
    pub(crate) fn acting_for(actor: &str) -> Self {
        Self {
            pid: 1,
            sandboxed: false,
            agent: false,
            actor: Some(actor.into()),
            sandbox: None,
        }
    }

    pub(crate) fn enter(self) {
        PEER.with(|peer| *peer.borrow_mut() = Some(self));
    }

    /// The one answer to every request of an agent's process: wsxd starts commands outside the
    /// caller's sandbox, and its `wsx` commands go to its host.
    pub(crate) fn agent_refusal(&self) -> Option<ApiError> {
        self.agent.then(|| {
            ApiError::new(
                "sandboxed_peer",
                format!(
                    "a sandboxed process (pid {}) of a wsx agent gets nothing from wsxd",
                    self.pid
                ),
            )
        })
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

/// Whether `pid` runs under a wsx agent boundary: it is denied the mark and not every name, as
/// under someone else's deny-by-default sandbox. A process that is already gone is denied both,
/// so it counts as an agent too: one can send its hello and leave the socket to a child.
fn agent(pid: i32) -> bool {
    pid <= 0
        || (confined(pid, Some(AGENT_MARK)) && !confined(pid, Some(c"wsx.agent-boundary.not")))
        // ^ Asked last: alive now means alive for the answers above.
        || wsx_core::process::born(pid).is_none()
}

fn sandboxed(pid: i32) -> bool {
    confined(pid, None)
}

/// Whether Seatbelt confines `pid` at all, or denies it the Mach lookup of `name`.
#[cfg(target_os = "macos")]
fn confined(pid: i32, name: Option<&CStr>) -> bool {
    extern "C" {
        fn sandbox_check(
            pid: libc::pid_t,
            operation: *const libc::c_char,
            kind: libc::c_int,
            ...
        ) -> libc::c_int;
    }
    const SANDBOX_FILTER_GLOBAL_NAME: libc::c_int = 2;
    // SAFETY: without a name, no operation and SANDBOX_FILTER_NONE ask only whether `pid` is
    // sandboxed; with one, the filter takes the one C string passed.
    unsafe {
        match name {
            None => sandbox_check(pid, std::ptr::null(), 0) != 0,
            Some(name) => {
                sandbox_check(
                    pid,
                    c"mach-lookup".as_ptr(),
                    SANDBOX_FILTER_GLOBAL_NAME,
                    name.as_ptr(),
                ) != 0
            }
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn confined(_pid: i32, _name: Option<&CStr>) -> bool {
    false
}

pub(crate) fn self_sandboxed() -> bool {
    static SELF: OnceLock<bool> = OnceLock::new();
    *SELF.get_or_init(|| sandboxed(std::process::id() as i32))
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    #[test]
    fn a_peer_that_is_gone_counts_as_an_agent() {
        let mut child = std::process::Command::new("/usr/bin/true")
            .spawn()
            .expect("run true");
        let pid = child.id() as i32;
        child.wait().expect("it ends");
        assert!(super::agent(pid));
    }
}
