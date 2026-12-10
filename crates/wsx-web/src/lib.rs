//! The wsx hosted web client: one paired site per process.
//! Contract: docs/web-client.md. Deployment: docs/web-deploy.md.
//! ^ This crate is a wsxd client like the TUI. It never starts, stops or replaces
//! the daemon.

mod assets;
mod chat;
mod commands;
mod compact;
mod devices;
mod events;
mod http;
mod open;
mod panels;
mod projects;
mod push;
mod question;
mod queue;
mod sandbox;
mod shell;
mod site;
mod tasks;
mod terminal;
mod theme;
mod views;

use anyhow::{Context, Result};
use std::future::IntoFuture;
use std::{
    collections::HashMap,
    net::{Ipv4Addr, SocketAddr},
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};
use wsx_core::media_store::{Entry, Media};

/// How long open event streams and terminals may keep a stopping server.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(2);

/// A lock that a panicked holder left poisoned still guards whole state: take it.
pub(crate) fn locked<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|lock| lock.into_inner())
}

pub(crate) struct App {
    site: site::Site,
    devices: devices::Devices,
    media: Media,
    push: Option<push::Push>,
    /// One pinned root per granted project that was opened, by canonical path.
    roots: Mutex<HashMap<std::path::PathBuf, Arc<sandbox::Root>>>,
    chat: chat::Chat,
    queue: queue::Queue,
    client: wsx_core::runtime::Client,
    assets: assets::Assets,
    limiter: http::Limiter,
    /// Tokens of the HTML pages shown in a sandboxed frame.
    views: views::Views,
    events: tokio::sync::broadcast::Sender<events::Message>,
    /// Latest workspace event, replayed first on every new stream.
    workspace: Mutex<Option<events::Message>>,
    streams: Mutex<HashMap<String, Vec<http::OpenStream>>>,
    /// Each open page by its id: its device, its event streams and the project it shows.
    pages: Mutex<HashMap<String, Page>>,
    /// Approvals whose action runs now, as `<store>/<id>`; a second tap is refused.
    approving: Mutex<std::collections::HashSet<String>>,
    /// Each project's last built task overview (`tasks::overview`).
    overviews: Mutex<tasks::Overviews>,
    /// When this server started, shown in Settings with the build.
    started_unix: u64,
    /// Why the upgrade of the running wsxd into this build failed, while it is still that
    /// daemon (docs/daemon-live-upgrade.md "A failed automatic upgrade").
    upgrade_failed: Mutex<Option<String>>,
}

/// A page of a device, for "no push for the project a page of that device shows".
pub(crate) struct Page {
    pub(crate) device: String,
    pub(crate) streams: usize,
    pub(crate) project: Option<u64>,
}

impl App {
    /// The devices with an open page that shows `project` now.
    pub(crate) fn showing(&self, project: u64) -> Vec<String> {
        let pages = crate::locked(&self.pages);
        pages
            .values()
            .filter(|page| page.streams > 0 && page.project == Some(project))
            .map(|page| page.device.clone())
            .collect()
    }

    /// The pinned root of a granted project. The caller checked the grant.
    fn root(&self, project: &Path) -> std::io::Result<Arc<sandbox::Root>> {
        let path = std::fs::canonicalize(project)?;
        let mut roots = crate::locked(&self.roots);
        if let Some(root) = roots.get(&path) {
            return Ok(root.clone());
        }
        let root = Arc::new(sandbox::Root::pin(&path)?);
        roots.insert(path, root.clone());
        Ok(root)
    }
}

pub use open::open;

/// The media store of the site named, or of the only one: chat mode's attachments go there, so
/// the web shows them.
pub fn media_store(named: Option<&str>) -> Result<Media> {
    let site = site::Site::load(&site::Site::resolve(named)?)?;
    Ok(Media::open(&site.state_dir, site.media)?)
}

/// The entry with its compact copy, when its type's copy is quick (a PDF's). A video's takes
/// minutes: a message does not wait for it and names the original.
pub fn quick_copy(media: &Media, entry: Entry) -> Entry {
    let quick = |ext: &str| compact::handles(ext) && !compact::is_slow(ext);
    match media.claim_prepare(&entry.hash, quick) {
        Some(claimed) => compact::prepare(media, &claimed.hash, &claimed.ext).unwrap_or(claimed),
        None => entry,
    }
}

/// The owner's skills a chat of `project` gets (`/` in a composer): each name and description.
pub fn owner_skills(project: &std::path::Path) -> Vec<(String, String)> {
    let listing = commands::owner_skills(project);
    let skills = listing.commands.into_iter();
    skills
        .map(|skill| (skill.name, skill.description))
        .collect()
}

/// `wsx web serve [<site>]`: run until SIGINT or SIGTERM.
pub fn serve(named: Option<&str>) -> Result<()> {
    let site = site::Site::load(&site::Site::resolve(named)?)?;
    // ^ A chat no host runs is read here too: its log of before stored places is rewritten once.
    // A chat whose host still runs older code is rewritten when that host has left. Goes with
    // `chat_migrate` once no log line holds `"to":[` (docs/design/chat-places.md).
    let swept = wsx_core::task::chat_migrate::sweep(None);
    for problem in swept.problems {
        eprintln!("{problem}");
    }
    if swept.waiting {
        std::thread::spawn(|| loop {
            std::thread::sleep(std::time::Duration::from_secs(5));
            if !wsx_core::task::chat_migrate::sweep(None).waiting {
                break;
            }
        });
    }
    let app = Arc::new(App {
        devices: devices::Devices::open(&site.state_dir)?,
        media: Media::open(&site.state_dir, site.media.clone())?,
        push: site
            .push
            .as_ref()
            .map(|settings| push::Push::open(&site.state_dir, settings))
            .transpose()?,
        roots: Mutex::new(HashMap::new()),
        chat: chat::Chat::new(),
        queue: queue::Queue::open(&site.state_dir)?,
        // Never `Client::local()`: a web server must not start wsxd.
        client: wsx_core::runtime::Client::new(wsx_core::runtime::default_socket_path()),
        assets: assets::Assets::build(&site),
        limiter: http::Limiter::new(),
        views: views::Views::new(),
        events: tokio::sync::broadcast::channel(256).0,
        workspace: Mutex::new(None),
        streams: Mutex::new(HashMap::new()),
        approving: Mutex::new(Default::default()),
        overviews: Mutex::new(HashMap::new()),
        pages: Mutex::new(HashMap::new()),
        started_unix: devices::now_unix(),
        upgrade_failed: Mutex::new(None),
        site,
    });
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async move {
            // Loopback only: the tailnet proxy is the single public entry.
            let address = SocketAddr::from((Ipv4Addr::LOCALHOST, app.site.port));
            let listener = tokio::net::TcpListener::bind(address)
                .await
                .with_context(|| format!("cannot listen on {address}"))?;
            eprintln!(
                "wsx web: site '{}' on http://{address}{} for {}{}",
                app.site.id,
                app.site.scope(),
                app.site.public.origin,
                app.site.scope()
            );
            // A listed project must be readable now; "all" pins each project on first use.
            if let site::Access::Projects(paths) = &app.site.access {
                for path in paths {
                    app.root(path)
                        .with_context(|| format!("cannot open project {}", path.display()))?;
                }
            }
            events::spawn(app.clone());
            let sweeper = app.clone();
            tokio::spawn(async move {
                let mut tick = tokio::time::interval(Duration::from_secs(60));
                loop {
                    tick.tick().await;
                    tokio::task::block_in_place(|| sweeper.media.sweep());
                }
            });
            // ^ Graceful shutdown waits for every open connection, and an event stream or a
            // terminal never ends by itself: after the signal they get a short grace period.
            let (stopping, mut stopped) = tokio::sync::watch::channel(false);
            let serve =
                axum::serve(listener, http::router(app)).with_graceful_shutdown(async move {
                    let mut terminate =
                        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
                            .expect("install SIGTERM handler");
                    tokio::select! {
                        _ = tokio::signal::ctrl_c() => {}
                        _ = terminate.recv() => {}
                    }
                    let _ = stopping.send(true);
                });
            let grace = async move {
                let _ = stopped.wait_for(|stopping| *stopping).await;
                tokio::time::sleep(SHUTDOWN_GRACE).await;
            };
            tokio::select! {
                result = serve.into_future() => result?,
                _ = grace => eprintln!("wsx web: closed the open streams at shutdown"),
            }
            Ok(())
        })
}

/// `wsx web pair [<site>] [--passkey]`: print a one-time pairing code, or a code from wsxd
/// for a paired device's passkey (docs/secrets.md "Web").
pub fn pair(named: Option<&str>, passkey: bool) -> Result<()> {
    let file = site::Site::resolve(named)?;
    let site = site::Site::load(&file)?;
    if passkey {
        let client = wsx_core::runtime::Client::local();
        let wsx_core::secret::Response::Code { code, .. } =
            wsx_core::secret::request(&client, wsx_core::secret::Action::PasskeyCode)?
        else {
            anyhow::bail!("wsxd gave no passkey code");
        };
        // ^ wsxd's code, not the site's: any paired device of this wsx may use it once.
        println!("passkey code: {code}");
        println!(
            "on the paired device open {}{}#/settings/secrets, choose Set up passkey and enter it within {} minutes",
            site.public.origin,
            site.scope(),
            wsx_core::secret::PASSKEY_CODE_SECONDS / 60
        );
        return Ok(());
    }
    let code = devices::Devices::open(&site.state_dir)?.create_pairing()?;
    println!("pairing code for '{}': {code}", site.id);
    println!("site file {}", file.display());
    println!(
        "open {}{} on the device and enter it within 10 minutes",
        site.public.origin,
        site.scope()
    );
    Ok(())
}

/// `wsx web devices [<site>] [--revoke <id>] [--json]`.
pub fn devices(named: Option<&str>, revoke: Option<&str>, json: bool) -> Result<()> {
    let site = site::Site::load(&site::Site::resolve(named)?)?;
    let devices = devices::Devices::open(&site.state_dir)?;
    if let Some(id) = revoke {
        anyhow::ensure!(devices.revoke(id)?, "no paired device has id {id}");
        println!("revoked device {id} from '{}'", site.id);
        // ^ Its passkey goes with it (docs/secrets.md "Web").
        let removed = wsx_core::secret::request(
            &wsx_core::runtime::Client::local(),
            wsx_core::secret::Action::PasskeyRemove {
                device: site.passkey_device(id),
            },
        );
        if let Err(error) = removed {
            eprintln!("warning: its passkey stays until wsxd answers: {error}");
        }
        return Ok(());
    }
    let list = devices.list()?;
    if json {
        let rows: Vec<_> = list
            .iter()
            .map(|device| {
                serde_json::json!({
                    "id": device.id, "name": device.name, "created_unix": device.created_unix,
                })
            })
            .collect();
        println!("{}", serde_json::to_string(&rows)?);
    } else if list.is_empty() {
        println!("no device is paired with '{}'", site.id);
    } else {
        println!("{} paired with '{}'", list.len(), site.id);
        println!("{:<10}{:<12}NAME", "ID", "PAIRED");
        for device in list {
            let days = devices::now_unix().saturating_sub(device.created_unix) / 86_400;
            println!(
                "{:<10}{:<12}{}",
                device.id,
                format!("{days}d ago"),
                device.name
            );
        }
    }
    Ok(())
}

/// `wsx web vapid`: print a new key pair for a site file's `[push]` section.
pub fn vapid() -> Result<()> {
    let (private, public) = push::generate_vapid()?;
    println!("# add to the site file; keep the file owner-only");
    println!("[push]\nsubject = \"mailto:you@example.com\"\nprivate_key = \"{private}\"");
    println!("# public key (the server derives it; shown for reference): {public}");
    Ok(())
}
