//! Chats: a chat with a name and a goal. Each is `tasks/chats/<name>/` (the name is its id,
//! unique on the machine) with its own log, `notes/`, an optional `goal.md` and `chat.json
//! {agent?, repos}`. A repo's `home.json` names its main chat, the owner's choice (`set_main`),
//! which hears what no open chat owns. The repo (files, tasks, rules, memory) is shared; a chat reaches another's context by
//! search or by `say`. ref: docs/tasks.md "Chats"

use super::chat_host::ApprovalLine;
use super::store::{self, ChatDir};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashSet;

/// The chat's goal: one line of what it is about now, in its agent's instructions. The first owner
/// message seeds it, the chat's own agent rewrites it (`wsx chat goal`); a changed goal reaches the
/// agent at its next turn.
const GOAL_FILE: &str = "goal.md";
/// Written by `chat close`; its host leaves. The notes and the log stay.
pub const CLOSED_FILE: &str = "closed";
/// `{agent?}`: the name of the `[[agents]]` entry the chat runs on; none runs the lead's.
pub const CHAT_FILE: &str = "chat.json";
pub const MAX_GOAL_BYTES: usize = 8 * 1024;
pub const MAX_NAME_CHARS: usize = 24;
/// A chat's shown title (`rename`), in characters.
pub const MAX_TITLE_CHARS: usize = 40;

/// A chat's name: a lowercase letter, then lowercase letters, digits and `-`, as the end of its
/// session label `task-<name>`; never `manager`.
pub fn checked_name(name: &str) -> Result<&str> {
    let mut chars = name.chars();
    let valid = chars.next().is_some_and(|first| first.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && name.len() <= MAX_NAME_CHARS;
    if !valid {
        bail!("a chat's name is a lowercase letter, then letters, digits or -, at most {MAX_NAME_CHARS}: {name:?}");
    }
    if name == "manager" {
        bail!("`manager` is the project's first chat, not a name to create");
    }
    if name.starts_with(REPO_PREFIX) {
        bail!("a chat's name does not start with {REPO_PREFIX}, which names a repo's service: {name:?}");
    }
    Ok(name)
}

/// A repo service's session is `task-repo-<repo-id>`: no chat's `task-<name>` may equal it.
const REPO_PREFIX: &str = "repo-";

/// Why `name` cannot be the name of a new chat, in a phrase, or none: the New chat forms of the
/// web and the TUI say it before they ask, with `open` the project's open chats. An empty name
/// has no problem yet.
pub fn name_problem(name: &str, open: &[String]) -> Option<String> {
    if name.is_empty() {
        None
    } else if name == "manager" {
        Some("manager: the project's first chat".into())
    } else if checked_name(name).is_err() {
        Some(format!(
            "{name}: a-z, 0-9 and -, up to {MAX_NAME_CHARS}, from a letter"
        ))
    } else {
        open.iter()
            .any(|each| each == name)
            .then(|| format!("{name}: already open"))
    }
}

/// Every chat folder of the machine, open or closed, by name.
pub(super) fn machine_chats() -> Vec<ChatDir> {
    let Ok(entries) = std::fs::read_dir(store::chats_root()) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| checked_name(name).is_ok())
        .collect();
    names.sort();
    names
        .iter()
        .filter_map(|name| ChatDir::existing(name).ok()?)
        .collect()
}

/// The chats that run in the repo `project_id`, open or closed, by name.
pub fn all(project_id: &str) -> Vec<ChatDir> {
    machine_chats()
        .into_iter()
        .filter(|dir| repos(dir).iter().any(|repo| repo == project_id))
        .collect()
}

pub fn is_open(dir: &ChatDir) -> bool {
    !dir.path.join(CLOSED_FILE).exists()
}

/// The open chats of the repo, by name.
pub fn open_chats(project_id: &str) -> Vec<ChatDir> {
    all(project_id).into_iter().filter(is_open).collect()
}

/// Where the router sends an owner message (docs/tasks.md "Router"): `/new <name>` forks the
/// words after it into the new chat `name`. Anything else stays in the chat it was written in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Route {
    New { name: String, text: String },
}

/// The router's rule: the owner's message `text`. `None` keeps it in the chat it was written in.
/// An error is a `/new` with no words after it.
pub fn route_rule(text: &str) -> Result<Option<Route>> {
    let text = text.trim_start();
    let split = |rest: &str| -> (String, String) {
        let rest = rest.trim_start();
        let (head, tail) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        (head.to_string(), tail.trim().to_string())
    };
    if let Some(rest) = text
        .strip_prefix("/new")
        .filter(|rest| rest.starts_with(char::is_whitespace))
    {
        let (name, words) = split(rest);
        checked_name(&name)?;
        if words.is_empty() {
            bail!("write the message after `/new {name}`: it is the new chat's first message");
        }
        return Ok(Some(Route::New { name, text: words }));
    }
    Ok(None)
}

/// The open chat of that name, or an error that says why there is none.
pub fn open_chat(name: &str) -> Result<ChatDir> {
    match ChatDir::existing(name)? {
        Some(dir) if is_open(&dir) => Ok(dir),
        _ => bail!(no_open_chat(name)),
    }
}

/// `open_chat` for a caller whose reach is one project: the chat must run in it (`repos`, its own
/// or one it joined). Another project's chat is answered as no chat is.
pub fn open_chat_in(project_id: &str, name: &str) -> Result<ChatDir> {
    let dir = open_chat(name)?;
    if !repos(&dir).iter().any(|repo| repo == project_id) {
        bail!(no_open_chat(name));
    }
    Ok(dir)
}

fn no_open_chat(name: &str) -> String {
    format!("there is no open chat {name}; `wsx chat list` names them")
}

/// The names of the open chats of the machine: a task made in one repo by a chat of another
/// belongs to that chat (`owner`).
pub fn open_names() -> Vec<String> {
    machine_chats()
        .iter()
        .filter(|dir| is_open(dir))
        .map(|dir| dir.name().to_string())
        .collect()
}

/// The repo's name, from its store id, in a chat's name form.
pub(super) fn repo_base(project_id: &str) -> String {
    let slug = project_id
        .rsplit_once('-')
        .filter(|(_, hash)| hash.len() == 8 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .map_or(project_id, |(slug, _)| slug);
    slug_name(slug)
}

/// `name` as a chat's name: lowercase letters, digits and `-`, from a letter, at most
/// `MAX_NAME_CHARS`.
pub(super) fn slug_name(name: &str) -> String {
    let mut slug: String = name
        .chars()
        .map(|c| match c.to_ascii_lowercase() {
            c if c.is_ascii_lowercase() || c.is_ascii_digit() => c,
            _ => '-',
        })
        .collect();
    slug = slug.trim_matches('-').to_string();
    if !slug.starts_with(|c: char| c.is_ascii_lowercase()) {
        slug.insert(0, 'r');
    }
    slug.truncate(MAX_NAME_CHARS - 3);
    let slug = slug.trim_end_matches('-');
    if slug == "manager" {
        "manager-repo".into()
    } else if let Some(rest) = slug.strip_prefix(REPO_PREFIX) {
        format!("rp-{rest}")
    } else {
        slug.to_string()
    }
}

/// The one ownership rule: a task (`TaskRecord::owner_chat`: the chat it moved to, else its
/// maker) or an approval request (`chat`) of an open chat belongs to that chat; every other one,
/// also one of a closed chat, belongs to the repo's main chat (`main`) when that is open, else to
/// no chat. The chat hears the task's events and the request's decision, and its view shows the
/// request and the task's looks.
pub fn owner<'a>(
    made_by: Option<&'a str>,
    open: &[String],
    main: Option<&'a str>,
) -> Option<&'a str> {
    let is_open = |name: &&str| open.iter().any(|open| open == name);
    made_by.filter(is_open).or(main.filter(is_open))
}

/// The chat that looks at a list and the open chats and main chat it is told apart from:
/// `owns` is `owner` for that chat, the one rule every list a chat shows reads (tasks,
/// approvals, the web overview, the ledger).
#[derive(Debug, Clone)]
pub struct Viewer {
    name: String,
    open: Vec<String>,
    main: Option<String>,
}

impl Viewer {
    /// Chat `chat` of the repo, or its main chat for `None` (with none, a viewer with no name
    /// that owns nothing).
    pub fn new(project_id: &str, chat: Option<&str>) -> Self {
        let main = store::main_chat(project_id);
        Self::named(
            chat.or(main.as_deref()).unwrap_or_default(),
            open_names(),
            main.as_deref(),
        )
    }

    pub fn named(name: &str, open: Vec<String>, main: Option<&str>) -> Self {
        Self {
            name: name.to_string(),
            open,
            main: main.map(str::to_string),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn main(&self) -> Option<&str> {
        self.main.as_deref()
    }

    pub fn open(&self) -> &[String] {
        &self.open
    }

    /// Whether what `made_by` made belongs to this chat.
    pub fn owns(&self, made_by: Option<&str>) -> bool {
        owner(made_by, &self.open, self.main.as_deref()) == Some(self.name.as_str())
    }
}

/// The lines of `approvals.jsonl` that `viewer` shows: its own requests and their decisions.
pub fn approvals_of(lines: Vec<ApprovalLine>, viewer: &Viewer) -> Vec<ApprovalLine> {
    let mine = |line: &ApprovalLine| match line {
        ApprovalLine::Request { chat, .. } => viewer.owns(chat.as_deref()),
        ApprovalLine::Decision { .. } | ApprovalLine::Ran { .. } => false,
    };
    let ids: HashSet<String> = lines
        .iter()
        .filter(|line| mine(line))
        .map(|line| line.id().to_string())
        .collect();
    lines
        .into_iter()
        .filter(|line| ids.contains(line.id()))
        .collect()
}

pub fn goal(dir: &ChatDir) -> String {
    store::read_bounded_if_exists(&dir.path.join(GOAL_FILE), MAX_GOAL_BYTES as u64)
        .ok()
        .flatten()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
        .unwrap_or_default()
}

/// A goal as given: UTF-8 text, at most 8 KiB; an empty goal is no purpose.
pub fn checked_goal(goal: &str) -> Result<&str> {
    if goal.len() > MAX_GOAL_BYTES {
        bail!("the chat's goal is larger than {MAX_GOAL_BYTES} bytes");
    }
    Ok(goal)
}

/// `chat.json`: the chat's own agent, the repos it runs in (the first is its own, where its
/// host runs).
#[derive(Debug, Default, Serialize, Deserialize)]
pub(super) struct ChatFile {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) agent: Option<String>,
    #[serde(default)]
    pub(super) repos: Vec<String>,
    /// The name the owner reads in place of the chat's id (`shown_name`); none shows the id.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(super) title: String,
    /// The name of the chat's agent, picked once (`lead_name`); it is not the chat's name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(super) lead: String,
    /// The name the owner gave the agent (`rename`), read in place of `lead`; it may be one that
    /// another chat has.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(super) owner_lead: String,
    /// A private chat: it runs on a local agent and its text never reaches a remote one. Set
    /// at creation, never off. ref: docs/tasks.md "Private chats"
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) private: bool,
}

fn chat_file(dir: &ChatDir) -> ChatFile {
    store::read_bounded_if_exists(&dir.path.join(CHAT_FILE), 4096)
        .ok()
        .flatten()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_chat_file(dir: &ChatDir, file: &ChatFile) -> Result<()> {
    crate::workspace::replace_private_file(&dir.path.join(CHAT_FILE), &serde_json::to_vec(file)?)
}

/// Whether the chat is private: the one rule every path that could carry its text asks.
pub fn is_private(dir: &ChatDir) -> bool {
    chat_file(dir).private
}

/// The name of the chat's own `[[agents]]` entry.
pub fn entry_name(dir: &ChatDir) -> Option<String> {
    chat_file(dir).agent
}

/// The folders of every private chat of this Mac, open or closed.
pub fn private_dirs() -> Vec<std::path::PathBuf> {
    machine_chats()
        .into_iter()
        .filter(is_private)
        .map(|dir| dir.path)
        .collect()
}

/// A chat as another chat's agent reads it: a private chat is its name and a mark, no words
/// (the goal, its title, its last reply) of the owner's. The `row` fields kept are the ones a
/// name needs. ref: docs/tasks.md "Private chats"
pub fn hide_private(rows: &mut [Value]) {
    for row in rows.iter_mut().filter(|row| row["private"] == true) {
        let keep = ["name", "state", "private", "main"];
        row.as_object_mut()
            .expect("a row is an object")
            .retain(|key, _| keep.contains(&key.as_str()));
    }
}

/// The repos the chat runs in; the first is its own.
pub fn repos(dir: &ChatDir) -> Vec<String> {
    chat_file(dir).repos
}

/// A chat that starts work in another project works in it from then on: the project joins its
/// `repos` after its own, so the project's lists show the chat and its records reach it. True
/// when it joined now. ref: docs/tasks.md "Chats"
pub fn join(dir: &ChatDir, project_id: &str) -> Result<bool> {
    let repos = repos(dir);
    if repos.is_empty() || repos.iter().any(|id| id == project_id) {
        return Ok(false);
    }
    change_file(dir, |file| {
        // ^ Again under the lock: another writer may have added it since the read above.
        if !file.repos.iter().any(|id| id == project_id) {
            file.repos.push(project_id.to_string());
        }
    })?;
    Ok(true)
}

/// A chat's title as `rename` keeps it: trimmed, one line, at most `MAX_TITLE_CHARS`; empty
/// clears it. The reason a title is refused is in the error.
pub fn checked_title(title: &str) -> Result<&str> {
    one_line(title, "a chat's title", MAX_TITLE_CHARS)
}

/// The agent's name as the owner gives it (`rename`): as a title, at most `MAX_NAME_CHARS`.
pub fn checked_lead(name: &str) -> Result<&str> {
    one_line(name, "a lead's name", MAX_NAME_CHARS)
}

fn one_line<'a>(text: &'a str, what: &str, most: usize) -> Result<&'a str> {
    let text = text.trim();
    if text.chars().any(char::is_control) {
        bail!("{what} is one line");
    }
    let chars = text.chars().count();
    if chars > most {
        bail!("{what} is at most {most} characters, this is {chars}");
    }
    Ok(text)
}

/// The name the owner reads for a chat, the one rule of every surface: its title, else for the
/// repo's main chat `home` (the project's shown name), else the chat's id.
pub fn shown_name(dir: &ChatDir, home: &str) -> String {
    shown_of(
        &chat_file(dir).title,
        dir.is_main().then_some(home),
        dir.name(),
    )
}

fn shown_of(title: &str, home: Option<&str>, id: &str) -> String {
    [title, home.unwrap_or_default(), id]
        .into_iter()
        .find(|name| !name.is_empty())
        .unwrap_or(id)
        .to_string()
}

/// What the owner calls an open chat (`title`) and its agent (`lead`); the id, its folder and
/// every reference stay. None leaves a name as it is; empty clears it, back to the id and to the
/// word the agent was given. Returns the title kept and the agent's name. The repo's main chat
/// with no title is named by its project.
pub fn rename(name: &str, title: Option<&str>, lead: Option<&str>) -> Result<(String, String)> {
    let title = title.map(checked_title).transpose()?;
    let lead = lead.map(checked_lead).transpose()?;
    let dir = open_chat(name)?;
    let file = change_file(&dir, |file| {
        if let Some(title) = title {
            file.title = title.to_string();
        }
        if let Some(lead) = lead {
            file.owner_lead = lead.to_string();
        }
    })?;
    Ok((file.title, lead_name_in(&dir)))
}

/// The chat's title, empty when it has none.
pub fn title(dir: &ChatDir) -> String {
    chat_file(dir).title
}

/// The names the open chats of the machine hold: each one's picked word, id and title, and apart
/// from those the names the owner gave their agents. `except` is left out: a chat is not taken by
/// itself.
fn held_names(except: &ChatDir) -> (HashSet<String>, HashSet<String>) {
    let (mut held, mut given) = (HashSet::new(), HashSet::new());
    for dir in machine_chats()
        .into_iter()
        .filter(|dir| is_open(dir) && dir.name() != except.name())
    {
        let file = chat_file(&dir);
        held.extend([file.lead, file.title, dir.name().to_string()]);
        given.insert(file.owner_lead);
    }
    (held, given)
}

/// A word of `WORDS` at random that `held` has not, else one with a number (`Otter 2`).
fn free_name(held: &HashSet<String>) -> String {
    use std::hash::{BuildHasher, Hasher};
    let words = &LEAD_NAMES;
    let start = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish() as usize
        % words.len();
    let free = (0..words.len())
        .map(|offset| words[(start + offset) % words.len()])
        .find(|word| !held.contains(*word));
    free.map_or_else(
        || {
            let word = words[start];
            (2..)
                .map(|n| format!("{word} {n}"))
                .find(|name| !held.contains(name))
                .expect("a number is free")
        },
        str::to_string,
    )
}

/// Change a chat's `chat.json` under the lock its names are written under, so no writer loses
/// another's change.
fn change_file(dir: &ChatDir, change: impl FnOnce(&mut ChatFile)) -> Result<ChatFile> {
    // ^ A writer that may not write beside the chat's folder changes it unlocked.
    let _lock = names_lock().ok();
    let mut file = chat_file(dir);
    change(&mut file);
    write_named(dir, &file)?;
    Ok(file)
}

fn names_lock() -> Result<std::fs::File> {
    store::open_locked(
        &store::chats_root().join("names.lock"),
        std::fs::OpenOptions::new().write(true).create(true),
    )
}

/// `chat.json` of `dir` with its lead's name set: one word at random that no open chat of the
/// machine holds, taken and written under one lock so two readers cannot take the same word.
/// An unwritable folder (a sandboxed reader) is an error. A chat whose name is kept and not held
/// by another keeps it.
fn named_file(dir: &ChatDir, set: impl FnOnce(&mut ChatFile)) -> Result<ChatFile> {
    let _lock = names_lock()?;
    // ^ Read under the lock: another writer may have named the chat since it was last read.
    let mut file = chat_file(dir);
    set(&mut file);
    let (mut held, given) = held_names(dir);
    // ^ A name the owner gave may repeat: it takes no chat's word from it, only from a new pick.
    if file.lead.is_empty() || held.contains(&file.lead) {
        held.extend(given);
        file.lead = free_name(&held);
    }
    write_named(dir, &file)?;
    Ok(file)
}

/// `lead_name` of `dir` as a surface without the project's settings reads it: the main chat's
/// `tasks.lead.name` is looked up in the config, so every surface shows the name the chat does.
pub fn lead_name_in(dir: &ChatDir) -> String {
    let configured = dir
        .is_main()
        .then(|| Registered::load().lead_config(&dir.project_id))
        .flatten();
    lead_name(dir, configured.as_deref())
}

/// The name of the chat's agent, the speaker the owner reads (`Juniper (lead)`): the one the
/// owner gave it, else a word picked once (never the chat's own name) and kept across restarts,
/// rotations and renames. A chat from before gets its first here. `configured`
/// (`tasks.lead.name`) is the main chat's: it is kept in place of the picked word. A folder that
/// cannot be written shows the chat's id.
pub fn lead_name(dir: &ChatDir, configured: Option<&str>) -> String {
    let file = chat_file(dir);
    if !file.owner_lead.is_empty() {
        return file.owner_lead;
    }
    if let Some(name) = configured.filter(|name| dir.is_main() && !name.is_empty()) {
        if file.lead != name {
            let _ = change_file(dir, |file| file.lead = name.to_string());
        }
        return name.to_string();
    }
    match file.lead.is_empty() {
        false => file.lead,
        true => named_file(dir, |_| ()).map_or_else(|_| dir.name().to_string(), |file| file.lead),
    }
}

/// `write_chat_file` for a chat that has its file: a chat folder with none is not given one.
fn write_named(dir: &ChatDir, file: &ChatFile) -> Result<()> {
    if !dir.path.join(CHAT_FILE).exists() {
        bail!("{} has no chat.json", dir.name());
    }
    write_chat_file(dir, file)
}

/// The names of the projects the chat runs in, its own first (`repos`, by the registered
/// project's name; one the config does not know shows its id without the hash).
pub fn project_names(dir: &ChatDir) -> Vec<String> {
    let registered = Registered::load();
    repos(dir).iter().map(|id| registered.name(id)).collect()
}

/// Every registered project's store id, name and path.
pub struct Registered(Vec<(String, String, std::path::PathBuf)>);

impl Registered {
    pub fn load() -> Self {
        Self(
            crate::config::global::GlobalConfig::load()
                .map(|(config, _)| {
                    config
                        .projects
                        .into_iter()
                        .map(|project| {
                            (
                                store::project_id(&project.name, &project.path),
                                project.name,
                                project.path,
                            )
                        })
                        .collect()
                })
                .unwrap_or_default(),
        )
    }

    fn name(&self, id: &str) -> String {
        self.0
            .iter()
            .find(|(each, ..)| each == id)
            .map_or_else(|| repo_base(id), |(_, name, _)| name.clone())
    }

    /// `tasks.lead.name` of project `id`, when it sets one: the name of its main chat's agent.
    fn lead_config(&self, id: &str) -> Option<String> {
        let (_, _, path) = self.0.iter().find(|(each, ..)| each == id)?;
        crate::config::project::load_task_config(path)
            .ok()?
            .lead_name
    }
}

/// The fields that name a chat in a row, one owner for the chats' rows of the ledger and of the
/// web overview: `shown` (`shown_name`, the project `project_id`'s name for its main chat),
/// `projects` (where it runs, its own first, by name), `lead` (its agent's name, `lead_name`) and
/// `title` when it has one.
pub fn naming(dir: &ChatDir, project_id: &str, is_main: bool, registered: &Registered) -> Naming {
    let file = chat_file(dir);
    let own = registered.name(project_id);
    let configured = is_main
        .then(|| registered.lead_config(project_id))
        .flatten();
    Naming {
        shown: shown_of(&file.title, is_main.then_some(own.as_str()), dir.name()),
        projects: file.repos.iter().map(|id| registered.name(id)).collect(),
        title: Some(file.title).filter(|title| !title.is_empty()),
        lead: lead_name(dir, configured.as_deref()),
    }
}

/// How a chat is named (`naming`): the fields of a row (`ChatRow`).
#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Naming {
    pub shown: String,
    pub projects: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub lead: String,
}

/// A new chat folder gets its `chat.json` with its repo.
pub(super) fn ensure_file(dir: &ChatDir) -> Result<()> {
    if dir.path.join(CHAT_FILE).exists() {
        return Ok(());
    }
    let file = ChatFile {
        repos: vec![dir.project_id.clone()],
        ..ChatFile::default()
    };
    write_chat_file(dir, &file)
}

/// A chat's own agent: a registry agent's adapter and model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatAgent {
    pub adapter: String,
    pub model: String,
}

fn entry_agent(entry: &str) -> Option<ChatAgent> {
    agent_entries()
        .into_iter()
        .find_map(|(name, agent)| (name == entry).then_some(agent))
}

/// `agent`: a name in `[[agents]]` that has a headless adapter and a model, as a task's
/// `--model` is checked before it is kept.
fn checked_agent(entry: &str) -> Result<&str> {
    if entry_agent(entry).is_none() {
        bail!("--agent {entry}: no agent of that name has an adapter and a model (an [[agents]] entry or `local-model`)");
    }
    Ok(entry)
}

/// The agents a chat may run on: the registry's (`local::registry`: `[[agents]]` and the
/// floor) with an adapter and a model, as `(name, agent)`.
pub fn agent_entries() -> Vec<(String, ChatAgent)> {
    crate::local::registry()
        .into_iter()
        .filter_map(|entry| {
            Some((
                entry.name,
                ChatAgent {
                    adapter: entry.adapter?,
                    model: entry.model?,
                },
            ))
        })
        .collect()
}

/// The chat's own agent; none runs the lead's (also when its entry is gone from the config).
pub fn agent(dir: &ChatDir) -> Option<ChatAgent> {
    entry_agent(&chat_file(dir).agent?)
}

/// What a chat's turns run on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Runs {
    pub adapter: String,
    pub model: String,
    /// `tasks.chats.eventModel`; none for a chat with its own agent.
    pub event_model: Option<String>,
    /// The owner's limit: `leadRotateTokens` for the lead, else `rotateTokens`; unset, the
    /// adapter's (`chats_rotate_limit`).
    pub rotate_tokens: Option<u64>,
}

/// Whether the chat is its project's lead: the main chat, whatever its goal. ref: docs/tasks.md "Lead"
fn is_lead(dir: &ChatDir) -> bool {
    dir.is_main()
}

/// Whether the chat runs as its project's lead: the lead with no agent of its own. Its host
/// launches it as `policy::Role::Lead` (docs/tasks.md "Lead", "Permissions").
pub fn runs_as_lead(dir: &ChatDir) -> bool {
    is_lead(dir) && agent(dir).is_none()
}

/// The chat's own agent; else, for the lead, `tasks.lead.model` and `rotateTokens` when the
/// owner set them; else `tasks.chats`'s. ref: docs/tasks.md "Lead"
pub fn runs_on(dir: &ChatDir, settings: &crate::model::workspace::TaskConfig) -> Runs {
    if let Some(own) = agent(dir) {
        return Runs {
            adapter: own.adapter,
            model: own.model,
            event_model: None,
            rotate_tokens: settings.chats_rotate_tokens,
        };
    }
    let lead = is_lead(dir);
    Runs {
        adapter: settings.chats_adapter.clone(),
        model: if lead {
            settings.lead_model()
        } else {
            &settings.chats_model
        }
        .to_string(),
        event_model: settings.chats_event_model.clone(),
        rotate_tokens: if lead {
            settings.lead_rotate_tokens
        } else {
            settings.chats_rotate_tokens
        },
    }
}

/// Open the chat in the repo `project_id`: a new folder, or a closed one again with its notes.
/// A new `goal` replaces the old (`set_goal`);
/// `private`: the chat runs on a local agent only (`local::is_local`) and is never the main
/// chat; a chat once private stays so when opened again.
pub fn create(
    project_id: &str,
    name: &str,
    goal: Option<&str>,
    agent: Option<&str>,
    private: bool,
) -> Result<ChatDir> {
    let name = checked_name(name)?;
    let agent = agent.map(checked_agent).transpose()?;
    let private = private || ChatDir::existing(name)?.is_some_and(|dir| is_private(&dir));
    if private {
        let own = agent.and_then(entry_agent);
        if !own.is_some_and(|own| crate::local::is_local(&own.adapter, &own.model)) {
            bail!("a private chat runs on a local agent: its --agent must name an agent whose model runs on this Mac");
        }
        // ^ A project's first chat is its main chat, which a private chat is never: the lead
        // stays on Claude, and what no chat owns is not told to a local model.
        if store::main_chat(project_id).is_none() {
            bail!("a private chat is never the main chat, and the project has none yet: open its main chat first");
        }
    }
    if let Some(goal) = goal {
        checked_goal(goal)?;
    }
    if let Some(dir) = ChatDir::existing(name)? {
        if is_open(&dir) {
            bail!("chat {name} is already open");
        }
        if repos(&dir).first().map(String::as_str) != Some(project_id) {
            bail!("chat {name} is a closed chat of another repo; choose another name");
        }
    }
    let dir = ChatDir::open_as(project_id, name)?;
    if let Some(goal) = goal {
        write_goal(&dir, goal)?;
    }
    named_file(&dir, |file| {
        file.agent = agent.map(str::to_string);
        file.private = private;
    })?;
    match std::fs::remove_file(dir.path.join(CLOSED_FILE)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            return Err(error).context("cannot open the closed chat again")
        }
        _ => {}
    }
    chats_home::clear(&dir)?;
    // ^ A project's first chat is its main chat.
    if store::main_chat(project_id).is_none() {
        store::set_main_chat(project_id, name)?;
    }
    Ok(dir)
}

/// Set an open chat's goal; an empty goal clears it. The chat's agent
/// reads it at its next turn (`ChatRunner::send_turn`).
pub fn set_goal(name: &str, goal: &str) -> Result<()> {
    checked_goal(goal)?;
    write_goal(&open_chat(name)?, goal)
}

fn write_goal(dir: &ChatDir, goal: &str) -> Result<()> {
    let path = dir.path.join(GOAL_FILE);
    if !goal.trim().is_empty() {
        return store::write_atomic(&path, goal.as_bytes());
    }
    match std::fs::remove_file(&path) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
            Err(error).context("cannot clear the chat's goal")
        }
        _ => Ok(()),
    }
}

/// Close an open chat (`wsx chat close`, the web's and the TUI's Close chat): its host sees
/// the file and leaves. The notes and the log stay; `create` of the same name opens it again.
/// An unknown or a closed name is refused. Returns the repo's main chat that is left, which gets
/// the hand-back (`hand_back`, the caller says it there); closing the main chat clears the
/// pointer, so the repo has none and the text is not handed to anyone. A private chat whose copy
/// holds changes the owner has not applied or dropped is refused (`private_copy`).
pub fn close(name: &str) -> Result<Option<String>> {
    let dir = open_chat(name)?;
    crate::private_copy::close(&dir)?;
    store::write_atomic(&dir.path.join(CLOSED_FILE), b"closed by the owner")?;
    let main = store::main_chat(&dir.project_id);
    if main.as_deref() == Some(name) {
        store::clear_main_chat(&dir.project_id)?;
        return Ok(None);
    }
    Ok(main)
}

/// The repo's main chat, which must be open: the one that hears what no chat owns and that
/// another project's `say` reaches. An error names `chat main` when there is none.
pub fn open_main(project_id: &str) -> Result<ChatDir> {
    let name = store::main_chat(project_id).context(
        "the project has no main chat; `wsx chat main <chat>` makes one of its chats the main chat",
    )?;
    open_chat(&name)
        .with_context(|| format!("its main chat {name} is closed; `wsx chat main` sets another"))
}

/// Make the open chat `name` the main chat of `project_id`, which it must name in its `repos`.
pub fn set_main(name: &str, project_id: &str) -> Result<()> {
    let dir = open_chat(name)?;
    if !repos(&dir).iter().any(|id| id == project_id) {
        bail!("chat {name} does not name this project; it cannot be its main chat");
    }
    if is_private(&dir) {
        bail!("chat {name} is private; a private chat is never the main chat");
    }
    store::set_main_chat(project_id, name)
}

/// The chat that `dir` was forked from (`ForkedFrom`), while `dir` has never owned a task (open
/// or ended) and its fork was not undone before (a fork reopened by name and closed again is
/// only closed): closing it then undoes the fork. ref: docs/tasks.md "Lead"
pub fn unstarted_fork(dir: &ChatDir) -> Result<Option<String>> {
    use super::chat_host::ChatEvent;
    let mut from = None;
    for entry in dir.read_log()? {
        match entry.event {
            ChatEvent::ForkedFrom { from: chat, .. } => from = Some(chat),
            ChatEvent::ForkUndone { .. } => return Ok(None),
            _ => {}
        }
    }
    let Some(from) = from else {
        return Ok(None);
    };
    // ^ A chat's tasks can be in any repo it names; a record that cannot be read counts as
    // owned, so a doubt keeps the hand-back.
    for project_id in repos(dir) {
        for id in store::task_numbers(&project_id)? {
            let owned = store::TaskDir::open(&project_id, id)
                .and_then(|task| task.read_record())
                .map_or(true, |record| record.owner_chat() == Some(dir.name()));
            if owned {
                return Ok(None);
            }
        }
    }
    Ok(Some(from))
}

/// How many of the closed chat's last decisions lines the hand-back carries.
const HAND_BACK_DECISIONS: usize = 5;

/// What a closing chat hands to the main chat: its goal, its open tasks, its last decisions.
/// The open tasks belong to the main chat from then on (`owner`).
pub fn hand_back(dir: &ChatDir) -> String {
    if is_private(dir) {
        // ^ The main chat is a Claude agent: it hears no word of a private chat.
        return format!("Chat {} is private and closed.", dir.name());
    }
    let goal = goal(dir);
    let goal = goal.lines().map(str::trim).find(|line| !line.is_empty());
    let tasks: Vec<String> = store::task_numbers(&dir.project_id)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|id| {
            store::TaskDir::open(&dir.project_id, id)
                .ok()?
                .read_record()
                .ok()
        })
        .filter(|record| record.owner_chat() == Some(dir.name()) && record.state.is_open())
        .map(|record| {
            format!(
                "#{} {} ({})",
                record.id,
                record.title.as_deref().unwrap_or_default(),
                record.state.as_str()
            )
        })
        .collect();
    // ^ The rules decided since the chat began: they are the project's records, and the notes
    // views are written to the main chat only.
    let since_ms = dir
        .read_log()
        .ok()
        .and_then(|log| log.first().map(|entry| entry.unix_ms))
        .unwrap_or(u64::MAX);
    let decisions: Vec<String> =
        crate::memory::Store::project(&dir.project_id, &dir.project_id, std::path::Path::new("/"))
            .and_then(|store| crate::memory::manage::rules_since(&store, since_ms))
            .unwrap_or_default()
            .into_iter()
            .rev()
            .take(HAND_BACK_DECISIONS)
            .rev()
            .collect();
    let list = |items: &[String]| match items.is_empty() {
        true => "none".to_string(),
        false => format!(
            "\n{}",
            items
                .iter()
                .map(|item| format!("- {item}"))
                .collect::<Vec<_>>()
                .join("\n")
        ),
    };
    format!(
        "Chat {name} is closed; its open tasks are yours now. Its notes stay readable in its folder.\nGoal: {goal}\nOpen tasks: {tasks}\nLast decisions: {decisions}",
        name = dir.name(),
        goal = goal.unwrap_or("none"),
        tasks = list(&tasks),
        decisions = list(&decisions),
    )
}

/// The chats as rows for the ledger, `chat list` and the views, by name: `{name, shown, projects,
/// state, goal, last_unix_ms, listed, main, title?, agent?, adapter?, model?}`. `shown` is the
/// name the owner reads (`shown_name`, the project's name for the main chat), `title` the chat's
/// own, `projects` the names of the projects it runs in, its own first; `goal` is the goal's
/// first line; `agent` is the entry's name, `adapter` and `model` its own, left out for a chat on
/// the lead's.
pub fn rows(project_id: &str) -> Vec<ChatRow> {
    let (main, registered) = (store::main_chat(project_id), Registered::load());
    all(project_id)
        .iter()
        .map(|dir| row(dir, project_id, main.as_deref(), &registered))
        .collect()
}

/// The open chats with their row (`rows`) and pill counts (`Attention::counts`): the ledger and
/// the web's Home rows read the same row. A closed chat is history.
pub fn open_rows(project_id: &str, attention: &super::needs::Attention) -> Vec<(ChatDir, ChatRow)> {
    let counts = &attention.counts;
    let (main, registered) = (store::main_chat(project_id), Registered::load());
    open_chats(project_id)
        .into_iter()
        .map(|dir| {
            let mut row = row(&dir, project_id, main.as_deref(), &registered);
            row.counts = Some(counts.get(dir.name()).copied().unwrap_or_default());
            let tail = dir.read_tail(REPLY_TAIL_BYTES).unwrap_or_default();
            row.message = chats_home::row_message(&tail);
            (dir, row)
        })
        .collect()
}

/// How much of a chat's last reply a row shows, and how much of the log's end it reads for it.
pub const LAST_REPLY_CHARS: usize = 120;
const REPLY_TAIL_BYTES: u64 = 64 * 1024;

fn row(dir: &ChatDir, project_id: &str, main: Option<&str>, registered: &Registered) -> ChatRow {
    let last = chats_home::last_message_ms(dir);
    let is_main = main == Some(dir.name());
    let (agent, adapter, model) = match (chat_file(dir).agent, agent(dir)) {
        (Some(entry), Some(own)) => (Some(entry), Some(own.adapter), Some(own.model)),
        _ => (None, None, None),
    };
    ChatRow {
        name: dir.name().to_string(),
        state: if is_open(dir) { "open" } else { "closed" },
        goal: goal(dir)
            .lines()
            .map(str::trim)
            .find(|line| !line.is_empty())
            .unwrap_or_default()
            .to_string(),
        last_unix_ms: last,
        listed: chats_home::listed_at(dir, || last),
        folder: chats_home::folder(dir),
        main: is_main,
        naming: naming(dir, project_id, is_main, registered),
        private: is_private(dir),
        // ^ Counted for any chat with a copy, whatever its `chat.json`, which its agent can write.
        unapplied: match crate::private_copy::pending(dir) {
            Ok(count @ 1..) => Some(count),
            _ => None,
        },
        agent,
        adapter,
        model,
        counts: None,
        message: None,
    }
}

/// A chat as a row: the ledger's, `chat list`'s and the web's Home row's. `agent`, `adapter` and
/// `model` are left out for a chat on the lead's; `counts` and `message` come
/// with `open_rows`.
#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ChatRow {
    pub name: String,
    pub state: &'static str,
    pub goal: String,
    pub last_unix_ms: u64,
    pub listed: bool,
    pub folder: Option<String>,
    pub main: bool,
    #[serde(flatten)]
    pub naming: Naming,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub private: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unapplied: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub adapter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts: Option<super::needs::ChatCounts>,
    /// The chat's newest message as its row says it and opens it (`chats_home::row_message`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<chats_home::RowMessage>,
}

const LEAD_NAMES: [&str; 128] = [
    "Alder", "Aspen", "Birch", "Cedar", "Clover", "Fennel", "Fern", "Hazel", "Holly", "Iris",
    "Ivy", "Juniper", "Larch", "Laurel", "Linden", "Maple", "Moss", "Myrtle", "Nettle", "Olive",
    "Poppy", "Reed", "Rowan", "Sage", "Sorrel", "Tansy", "Thistle", "Thyme", "Willow", "Yarrow",
    "Bramble", "Cypress", "Badger", "Beaver", "Bison", "Crane", "Curlew", "Dingo", "Egret",
    "Falcon", "Ferret", "Finch", "Gecko", "Heron", "Ibis", "Jackal", "Kestrel", "Koala", "Lemur",
    "Lynx", "Magpie", "Marten", "Newt", "Ocelot", "Orca", "Otter", "Panda", "Puffin", "Raven",
    "Robin", "Swift", "Tapir", "Walrus", "Wren", "Agate", "Amber", "Basalt", "Beryl", "Cobalt",
    "Copper", "Coral", "Flint", "Garnet", "Granite", "Jade", "Jasper", "Marble", "Mica", "Nickel",
    "Onyx", "Opal", "Pearl", "Pumice", "Quartz", "Ruby", "Shale", "Slate", "Topaz", "Zircon",
    "Ochre", "Cinder", "Pebble", "Chalk", "Silver", "Indigo", "Umber", "Aurora", "Bay", "Breeze",
    "Brook", "Canyon", "Cloud", "Comet", "Cove", "Dawn", "Delta", "Dune", "Ember", "Fjord",
    "Frost", "Glade", "Harbor", "Island", "Lagoon", "Meadow", "Mesa", "Mist", "Nova", "Orbit",
    "Prairie", "Rain", "Ridge", "River", "Summit", "Tide", "Tundra", "Vale", "Zephyr",
];

#[allow(dead_code)]
pub(super) mod chats_home {
    //! Which open chats Home lists (the web's Home, the TUI's chat section). The owner dismisses a
    //! chat's row with `dismissed` in its directory, the time of the dismissal in ms; the chat, its
    //! repo and its tasks go on. The row is listed again when a message the owner would read comes
    //! after that time, or when the chat is opened again (`clear`). The owner also puts a chat in one
    //! folder of Home with `folder` beside it (`set_folder`, `sections`). ref: docs/tasks.md "Chats"

    use crate::task::chat_host::{Author, ChatEntry, ChatEvent, Short};
    use crate::task::chats::{self, CHAT_FILE};
    use crate::task::store::{self, ChatDir};
    use crate::task::{chat, thread, view};
    use anyhow::{bail, Result};
    use std::io::ErrorKind;

    pub const DISMISSED_FILE: &str = "dismissed";
    pub const FOLDER_FILE: &str = "folder";
    const MAX_FOLDER_CHARS: usize = 24;
    const TAIL_BYTES: u64 = 64 * 1024;

    /// Whether the owner would read this entry as a message: their own, a reply that is not quiet, a
    /// `say` of another chat, or events that wake the chat. A rotation, a hold, a ping, a recap and
    /// the events that start no turn (`Short::wakes` false) are not.
    fn is_message(entry: &ChatEntry) -> bool {
        match &entry.event {
            ChatEvent::Message { from, short, .. } => match from {
                Author::Owner | Author::Peer { .. } => true,
                Author::Events => Short::any_wakes(short),
                Author::Recap => false,
            },
            ChatEvent::Reply { quiet, .. } => !quiet,
            _ => false,
        }
    }

    /// The newest message of `tail` (`is_message`): the one entry Home's row is about.
    fn newest_message(tail: &[ChatEntry]) -> Option<&ChatEntry> {
        tail.iter().rev().find(|entry| is_message(entry))
    }

    /// What a Home row says of its chat's newest message, and where a tap opens it. One entry gives
    /// both, so the words and the place cannot name different messages.
    #[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
    #[cfg_attr(feature = "ts", derive(ts_rs::TS))]
    pub struct RowMessage {
        /// Its first words, headed by who wrote it when that is not the lead (`You: `, a chat's
        /// name), and by `in thread: <root> · ` when it is in a thread (`thread::preview`).
        pub text: String,
        /// The key of its thread: what the row opens; none when it is in the main chat.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pub thread: Option<String>,
    }

    /// The newest message of `tail` as Home's row shows and opens it: none when the log has none.
    /// `last_message_ms` stamps the same entry.
    pub fn row_message(tail: &[ChatEntry]) -> Option<RowMessage> {
        let entry = newest_message(tail)?;
        let (words, thread) = thread::preview(tail, entry, chats::LAST_REPLY_CHARS);
        let who = match &entry.event {
            ChatEvent::Message {
                from: Author::Owner,
                ..
            } => Some("You".to_string()),
            ChatEvent::Message {
                from: Author::Peer { from, .. },
                ..
            } => Some(chat::peer_name(from)),
            _ => None,
        };
        let text = match who {
            Some(who) => view::clip(&format!("{who}: {words}"), chats::LAST_REPLY_CHARS),
            None => words,
        };
        Some(RowMessage { text, thread })
    }

    /// When the chat last had a message (`is_message`), else when it was opened. The one time Home
    /// sorts and shows, and dismisses by.
    pub fn last_message_ms(dir: &ChatDir) -> u64 {
        dir.read_tail(TAIL_BYTES)
            .ok()
            .and_then(|entries| newest_message(&entries).map(|entry| entry.unix_ms))
            .unwrap_or_else(|| {
                std::fs::metadata(dir.path.join(CHAT_FILE))
                    .and_then(|meta| meta.modified())
                    .ok()
                    .and_then(crate::fs_util::unix_ms)
                    .unwrap_or(0)
            })
    }

    /// Whether the chat's row is on Home: not dismissed, or a message after the dismissal.
    pub fn listed(dir: &ChatDir) -> bool {
        listed_at(dir, || last_message_ms(dir))
    }

    /// `listed` for a caller that has `last_message_ms` already, or reads it only when a mark exists.
    pub fn listed_at(dir: &ChatDir, last: impl FnOnce() -> u64) -> bool {
        let at = std::fs::read_to_string(dir.path.join(DISMISSED_FILE))
            .ok()
            .and_then(|text| text.trim().parse::<u64>().ok());
        at.is_none_or(|at| last() > at)
    }

    /// The owner dismisses an open chat's row at `now` (ms). An unknown or a closed name is refused.
    pub fn dismiss(name: &str, now: u64) -> Result<()> {
        let dir = chats::open_chat(name)?;
        store::write_atomic(&dir.path.join(DISMISSED_FILE), now.to_string().as_bytes())
    }

    /// The Home folder the owner put the chat in, if any. A folder exists only while a chat is in it.
    pub fn folder(dir: &ChatDir) -> Option<String> {
        let text = std::fs::read_to_string(dir.path.join(FOLDER_FILE)).ok()?;
        Some(text.trim().to_string()).filter(|name| !name.is_empty())
    }

    /// A folder's name: one line of 1 to `MAX_FOLDER_CHARS` characters, trimmed.
    fn checked_folder(name: &str) -> Result<&str> {
        let name = name.trim();
        let chars = name.chars().count();
        if chars == 0 || chars > MAX_FOLDER_CHARS || name.chars().any(char::is_control) {
            bail!("a folder's name is one line of 1 to {MAX_FOLDER_CHARS} characters: {name:?}");
        }
        Ok(name)
    }

    /// The owner puts an open chat in a folder, or in none (`None`: "No folder"). An unknown or a
    /// closed name is refused. No registry: a folder is its chats' `folder` files, so it is gone with
    /// its last chat.
    pub fn set_folder(name: &str, folder: Option<&str>) -> Result<()> {
        let dir = chats::open_chat(name)?;
        let path = dir.path.join(FOLDER_FILE);
        match folder {
            Some(folder) => store::write_atomic(&path, checked_folder(folder)?.as_bytes()),
            None => match std::fs::remove_file(path) {
                Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
                _ => Ok(()),
            },
        }
    }

    /// One section of Home: the chats of a folder, or those of none (`name` None).
    pub struct Section<T> {
        pub name: Option<String>,
        pub items: Vec<T>,
    }

    /// Home's sections of the chats `ordered` as Home lists them: a folder where its first chat is,
    /// so folders go by their newest chat, each keeps its chats in that order; the chats of no folder
    /// come last. Nothing here sorts.
    pub fn sections<T>(
        ordered: Vec<T>,
        folder_of: impl Fn(&T) -> Option<String>,
    ) -> Vec<Section<T>> {
        let mut out: Vec<Section<T>> = Vec::new();
        let mut none = Vec::new();
        for item in ordered {
            let Some(name) = folder_of(&item) else {
                none.push(item);
                continue;
            };
            match out
                .iter_mut()
                .find(|found| found.name.as_deref() == Some(&name))
            {
                Some(found) => found.items.push(item),
                None => out.push(Section {
                    name: Some(name),
                    items: vec![item],
                }),
            }
        }
        if !none.is_empty() {
            out.push(Section {
                name: None,
                items: none,
            });
        }
        out
    }

    /// The chat is opened again: its row is listed from now on.
    pub fn clear(dir: &ChatDir) -> Result<()> {
        match std::fs::remove_file(dir.path.join(DISMISSED_FILE)) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_reads_a_private_chat_as_its_name_and_a_mark() {
        let mut rows = vec![
            serde_json::json!({"name": "diary", "private": true, "goal": "tax words", "shown": "Taxes", "state": "open"}),
            serde_json::json!({"name": "plain", "goal": "ship", "state": "open"}),
        ];
        hide_private(&mut rows);
        assert_eq!(
            rows[0],
            serde_json::json!({"name": "diary", "private": true, "state": "open"})
        );
        assert_eq!(rows[1]["goal"], "ship");
    }

    #[test]
    fn the_shown_name_is_the_title_then_the_main_name_then_the_id() {
        assert_eq!(shown_of("Fee table", None, "fees"), "Fee table");
        assert_eq!(shown_of("Fee table", Some("wsx"), "fees"), "Fee table");
        assert_eq!(shown_of("", Some("wsx"), "manager-chat"), "wsx");
        assert_eq!(shown_of("", None, "fees"), "fees");
    }

    #[test]
    fn a_title_is_trimmed_one_line_and_at_most_forty_characters() {
        assert_eq!(checked_title("  Fee table \n").unwrap(), "Fee table");
        assert_eq!(checked_title("   ").unwrap(), "");
        assert!(checked_title(&"x".repeat(40)).is_ok());
        let long = checked_title(&"é".repeat(41)).unwrap_err().to_string();
        assert!(long.contains("at most 40") && long.contains("41"), "{long}");
        let lines = checked_title("two\nlines").unwrap_err().to_string();
        assert!(lines.contains("one line"), "{lines}");
    }

    #[test]
    fn a_lead_name_is_a_free_word_and_a_number_when_every_word_is_taken() {
        let words = super::LEAD_NAMES;
        assert_eq!(words.len(), 128);
        assert_eq!(
            words.iter().collect::<HashSet<_>>().len(),
            128,
            "a word repeats in the list"
        );
        let mut held: HashSet<String> = words.iter().map(|word| word.to_string()).collect();
        // ^ One word free: it is the pick, whatever the random start.
        held.remove("Otter");
        for _ in 0..20 {
            assert_eq!(free_name(&held), "Otter");
        }
        held.insert("Otter".into());
        let numbered = free_name(&held);
        let (word, n) = numbered.split_once(' ').expect("a word and a number");
        assert!(words.contains(&word) && n == "2", "{numbered}");
    }
}
