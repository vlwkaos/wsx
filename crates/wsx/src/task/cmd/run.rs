//! `wsx project run`: an agent asks the owner to run one command outside its boundary.
//! ref: docs/tasks.md "Approved runs"

use super::approve::{ask_covering, request_of};
use crate::task::{acting_as_chat, project_entry};
use anyhow::{bail, Context, Result};
use std::path::PathBuf;
use wsx_core::task::chat_host::{ApprovalAction, ApprovalLine, RunSpec};
use wsx_core::task::store;

const MAX_WORDS: usize = 64;
const MAX_WORD_BYTES: usize = 4096;
const MAX_WHY_CHARS: usize = 500;

/// Record a run request. Only an agent asks: the owner runs a command in a terminal.
pub(crate) fn ask(
    project: Option<&str>,
    cwd: Option<PathBuf>,
    why: Option<String>,
    argv: Vec<String>,
    json: bool,
) -> Result<()> {
    if !acting_as_chat() {
        bail!(
            "wsx project run is how an agent asks the owner; the owner runs the command in a terminal"
        );
    }
    if argv.is_empty() || argv.len() > MAX_WORDS || argv[0].is_empty() {
        bail!("a run is one command of 1-{MAX_WORDS} words; nothing was asked");
    }
    // ^ The owner approves what the card shows: no word may hold a character that changes how
    // it reads (a control, a line break, a bidi or zero-width mark).
    if let Some(word) = argv.iter().find(|word| {
        word.len() > MAX_WORD_BYTES || word.chars().any(wsx_core::task::owner::misleading_char)
    }) {
        bail!(
            "a word of the command is over {MAX_WORD_BYTES} bytes or holds a control, line break or bidi character ({}); nothing was asked",
            wsx_core::task::owner::shown_word(&word.chars().take(40).collect::<String>())
        );
    }
    let why = why.unwrap_or_default();
    // ^ One line: a second line could pose as the owner's or wsx's words on the card.
    if why.chars().count() > MAX_WHY_CHARS
        || why.chars().any(wsx_core::task::owner::misleading_char)
    {
        bail!("--why is one line of at most {MAX_WHY_CHARS} characters; nothing was asked");
    }
    let cwd = match cwd {
        Some(cwd) => cwd,
        None => std::env::current_dir().context("no current folder")?,
    };
    let cwd = cwd
        .canonicalize()
        .with_context(|| format!("--cwd {} is not a folder here", cwd.display()))?;
    if !cwd.is_dir() {
        bail!("--cwd {} is not a folder", cwd.display());
    }
    let (name, main) = project_entry(project)?;
    let project_id = store::project_id(&name, &main);
    let mut request = request_of(ApprovalAction::Run, None, None, None);
    if let ApprovalLine::Request { run, .. } = &mut request {
        *run = Some(RunSpec {
            argv,
            cwd: cwd.display().to_string(),
            why,
        });
    }
    // ^ Never approved by an owner's chat message: the owner sees the command before it runs.
    ask_covering(&main, &project_id, request, None, json).map(drop)
}
