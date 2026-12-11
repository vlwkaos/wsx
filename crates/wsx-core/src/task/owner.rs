//! What the owner does through a project's lead: start it, talk to it, and decide
//! its approval requests. Shared by `wsx task` and the web client.
//! ref: docs/tasks.md "Chat host", "Approvals"

use super::chat_host::{
    pending_approvals, waiting_approvals, ApprovalAction, ApprovalLine, ChatRequest, ChatResponse,
    DecisionResult, DecisionState,
};
use super::store::{self, ChatDir, TaskDir};
use super::{call_socket, now_unix_ms, MAX_MESSAGE_BYTES};
use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Set to `chat:<name>` (`Actor`) for a chat's agent; its commands then ask instead of acting.
pub const ACTOR_ENV: &str = "WSX_TASK_ACTOR";

/// Whether a chat's agent runs this command: any value of `ACTOR_ENV`, also one this wsx does
/// not read as a chat. The one question every command guard asks.
/// ^ A guard against the agents' mistakes, not a security boundary: anything that runs commands
/// as the owner can unset it (docs/tasks.md "Approvals").
pub fn acting_as_chat() -> bool {
    std::env::var_os(ACTOR_ENV).is_some_and(|actor| !actor.is_empty())
}
pub const HOST_TIMEOUT: Duration = Duration::from_secs(15);
/// A landing rebases the branch onto the default branch before the host answers.
pub const LAND_TIMEOUT: Duration = Duration::from_secs(300);
const MANAGER_START_WAIT: Duration = Duration::from_secs(10);
/// Most characters of an action's answer kept in its decision.
const MAX_OUTCOME_CHARS: usize = 1000;

/// Start the open chat's host (the repo's main chat when `chat` is none), and the repo's
/// service when that is not running either, unless they answer. True when the chat's host was
/// started. `launch` creates the hidden session (its label, `task-<chat>` or
/// `task-repo-<repo-id>`) in the main checkout with the given argv; the CLI may start wsxd for
/// it, the web client never does.
pub fn ensure_lead(
    name: &str,
    main: &Path,
    wsx: &Path,
    chat: Option<&str>,
    launch: impl Fn(String, Vec<String>) -> Result<()>,
) -> Result<(bool, ChatDir)> {
    let project_id = store::project_id(name, main);
    let dir = match chat {
        None => super::chats::open_main(&project_id)?,
        Some(chat) => super::chats::open_chat(chat)?,
    };
    let status =
        || call_socket::<_, ChatResponse>(&dir.socket_path(), &ChatRequest::Status, HOST_TIMEOUT);
    // ^ The service of a chat's own repo; another repo's runs on its own.
    if dir.project_id == project_id {
        ensure_repo(name, main, wsx, &launch)?;
    }
    // ^ A host hung in a turn under an older wsx is closed and started again here.
    if let Ok(answer) = status() {
        if !super::replace::close_hung_chat(&dir, main, &answer)? {
            return Ok((false, dir));
        }
    }
    let _start = store::lock_start(&dir.socket_path())?;
    if status().is_ok() {
        return Ok((false, dir));
    }
    let mut argv = vec![wsx.to_string_lossy().into_owned()];
    argv.extend(dir.host_args());
    let label = format!("task-{}", dir.name());
    super::close_left_session(&label, main);
    launch(label.clone(), argv).context("the chat did not start; no session was left running")?;
    let deadline = Instant::now() + MANAGER_START_WAIT;
    while Instant::now() < deadline {
        if status().is_ok() {
            return Ok((true, dir));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    bail!(
        "the session started but its host does not answer; look at session {label} in {}",
        main.display()
    )
}

/// The session label of a repo's service.
pub fn repo_label(project_id: &str) -> String {
    format!("task-repo-{project_id}")
}

/// Start the repo's service, `wsx task repo-host <repo-id>`, unless it answers. One that is
/// running but answers nothing is closed and started again when `replace_hung` is set (the
/// sweep after a deploy); `ensure_lead` leaves it to that sweep. True when it started one.
pub fn ensure_repo(
    name: &str,
    main: &Path,
    wsx: &Path,
    launch: impl Fn(String, Vec<String>) -> Result<()>,
) -> Result<bool> {
    ensure_repo_with(name, main, wsx, launch, false)
}

pub fn ensure_repo_with(
    name: &str,
    main: &Path,
    wsx: &Path,
    launch: impl Fn(String, Vec<String>) -> Result<()>,
    replace_hung: bool,
) -> Result<bool> {
    let project_id = store::project_id(name, main);
    let socket = store::repo_socket(&project_id)?;
    let status =
        || call_socket::<_, ChatResponse>(&socket, &ChatRequest::Status, HOST_TIMEOUT).is_ok();
    if status() {
        return Ok(false);
    }
    // ^ Another start may have won the lock: its host answers now.
    let _start = store::lock_start(&socket)?;
    if status() {
        return Ok(false);
    }
    let args = ["task", "repo-host", project_id.as_str()];
    let label = repo_label(&project_id);
    if let Some(pid) = super::replace::host_pid(&args) {
        // ^ The service's own sweep never closes the service it runs in.
        if !replace_hung || pid as u32 == std::process::id() {
            return Ok(false);
        }
        let _ = super::close_session(&label, main);
        super::replace::stop_tree(Some(pid));
        // SAFETY: a signal to a process of this user; the host ends on it.
        unsafe { libc::kill(pid, libc::SIGTERM) };
    }
    let mut argv = vec![wsx.to_string_lossy().into_owned()];
    argv.extend(args.map(String::from));
    super::close_left_session(&label, main);
    launch(label.clone(), argv)
        .context("the repo service did not start; no session was left running")?;
    let deadline = Instant::now() + MANAGER_START_WAIT;
    while Instant::now() < deadline {
        if status() {
            return Ok(true);
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    bail!(
        "the session started but the repo service does not answer; look at session {label} in {}",
        main.display()
    )
}

/// Give the lead, or the open chat `chat`, a message, starting it first when needed.
/// `from` is another lead or chat; none is the owner. `short`: an events message's lines
/// as the chat shows them.
#[allow(clippy::too_many_arguments)]
pub fn say(
    name: &str,
    main: &Path,
    wsx: &Path,
    chat: Option<&str>,
    launch: impl Fn(String, Vec<String>) -> Result<()>,
    text: String,
    from: Option<super::chat_host::Author>,
    short: Vec<super::chat_host::Short>,
    quote: Option<super::chat_host::Quote>,
    thread: Option<super::chat_host::Thread>,
) -> Result<ChatResponse> {
    send_starting(
        || Ok(ensure_lead(name, main, wsx, chat, &launch)?.1.socket_path()),
        &ChatRequest::Say {
            text,
            from,
            short,
            quote,
            thread,
        },
    )
}

/// Send `request` to the chat host `start` answers with. A host that answered the start check
/// may leave (idle past its linger) before the request reaches it: on an error that says it did
/// not take the request (`not_taken`), `start` starts it again. A host counts what it takes as
/// activity, so it does not leave idle before it answers; one that dies or execs a new binary
/// between logging a message and answering would get it twice.
fn send_starting(
    mut start: impl FnMut() -> Result<PathBuf>,
    request: &ChatRequest,
) -> Result<ChatResponse> {
    let mut tries = 0;
    loop {
        match call_socket(&start()?, request, HOST_TIMEOUT) {
            Err(error) if tries < 2 && super::not_taken(&error) => tries += 1,
            answer => return answer,
        }
    }
}

/// How a chat closed: its hand-back reached the main chat, there is no main chat to take its
/// open tasks, or it was a fork that owned no task and the fork is undone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Closed {
    Handed,
    NoMain,
    ForkUndone,
}

/// Apply what a private chat's copy changed to the project (`private_copy::apply`): the web,
/// the TUI and `wsx chat close --apply` call this. A conflict is also told to the chat, whose
/// agent can bring its copy up to date. Returns how many files were written.
pub fn apply_copy(
    project: (&str, &Path),
    wsx: &Path,
    name: &str,
    seen: Option<&str>,
    launch: impl Fn(String, Vec<String>) -> Result<()>,
) -> Result<usize> {
    let dir = super::chats::open_chat(name)?;
    // ^ What its agent writes after Apply has read the copy would go with the copy.
    let status =
        call_socket::<_, ChatResponse>(&dir.socket_path(), &ChatRequest::Status, HOST_TIMEOUT);
    if status.is_ok_and(|status| status.busy) {
        bail!("not applied: chat {name} is at work; apply when its turn ends");
    }
    match super::private_copy::apply(&dir, seen) {
        Ok(files) => {
            // ^ The files are written: a note that cannot be appended does not undo them.
            let _ = copy_ended(&dir, true, files);
            Ok(files)
        }
        Err(error) => {
            if let Some(conflict) = error.downcast_ref::<super::private_copy::Conflict>() {
                let text = format!(
                    "Apply was refused: the project changed {} since your copy was made. Bring \
                     your copy up to date (`git pull` in it), keeping your change. A change the \
                     owner has not committed is not pulled: say so to the owner.",
                    conflict.0.join(", ")
                );
                let short = super::chat_host::Short::event("Apply was refused", true);
                // ^ The refusal stands whether the chat hears it or not.
                let _ = say(
                    project.0,
                    project.1,
                    wsx,
                    Some(name),
                    launch,
                    text,
                    Some(super::chat_host::Author::Events),
                    vec![short],
                    None,
                    None,
                );
            }
            Err(error)
        }
    }
}

/// Drop a private chat's copy and its changes. Returns how many files it had changed.
pub fn drop_copy(name: &str) -> Result<usize> {
    let dir = super::chats::open_chat(name)?;
    let files = super::private_copy::discard(&dir)?;
    copy_ended(&dir, false, files)?;
    Ok(files)
}

fn copy_ended(dir: &ChatDir, applied: bool, files: usize) -> Result<()> {
    if files > 0 {
        dir.append(super::chat_host::ChatEvent::CopyEnded {
            applied,
            files: files as u32,
        })?;
    }
    Ok(())
}

/// Close the open chat `name` of the repo (`wsx chat close`, the web's and the TUI's Close
/// chat) and hand it back: its goal, open tasks and last decisions go to the repo's main chat
/// as one message of wsx, which the main chat reads with no turn. The open tasks are the main
/// chat's from then on (`chats::owner`). Closing the main chat leaves the repo with none, and
/// its open tasks have no chat (`NoMain`). A fork that owned no task is undone instead
/// (`ForkUndone`). ref: docs/tasks.md "Chats", "Lead"
pub fn close_chat(
    project: (&str, &Path),
    wsx: &Path,
    name: &str,
    launch: impl Fn(String, Vec<String>) -> Result<()>,
) -> Result<Closed> {
    // ^ A fork closed before it owned a task is undone: the chat it came from is told in a note
    // that no turn reads, and nothing is handed back (its goal would be forked again).
    let dir = super::chats::open_chat(name)?;
    let fork = super::chats::unstarted_fork(&dir)?;
    let text = fork.is_none().then(|| super::chats::hand_back(&dir));
    let main = super::chats::close(name)?;
    if let Some(from) = fork {
        // ^ Both logs note it: the fork's own, so a reopen of the name closes as any chat.
        let undone = super::chat_host::ChatEvent::ForkUndone {
            to: name.to_string(),
        };
        dir.append(undone.clone())?;
        if let Some(origin) = ChatDir::existing(&from)? {
            origin.append(undone)?;
        }
        return Ok(Closed::ForkUndone);
    }
    let (Some(main), Some(text)) = (main, text) else {
        return Ok(Closed::NoMain);
    };
    let short = super::chat_host::Short::event(
        format!("Chat {name} closed; its open tasks are yours"),
        false,
    );
    say(
        project.0,
        project.1,
        wsx,
        Some(&main),
        launch,
        text,
        Some(super::chat_host::Author::Events),
        vec![short],
        None,
        None,
    )
    .map(|_| Closed::Handed)
    .context("the chat is closed, but its hand-back did not reach the main chat")
}

/// The goal of a chat forked from the owner's message `text`: its first line, at most 200
/// characters, so the new chat's purpose is the owner's own words.
pub fn fork_goal(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default()
        .chars()
        .take(200)
        .collect()
}

/// Fork the owner's message `message` of chat `origin` (its `text`, from that chat's log) into
/// the new chat `name` of the project: the new chat's goal is `fork_goal`, and it starts on the
/// message as the owner's own words. The name is taken by making its folder, so a used name is
/// refused and two forks at once cannot share one; `origin` notes the fork before the message
/// goes. When the message does not reach the new chat, its host stops, it closes and both logs
/// say the fork is undone. Returns the new chat's goal and the message's id there.
/// The one fork: the owner's `/new` through the router. ref: docs/tasks.md "Lead"
#[allow(clippy::too_many_arguments)]
pub fn fork(
    project: (&str, &Path),
    wsx: &Path,
    launch: impl Fn(String, Vec<String>) -> Result<()>,
    origin: &ChatDir,
    message: u64,
    text: String,
    name: &str,
    agent: Option<&str>,
) -> Result<(String, Option<u64>)> {
    use super::chat_host::{Author, ChatEvent};
    let name = super::chats::checked_name(name)?;
    let goal = fork_goal(&text);
    if goal.is_empty() {
        bail!("the message has no words to fork; nothing was done");
    }
    // ^ Private as every chat folder (`store::create_private_dir`).
    let made = {
        use std::os::unix::fs::DirBuilderExt;
        std::fs::DirBuilder::new()
            .mode(0o700)
            .create(store::chats_root().join(name))
    };
    if let Err(error) = made {
        match error.kind() {
            std::io::ErrorKind::AlreadyExists => {
                bail!("chat {name} was opened before: a fork needs a new name; nothing was done")
            }
            _ => bail!("cannot make the folder of chat {name}: {error}; nothing was done"),
        }
    }
    origin.append(ChatEvent::Forked {
        to: name.to_string(),
        message,
    })?;
    let project_id = store::project_id(project.0, project.1);
    // ^ A fork of a private chat is private, on its agent: its first words stay on this Mac.
    let private = super::chats::is_private(origin);
    let own_agent = private.then(|| super::chats::entry_name(origin)).flatten();
    let agent = agent.or(own_agent.as_deref());
    let dir = super::chats::create(&project_id, name, Some(&goal), agent, private)?;
    let sent = dir
        .append(ChatEvent::ForkedFrom {
            from: origin.name().to_string(),
            message,
        })
        .and_then(|()| {
            say(
                project.0,
                project.1,
                wsx,
                Some(name),
                launch,
                text,
                // ^ The owner's words, already routed: `Owner`, so no router moves them again.
                Some(super::chat_host::Author::Owner),
                Vec::new(),
                None,
                None,
            )
        });
    // ^ The fork stands once the message is in the new chat's log, also when the answer did not
    // come back in time (a host that took it, then was slow).
    let arrived = || {
        dir.read_log().ok().and_then(|log| {
            log.into_iter().find_map(|entry| match entry.event {
                ChatEvent::Message {
                    id,
                    from: Author::Owner,
                    ..
                } => Some(id),
                _ => None,
            })
        })
    };
    let id = match sent {
        Ok(response) if response.ok => response.id,
        failed => {
            let Some(id) = arrived() else {
                let why = match failed {
                    Ok(response) => response.message,
                    Err(error) => format!("{error:#}"),
                };
                // ^ No half fork runs: its host stops, the chat closes (its name stays used) and
                // both logs say the fork is undone.
                let _ = super::replace::stop_host(&dir, project.1);
                let _ = super::chats::close(name);
                let undone = ChatEvent::ForkUndone {
                    to: name.to_string(),
                };
                let _ = dir.append(undone.clone());
                let _ = origin.append(undone);
                bail!("the fork to {name} did not start: {why}; chat {name} is closed");
            };
            Some(id)
        }
    };
    Ok((goal, id))
}

/// Ask the repo's main chat to write to the owner with no turn, starting its host first. An
/// error when its host does not start, `ok: false` with `busy` while a turn runs.
#[allow(clippy::too_many_arguments)]
pub fn post(
    name: &str,
    main: &Path,
    wsx: &Path,
    launch: impl Fn(String, Vec<String>) -> Result<()>,
    event: String,
    text: String,
    level: Option<super::chat_host::Level>,
) -> Result<ChatResponse> {
    send_starting(
        || Ok(ensure_lead(name, main, wsx, None, &launch)?.1.socket_path()),
        &ChatRequest::Post { event, text, level },
    )
}

/// Ask the repo's service to send `why` as an event to `chat` (the main chat when none) at
/// `at_ms`, in place of that chat's last check-in. It starts the service when needed.
pub fn checkin(
    name: &str,
    main: &Path,
    wsx: &Path,
    launch: impl Fn(String, Vec<String>) -> Result<()>,
    chat: Option<String>,
    at_ms: u64,
    why: String,
) -> Result<ChatResponse> {
    ensure_repo(name, main, wsx, launch)?;
    call_socket(
        &store::repo_socket(&store::project_id(name, main))?,
        &ChatRequest::Checkin { at_ms, why, chat },
        HOST_TIMEOUT,
    )
}

pub fn action_name(action: ApprovalAction) -> &'static str {
    match action {
        ApprovalAction::Land => "land",
        ApprovalAction::Deploy => "deploy",
        ApprovalAction::Release => "release",
        ApprovalAction::Discard => "close --discard",
        ApprovalAction::Push => "push",
        ApprovalAction::Project => "project add",
        ApprovalAction::Run => "run",
    }
}

/// A character that could make a shown command read as another: a control, a format (zero
/// width, bidi) or a line break. `wsx project run` refuses words with one.
pub fn misleading_char(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}' | '\u{2028}' | '\u{2029}')
}

/// A word with each misleading character written as its escape, so the card shows what runs.
pub fn shown_word(word: &str) -> String {
    word.chars()
        .map(|c| match misleading_char(c) {
            true => c.escape_unicode().to_string(),
            false => c.to_string(),
        })
        .collect()
}

/// A run's command as one line the owner reads: each word as given, quoted when it holds a
/// space, a quote or nothing.
pub fn command_line(argv: &[String]) -> String {
    argv.iter()
        .map(|word| shown_word(word))
        .map(|word| {
            if !word.is_empty()
                && !word
                    .chars()
                    .any(|c| c.is_whitespace() || matches!(c, '\'' | '"' | '\\' | '$' | '`'))
            {
                word.clone()
            } else {
                format!("'{}'", word.replace('\'', "'\\''"))
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// An approval request as the action it asks for, never its id: "Approve land #3",
/// "Approve release", "Approve deploy". A push names what it carries: "Approve push #319
/// #320 (9 commits)", else the commit. ref: docs/web-client-tasks.md
pub fn approval_label(request: &ApprovalLine) -> String {
    let ApprovalLine::Request {
        action,
        task,
        commit,
        lease,
        tasks,
        commits,
        path,
        run,
        ..
    } = request
    else {
        return String::new();
    };
    // ^ A run names its command; why it asks is the card's second line.
    if let Some(run) = run {
        return format!("Approve run: {}", command_line(&run.argv));
    }
    let verb = match action {
        ApprovalAction::Discard => "discard",
        ApprovalAction::Push if lease.is_some() => "force push",
        other => action_name(*other),
    };
    let mut label = match (task, action, commit) {
        (Some(task), ..) => format!("Approve {verb} #{task}"),
        // ^ A project add names the folder; the URL is the card's second line.
        _ if path.is_some() => format!("Approve {verb} {}", path.as_deref().unwrap_or_default()),
        // ^ A push with no landed task names the commit: "Approve force push 1a2b3c4d5e6f".
        (None, ApprovalAction::Push, Some(commit)) if tasks.is_empty() => {
            format!("Approve {verb} {}", super::view::short_commit(commit))
        }
        _ => format!("Approve {verb}"),
    };
    for task in tasks.iter().take(MAX_LABEL_TASKS) {
        label += &format!(" #{task}");
    }
    if tasks.len() > MAX_LABEL_TASKS {
        label += &format!(" +{} more", tasks.len() - MAX_LABEL_TASKS);
    }
    match commits {
        Some(1) => label += " (1 commit)",
        Some(count) => label += &format!(" ({count} commits)"),
        None => {}
    }
    label
}

/// A request the owner approved in the chat that waits for task `after` to land, in words:
/// "release after #382, approved by the owner". ref: docs/tasks.md "Approvals"
pub fn waiting_label(request: &ApprovalLine) -> String {
    let after = match request {
        ApprovalLine::Request {
            after: Some(after), ..
        } => *after,
        _ => return String::new(),
    };
    let label = approval_label(request);
    format!(
        "{} after #{after}, approved by the owner",
        label.strip_prefix("Approve ").unwrap_or(&label)
    )
}

/// Most task numbers a push label lists before "+n more".
const MAX_LABEL_TASKS: usize = 8;

/// What a push of `to` brings to origin, whose tip is `from` (none: a branch origin lacks):
/// the landed tasks (by number) whose landed commit lies in `from..to`, and the commits.
/// Commits carry no task ids, so a task is matched by the `Landed` entry of its log.
pub fn carried(
    project_id: &str,
    main: &Path,
    from: Option<&str>,
    to: &str,
) -> Result<(Vec<u32>, u32)> {
    let commits = super::copy::commits_after(main, from, to)?;
    let on = |commit: &str, tip: &str| super::copy::is_ancestor(main, commit, tip).unwrap_or(false);
    let mut tasks = Vec::new();
    for id in store::task_numbers(project_id)? {
        let Ok(dir) = TaskDir::open(project_id, id) else {
            continue;
        };
        if dir
            .read_record()
            .map_or(true, |record| record.state != super::TaskState::Landed)
        {
            continue;
        }
        let landed = dir.last_entry(|entry| match &entry.event {
            super::LogEvent::Landed { commit } => Some(commit.clone()),
            _ => None,
        });
        if let Ok(Some(commit)) = landed {
            if on(&commit, to) && !from.is_some_and(|from| on(&commit, from)) {
                tasks.push(id);
            }
        }
    }
    Ok((tasks, commits))
}

/// A decided request in words, from its label: "Approved land #3", "Denied land #4",
/// "Dropped land #4: #4 is closed".
pub fn decision_words(label: &str, approved: bool, result: &DecisionResult) -> String {
    match (approved, result.state) {
        (true, _) => label.replacen("Approve", "Approved", 1),
        (false, DecisionState::Dropped) => {
            let dropped = label.replacen("Approve", "Dropped", 1);
            format!("{dropped}: {}", result.why())
        }
        (false, _) => label.replacen("Approve", "Denied", 1),
    }
}

/// An approval as its bubble draws it: Deny and Approve while it waits, then one line of what
/// came of it, in every place that shows the bubble. ref: docs/tasks.md "Approvals"
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct Asked {
    pub approval: String,
    pub label: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub task: Option<u32>,
    /// The line in the buttons' place: what came of it, or what it waits for; none while the
    /// owner decides.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub failed: bool,
    /// When it came to its outcome, else when it was asked.
    pub unix_ms: u64,
    #[serde(skip)]
    pub asked_unix_ms: u64,
}

/// Every request of `lines` with its state, the oldest first.
pub fn asked(lines: &[ApprovalLine]) -> Vec<Asked> {
    let requests = lines.iter().filter_map(|line| match line {
        ApprovalLine::Request {
            id,
            task,
            after,
            unix_ms,
            ..
        } => Some((line, id, *task, *after, *unix_ms)),
        _ => None,
    });
    // ^ The newest `Ran` and decision of each request, in one pass: the log keeps them all.
    let (mut ran_of, mut decided_of) = (HashMap::new(), HashMap::new());
    for line in lines {
        match line {
            ApprovalLine::Ran {
                id, exit, unix_ms, ..
            } => {
                ran_of.insert(id, (*exit, *unix_ms));
            }
            ApprovalLine::Decision {
                id,
                approved,
                result,
                unix_ms,
                ..
            } => {
                decided_of.insert(id, (*approved, result, *unix_ms));
            }
            ApprovalLine::Request { .. } => {}
        }
    }
    requests
        .map(|(request, id, task, after, asked_at)| {
            let label = approval_label(request);
            let ran = ran_of.get(id).copied();
            let decided = decided_of.get(id).copied();
            let (done, failed, at) = match decided {
                Some((approved, result, at)) => {
                    let (words, failed) = outcome_words(&label, approved, result, ran.map(|r| r.0));
                    (Some(words), failed, ran.map_or(at, |ran| ran.1))
                }
                None => (
                    after.map(|task| format!("{label} · runs when #{task} lands")),
                    false,
                    asked_at,
                ),
            };
            Asked {
                approval: id.clone(),
                label,
                task,
                done,
                failed,
                unix_ms: at,
                asked_unix_ms: asked_at,
            }
        })
        .collect()
}

/// The words a decided approval leaves, and whether it failed. `ran`: an approved run's exit.
fn outcome_words(
    label: &str,
    approved: bool,
    result: &DecisionResult,
    ran: Option<Option<i32>>,
) -> (String, bool) {
    let words = decision_words(label, approved, result);
    match (approved, ran, result.state) {
        (true, Some(Some(0)), _) => (words, false),
        (true, Some(exit), _) => {
            let end = exit.map_or_else(|| "a signal".into(), |code| format!("exit {code}"));
            (format!("{words} · failed ({end})"), true)
        }
        (true, None, DecisionState::Failed) => (format!("{words} · {}", result.outcome), true),
        // ^ An approved run under way: its `Ran` line says how it ends.
        (true, None, DecisionState::Running) if result.outcome.starts_with("running in ") => {
            (format!("{words} · running"), false)
        }
        (true, None, DecisionState::NotRun) => {
            (format!("{label} did not run: {}", result.outcome), true)
        }
        _ => (words, false),
    }
}

/// Why a pending request no longer applies: its task left or moved past the revision it
/// names. ref: docs/tasks.md "Approvals"
pub fn stale_reason(request: &ApprovalLine, record: &super::TaskRecord) -> Option<String> {
    let ApprovalLine::Request { task, revision, .. } = request else {
        return None;
    };
    let task = (*task)?;
    if !record.state.is_open() {
        return Some(format!("#{task} is {}", record.state.as_str()));
    }
    revision
        .filter(|revision| *revision != record.revision)
        .map(|revision| format!("#{task} moved from r{revision} to r{}", record.revision))
}

/// What the newest decision on request `id` says, if it was decided.
pub fn decided_outcome<'a>(lines: &'a [ApprovalLine], id: &str) -> Option<&'a str> {
    lines.iter().rev().find_map(|line| match line {
        ApprovalLine::Decision {
            id: decided,
            result,
            ..
        } if decided == id => Some(result.outcome.as_str()),
        _ => None,
    })
}

/// The pending request `id`. A request that was decided answers with its outcome ("dropped;
/// replaced by a170"), and nothing runs.
pub fn find_request<'a>(lines: &'a [ApprovalLine], id: &str) -> Result<&'a ApprovalLine> {
    pending_approvals(lines)
        .into_iter()
        .find(|line| matches!(line, ApprovalLine::Request { id: pending, .. } if pending == id))
        .with_context(|| {
            let decided = decided_outcome(lines, id);
            let waiting = waiting_approvals(lines)
                .into_iter()
                .find_map(|line| match line {
                    ApprovalLine::Request {
                        id: waiting,
                        after: Some(after),
                        ..
                    } if waiting == id => Some(*after),
                    _ => None,
                });
            match (decided, waiting) {
                (_, Some(after)) => format!(
                    "approval {id} was approved by the owner's message; it runs when #{after} lands"
                ),
                (Some(outcome), _) => format!("approval {id} was decided: {outcome}; nothing ran"),
                (None, _) => {
                    format!("no pending approval {id}; `wsx chat ledger` lists the pending ones")
                }
            }
        })
}

/// What an approved action did.
pub struct Approved {
    pub decided: DecisionResult,
    /// The action's own `--json` answer, or null.
    pub result: serde_json::Value,
}

impl Approved {
    /// It ran, or is under way.
    pub fn ok(&self) -> bool {
        matches!(
            self.decided.state,
            DecisionState::Done | DecisionState::Running
        )
    }
}

/// Run an approved request's action as its own `wsx task` command, without the actor
/// mark, and record the decision. A task that moved past the requested revision is
/// recorded as not run and is an error.
pub fn approve(name: &str, main: &Path, id: &str, wsx: &Path) -> Result<Approved> {
    let project_id = store::project_id(name, main);
    let lines = store::read_approvals(&project_id)?;
    run_request(
        name,
        main,
        &project_id,
        find_request(&lines, id)?.clone(),
        wsx,
    )
}

/// Run a request that waited for its `after` task, once that task has landed: the same run
/// as `approve`, its decision naming the owner's message. Refused while the task is open.
/// ref: docs/tasks.md "Approvals"
pub fn approve_waiting(name: &str, main: &Path, id: &str, wsx: &Path) -> Result<Approved> {
    let project_id = store::project_id(name, main);
    let lines = store::read_approvals(&project_id)?;
    let request = waiting_approvals(&lines)
        .into_iter()
        .find(|line| line.id() == id)
        .with_context(|| format!("no waiting approval {id}"))?
        .clone();
    if let ApprovalLine::Request {
        after: Some(after), ..
    } = &request
    {
        let state = TaskDir::open(&project_id, *after)?.read_record()?.state;
        if state != super::TaskState::Landed {
            bail!("#{after} is {}, not landed; {id} waits", state.as_str());
        }
    }
    run_request(name, main, &project_id, request, wsx)
}

fn run_request(
    name: &str,
    main: &Path,
    project_id: &str,
    request: ApprovalLine,
    wsx: &Path,
) -> Result<Approved> {
    let ApprovalLine::Request {
        id,
        action,
        task,
        revision,
        commit,
        lease,
        path,
        url,
        said: owner_said,
        run,
        ..
    } = request
    else {
        unreachable!("only requests run");
    };
    let id = id.as_str();
    if action == ApprovalAction::Run {
        return start_run(name, main, project_id, id, run.as_ref(), wsx, owner_said);
    }
    // ^ The owner approves one revision: a task that moved on needs a new request.
    if let (Some(task), Some(revision)) = (task, revision) {
        let now = TaskDir::open(project_id, task)?.read_record()?.revision;
        if now != revision {
            let outcome = format!("not run: #{task} moved from r{revision} to r{now}; ask again");
            let result = DecisionResult::new(DecisionState::NotRun, outcome.as_str());
            decide(project_id, id, true, None, result, owner_said)?;
            bail!("{outcome}");
        }
    }
    // ^ Land and discard are `wsx task` commands; the rest are `wsx project`'s.
    let group = match action {
        ApprovalAction::Land | ApprovalAction::Discard => "task",
        _ => "project",
    };
    let mut argv: Vec<String> = vec![group.into()];
    match action {
        ApprovalAction::Land => {
            argv.extend(["land".into(), task.unwrap_or_default().to_string()]);
        }
        ApprovalAction::Discard => argv.extend([
            "close".into(),
            task.unwrap_or_default().to_string(),
            "--discard".into(),
        ]),
        ApprovalAction::Project => {
            argv.extend(["add".into(), path.unwrap_or_default()]);
            if let Some(url) = url {
                argv.extend(["--clone".into(), url]);
            }
        }
        ApprovalAction::Run => unreachable!("a run starts in a session (start_run)"),
        ApprovalAction::Push => {
            argv.push("push".into());
            // ^ No commit: the default branch tip at run time (a push that waited for a land).
            if let Some(commit) = commit {
                argv.extend(["--commit".into(), commit]);
            }
            // ^ The owner approved a rewrite over the origin tip the request saw, no other.
            if let Some(lease) = lease {
                argv.extend(["--force".into(), format!("--lease={lease}")]);
            }
        }
        ApprovalAction::Deploy | ApprovalAction::Release => {
            // ^ An approved run waits for a running deploy or release, as a land's deploy does.
            argv.extend([action_name(action).into(), "--approved".into()]);
            if let Some(commit) = commit {
                argv.extend(["--commit".into(), commit]);
            }
            // ^ The owner's message asked for it, as it would a release now: open To check
            // items stay on the release.
            if owner_said.is_some() && action == ApprovalAction::Release {
                argv.push("--checks-waived".into());
            }
        }
    }
    argv.extend(["-p".into(), name.into(), "--json".into()]);
    let output = std::process::Command::new(wsx)
        .args(&argv)
        .env_remove(ACTOR_ENV)
        .stdin(std::process::Stdio::null())
        .output()
        .context("cannot run the approved action")?;
    let result: serde_json::Value =
        serde_json::from_slice(&output.stdout).unwrap_or(serde_json::Value::Null);
    let said = result["message"]
        .as_str()
        .map(str::to_string)
        .or_else(|| {
            result["state"]
                .as_str()
                .map(|state| format!("state {state}"))
        })
        .unwrap_or_else(|| String::from_utf8_lossy(&output.stderr).trim().to_string());
    let (state, word) = if output.status.success() {
        (DecisionState::Done, "done")
    } else {
        (DecisionState::Failed, "failed")
    };
    let decided = DecisionResult::new(state, format!("{word}: {said}"));
    decide(project_id, id, true, None, decided.clone(), owner_said)?;
    Ok(Approved { decided, result })
}

/// The session an approved run's command runs in.
pub fn run_session(id: &str) -> String {
    format!("run-{id}")
}

/// The decision of a run that starts: where it runs, and its command.
fn running_in_session(id: &str, argv: &[String]) -> DecisionResult {
    DecisionResult::new(
        DecisionState::Running,
        format!(
            "running in session {}: {}",
            run_session(id),
            command_line(argv)
        ),
    )
}

/// Start an approved run in a session of the project's main checkout: the pane runs
/// `wsx task ran <id>`, which runs the request's own command on the pane's terminal, so the
/// owner watches it and answers a prompt (`sudo`) there. The decision says where it runs;
/// its end is a `Ran` line. ref: docs/tasks.md "Approved runs"
fn start_run(
    name: &str,
    main: &Path,
    project_id: &str,
    id: &str,
    run: Option<&super::chat_host::RunSpec>,
    wsx: &Path,
    owner_said: Option<u64>,
) -> Result<Approved> {
    let Some(run) = run else {
        let outcome = "not run: the request names no command";
        let result = DecisionResult::new(DecisionState::NotRun, outcome);
        decide(project_id, id, true, None, result, owner_said)?;
        bail!("{outcome}");
    };
    let (config, _) = crate::config::global::GlobalConfig::load()?;
    let argv = vec![
        wsx.display().to_string(),
        "task".into(),
        "ran".into(),
        id.into(),
        "-p".into(),
        name.into(),
    ];
    // ^ The decision comes first: the pane's `ran` refuses a request that is not approved.
    let decided = running_in_session(id, &run.argv);
    decide(project_id, id, true, None, decided.clone(), owner_said)?;
    let started = crate::ops::create_session_launch(
        &crate::runtime::Client::local(),
        &config,
        main,
        run_session(id),
        argv,
        None,
    );
    match started {
        Ok(_) => Ok(Approved {
            decided,
            result: serde_json::Value::Null,
        }),
        // ^ No pane, no run: its end says so, and the asker hears it as it hears any end.
        Err(error) => {
            let said = format!("not run: no session started ({error:#})");
            store::append_approval(
                project_id,
                ApprovalLine::Ran {
                    id: id.into(),
                    exit: None,
                    tail: said.clone(),
                    unix_ms: now_unix_ms(),
                },
            )?;
            Ok(Approved {
                decided: DecisionResult::new(DecisionState::NotRun, said),
                result: serde_json::Value::Null,
            })
        }
    }
}

/// Run `wsx <argv> -p <project> --json` as the owner (no task actor) and return its JSON
/// answer, or what it said when it failed. The web and the TUI both run an owner's task
/// action this way, the CLI's own path.
pub fn run_as_owner(
    wsx: &Path,
    project: &str,
    mut argv: Vec<String>,
) -> Result<serde_json::Value, String> {
    argv.extend(["-p".into(), project.into(), "--json".into()]);
    let output = std::process::Command::new(wsx)
        .args(&argv)
        .env_remove(ACTOR_ENV)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(|error| error.to_string())?;
    if !output.status.success() {
        let said = String::from_utf8_lossy(&output.stderr);
        return Err(said.trim().trim_start_matches("Error: ").to_string());
    }
    serde_json::from_slice(&output.stdout)
        .map_err(|_| format!("wsx {} did not print JSON", argv[1]))
}

/// Record that the owner denied a pending request.
pub fn deny(name: &str, main: &Path, id: &str, note: Option<String>) -> Result<()> {
    let project_id = store::project_id(name, main);
    find_request(&store::read_approvals(&project_id)?, id)?;
    let note = note.filter(|note| !note.trim().is_empty());
    if note
        .as_ref()
        .is_some_and(|note| note.len() > MAX_MESSAGE_BYTES)
    {
        bail!("the note is larger than the limit of {MAX_MESSAGE_BYTES} bytes");
    }
    let result = DecisionResult::new(DecisionState::NotRun, "denied");
    decide(&project_id, id, false, note, result, None)
}

/// Settle a pending request that no longer applies, with why; the chat host tells the
/// lead and the owner in the chat.
pub fn drop_request(project_id: &str, id: &str, why: &str) -> Result<()> {
    let result = DecisionResult::dropped(why);
    decide(project_id, id, false, None, result, None)
}

/// Record a request the owner approved by asking for it in the chat: the lead names the
/// owner's message `said` of its running turn, and the action runs without a button.
/// The id of the recorded request is returned. ref: docs/tasks.md "Approvals"
pub fn approve_by_message(project_id: &str, request: ApprovalLine, said: u64) -> Result<String> {
    check_owner_said(project_id, request.chat(), said)?;
    let line = store::append_approval(project_id, request)?;
    let id = line.id().to_string();
    store::append_approval(
        project_id,
        ApprovalLine::Decision {
            id: id.clone(),
            approved: true,
            note: None,
            result: DecisionResult::new(
                DecisionState::Running,
                format!("approved by owner message {said}"),
            ),
            owner_said: Some(said),
            unix_ms: now_unix_ms(),
        },
    )?;
    Ok(id)
}

/// Record a request the owner approved in the chat that can run only once task `after` has
/// landed: `said` is checked now, in the owner's turn, and kept on the request; the lead
/// host runs it when `after` lands (`approve_waiting`). Nothing is recorded when a check fails.
/// ref: docs/tasks.md "Approvals"
pub fn approve_after(project_id: &str, mut request: ApprovalLine, said: u64) -> Result<String> {
    check_owner_said(project_id, request.chat(), said)?;
    let ApprovalLine::Request {
        after: Some(after),
        task,
        said: kept,
        ..
    } = &mut request
    else {
        bail!("only a request that waits is recorded");
    };
    if *task == Some(*after) {
        bail!("--after {after}: a task cannot wait for itself; nothing was recorded");
    }
    let state = TaskDir::open(project_id, *after)
        .and_then(|dir| dir.read_record())
        .with_context(|| format!("--after {after}: no such task; nothing was recorded"))?
        .state;
    if !state.is_open() {
        bail!(
            "--after {after}: #{after} is {}, not open; nothing was recorded",
            state.as_str()
        );
    }
    *kept = Some(said);
    Ok(store::append_approval(project_id, request)?
        .id()
        .to_string())
}

/// Refuse unless `said` is an owner message of the lead's running turn.
pub fn check_owner_said(project_id: &str, chat: Option<&str>, said: u64) -> Result<()> {
    let manager = ChatDir::existing_in(project_id, chat)?
        .context("the chat has no log, so no owner message")?;
    super::chat_host::owner_said_in_turn(&manager.read_log()?, said)
        .map_err(|why| anyhow::anyhow!("--owner-said {said}: {why}; nothing was run"))
}

fn decide(
    project_id: &str,
    id: &str,
    approved: bool,
    note: Option<String>,
    mut result: DecisionResult,
    owner_said: Option<u64>,
) -> Result<()> {
    result.outcome = result.outcome.chars().take(MAX_OUTCOME_CHARS).collect();
    store::append_approval(
        project_id,
        ApprovalLine::Decision {
            id: id.into(),
            approved,
            note,
            result,
            owner_said,
            unix_ms: now_unix_ms(),
        },
    )
    .map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::os::unix::net::UnixListener;

    #[test]
    fn a_request_a_leaving_host_did_not_take_goes_to_the_host_started_again() {
        let dir = std::env::current_dir().unwrap().join(".work/s");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("say-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        // ^ The first connection is closed unanswered, as by a host that exits; the next is answered.
        let host = std::thread::spawn(move || {
            for answer in ["", r#"{"ok":true,"busy":false,"message":"taken"}"#] {
                let (mut stream, _) = listener.accept().unwrap();
                stream.read_to_end(&mut Vec::new()).unwrap();
                stream.write_all(answer.as_bytes()).unwrap();
            }
        });
        let mut starts = 0;
        // ^ The first start's host has left already: no socket.
        let answer = send_starting(
            || {
                starts += 1;
                Ok(match starts {
                    1 => dir.join("gone"),
                    _ => path.clone(),
                })
            },
            &ChatRequest::Status,
        )
        .unwrap();
        host.join().unwrap();
        std::fs::remove_file(path).unwrap();
        assert_eq!((answer.message.as_str(), starts), ("taken", 3));
    }

    #[test]
    fn a_decision_is_read_by_its_state_and_an_older_line_by_its_words() {
        let read = |fields: serde_json::Value| {
            let mut line =
                serde_json::json!({"kind": "decision", "id": "a2", "approved": true, "unix_ms": 1});
            line.as_object_mut()
                .unwrap()
                .extend(fields.as_object().unwrap().clone());
            match serde_json::from_value(line).unwrap() {
                ApprovalLine::Decision { result, .. } => result,
                other => panic!("not a decision: {other:?}"),
            }
        };
        // ^ What `start_run` records, written and read again.
        let started = running_in_session("a2", &["sleep".into(), "1".into()]);
        assert_eq!(started.state, DecisionState::Running);
        assert_eq!(read(serde_json::to_value(&started).unwrap()), started);
        for (words, state) in [
            ("done", DecisionState::Done),
            ("done: landed", DecisionState::Done),
            ("failed: no remote", DecisionState::Failed),
            ("running in session run-a2: make", DecisionState::Running),
            ("approved by owner message 7", DecisionState::Running),
            ("not run: #3 moved from r1 to r2", DecisionState::NotRun),
            ("denied", DecisionState::NotRun),
            ("dropped; #3 is closed", DecisionState::Dropped),
        ] {
            let old = read(serde_json::json!({ "outcome": words }));
            assert_eq!((old.state, old.outcome.as_str()), (state, words));
        }
        let dropped = read(serde_json::json!({ "outcome": "dropped; #3 is closed" }));
        assert_eq!(
            decision_words("Approve land #3", false, &dropped),
            "Dropped land #3: #3 is closed"
        );
    }
}
