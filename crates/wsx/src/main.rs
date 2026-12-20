// wsx — workspace manager TUI
// Manages project worktrees and wsxd-owned terminals via ratatui.

mod action;
mod app;
mod attach;
mod chat_areas;
mod chat_view;
mod cli;
mod event;
mod follow;
mod home;
mod hyperlink;
mod keys;
mod mentions;
mod open_file;
mod panel_view;
mod picture;
mod refresh;
mod review;
mod runtime_util;
mod search;
mod session_state;
mod task;
mod task_chat;
mod task_new_chat;
mod terminal_surface;
#[cfg(test)]
mod terminal_surface_tests;
mod tui;
mod ui;
mod update;

use anyhow::{bail, Context, Result};
use app::App;
use clap::Parser;

fn main() -> Result<()> {
    // ^ The lead agent's commands go to its host before anything else runs (broker.rs).
    task::broker::forward_if_brokered();
    let args = cli::Args::parse();
    reject_nested_tui(
        args.command.as_ref(),
        std::env::var_os(wsx_core::runtime::WSX_PANE_ID_ENV).as_deref(),
    )?;
    // ^ The mode is the command: `wsx` is the workspace (session mode), `wsx chat` chat mode. The TUI
    // renders its config-backed shell before background runtime discovery completes.
    if cli::opens_screen(args.command.as_ref()) {
        return run_tui(
            args.mobile,
            args.command.is_some(),
            args.followed_from
                .map(|version| (version, args.follow_pane.map(wsx_core::runtime::PaneId))),
        );
    }
    // ^ Observation/report handlers must bypass this eager bootstrap AND use
    // a non-starting Client.
    if matches!(
        args.command,
        Some(
            cli::Command::Routine { .. }
                | cli::Command::Memory { .. }
                | cli::Command::LocalModel { .. }
                | cli::Command::Web { .. }
                | cli::Command::Daemon { .. }
                | cli::Command::Agent {
                    subcommand: cli::AgentCmd::Install { .. }
                        | cli::AgentCmd::Context { .. }
                        | cli::AgentCmd::Report { .. }
                        | cli::AgentCmd::PresenceRenew { .. }
                        | cli::AgentCmd::WakeHeartbeat { .. },
                }
                | cli::Command::Session {
                    subcommand: cli::SessionCmd::Current { .. },
                }
        )
    ) || match &args.command {
        Some(cli::Command::Chat { subcommand, .. }) => {
            subcommand.as_ref().is_some_and(|sub| sub.without_daemon())
        }
        Some(cli::Command::Task { subcommand, .. }) => subcommand.without_daemon(),
        Some(cli::Command::Project { .. }) | Some(cli::Command::Workstream { .. }) => true,
        _ => false,
    } {
        return cli::run(args.command.expect("matched Some"));
    }
    let cmd = args.command.expect("a command that opens no screen");
    // ^ [[wsx Architecture]] CLI mutations require a ready adjacent daemon.
    let availability = wsx_core::runtime::ensure_available(&wsx_core::runtime::Client::local())
        .context("wsxd is unavailable")?;
    // ^ JSON callers parse the output; other callers get the notice on one line.
    if !cmd.json_output() {
        if let Some((_, message)) = app::runtime_availability_notice(&availability) {
            eprintln!("wsx: {}", message.replace('\n', "; "));
        }
    }
    cli::run(cmd)
}

// ^ [[wsx Architecture]] wsxd marks managed PTYs; only interactive TUI startup
// is rejected because explicit CLI commands are valid from managed terminals.
fn reject_nested_tui(
    command: Option<&cli::Command>,
    pane_marker: Option<&std::ffi::OsStr>,
) -> Result<()> {
    if cli::opens_screen(command) && pane_marker.is_some_and(|marker| !marker.is_empty()) {
        bail!(
            "cannot start a nested wsx TUI inside a wsx-managed terminal; use the outer wsx workspace instead"
        );
    }
    Ok(())
}

fn run_tui(
    mobile: bool,
    chats: bool,
    followed: Option<(String, Option<wsx_core::runtime::PaneId>)>,
) -> Result<()> {
    let (mut session, mut terminal) = tui::init().context("terminal init failed")?;
    let mut app = match App::new(mobile) {
        Ok(app) => app,
        Err(error) => {
            let _ = session.restore();
            session.record_failure("app_start_failed", &error);
            return Err(error);
        }
    };
    if chats {
        app.open_chats();
    }
    if let Some((from_version, pane)) = followed {
        app.resume_after_follow(&from_version, pane);
    }
    let result = app.run(&mut terminal, &session);
    // Restore before diagnostic I/O and cache flush; Drop retries a failed restoration.
    let restored = session.restore();
    if let Err(error) = &result {
        session.record_failure("app_run_failed", error);
    }
    let persisted = app.flush_cache();
    if let Err(error) = &persisted {
        session.record_failure("cache_flush_failed", error);
    }
    result?;
    restored?;
    persisted
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn managed_terminal_rejects_plain_mobile_and_chat_screen_startup() {
        for args in [
            cli::Args::try_parse_from(["wsx"]).unwrap(),
            cli::Args::try_parse_from(["wsx", "--mobile"]).unwrap(),
            cli::Args::try_parse_from(["wsx", "chat"]).unwrap(),
        ] {
            let error =
                reject_nested_tui(args.command.as_ref(), Some(OsStr::new("42"))).unwrap_err();
            assert_eq!(
                error.to_string(),
                "cannot start a nested wsx TUI inside a wsx-managed terminal; use the outer wsx workspace instead"
            );
        }
    }

    #[test]
    fn managed_terminal_allows_explicit_subcommands() {
        let args = cli::Args::try_parse_from(["wsx", "daemon", "status"]).unwrap();
        assert!(reject_nested_tui(args.command.as_ref(), Some(OsStr::new("42"))).is_ok());
    }

    #[test]
    fn unmanaged_or_empty_marker_allows_tui_startup() {
        assert!(reject_nested_tui(None, None).is_ok());
        assert!(reject_nested_tui(None, Some(OsStr::new(""))).is_ok());
    }
}
