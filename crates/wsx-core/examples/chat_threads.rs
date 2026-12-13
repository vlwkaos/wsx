//! The rows `chat_rows` draws for a past window of a chat, as JSON, with each row's thread:
//! what docs/design/task-threads/measure.py `--built` counts.
//! `cargo run -q -p wsx-core --example chat_threads -- <chat folder> <since ms> <until ms>`
//! A task's thread is rooted as the chat roots it (`thread::root_tasks`); the looks that still
//! wait for the owner (`thread::waiting_looks`) go to stderr, one line each.

use std::path::Path;
use wsx_core::task::chat::{chat_rows, Names};
use wsx_core::task::chat_host::ChatEntry;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [folder, since, until] = args.as_slice() else {
        anyhow::bail!("usage: chat_threads <chat folder> <since ms> <until ms>");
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
    wsx_core::task::chat_host::apply_moves(&mut log);
    let window: Vec<&ChatEntry> = log
        .iter()
        .filter(|entry| entry.unix_ms > since && entry.unix_ms <= until)
        .collect();
    let mut rows = chat_rows(&window, &[], &[], &[], &Names { own: "lead" });
    wsx_core::task::thread::root_tasks(&mut rows);
    let owned: Vec<ChatEntry> = window.iter().map(|entry| (*entry).clone()).collect();
    for look in wsx_core::task::thread::waiting_looks(&owned) {
        eprintln!("look #{} at {}: {}", look.task, look.unix_ms, look.say);
    }
    println!("{}", serde_json::to_string(&rows)?);
    Ok(())
}
