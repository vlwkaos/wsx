use super::*;

pub(super) fn cmd_plugin_list(json: bool) -> Result<()> {
    match runtime::Client::local().call(&runtime::Request::PluginList)? {
        runtime::Response::Plugins(plugins) if json => {
            print_json(&plugins)?;
            Ok(())
        }
        runtime::Response::Plugins(plugins) => {
            for plugin in plugins {
                println!(
                    "{}\t{}\t{}",
                    plugin.id,
                    if plugin.enabled {
                        "enabled"
                    } else {
                        "disabled"
                    },
                    plugin.name
                );
            }
            Ok(())
        }
        other => unexpected_response(other, "wsxd returned an unexpected plugin response"),
    }
}

pub(super) fn cmd_plugin_reload() -> Result<()> {
    match runtime::Client::local().call(&runtime::Request::PluginReload)? {
        runtime::Response::Plugins(plugins) => {
            println!("reloaded {} plugins", plugins.len());
            Ok(())
        }
        other => unexpected_response(other, "wsxd returned an unexpected plugin reload response"),
    }
}

// ^ docs/daemon-live-upgrade.md: a stop ends every running program, so it needs `--force`
// while sessions are live. `None` means the daemon cannot report what it runs.
pub(super) fn sessions_a_stop_would_end(client: &runtime::Client) -> Result<Option<usize>> {
    Ok(match client.status()? {
        runtime::DaemonStatus::Missing => Some(0),
        runtime::DaemonStatus::Compatible => {
            let snapshot = expect_snapshot(
                client.call(&runtime::Request::Snapshot)?,
                "wsxd returned an unexpected snapshot response",
            )?;
            Some(
                snapshot
                    .sessions
                    .iter()
                    .filter(|session| {
                        snapshot
                            .panes
                            .iter()
                            .any(|pane| pane.session_id == session.id && !pane.exited)
                    })
                    .count(),
            )
        }
        runtime::DaemonStatus::Incompatible { lifecycle, .. } => {
            lifecycle.map(|status| status.live_runtimes)
        }
    })
}

pub(super) fn cmd_daemon_stop(force: bool, json: bool) -> Result<()> {
    let client = runtime::Client::local();
    let live = if force {
        None
    } else {
        match sessions_a_stop_would_end(&client)? {
            Some(0) => None,
            live => Some(live),
        }
    };
    if let Some(live) = live {
        if json {
            println!(
                "{}",
                serde_json::json!({"stopped": false, "reason": "live_sessions", "live_sessions": live})
            );
        }
        let count = live.map_or("an unknown number of".to_string(), |live| live.to_string());
        bail!(
            "wsxd not stopped: {count} running session(s) would end. `wsx daemon restart` keeps them running. Use `wsx daemon stop --force` to end them."
        );
    }
    if force {
        client.force_shutdown()?;
    } else {
        client.shutdown()?;
    }
    if json {
        println!("{}", serde_json::json!({"stopped": true}));
    } else {
        println!(
            "wsxd stopped and the programs in its sessions ended; saved session commands restart on next launch"
        );
    }
    Ok(())
}

// ^ `wsx daemon restart --if-needed` waits this long for another TUI to quit.
const TUI_WAIT: Duration = Duration::from_secs(60);

pub(super) fn cmd_daemon_restart(if_needed: bool, close_exited: bool, json: bool) -> Result<()> {
    let wait = if_needed.then_some(TUI_WAIT);
    let mut outcome = runtime::restart_daemon(wait)?;
    // ^ docs/daemon-live-upgrade.md: only a wsxd from before the live-pane rule refuses this way.
    if let runtime::DaemonRestart::Deferred { blockers, .. } = &outcome {
        if close_exited && pane_count_refused(blockers).is_some() {
            eprintln!("{}", closed_exited_line(&runtime::Client::local())?);
            outcome = runtime::restart_daemon(wait)?;
        }
    }
    let (state, live_runtimes, message) = restart_report(&outcome);
    if json {
        println!(
            "{}",
            serde_json::json!({"state": state, "live_runtimes": live_runtimes, "message": message})
        );
    }
    if matches!(outcome, runtime::DaemonRestart::Unsupported { .. })
        || (if_needed && matches!(outcome, runtime::DaemonRestart::Deferred { .. }))
    {
        bail!(message);
    }
    if !json {
        println!("{message}");
    }
    Ok(())
}

/// `wsx daemon adopt`: fails unless wsxd now runs in a context at least as good as this one,
/// so a launchd job that runs it tries again. ref: docs/daemon-live-upgrade.md "Adopt"
pub(super) fn cmd_daemon_adopt(json: bool) -> Result<()> {
    let (state, live_runtimes, message, kept) = match runtime::adopt_daemon()? {
        runtime::DaemonAdopt::Kept { daemon, caller } => (
            "kept",
            0,
            format!(
                "wsxd stays in its {} context (this one is {})",
                daemon.as_str(),
                caller.as_str()
            ),
            true,
        ),
        runtime::DaemonAdopt::Handoff { from, to, outcome } => {
            let (state, live_runtimes, message) = restart_report(&outcome);
            let message = format!("wsxd {} -> {}: {message}", from.as_str(), to.as_str());
            let moved = matches!(outcome, runtime::DaemonRestart::Restarted { .. });
            (state, live_runtimes, message, moved)
        }
    };
    if json {
        println!(
            "{}",
            serde_json::json!({"state": state, "live_runtimes": live_runtimes, "message": message})
        );
    }
    if !kept {
        bail!(message);
    }
    if !json {
        println!("{message}");
    }
    Ok(())
}

fn restart_report(outcome: &runtime::DaemonRestart) -> (&'static str, usize, String) {
    match outcome {
        runtime::DaemonRestart::Current => (
            "current",
            0,
            format!("wsxd is the installed build ({})", runtime::WSX_VERSION),
        ),
        runtime::DaemonRestart::NotRunning => (
            "not_running",
            0,
            "wsxd is not running; the next wsx command starts it".to_string(),
        ),
        runtime::DaemonRestart::Restarted { live_runtimes } => (
            "restarted",
            *live_runtimes,
            format!(
                "wsxd restarted as {}; {live_runtimes} running terminal(s) kept",
                runtime::WSX_VERSION
            ),
        ),
        runtime::DaemonRestart::Deferred {
            live_runtimes,
            blockers,
        } => (
            "deferred",
            *live_runtimes,
            format!(
                "wsxd restart is waiting. {} {}",
                crate::app::replacement_wait_reason(blockers),
                deferred_tail(blockers, *live_runtimes)
            ),
        ),
        runtime::DaemonRestart::Unsupported { daemon_version } => (
            "unsupported",
            0,
            format!(
                "wsxd {daemon_version} cannot restart into the same build without ending its sessions; nothing was stopped."
            ),
        ),
    }
}

// ^ A handoff carries at most MAX_HANDOFF_PANES running panes; a wsxd older than that rule counts
// every pane, exited ones too. The total pane count when that refused, which never goes on by itself.
fn pane_count_refused(blockers: &[runtime::ReplacementBlocker]) -> Option<usize> {
    if !blockers.contains(&runtime::ReplacementBlocker::HandoffUnavailable) {
        return None;
    }
    match runtime::Client::local().call(&runtime::Request::Snapshot) {
        Ok(runtime::Response::Snapshot(snapshot))
            if snapshot.panes.len() > runtime::MAX_HANDOFF_PANES =>
        {
            Some(snapshot.panes.len())
        }
        _ => None,
    }
}

fn deferred_tail(blockers: &[runtime::ReplacementBlocker], running: usize) -> String {
    match pane_count_refused(blockers) {
        Some(panes) => format!(
            "wsxd holds {panes} panes ({running} running); a handoff carries at most {} running panes. Sessions keep running. Run `wsx daemon close-exited`, then restart again.",
            runtime::MAX_HANDOFF_PANES
        ),
        None => "Sessions keep running. The restart then continues by itself.".into(),
    }
}

fn closed_exited_line(client: &runtime::Client) -> Result<String> {
    let closed = wsx_core::ops::close_exited_sessions(client)?;
    Ok(format!("closed {closed} exited session(s)"))
}

pub(super) fn cmd_daemon_close_exited(json: bool) -> Result<()> {
    let client = runtime::Client::local();
    if json {
        let closed = wsx_core::ops::close_exited_sessions(&client)?;
        println!("{}", serde_json::json!({"closed": closed}));
    } else {
        println!("{}", closed_exited_line(&client)?);
    }
    Ok(())
}

pub(super) fn cmd_daemon_recover() -> Result<()> {
    runtime::recover_daemon()?;
    println!("wsxd recovered");
    Ok(())
}

pub(super) fn runtime_status_state(lifecycle: Option<&runtime::DaemonLifecycle>) -> &'static str {
    match lifecycle {
        Some(status) if status.phase == runtime::DaemonPhase::ReplacementPending => {
            "replacement_deferred"
        }
        Some(status) if status.daemon_revision < runtime::DAEMON_REVISION => "upgrade_available",
        _ => "ready",
    }
}

pub(super) fn incompatible_runtime_status_json(
    socket: &std::path::Path,
    daemon_protocol: Option<u32>,
    lifecycle: Option<&runtime::DaemonLifecycle>,
    lifecycle_error: Option<&str>,
) -> serde_json::Value {
    serde_json::json!({
        "running": true,
        "compatible": false,
        "state": "incompatible",
        "socket": socket,
        "daemon_protocol": daemon_protocol,
        "lifecycle": lifecycle,
        "lifecycle_error": lifecycle_error,
        "client": {
            "version": runtime::WSX_VERSION,
            "protocol": runtime::PROTOCOL_VERSION,
            "daemon_revision": runtime::DAEMON_REVISION,
        },
    })
}

pub(super) fn runtime_lifecycle_lines(lifecycle: &runtime::DaemonLifecycle) -> Vec<String> {
    let mut lines = vec![
        format!(
            "Lifecycle: {:?}, version {}, daemon revision {}, {} live runtimes, {} clients, {} TUIs",
            lifecycle.phase,
            if lifecycle.version.is_empty() {
                "unknown"
            } else {
                &lifecycle.version
            },
            lifecycle.daemon_revision,
            lifecycle.live_runtimes,
            lifecycle.active_clients,
            lifecycle.active_tuis,
        ),
        format!("Binary: {}", lifecycle.binary_id),
        format!("Launch context: {}", lifecycle.launch_context.as_str()),
    ];
    if let Some(target) = lifecycle.replacement_target.as_deref() {
        lines.push(format!(
            "Target: {} (version {})",
            target,
            if lifecycle.replacement_target_version.is_empty() {
                "unknown"
            } else {
                &lifecycle.replacement_target_version
            }
        ));
    }
    if !lifecycle.replacement_blockers.is_empty() {
        lines.push(format!(
            "Blockers: {}",
            lifecycle
                .replacement_blockers
                .iter()
                .map(|blocker| format!("{blocker:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    // ^ docs/daemon-live-upgrade.md "A failed handoff": the daemon's stderr goes nowhere.
    if let Some(failure) = &lifecycle.last_handoff_error {
        let now = wsx_core::workspace::now_unix_ms();
        lines.push(format!(
            "Last handoff failed {}s ago: {} failed: {}",
            now.saturating_sub(failure.unix_ms) / 1000,
            failure.step,
            failure.error
        ));
    }
    lines
}

pub(super) fn cmd_runtime_status(json: bool) -> Result<()> {
    let client = runtime::Client::local();
    match client.status() {
        Ok(runtime::DaemonStatus::Missing) => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "running": false,
                        "compatible": false,
                        "state": "stopped",
                        "socket": client.socket(),
                    })
                );
            } else {
                println!("Runtime: stopped");
                println!("Socket: {}", client.socket().display());
            }
            return Ok(());
        }
        Ok(runtime::DaemonStatus::Incompatible {
            daemon_protocol,
            lifecycle,
            lifecycle_error,
        }) => {
            if json {
                print_json(&incompatible_runtime_status_json(
                    client.socket(),
                    daemon_protocol,
                    lifecycle.as_deref(),
                    lifecycle_error.as_deref(),
                ))?;
            } else {
                println!("Runtime: running (incompatible)");
                println!("Socket: {}", client.socket().display());
                println!(
                    "Protocol: daemon {}, client {}",
                    daemon_protocol
                        .map(|protocol| protocol.to_string())
                        .unwrap_or_else(|| "unknown".into()),
                    runtime::PROTOCOL_VERSION
                );
                if let Some(lifecycle) = lifecycle.as_deref() {
                    for line in runtime_lifecycle_lines(lifecycle) {
                        println!("{line}");
                    }
                }
                if let Some(error) = lifecycle_error {
                    println!("Lifecycle: unavailable ({error})");
                }
                println!("Open the matching wsx version or launch wsx to request an upgrade.");
            }
            return Ok(());
        }
        Ok(runtime::DaemonStatus::Compatible) => {}
        Err(error) => {
            if json {
                println!(
                    "{}",
                    serde_json::json!({
                        "running": serde_json::Value::Null,
                        "compatible": false,
                        "state": "unavailable",
                        "socket": client.socket(),
                        "error": error.to_string(),
                    })
                );
            } else {
                println!("Runtime: unavailable");
                println!("Socket: {}", client.socket().display());
                println!("Reason: {error}");
            }
            return Ok(());
        }
    }

    let snapshot = match client.call(&runtime::Request::Snapshot) {
        Ok(runtime::Response::Snapshot(snapshot)) => snapshot,
        Ok(runtime::Response::Error(error)) => return Err(api_error(error)),
        Ok(_) => bail!("wsxd returned an unexpected status response"),
        Err(error) => bail!("wsxd became unavailable while reading status: {error}"),
    };
    let lifecycle = if snapshot.capabilities.lifecycle_coordination {
        match client.call(&runtime::Request::LifecycleStatus) {
            Ok(runtime::Response::Lifecycle(status)) => Some(status),
            _ => None,
        }
    } else {
        None
    };
    let state = runtime_status_state(lifecycle.as_ref());
    if json {
        print_json(&serde_json::json!({
            "running": true,
            "compatible": true,
            "state": state,
            "socket": client.socket(),
            "protocol": snapshot.protocol,
            "epoch": snapshot.epoch,
            "revision": snapshot.revision,
            "projects": snapshot.projects.len(),
            "worktrees": snapshot.worktrees.len(),
            "sessions": snapshot.sessions.len(),
            "panes": snapshot.panes.len(),
            "capabilities": snapshot.capabilities,
            "lifecycle": lifecycle,
            "client": {
                "version": runtime::WSX_VERSION,
                "protocol": runtime::PROTOCOL_VERSION,
                "daemon_revision": runtime::DAEMON_REVISION,
            },
        }))?;
    } else {
        println!(
            "Runtime: running ({state}), protocol {}, epoch {}, revision {}",
            snapshot.protocol, snapshot.epoch, snapshot.revision
        );
        println!("Socket: {}", client.socket().display());
        if let Some(lifecycle) = lifecycle {
            for line in runtime_lifecycle_lines(&lifecycle) {
                println!("{line}");
            }
        }
        println!(
            "Resources: {} projects, {} worktrees, {} sessions, {} panes",
            snapshot.projects.len(),
            snapshot.worktrees.len(),
            snapshot.sessions.len(),
            snapshot.panes.len()
        );
    }
    Ok(())
}
