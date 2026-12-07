//! The rows `chat_rows` draws for a past window of a chat, as JSON, with each row's thread:
//! what docs/design/task-threads/measure.py `--built` counts.
//! `cargo run -q -p wsx-core --example chat_threads -- <chat folder> <since ms> <until ms> [<project id>]`
//! With a project id the To check items of its tasks group each task's talk (`thread::group_checks`).

use std::path::Path;
use wsx_core::task::chat::{chat_rows, Names};
use wsx_core::task::chat_host::ChatEntry;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, since, until, project @ ..] = args.as_slice() else {
        anyhow::bail!("usage: chat_threads <chat folder> <since ms> <until ms> [<project id>]");
    };
    let (since, until): (u64, u64) = (since.parse()?, until.parse()?);
    // ^ `log.<n>.jsonl` oldest first, then `log.jsonl`.
    let mut rolled: Vec<(u64, std::path::PathBuf)> = std::fs::read_dir(folder)?
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            let name = path.file_name()?.to_str()?;
            let n = name
                .strip_prefix("log.")?
                .strip_suffix(".jsonl")?
                .parse()
                .ok()?;
            Some((n, path))
        })
        .collect();
    rolled.sort();
    let mut log: Vec<ChatEntry> = Vec::new();
    for path in rolled
        .into_iter()
        .map(|(_, path)| path)
        .chain([Path::new(folder).join("log.jsonl")])
    {
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        log.extend(
            text.lines()
                .filter_map(|line| serde_json::from_str::<ChatEntry>(line).ok()),
        );
    }
    let window: Vec<&ChatEntry> = log
        .iter()
        .filter(|entry| entry.unix_ms > since && entry.unix_ms <= until)
        .collect();
    let mut rows = chat_rows(&window, &[], &[], &[], &Names { own: "lead" });
    if let Some(project) = project.first() {
        wsx_core::task::thread::group_checks(
            &mut rows,
            &wsx_core::task::checks::read(project)?,
            false,
        );
    }
    println!("{}", serde_json::to_string(&rows)?);
    Ok(())
}
