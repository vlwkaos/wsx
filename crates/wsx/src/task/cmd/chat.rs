//! The chats: `say`, `chat`, `search` (docs/tasks.md "Chat host", "Chats").

use super::approve::owner_only;
use crate::cli::load_config;
use crate::cli::PromptSource;
use crate::runtime_util::print_json;
use crate::task::args::ChatCmd;
use crate::task::chat_runner;
use crate::task::{acting_as_chat, actor, launch_chat, open, project_entry};
use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use wsx_core::config::project::load_task_config;
use wsx_core::memory::{backend, index::Target};
use wsx_core::task::chat::{self, Reading, RowKind, Window};
use wsx_core::task::chat_host::{
    pending_approvals, Author, ChatEntry, ChatEvent, ChatRequest, ChatResponse, Party,
};
use wsx_core::task::chats;
use wsx_core::task::owner::{self};
use wsx_core::task::store::ChatDir;
use wsx_core::task::store::{self, TaskDir};
use wsx_core::task::text;
use wsx_core::task::MAX_MESSAGE_BYTES;

pub(crate) fn ensure_lead(project: Option<&str>) -> Result<(bool, ChatDir)> {
    let (name, main) = project_entry(project)?;
    let exe = std::env::current_exe().context("cannot find the wsx binary")?;
    owner::ensure_lead(&name, &main, &exe, None, launch_chat(&main))
}

/// Start the repo's service unless it runs.
pub(crate) fn ensure_repo(project: Option<&str>) -> Result<bool> {
    let (name, main) = project_entry(project)?;
    let exe = std::env::current_exe().context("cannot find the wsx binary")?;
    owner::ensure_repo(&name, &main, &exe, launch_chat(&main))
}

/// `wsx chat say`: to the lead, or to the open chat `to`, from the owner or a chat.
/// `from_chat`: this host's agent sends it (`reply`: as a reply); the sender is the acting chat
/// (the first as `manager`), and for another project (`-p`) its first chat is the one reached.
pub(crate) fn say_command(
    project: Option<&str>,
    to: Option<&str>,
    text: PromptSource,
    (from_chat, reply): (bool, bool),
    json: bool,
) -> Result<()> {
    if reply && !from_chat {
        bail!("--reply answers with --from-chat");
    }
    let text = text.read(MAX_MESSAGE_BYTES)?;
    let (name, main) = project_entry(project)?;
    let project_id = store::project_id(&name, &main);
    let from = match from_chat.then_some(reply) {
        None => None,
        Some(reply) => {
            let sender = actor()
                .chat()
                .filter(|_| acting_as_chat())
                .context("--from-chat is for a chat's agent")?
                .to_string();
            // ^ A chat reaches another project's main chat (broker.rs, policy.rs).
            let own = ChatDir::existing(&sender)?.map(|dir| dir.project_id);
            let own_repo = own.as_deref() == Some(project_id.as_str());
            let target = match (to, own_repo) {
                (Some(to), true) => to.to_string(),
                (None, _) => chats::open_main(&project_id)?.chat,
                (Some(_), false) => {
                    bail!("--from-chat reaches another project's main chat, with no --to")
                }
            };
            if sender == target {
                bail!("--from-chat messages another chat, not itself");
            }
            Some(Author::Peer {
                from: Party::Chat(sender),
                reply,
            })
        }
    };
    let chat = to;
    let exe = std::env::current_exe().context("cannot find the wsx binary")?;
    let sent = from.is_some().then(|| text.clone());
    let response = owner::say(
        &name,
        &main,
        &exe,
        chat,
        launch_chat(&main),
        text,
        from,
        Vec::new(),
        None,
        None,
    )?;
    // ^ A chat's message always answers in JSON: its host logs `sent` from
    // the `text` (broker.rs). ref: docs/tasks.md "Chats"
    if json || sent.is_some() {
        let mut value = serde_json::to_value(&response)?;
        if let Some(text) = sent {
            value["text"] = json!(text);
        }
        print_json(&value)?;
    } else {
        println!(
            "message {}: {}",
            response.id.map_or("-".into(), |id| id.to_string()),
            response.message
        );
    }
    if !response.ok {
        bail!("the chat refused the message: {}", response.message);
    }
    Ok(())
}

/// The conversation after message `after` or around message `around`, as the other chats show
/// it (`chat::read_for`); `bubbles`, the ids of the entries shown as a bubble (the row rule);
/// `asks`, the open questions (docs/tasks.md "Log window"); and `approvals`, the ids this chat owns and shows (`chats::owner`).
pub(crate) fn chat(
    project: Option<&str>,
    chat: Option<&str>,
    (after, around): (Option<u64>, Option<u64>),
    json: bool,
) -> Result<()> {
    let (name, main) = project_entry(project)?;
    let project_id = store::project_id(&name, &main);
    let dir = ChatDir::existing_in(&project_id, chat)?.filter(|dir| dir.project_id == project_id);
    if chat.is_some() && dir.is_none() {
        bail!("the project has no chat {}", chat.unwrap_or_default());
    }
    // ^ A private chat is read by the owner and by itself: no other agent gets its words.
    if let Some(dir) = dir.as_ref().filter(|dir| chats::is_private(dir)) {
        if acting_as_chat() && actor().chat() != Some(dir.name()) {
            bail!("chat {} is private: its words are the owner's", dir.name());
        }
    }
    let window = Window::new(None, after, around);
    let settings = load_task_config(&main).unwrap_or_default();
    let Reading {
        page,
        approvals,
        asks: _,
        tasks: _,
    } = chat::read_for(
        dir.as_ref(),
        (&name, &project_id),
        &settings,
        &window,
        |_| {},
    )?;
    let asks: Vec<u64> = page.asks.iter().map(|ask| ask.id).collect();
    // ^ The owner messages a held lead has not taken into a turn, as the chats show them.
    let waiting = chat::waiting_ids(&page.log);
    if json {
        let bubbles: Vec<u64> = page
            .rows
            .iter()
            .filter(|row| row.kind == RowKind::Message)
            .filter_map(|row| row.id)
            .collect();
        return print_json(&json!({
            "entries": page.entries, "skipped": page.skipped, "asks": asks, "waiting": waiting,
            "bubbles": bubbles,
            "approvals": pending_approvals(&approvals).iter().map(|line| line.id()).collect::<Vec<_>>(),
        }));
    }
    // ^ The lead reads what wsx wrote for its upkeep too; the owner's chat shows none of it.
    let mut lines: Vec<(u64, String)> = page.entries.iter().flat_map(upkeep_lines).collect();
    lines.extend(page.rows.iter().map(|row| {
        let line = match (&row.name, row.id) {
            (Some(name), Some(id)) => {
                let flag = if row.asks {
                    " (asks)"
                } else if row.queued {
                    " (waiting)"
                } else {
                    ""
                };
                format!("[{id}] {name}{flag}: {}", row.text)
            }
            // ^ A dismissed question's line says which reply it was (`thread::dismissed_rows`).
            _ => match row.key.strip_prefix("done-reply-") {
                Some(id) => format!("({} [{id}])", row.text),
                None => format!("({})", row.text),
            },
        };
        (row.unix_ms, line)
    }));
    lines.sort_by_key(|(at, _)| *at);
    for (_, line) in lines {
        println!("{line}");
    }
    Ok(())
}

/// What wsx wrote for its own upkeep, as `(words)` lines: an events message's lines, a new
/// conversation, a usage limit and its end.
fn upkeep_lines(entry: &ChatEntry) -> Vec<(u64, String)> {
    let lines: Vec<String> = match &entry.event {
        ChatEvent::Message {
            from: Author::Events,
            text,
            ..
        } => text.lines().map(str::to_string).collect(),
        ChatEvent::Rotated { tokens, reason } => vec![match reason {
            Some(reason) => format!("New conversation: {reason}"),
            None => format!("New conversation after {tokens} tokens"),
        }],
        ChatEvent::Limit {
            until: Some(until), ..
        } => {
            let until = wsx_core::task::chat::limit_time(until).0;
            vec![format!("paused: usage limit, resumes at {until}")]
        }
        ChatEvent::Limit { until: None, .. } => vec!["resumed".into()],
        _ => Vec::new(),
    };
    lines
        .into_iter()
        .map(|line| (entry.unix_ms, format!("({line})")))
        .collect()
}

/// `wsx chat search <words>`: ranked hits in one project or every registered one, each with
/// the reference to quote it by. ref: docs/tasks.md "Search"
pub(crate) fn search(
    project: Option<&str>,
    words: &str,
    task: Option<&str>,
    all: bool,
    limit: Option<usize>,
    reindex: bool,
    json: bool,
) -> Result<()> {
    let mut only = None;
    if let Some(task) = task {
        let dir = open(project, task)?;
        if words.trim().is_empty() {
            return history(&dir, limit.unwrap_or(HISTORY_LINES), json);
        }
        only = Some(dir.id);
    }
    let current = project_entry(project).ok().map(|(name, _)| name);
    let targets: Vec<Target> = match all {
        true => load_config()?
            .projects
            .iter()
            .map(|project| Target {
                name: project.name.clone(),
                project_id: store::project_id(&project.name, &project.path),
            })
            .collect(),
        false => {
            let (name, main) = project_entry(project)?;
            vec![Target {
                project_id: store::project_id(&name, &main),
                name,
            }]
        }
    };
    let started = Instant::now();
    let found = backend::lines(
        &backend::Engines::configured(),
        &targets,
        current.as_deref(),
        words,
        limit.unwrap_or(SEARCH_HITS),
        reindex,
        only,
    )?;
    if json {
        let mut value = serde_json::to_value(&found)?;
        value["ms"] = json!(started.elapsed().as_millis() as u64);
        return print_json(&value);
    }
    for hit in &found.hits {
        let said = |key: &str| hit.extra.get(key).and_then(Value::as_str);
        let reference =
            said("quote").map_or(hit.slug.clone(), |quote| format!("{}  {quote}", hit.slug));
        let outcome = said("outcome").map_or(String::new(), |o| format!(" [{o}]"));
        println!(
            "{reference}{outcome}  {} {}  {}",
            text::day_of(
                hit.extra
                    .get("unix_ms")
                    .and_then(Value::as_u64)
                    .unwrap_or(0)
            ),
            said("by").unwrap_or_default(),
            said("line").unwrap_or_default()
        );
    }
    for problem in &found.problems {
        eprintln!("skipped {problem}");
    }
    for notice in &found.notices {
        eprintln!("wsx: {notice}");
    }
    if found.hits.is_empty() {
        println!("nothing found in {} records", found.docs);
    }
    Ok(())
}

/// The lines of `wsx chat search --task <n>` shown without `--limit`, and the hits of a search.
pub(crate) const HISTORY_LINES: usize = 40;

pub(crate) const SEARCH_HITS: usize = 10;

/// `wsx chat search --task <n>`: the task's story as dated lines, newest last.
/// ref: docs/tasks.md "Search"
pub(crate) fn history(dir: &TaskDir, limit: usize, json: bool) -> Result<()> {
    let history = wsx_core::task::history::read(dir, limit)?;
    if json {
        return print_json(&serde_json::to_value(&history)?);
    }
    println!("t{} [{}]  {}", history.task, history.outcome, history.title);
    if history.skipped > 0 {
        println!(
            "({} earlier lines left out; --limit shows more)",
            history.skipped
        );
    }
    for entry in &history.entries {
        println!(
            "{} {:<8} {}",
            wsx_core::task::history::stamp(entry.unix_ms),
            entry.label,
            entry.text
        );
    }
    Ok(())
}

/// `wsx chat dismiss <id>`: the owner's; the lead answers a question, it does not close it.
/// ref: docs/tasks.md "Chat host"
pub(crate) fn dismiss(project: Option<&str>, id: u64, json: bool) -> Result<()> {
    owner_only("chat dismiss")?;
    let (name, main) = project_entry(project)?;
    let dir = chats::open_main(&store::project_id(&name, &main))?;
    chat::dismiss(&dir, id, wsx_core::task::now_unix_ms())?;
    let message = format!("reply {id} asks no more");
    if json {
        return print_json(&json!({ "ok": true, "message": message }));
    }
    println!("{message}");
    Ok(())
}

/// `wsx chat read-thread <key>`: the owner read the thread of the root row `key`; it is no longer
/// listed as unread. ref: docs/design/task-threads.md "Threads view"
pub(crate) fn read_thread(
    project: Option<&str>,
    chat: Option<&str>,
    key: &str,
    json: bool,
) -> Result<()> {
    owner_only("chat read-thread")?;
    let (name, main) = project_entry(project)?;
    let project_id = store::project_id(&name, &main);
    let dir = match chat {
        None => chats::open_main(&project_id)?,
        Some(chat) => ChatDir::existing(chat)?
            .filter(|dir| dir.project_id == project_id)
            .with_context(|| format!("the project has no chat {chat}"))?,
    };
    chat::mark_read(&dir, key)?;
    if json {
        return print_json(&json!({ "ok": true }));
    }
    println!("thread {key} read");
    Ok(())
}

/// `wsx chat new|list|close|goal|main`: the owner's; a chat's agent opens and closes a chat when
/// the owner's message of its turn asks (`--owner-said`, as for `land`). ref: docs/tasks.md "Chats"
pub(crate) fn chat_command(action: ChatCmd, project: Option<&str>, json: bool) -> Result<()> {
    match action {
        ChatCmd::New {
            name,
            goal,
            agent,
            private,
            said,
        } => {
            let (project, main) = lifecycle("chat new", project, said.owner_said)?;
            let project_id = store::project_id(&project, &main);
            let goal = goal.as_deref().map(read_goal).transpose()?;
            chats::create(
                &project_id,
                &name,
                goal.as_deref(),
                agent.as_deref(),
                private,
            )?;
            let message = format!("chat {name} is open; `wsx chat say --to {name}` talks to it");
            if json {
                return print_json(&json!({ "chat": name, "state": "open", "message": message }));
            }
            println!("{message}");
            Ok(())
        }
        ChatCmd::List => {
            owner_only("chat list")?;
            let (name, main) = project_entry(project)?;
            let mut rows: Vec<Value> = chats::rows(&store::project_id(&name, &main))
                .iter()
                .map(|row| json!(row))
                .collect();
            for row in &mut rows {
                let socket = row["name"]
                    .as_str()
                    .map(ChatDir::existing)
                    .transpose()?
                    .flatten()
                    .map(|dir| dir.socket_path());
                let answer = socket.and_then(|socket| {
                    wsx_core::task::call_socket::<_, ChatResponse>(
                        &socket,
                        &ChatRequest::Status,
                        Duration::from_secs(2),
                    )
                    .ok()
                });
                // ^ `running`: its host answers; `busy`: a turn of its agent runs now.
                row["running"] = json!(answer.is_some());
                row["busy"] = json!(answer.is_some_and(|answer| answer.busy));
            }
            if json {
                return print_json(&json!({ "chats": rows }));
            }
            for row in &rows {
                println!(
                    "{} {}{}{}",
                    row["name"].as_str().unwrap_or_default(),
                    row["state"].as_str().unwrap_or_default(),
                    row["agent"]
                        .as_str()
                        .map_or(String::new(), |agent| format!(" {agent}")),
                    if row["main"].as_bool() == Some(true) {
                        " main"
                    } else {
                        ""
                    }
                );
            }
            Ok(())
        }
        ChatCmd::Close {
            name,
            apply,
            drop,
            said,
        } => {
            // ^ A private chat's words reach the project only by the owner's own hand.
            if apply || drop {
                owner_only("chat close --apply and --drop")?;
            }
            let (project, main) = lifecycle("chat close", project, said.owner_said)?;
            chat_of_repo(&name, &store::project_id(&project, &main))?;
            let exe = std::env::current_exe().context("cannot find the wsx binary")?;
            if apply {
                let to = (project.as_str(), main.as_path());
                owner::apply_copy(to, &exe, &name, None, launch_chat(&main))?;
            }
            if drop {
                owner::drop_copy(&name)?;
            }
            let closed = owner::close_chat((&project, &main), &exe, &name, launch_chat(&main))?;
            let message = match closed {
                owner::Closed::Handed => format!("chat {name} is closed; its notes stay, its open tasks are the main chat's"),
                owner::Closed::NoMain => format!("chat {name} is closed; its notes stay. {project} has no main chat now: its open tasks have no chat"),
                owner::Closed::ForkUndone => format!("chat {name} is closed before it owned a task: the fork is undone"),
            };
            if json {
                return print_json(&json!({ "chat": name, "state": "closed", "message": message }));
            }
            println!("{message}");
            Ok(())
        }
        ChatCmd::Goal { name, goal, said } => {
            let Some(path) = goal else {
                owner_only("chat goal")?;
                let (project, main) = project_entry(project)?;
                let goal = chats::goal(&chat_of_repo(&name, &store::project_id(&project, &main))?);
                if json {
                    return print_json(&json!({ "chat": name, "goal": goal }));
                }
                println!("{goal}");
                return Ok(());
            };
            // ^ A chat's agent keeps its own goal current; another chat's is the owner's.
            let own = actor().chat() == Some(name.as_str()) && acting_as_chat();
            let (project, main) = match own {
                true => asker_project(&name)?,
                false => lifecycle("chat goal", project, said.owner_said)?,
            };
            chat_of_repo(&name, &store::project_id(&project, &main))?;
            let goal = read_goal(&path)?;
            chats::set_goal(&name, &goal)?;
            let message = match goal.trim().is_empty() {
                true => {
                    format!("chat {name} has no purpose now; its agent reads that at its next turn")
                }
                false => {
                    format!("chat {name} has a new purpose; its agent reads it at its next turn")
                }
            };
            if json {
                return print_json(&json!({ "chat": name, "goal": goal, "message": message }));
            }
            println!("{message}");
            Ok(())
        }
        ChatCmd::Rename { name, title, lead } => {
            owner_only("chat rename")?;
            let (project, main) = project_entry(project)?;
            chat_of_repo(&name, &store::project_id(&project, &main))?;
            let (kept, agent) = chats::rename(&name, title.as_deref(), lead.as_deref())?;
            let shown = title.map(|_| match kept.is_empty() {
                true => format!("chat {name} is shown by its id again"),
                false => format!("chat {name} is shown as {kept:?}; its id stays {name}"),
            });
            let called = lead.map(|_| format!("the agent of chat {name} is called {agent}"));
            let message = [shown, called]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join("; ");
            if json {
                return print_json(
                    &json!({ "chat": name, "title": kept, "lead": agent, "message": message }),
                );
            }
            println!("{message}");
            Ok(())
        }
        ChatCmd::Move { ids, to, said } => {
            let (project, main) = lifecycle("chat move", project, said.owner_said)?;
            let dir = chats::open_main(&store::project_id(&project, &main))?;
            let place = chat::move_entries(&dir, &ids, &to, said.owner_said)?;
            let message = format!("{} moved {place}", ids.len());
            if json {
                return print_json(&json!({ "ok": true, "moved": ids, "message": message }));
            }
            println!("{message}");
            Ok(())
        }
        ChatCmd::Main { name, said } => {
            let (project, main) = lifecycle("chat main", project, said.owner_said)?;
            chats::set_main(&name, &store::project_id(&project, &main))?;
            let message = format!("chat {name} is the main chat of {project}");
            if json {
                return print_json(&json!({ "chat": name, "main": true, "message": message }));
            }
            println!("{message}");
            Ok(())
        }
    }
}

/// The repo of a chat lifecycle or workflow command: the owner's own `-p`; a chat's agent acts in its own
/// repo on the owner's message of its turn. ref: docs/tasks.md "Chats"
pub(super) fn lifecycle(
    command: &str,
    project: Option<&str>,
    said: Option<u64>,
) -> Result<(String, PathBuf)> {
    if !acting_as_chat() {
        return project_entry(project);
    }
    let asker = actor().chat().map(str::to_string).unwrap_or_default();
    let said = crate::task::owner_said(said).with_context(|| {
        format!(
            "wsx {command} is the owner's; a chat's agent runs it when the owner's message of this turn asks: pass --owner-said <id>; nothing was done"
        )
    })?;
    owner::check_owner_said(&asker_project_id(&asker)?, Some(&asker), said)?;
    asker_project(&asker)
}

/// The project (name, main folder) of the chat `asker`.
fn asker_project(asker: &str) -> Result<(String, PathBuf)> {
    crate::task::project_by_id(&asker_project_id(asker)?)
}

fn asker_project_id(asker: &str) -> Result<String> {
    Ok(ChatDir::existing(asker)?
        .context("the asking chat has no folder")?
        .project_id)
}

/// The open chat `name`, which must run in the repo `project_id`.
pub(super) fn chat_of_repo(name: &str, project_id: &str) -> Result<ChatDir> {
    match chats::open_chat(name)? {
        dir if dir.project_id == project_id => Ok(dir),
        _ => bail!("chat {name} runs in another project"),
    }
}

/// A chat's goal from a file, or `-` for standard input.
pub(crate) fn read_goal(path: &Path) -> Result<String> {
    use std::io::Read;
    let mut bytes = Vec::new();
    let limit = chats::MAX_GOAL_BYTES as u64 + 1;
    match path.as_os_str() == "-" {
        true => std::io::stdin().lock().take(limit).read_to_end(&mut bytes),
        false => std::fs::File::open(path)
            .with_context(|| format!("cannot read the goal {}", path.display()))?
            .take(limit)
            .read_to_end(&mut bytes),
    }
    .context("cannot read the goal")?;
    let goal = String::from_utf8(bytes).context("the goal is not UTF-8 text")?;
    chats::checked_goal(&goal)?;
    Ok(goal)
}

/// `wsx chat lead`: start the project's lead, or say that it runs.
pub(crate) fn lead_command(project: Option<&str>, json: bool) -> Result<()> {
    let (started, dir) = ensure_lead(project)?;
    let state = if started { "started" } else { "running" };
    if json {
        let (_, main) = project_entry(project)?;
        let settings = load_task_config(&main).map_err(|error| anyhow::anyhow!(error))?;
        let name = chats::lead_name(&dir, settings.lead_name.as_deref());
        print_json(&json!({ "state": state, "socket": dir.socket_path(), "name": name }))
    } else {
        println!("lead {state}");
        Ok(())
    }
}

/// `wsx task boundary-profile`: the lead's Seatbelt profile (hidden; the boundary scenario).
pub(crate) fn boundary_profile(project: Option<&str>, untrusted: bool) -> Result<()> {
    let (name, main) = project_entry(project)?;
    chat_runner::print_profile(&name, &main, untrusted)
}
