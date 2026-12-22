//! Pushes about a project's workstreams (docs/web-client.md "Notifications"): a reply to the
//! owner in Front, an epic or a work chat, a proposal that waits for the owner or failed, and a
//! routine run that failed or found something. What is there when the server starts is not
//! news. A device whose open page shows the place gets nothing; a private chat's push names no
//! chat and carries none of its words.

use crate::events::deliver;
use crate::push::Switch;
use crate::workstreams::{self, Scope};
use crate::{chat, App};
use serde_json::json;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use wsx_core::routine::{self, Action, Response as RoutineResponse, RunStatus};
use wsx_core::workstream::{Author, Conversation, Privacy, ProjectState, ProposalState};

const EVERY: Duration = Duration::from_secs(3);
/// Routine runs are asked of wsxd less often: a run takes minutes, not seconds.
const ROUTINES_EVERY: Duration = Duration::from_secs(30);

pub fn spawn(app: Arc<App>) {
    if app.push.is_none() {
        return;
    }
    thread::Builder::new()
        .name("wsx-web-workstream-push".into())
        .spawn(move || {
            let mut watch = Watch::default();
            loop {
                watch.tick(&app);
                thread::sleep(EVERY);
            }
        })
        .expect("spawn the workstream push watch");
}

/// What one project held when last looked at.
struct Seen {
    message: u64,
    proposals: HashMap<u64, ProposalState>,
}

#[derive(Default)]
struct Watch {
    projects: HashMap<String, Seen>,
    /// The newest finished run seen, by project path and routine.
    runs: HashMap<(String, String), String>,
    /// The projects whose routines answered once: the runs seen then are no news.
    routine_seen: HashSet<String>,
    routines_at: Option<Instant>,
}

/// One push: its place is the `url` a tap opens and an open page reports.
struct Alert {
    tag: String,
    title: String,
    body: String,
    url: String,
}

impl Watch {
    fn tick(&mut self, app: &Arc<App>) {
        let Ok(snapshot) = chat::snapshot(&app.client) else {
            return;
        };
        let scopes = workstreams::scopes(&snapshot, &app.site.access);
        let mut alerts = Vec::new();
        let mut needs = 0;
        for scope in &scopes {
            let state = match workstreams::load_shared(scope) {
                Ok((Some(state), _)) => state,
                // ^ No state yet: an empty baseline, so the project's first reply is news.
                Ok((None, _)) => {
                    self.projects.entry(scope.store.clone()).or_insert(Seen {
                        message: 0,
                        proposals: HashMap::new(),
                    });
                    continue;
                }
                Err(_) => continue,
            };
            needs += state
                .proposals
                .iter()
                .filter(|p| matches!(p.state, ProposalState::Ready | ProposalState::PendingReview))
                .count();
            alerts.extend(self.project(scope, &state));
        }
        if self
            .routines_at
            .is_none_or(|at| at.elapsed() >= ROUTINES_EVERY)
        {
            self.routines_at = Some(Instant::now());
            alerts.extend(self.routines(app, &scopes));
        }
        for alert in alerts {
            let showing = app.showing(&alert.url);
            let payload = json!({
                "kind": Switch::Needs,
                "title": alert.title,
                "body": alert.body,
                "url": alert.url,
                "tag": format!("wsx-{}-{}", app.site.id, alert.tag),
                "replace": true,
                "badge": needs,
            });
            deliver(app, Switch::Needs, |device| {
                (!showing.contains(&device.device_id)).then(|| payload.clone())
            });
        }
    }

    fn project(&mut self, scope: &Scope, state: &ProjectState) -> Vec<Alert> {
        let newest = state.messages.iter().map(|m| m.id).max().unwrap_or(0);
        let proposals: HashMap<u64, ProposalState> =
            state.proposals.iter().map(|p| (p.id, p.state)).collect();
        let Some(seen) = self.projects.get_mut(&scope.store) else {
            self.projects.insert(
                scope.store.clone(),
                Seen {
                    message: newest,
                    proposals,
                },
            );
            return Vec::new();
        };
        let mut alerts = Vec::new();
        // ^ One push per conversation: its newest reply, which takes an older one's place.
        let mut replied: HashSet<String> = HashSet::new();
        for message in state.messages.iter().rev().filter(|m| m.id > seen.message) {
            if !matches!(message.author, Author::Lead | Author::Worker { .. })
                || message.kind == wsx_core::workstream::MessageKind::Plan
            {
                continue;
            }
            let (place, name, private) = conversation(scope, state, &message.conversation);
            if !replied.insert(place.clone()) {
                continue;
            }
            alerts.push(Alert {
                tag: format!("ws-{}-{}", scope.project, place.trim_start_matches("#/w/")),
                title: if private {
                    scope.name.clone()
                } else {
                    format!("{} · {name}", scope.name)
                },
                body: if private {
                    "A private chat replied".into()
                } else {
                    line(&message.body)
                },
                url: place,
            });
        }
        for proposal in &state.proposals {
            let before = seen.proposals.get(&proposal.id).copied();
            if before == Some(proposal.state) {
                continue;
            }
            let words = match proposal.state {
                ProposalState::Ready => "Ready to land",
                ProposalState::PendingReview => "Needs your review",
                ProposalState::Failed => "Failed",
                _ => continue,
            };
            let ws = Conversation::Workstream(proposal.workstream);
            let (place, name, private) = conversation(scope, state, &ws);
            alerts.push(Alert {
                tag: format!("ws-{}-proposal-{}", scope.project, proposal.id),
                title: if private {
                    scope.name.clone()
                } else {
                    format!("{} · {name}", scope.name)
                },
                body: if private {
                    format!("{words}: a private chat's proposal")
                } else {
                    format!("{words}: {}", line(&proposal.title))
                },
                url: place,
            });
        }
        seen.message = seen.message.max(newest);
        seen.proposals = proposals;
        alerts
    }

    fn routines(&mut self, app: &Arc<App>, scopes: &[Scope]) -> Vec<Alert> {
        let mut alerts = Vec::new();
        for scope in scopes {
            let Ok(RoutineResponse::Routines { routines, .. }) =
                routine::request(&app.client, &scope.path, Action::List)
            else {
                continue;
            };
            // ^ Per project, from its first answer: a wsxd that was not up yet, or a project
            // granted later, does not make every old run news.
            let first = self.routine_seen.insert(scope.path.display().to_string());
            let runs = &mut self.runs;
            for view in routines {
                let Some(run) = view.latest_run.filter(|run| run.finished_epoch.is_some()) else {
                    continue;
                };
                let key = (scope.path.display().to_string(), view.routine.name.clone());
                if runs.get(&key) == Some(&run.id) {
                    continue;
                }
                runs.insert(key, run.id.clone());
                let words = match run.status {
                    RunStatus::Failed | RunStatus::SpawnFailed | RunStatus::Interrupted => "failed",
                    RunStatus::Findings => "found something",
                    _ => continue,
                };
                if first {
                    continue;
                }
                alerts.push(Alert {
                    tag: format!("routine-{}-{}", scope.project, view.routine.name),
                    title: format!("{} · routine {}", scope.name, view.routine.name),
                    body: match line(&run.final_output) {
                        out if out.is_empty() => format!("The run {words}"),
                        out => format!("The run {words}: {out}"),
                    },
                    url: format!("#/w/{}", scope.project),
                });
            }
        }
        alerts
    }
}

/// A conversation's place (the route a tap opens), its name, and whether it is private.
fn conversation(scope: &Scope, state: &ProjectState, at: &Conversation) -> (String, String, bool) {
    let front = format!("#/w/{}", scope.project);
    match at {
        Conversation::Front => (front, "Front".into(), false),
        Conversation::Companion(id) => {
            let title = state
                .companions
                .iter()
                .find(|c| c.id == *id)
                .map_or_else(|| format!("epic {id}"), |c| c.title.clone());
            (format!("{front}/companion/{id}"), title, false)
        }
        Conversation::Workstream(id) => {
            let ws = state.workstream(*id);
            let title = ws.map_or_else(|| format!("#{id}"), |ws| format!("#{id} {}", ws.title));
            let private = ws.is_some_and(|ws| ws.privacy == Privacy::Private);
            (format!("{front}/ws/{id}"), title, private)
        }
    }
}

/// The first line of `text`, clipped for a notification.
fn line(text: &str) -> String {
    let first = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    wsx_core::workspace::clip(first, 140)
}
