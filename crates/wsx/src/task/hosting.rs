//! Starting follow-up wsx commands for project operations (`wsx project commit`, deploy and
//! routine maintenance).
//! ref: docs/tasks.md "Deploy and release"

use anyhow::{Context, Result};
use std::path::PathBuf;

/// Start `wsx <args>` in a session of its own, its output appended to `log`, so it outlives
/// this caller (deploy/release). `keep` stays open in it under the same descriptor number,
/// so a lock held on it passes to the new process.
pub fn spawn_wsx(args: &[&str], log: std::fs::File, keep: Option<&std::fs::File>) -> Result<()> {
    use std::os::unix::io::AsRawFd;
    use std::os::unix::process::CommandExt;
    let mut command = wsx_command(args)?;
    command
        .stdin(std::process::Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log);
    let keep = keep.map(|file| file.as_raw_fd());
    // SAFETY: setsid and fcntl are async-signal-safe and touch no memory of this process.
    unsafe {
        command.pre_exec(move || {
            if libc::setsid() < 0 {
                return Err(std::io::Error::last_os_error());
            }
            if let Some(fd) = keep {
                if libc::fcntl(fd, libc::F_SETFD, 0) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
            }
            Ok(())
        });
    }
    command
        .spawn()
        .with_context(|| format!("cannot start wsx {}", args.join(" ")))?;
    Ok(())
}

/// `wsx <args>` of the file this caller runs as, from `/`: a detached follow-up must not hold
/// the caller's directory open for as long as it runs.
pub(super) fn wsx_command(args: &[&str]) -> Result<std::process::Command> {
    let path = std::env::args_os()
        .next()
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
        .map_or_else(std::env::current_exe, Ok)
        .context("cannot find the wsx binary")?;
    let mut command = std::process::Command::new(path);
    command
        .args(args)
        .current_dir("/")
        .env_remove(wsx_core::task::owner::ACTOR_ENV)
        .env_remove(wsx_core::process::OWNER_ENV);
    Ok(command)
}
