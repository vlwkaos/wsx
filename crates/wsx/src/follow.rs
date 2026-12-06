// An open TUI follows a live daemon upgrade: it replaces its own process with the
// installed wsx. See docs/daemon-live-upgrade.md.

use std::{io, os::unix::process::CommandExt, path::PathBuf, process::Command};
use wsx_core::runtime;

/// The wsx file this process was started from, as the user's shell resolved it.
pub struct Installed {
    path: PathBuf,
    started_as: String,
    // An install that could not be started is not tried again.
    refused: Option<String>,
}

/// A replaced install whose adjacent wsxd is the running daemon.
pub struct Target {
    identity: String,
    pub daemon_version: String,
}

impl Installed {
    pub fn capture() -> Option<Self> {
        let path = std::env::current_exe().ok()?;
        let started_as = runtime::binary_identity(&path).ok()?;
        Some(Self {
            path,
            started_as,
            refused: None,
        })
    }

    /// The identity of the file now at the start path, when it is another file.
    pub fn replaced(&self) -> Option<(PathBuf, String)> {
        let now = runtime::binary_identity(&self.path).ok()?;
        (now != self.started_as && self.refused.as_ref() != Some(&now))
            .then(|| (self.path.clone(), now))
    }

    pub fn refuse(&mut self, target: Target) {
        self.refused = Some(target.identity);
    }

    /// The arguments the new process starts with: `chat` opens chat mode again, also behind a
    /// shell (`--follow-pane`), whose Esc then goes back to the chat screen.
    fn args(mobile: bool, pane: Option<runtime::PaneId>, chats: bool) -> Vec<String> {
        let mut args = Vec::new();
        if mobile {
            args.push("--mobile".to_string());
        }
        args.extend([
            "--followed-from".to_string(),
            runtime::WSX_VERSION.to_string(),
        ]);
        if let Some(pane) = pane {
            args.extend(["--follow-pane".to_string(), pane.0.to_string()]);
        }
        if chats {
            args.push("chat".to_string());
        }
        args
    }

    /// Replace this process. Returns only when the installed wsx could not start.
    pub fn exec(&self, mobile: bool, pane: Option<runtime::PaneId>, chats: bool) -> io::Error {
        Command::new(&self.path)
            .args(Self::args(mobile, pane, chats))
            .exec()
    }
}

/// Runs off the UI thread: it asks the daemon which binary it is.
/// The packages ship wsx and wsxd together, so a running daemon that is the wsxd beside
/// the replaced wsx means that wsx is the daemon's own release.
pub fn target(client: &runtime::Client, path: PathBuf, identity: String) -> Option<Target> {
    let status = client.lifecycle().ok()?;
    let daemon = path.with_file_name(format!("wsxd{}", std::env::consts::EXE_SUFFIX));
    runtime::binary_identity_matches_file(&daemon, &status.binary_id)
        .ok()?
        .then_some(Target {
            identity,
            daemon_version: status.version,
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::Args;
    use clap::Parser;

    /// Chat mode follows as `wsx --followed-from V [--follow-pane N] chat`, which parses back to
    /// the screen it came from.
    #[test]
    fn a_followed_chat_window_starts_chat_mode_again() {
        let args = Installed::args(false, Some(runtime::PaneId(3)), true);
        assert_eq!(args.last().map(String::as_str), Some("chat"));
        let parsed = Args::try_parse_from(std::iter::once("wsx".to_string()).chain(args)).unwrap();
        assert_eq!(parsed.follow_pane, Some(3));
        assert!(crate::cli::opens_screen(parsed.command.as_ref()) && parsed.command.is_some());
        let plain = Installed::args(true, None, false);
        assert_eq!(plain, ["--mobile", "--followed-from", runtime::WSX_VERSION]);
    }
}
