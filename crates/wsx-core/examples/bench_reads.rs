//! Per-source timing of wsx-core's readers, in process, on whatever state the environment points at
//! (`WSX_HOME` for the bench's own, none for the owner's real one). Read-only: it calls readers, never a
//! writer. A bench, never a test (AGENTS.md "Test placement").
//!   cargo run --release -p wsx-core --example bench_reads [runs]
//! One JSON line: the state's size, then per reader the median ms of a sweep over every project (what a
//! request that walks the granted projects pays) or of one call. `BENCH_REPO` is the checkout the git
//! readers run on (default: the current folder); `BENCH_SCAN=1` also walks the home folder once.
use std::hint::black_box;
use std::path::PathBuf;
use std::time::Instant;
use wsx_core::config::global::GlobalConfig;
use wsx_core::runtime::{default_socket_path, Client, Request, Response};
use wsx_core::task::{chats, chats_home, needs, private_copy, store, view};

/// Uses a result, so the read is not optimised away.
fn keep<T>(value: T) {
    black_box(value);
}

fn median(mut ms: Vec<f64>) -> f64 {
    ms.sort_by(|a, b| a.total_cmp(b));
    ms[ms.len() / 2]
}

fn main() {
    let runs: usize = std::env::args()
        .nth(1)
        .and_then(|runs| runs.parse().ok())
        .unwrap_or(15);
    let projects: Vec<(String, PathBuf)> = GlobalConfig::load()
        .map(|(config, _)| {
            config
                .projects
                .into_iter()
                .map(|project| (project.name, project.path))
                .collect()
        })
        .unwrap_or_default();
    let ids: Vec<String> = projects
        .iter()
        .map(|(name, path)| store::project_id(name, path))
        .collect();
    let names = chats::open_names();
    let dirs: Vec<_> = names
        .iter()
        .filter_map(|name| chats::open_chat(name).ok())
        .collect();
    let tail_bytes: u64 = dirs
        .iter()
        .map(|dir| {
            std::fs::metadata(dir.path.join("log.jsonl"))
                .map_or(0, |meta| meta.len().min(64 * 1024))
        })
        .sum();
    let log_bytes: u64 = dirs
        .iter()
        .map(|dir| std::fs::metadata(dir.path.join("log.jsonl")).map_or(0, |meta| meta.len()))
        .sum();
    let rows_total: usize = ids.iter().map(|id| chats::open_chats(id).len()).sum();

    // ^ The ledger's other parts are timed on the project with most tasks: one call, not a sweep.
    let busiest = projects
        .iter()
        .zip(&ids)
        .max_by_key(|(_, id)| view::project_tasks(id).map_or(0, |tasks| tasks.len()))
        .map(|(project, _)| project.clone());
    let repo = std::env::var_os("BENCH_REPO")
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_default());
    let client = Client::new(default_socket_path());
    let sessions = match client.call(&Request::Snapshot) {
        Ok(Response::Snapshot(snapshot)) => Some(snapshot.sessions.len()),
        _ => None,
    };
    let mut out = serde_json::Map::new();
    out.insert(
        "sessions_in_wsxd".into(),
        sessions.map_or(serde_json::Value::Null, Into::into),
    );
    out.insert("projects".into(), ids.len().into());
    out.insert("open_chats".into(), dirs.len().into());
    out.insert("chat_rows_over_projects".into(), rows_total.into());
    out.insert("tail_bytes_read_per_sweep".into(), tail_bytes.into());
    out.insert("log_bytes_total".into(), log_bytes.into());

    // ^ Each reader is one sweep: all projects (or all chats) once. The sweeps are interleaved per run,
    // so a slow moment of the machine hits every reader alike.
    type Sweep<'a> = (&'a str, Box<dyn Fn() + 'a>);
    let sweeps: Vec<Sweep> = vec![
        ("config_load", Box::new(|| keep(GlobalConfig::load()))),
        (
            "registered_load",
            Box::new(|| keep(chats::Registered::load())),
        ),
        ("open_names", Box::new(|| keep(chats::open_names()))),
        (
            "chats_all_per_project",
            Box::new(|| ids.iter().for_each(|id| keep(chats::all(id)))),
        ),
        (
            "main_chat_per_project",
            Box::new(|| ids.iter().for_each(|id| keep(store::main_chat(id)))),
        ),
        (
            "stamp_per_project",
            Box::new(|| ids.iter().for_each(|id| keep(store::stamp(id)))),
        ),
        (
            "tail_64k_per_chat",
            Box::new(|| dirs.iter().for_each(|dir| keep(dir.read_tail(64 * 1024)))),
        ),
        (
            "last_message_ms_per_chat",
            Box::new(|| {
                dirs.iter()
                    .for_each(|dir| keep(chats_home::last_message_ms(dir)))
            }),
        ),
        (
            "private_copy_pending_per_chat",
            Box::new(|| dirs.iter().for_each(|dir| keep(private_copy::pending(dir)))),
        ),
        (
            "project_tasks_per_project",
            Box::new(|| ids.iter().for_each(|id| keep(view::project_tasks(id)))),
        ),
        (
            "rows_per_project",
            Box::new(|| ids.iter().for_each(|id| keep(chats::rows(id)))),
        ),
        (
            "open_rows_per_project (the mentions path)",
            Box::new(|| {
                ids.iter()
                    .for_each(|id| keep(chats::open_rows(id, &needs::Attention::default())))
            }),
        ),
        (
            "attention_read_per_project",
            Box::new(|| {
                ids.iter()
                    .for_each(|id| keep(needs::Attention::read(id, false)))
            }),
        ),
        (
            "home_read_per_project (the TUI's and Home's cold read)",
            Box::new(|| ids.iter().for_each(|id| keep(needs::Home::read(id, false)))),
        ),
        (
            "ledger_per_project (chat ledger, no usage)",
            Box::new(|| {
                projects.iter().for_each(|(name, path)| {
                    keep(wsx_core::task::ledger::build_without_usage(name, path))
                })
            }),
        ),
        (
            "read_log_whole_per_chat (what the chat host reads per turn)",
            Box::new(|| dirs.iter().for_each(|dir| keep(dir.read_log()))),
        ),
        (
            "wsxd_snapshot (one request)",
            Box::new(|| keep(client.call(&Request::Snapshot))),
        ),
        (
            "git_info (worktree status, one checkout)",
            Box::new(|| keep(wsx_core::git::info::get_git_info(&repo, "main", &[]))),
        ),
        (
            "git_work_summary (commits ahead, one checkout)",
            Box::new(|| keep(wsx_core::git::info::work_summary(&repo, "main"))),
        ),
        (
            "ledger_with_usage (busiest project, one call)",
            Box::new(|| {
                busiest.iter().for_each(|(name, path)| {
                    keep(wsx_core::task::ledger::build(name, path));
                })
            }),
        ),
        (
            "ledger_with_census (busiest project: what `wsx chat ledger` builds)",
            Box::new(|| {
                busiest.iter().for_each(|(name, path)| {
                    keep(wsx_core::task::ledger::build_with_census(name, path));
                })
            }),
        ),
    ];
    let mut times: Vec<Vec<f64>> = vec![Vec::new(); sweeps.len()];
    for _ in 0..runs {
        for (at, (_, sweep)) in sweeps.iter().enumerate() {
            let start = Instant::now();
            sweep();
            times[at].push(start.elapsed().as_secs_f64() * 1000.0);
        }
    }
    // ^ The slow ones run three times: the census of every project (git, wsxd, processes) and, with
    // `BENCH_SCAN`, the walk of the home folder that the TUI's add-project sheet starts.
    let mut slow: Vec<(&str, Vec<f64>)> = Vec::new();
    let mut once = |name: &'static str, read: &dyn Fn()| {
        let ms = (0..3)
            .map(|_| {
                let start = Instant::now();
                read();
                start.elapsed().as_secs_f64() * 1000.0
            })
            .collect();
        slow.push((name, ms));
    };
    once("stale_census (every project's leftovers)", &|| {
        keep(wsx_core::stale::census(&projects))
    });
    if std::env::var_os("BENCH_SCAN").is_some() {
        once("project_search_scan_git_repos (home folder walk)", &|| {
            let (tx, rx) = std::sync::mpsc::channel();
            wsx_core::project_search::scan_git_repos(tx);
            keep(rx.iter().count());
        });
    }
    let rows: Vec<serde_json::Value> = sweeps
        .iter()
        .zip(times)
        .map(|((name, _), ms)| {
            serde_json::json!({ "reader": name, "sweep_ms": (median(ms) * 100.0).round() / 100.0 })
        })
        .collect();
    let mut rows = rows;
    rows.extend(slow.into_iter().map(|(name, ms)| {
        serde_json::json!({ "reader": name, "sweep_ms": (median(ms) * 100.0).round() / 100.0 })
    }));
    out.insert("readers".into(), rows.into());
    println!("{}", serde_json::Value::Object(out));
}
