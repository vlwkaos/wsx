//! The Threads list of a chat as the web draws it: each row's title, state word and line.
//! `XDG_STATE_HOME=<copy of the state> cargo run -q -p wsx-core --example thread_rows -- <project id> <chat>`
//! Read it from a copy: reading a chat can write its files.

use wsx_core::task::chat::{page, Names, Window};
use wsx_core::task::needs::Attention;
use wsx_core::task::store::ChatDir;
use wsx_core::task::thread::{arrange, follow_tasks, listed};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [project, chat] = args.as_slice() else {
        anyhow::bail!("usage: thread_rows <project id> <chat>");
    };
    let dir = ChatDir::existing(chat)?.ok_or_else(|| anyhow::anyhow!("no chat {chat}"))?;
    let now = wsx_core::task::now_unix_ms();
    let every = wsx_core::task::checks::read(project)?;
    let mut page = page(
        &dir,
        &Window::Tail,
        &Names { own: "lead" },
        &[],
        &every,
        now,
        |_| {},
    )?;
    let mut attention = Attention::read(project, false);
    let tasks = attention.tasks.remove(&dir.chat).unwrap_or_default();
    follow_tasks(&mut page.rows, &attention.words, &tasks);
    arrange(
        &mut page.rows,
        &attention.of(&dir.chat),
        &[],
        &tasks,
        now,
        3,
    );
    for row in listed(&page.rows)
        .into_iter()
        .filter(|row| row.task.is_some())
    {
        let state = row.word.map_or("-", |word| word.name());
        let line = row.last.as_ref().map_or("", |last| last.line.as_str());
        let title = row.quote.as_deref().unwrap_or(&row.text);
        let title = title.lines().next().unwrap_or_default();
        println!("{state:<12} {title}\n{:<12} {line}", "");
    }
    Ok(())
}
