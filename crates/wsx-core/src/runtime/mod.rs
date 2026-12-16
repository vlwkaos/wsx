//! Stable wsx daemon domain and local protocol.
//!
//! The types in this module are provider-neutral. Terminal emulators, agent
//! vendors, and executable plugins implement these contracts without becoming
//! the workspace model.

mod client;
mod domain;
mod protocol;
mod review;

pub(crate) use client::lost_to_handoff;
pub use client::{
    adopt_daemon, ensure_available, ensure_background_available, handoff_socket_path,
    handoff_to_caller, lifecycle_marker_path, new_client_id, peer_pid, pending_upgrade,
    process_identity, recover_daemon, restart_daemon, upgrade_failure, write_lifecycle_marker,
    Availability, Client, DaemonAdopt, DaemonRestart, DaemonStatus, EventMonitor, EventSignal,
    PendingUpgrade, RawTerminalStream, TerminalStream,
};
pub use domain::*;
pub use protocol::*;
pub use review::*;
