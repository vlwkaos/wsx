//! `wsx secret`: names and lists; a value goes in through stdin or a prompt that does not
//! echo, and no command prints one (docs/secrets.md "CLI").
use super::*;
use std::io::{IsTerminal, Read};
use wsx_core::secret::{self, Action, Change, Response, Value, GLOBAL, MIN_REDACT_BYTES};

fn send(action: Action) -> Result<Response> {
    let client = runtime::Client::local();
    runtime::ensure_available(&client)?;
    Ok(secret::request(&client, action)?)
}

/// The list `-p <project>` names: its project id (`task::store::project_id`), and its name.
fn project_list(project: &str) -> Result<(String, String)> {
    let (config, _) = GlobalConfig::load()?;
    let found = config
        .projects
        .iter()
        .find(|known| known.name == project)
        .or_else(|| {
            let path = Path::new(project).canonicalize().ok()?;
            config.projects.iter().find(|known| known.path == path)
        })
        .ok_or_else(|| anyhow::anyhow!("project '{project}' not found"))?;
    Ok((
        wsx_core::task::store::project_id(&found.name, &found.path),
        found.name.clone(),
    ))
}

fn named(list: &SecretList) -> Result<(String, String)> {
    match &list.project {
        Some(project) => project_list(project),
        None => Ok((GLOBAL.into(), "Global".into())),
    }
}

pub(crate) fn cmd_secret(command: SecretCmd) -> Result<()> {
    match command {
        SecretCmd::List {
            project,
            global,
            json,
            log,
        } => list(project.as_deref(), global, json, log),
        SecretCmd::Set { name, list } => {
            let (id, label) = named(&list)?;
            let changes = match name {
                Some(name) => {
                    anyhow::ensure!(
                        secret::valid_name(&name),
                        "{name:?} is not a NAME ([A-Z_][A-Z0-9_]*, at most 64)"
                    );
                    let value = read_value(&name)?;
                    vec![Change {
                        name,
                        value: Some(value),
                        remove: false,
                    }]
                }
                None => {
                    let mut text = secret::Zeroizing::new(String::new());
                    std::io::stdin()
                        .read_to_string(&mut text)
                        .context("cannot read NAME=value lines from stdin")?;
                    let parsed = secret::dotenv::parse(&text);
                    for line in &parsed.skipped {
                        eprintln!("line {line} skipped: not NAME=value");
                    }
                    anyhow::ensure!(!parsed.pairs.is_empty(), "stdin holds no NAME=value line");
                    parsed
                        .pairs
                        .into_iter()
                        .map(|(name, value)| Change {
                            name,
                            value: Some(value),
                            remove: false,
                        })
                        .collect()
                }
            };
            for change in &changes {
                if change
                    .value
                    .as_ref()
                    .is_some_and(|value| value.len() < MIN_REDACT_BYTES)
                {
                    eprintln!(
                        "warning: {} is shorter than {MIN_REDACT_BYTES} bytes, so its output is not redacted",
                        change.name
                    );
                }
            }
            saved(
                send(Action::Set {
                    list: id,
                    changes,
                    sessions: None,
                    device: None,
                    assertion: None,
                })?,
                &label,
            )
        }
        SecretCmd::Remove { name, list } => {
            let (id, label) = named(&list)?;
            saved(
                send(Action::Set {
                    list: id,
                    changes: vec![Change {
                        name,
                        value: None,
                        remove: true,
                    }],
                    sessions: None,
                    device: None,
                    assertion: None,
                })?,
                &label,
            )
        }
        SecretCmd::Sessions { state, project } => {
            let (id, label) = project_list(&project)?;
            saved(
                send(Action::Set {
                    list: id,
                    changes: Vec::new(),
                    sessions: Some(matches!(state, OnOff::On)),
                    device: None,
                    assertion: None,
                })?,
                &label,
            )
        }
    }
}

/// The value from stdin when it is no terminal (one trailing newline goes), else from a
/// prompt on the terminal that does not echo.
fn read_value(name: &str) -> Result<Value> {
    let mut text = secret::Zeroizing::new(String::new());
    if std::io::stdin().is_terminal() {
        eprint!("{name}: ");
        read_hidden(&mut text)?;
        eprintln!();
    } else {
        std::io::stdin()
            .read_to_string(&mut text)
            .context("cannot read the value from stdin")?;
    }
    let length = text.trim_end_matches(['\n', '\r']).len();
    text.truncate(length);
    anyhow::ensure!(!text.is_empty(), "no value");
    Ok(Value::new(text))
}

/// One line from the terminal with echo off, restored after, also when reading fails.
fn read_hidden(text: &mut String) -> Result<()> {
    use std::os::fd::AsRawFd;
    struct Restore(i32, libc::termios);
    impl Drop for Restore {
        fn drop(&mut self) {
            // SAFETY: the terminal's own settings, read before they changed.
            unsafe { libc::tcsetattr(self.0, libc::TCSANOW, &self.1) };
        }
    }
    let stdin = std::io::stdin();
    let fd = stdin.as_raw_fd();
    // SAFETY: termios of this process's own terminal.
    let _restore = unsafe {
        let mut saved: libc::termios = std::mem::zeroed();
        anyhow::ensure!(
            libc::tcgetattr(fd, &mut saved) == 0,
            "cannot read the terminal"
        );
        let mut quiet = saved;
        quiet.c_lflag &= !libc::ECHO;
        quiet.c_lflag |= libc::ECHONL;
        anyhow::ensure!(
            libc::tcsetattr(fd, libc::TCSANOW, &quiet) == 0,
            "cannot turn the terminal's echo off, so no value is read from it"
        );
        Restore(fd, saved)
    };
    stdin.read_line(text).context("cannot read the value")?;
    Ok(())
}

fn saved(response: Response, label: &str) -> Result<()> {
    let Response::Saved { saved, .. } = response else {
        bail!("unexpected wsxd answer");
    };
    for entry in saved {
        let what = match entry.action {
            secret::AuditAction::Set => "set",
            secret::AuditAction::Replace => "replaced",
            secret::AuditAction::Remove => "removed",
            secret::AuditAction::Sessions => {
                println!("{label}: new sessions get its values: {}", entry.name);
                continue;
            }
            _ => "changed",
        };
        println!("{what} {} in {label}", entry.name);
    }
    Ok(())
}

fn list(project: Option<&str>, global: bool, json: bool, log: bool) -> Result<()> {
    let Response::Lists { lists, audit, .. } = send(Action::List { log })? else {
        bail!("unexpected wsxd answer");
    };
    if json {
        return print_json(&serde_json::json!({ "lists": lists, "audit": audit }));
    }
    if log {
        for line in &audit {
            println!(
                "{} {:?} {} {} {}",
                line.unix_ms, line.action, line.name, line.list, line.by
            );
        }
        return Ok(());
    }
    let shown = |list: &secret::ListView| list.project.clone().unwrap_or_else(|| GLOBAL.into());
    let global_list = lists.iter().find(|list| list.list == GLOBAL);
    match (project, global) {
        (Some(project), _) => {
            // ^ What the project's commands have: its own names, and Global's it does not override.
            let (id, name) = project_list(project)?;
            let own = lists.iter().find(|list| list.list == id);
            for entry in global_list.iter().flat_map(|list| &list.names) {
                if !own.is_some_and(|own| own.names.iter().any(|known| known.name == entry.name)) {
                    println!("{:<32}{GLOBAL}", entry.name);
                }
            }
            for entry in own.iter().flat_map(|list| &list.names) {
                println!("{:<32}{name}", entry.name);
            }
            let on = own.and_then(|own| own.sessions).unwrap_or(false);
            println!("new sessions get these: {}", if on { "on" } else { "off" });
        }
        (None, true) => {
            for entry in global_list.iter().flat_map(|list| &list.names) {
                println!("{}", entry.name);
            }
        }
        (None, false) => {
            for list in &lists {
                for entry in &list.names {
                    println!("{:<32}{}", entry.name, shown(list));
                }
            }
        }
    }
    Ok(())
}

/// Whether a broker host runs this command for an agent (`WSX_TASK_ACTOR`).
fn for_agent() -> bool {
    std::env::var(wsx_core::task::owner::ACTOR_ENV).is_ok_and(|actor| !actor.is_empty())
}

/// For an agent (the broker host runs this command with `WSX_TASK_ACTOR`): exit 2 when the
/// project's new sessions get its secrets, so no agent starts, types into or reads such a
/// session (docs/secrets.md "The model"). wsxd refuses the same itself (`secret::guard_panes`);
/// this says why, with the broker's exit code.
pub(crate) fn refuse_agent_session(project: &str, path: &Path) -> Result<()> {
    if for_agent() {
        let id = wsx_core::task::store::project_id(project, path);
        let on = matches!(
            send(Action::List { log: false })?,
            Response::Lists { lists, .. }
                if lists.iter().any(|list| list.list == id && list.sessions == Some(true))
        );
        if on {
            eprintln!(
                "wsx: the sessions of {project} get its secrets, so an agent does not create, type into or read them"
            );
            std::process::exit(2);
        }
    }
    Ok(())
}

/// [`refuse_agent_session`] for the session or pane `selector` names.
pub(crate) fn refuse_agent_pane(selector: &str, scope: &SessionScope) -> Result<()> {
    if !for_agent() {
        return Ok(());
    }
    let snapshot = ops::runtime_snapshot(&runtime::Client::local())?;
    let resolved = resolve_session(selector, scope)?;
    let project = snapshot
        .sessions
        .iter()
        .find(|session| session.id == resolved.session_id)
        .and_then(|session| {
            snapshot
                .worktrees
                .iter()
                .find(|worktree| worktree.id == session.worktree_id)
        })
        .and_then(|worktree| {
            snapshot
                .projects
                .iter()
                .find(|project| project.id == worktree.project_id)
        });
    match project {
        Some(project) => refuse_agent_session(&project.name, &project.path),
        None => Ok(()),
    }
}
