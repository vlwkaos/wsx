//! The owner's model favorites and the harness sign-ins, Settings > Models and every model picker
//! (docs/web-client-tasks.md "Models"). A favorite is a global `[[agents]]` entry with a chat
//! adapter and a model, in file order; the other entries are kept where they are.
use crate::chat::{Fault, Outcome};
use serde::{Deserialize, Serialize};
use ts_rs::TS;
use wsx_core::config::global::{validate_agents, AgentEntry, GlobalConfig, TASK_ADAPTERS};
use wsx_core::provider;

/// Models offered before the owner has them: name, label, adapter, model, hint. OpenCode Go
/// models use the OpenCode CLI adapter.
const PRESETS: &[(&str, &str, &str, &str, &str)] = &[
    (
        "deepseek-v4.1-flash",
        "DeepSeek V4.1 Flash 1214",
        "opencode",
        "opencode-go/deepseek-v4.1-flash",
        "OpenCode Go",
    ),
    (
        "muse-ember-1.1",
        "Muse Ember 1.1",
        "opencode",
        "opencode-go/muse-ember-1.1",
        "OpenCode Go",
    ),
    ("claude-opus", "Claude Opus", "claude", "opus", "Claude"),
    (
        "claude-sonnet",
        "Claude Sonnet",
        "claude",
        "sonnet",
        "Claude",
    ),
    ("claude-haiku", "Claude Haiku", "claude", "haiku", "Claude"),
];

const MAX_FAVORITES: usize = 32;

/// `GET api/models` and `PUT api/models/favorites`.
#[derive(Serialize, TS)]
pub struct ModelsReply {
    favorites: Vec<FavoriteModel>,
    /// The presets the owner has not made favorites.
    suggestions: Vec<ModelSuggestion>,
    harnesses: Vec<Harness>,
    /// The favorite each job runs on (`[roles]`); null: the job's default.
    roles: RolesReply,
}

/// `[roles]` by favorite name. ref: docs/design/unified-workstreams.md "Roles"
#[derive(Serialize, TS)]
struct RolesReply {
    front: Option<String>,
    planner: Option<String>,
    worker: Option<String>,
    advisor: Option<String>,
    stand_in: Option<String>,
}

/// `PUT api/models/roles`: one job's favorite, or none (`name` null) for the job's default.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RoleInput {
    role: String,
    #[serde(default)]
    name: Option<String>,
}

#[derive(Serialize, TS)]
struct FavoriteModel {
    name: String,
    adapter: String,
    model: String,
    effort: Option<String>,
    tags: Vec<String>,
    level: Option<u8>,
    hint: String,
    signed_in: Option<bool>,
}

#[derive(Serialize, TS)]
struct ModelSuggestion {
    name: String,
    label: String,
    adapter: String,
    model: String,
    hint: String,
    signed_in: Option<bool>,
}

/// A harness and whether its sign-in is found on this machine; `null`: checked per model.
#[derive(Serialize, TS)]
struct Harness {
    adapter: String,
    label: String,
    signed_in: Option<bool>,
    sign_in: String,
}

/// One favorite as the page sends it.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FavoriteInput {
    name: String,
    adapter: String,
    model: String,
    #[serde(default)]
    effort: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    level: Option<u8>,
}

/// Whether this adapter/model's harness is signed in on this machine, cheaply: its key in
/// the environment, or its credential file/database present. The pickers show it so a
/// missing login is fixed before a turn fails, not discovered from an error bubble.
/// ref: docs/design/unified-workstreams.md "Providers"
fn signed_in(adapter: &str, model: &str) -> Option<bool> {
    let provider = provider::for_model(adapter, model)?;
    if !provider.key_env.is_empty()
        && std::env::var_os(provider.key_env).is_some_and(|v| !v.is_empty())
    {
        return Some(true);
    }
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    let present = match adapter {
        "opencode" => std::env::var_os("OPENCODE_DB")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                home.as_ref()
                    .map(|h| h.join(".local/share/opencode/opencode.db"))
            })
            .is_some_and(|p| p.exists()),
        "claude" => std::env::var_os("CLAUDE_CONFIG_DIR")
            .map(std::path::PathBuf::from)
            .or_else(|| home.as_ref().map(|h| h.join(".claude")))
            .is_some_and(|d| d.join(".credentials.json").exists()),
        "pi" => home
            .as_ref()
            .map(|h| h.join(".pi/agent/auth.json"))
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .is_some_and(|v| v.get(provider.id).is_some()),
        _ => false,
    };
    Some(present)
}

fn hint(label: &str, signed_in: Option<bool>) -> String {
    match signed_in {
        Some(true) => format!("{label} · signed in"),
        Some(false) => format!("{label} · no sign-in found"),
        None => label.to_string(),
    }
}

fn harness_label(adapter: &str) -> &'static str {
    match adapter {
        "claude" => "Claude",
        "opencode" => "OpenCode",
        _ => "Pi",
    }
}

/// A favorite's adapter and model: an entry with a chat adapter and a model.
fn favorite_pair(agent: &AgentEntry) -> Option<(&str, &str)> {
    let adapter = agent.adapter.as_deref()?;
    TASK_ADAPTERS
        .contains(&adapter)
        .then_some((adapter, agent.model.as_deref()?))
}

fn harnesses() -> Vec<Harness> {
    [
        (
            "claude",
            signed_in("claude", "opus"),
            "Run claude in a terminal and type /login",
        ),
        (
            "opencode",
            signed_in("opencode", "opencode-go/deepseek-v4.1-flash"),
            "Sign in here, or run opencode auth login in a terminal",
        ),
        (
            "pi",
            None,
            "Run pi in a terminal and type /login; each model shows its provider's sign-in",
        ),
    ]
    .into_iter()
    .map(|(adapter, signed_in, how)| Harness {
        adapter: adapter.into(),
        label: harness_label(adapter).into(),
        signed_in,
        sign_in: how.into(),
    })
    .collect()
}

fn reply(config: &GlobalConfig) -> ModelsReply {
    let roles = &config.roles;
    let mut out = reply_agents(&config.agents);
    out.roles = RolesReply {
        front: roles.front.clone(),
        planner: roles.planner.clone(),
        worker: roles.worker.clone(),
        advisor: roles.advisor.clone(),
        stand_in: roles.stand_in.clone(),
    };
    out
}

fn reply_agents(agents: &[AgentEntry]) -> ModelsReply {
    let favorites: Vec<FavoriteModel> = agents
        .iter()
        .filter_map(|agent| {
            let (adapter, model) = favorite_pair(agent)?;
            let signed_in = signed_in(adapter, model);
            Some(FavoriteModel {
                name: agent.name.clone(),
                hint: hint(harness_label(adapter), signed_in),
                signed_in,
                effort: agent.effort.clone(),
                tags: agent.tags.clone(),
                level: agent.level,
                adapter: adapter.into(),
                model: model.into(),
            })
        })
        .collect();
    let suggestions = PRESETS
        .iter()
        .filter(|(_, _, adapter, model, _)| {
            !favorites
                .iter()
                .any(|favorite| favorite.adapter == *adapter && favorite.model == *model)
        })
        .map(|(name, label, adapter, model, kind)| {
            let signed_in = signed_in(adapter, model);
            ModelSuggestion {
                name: (*name).into(),
                label: (*label).into(),
                adapter: (*adapter).into(),
                model: (*model).into(),
                hint: hint(kind, signed_in),
                signed_in,
            }
        })
        .collect();
    ModelsReply {
        favorites,
        suggestions,
        harnesses: harnesses(),
        roles: RolesReply {
            front: None,
            planner: None,
            worker: None,
            advisor: None,
            stand_in: None,
        },
    }
}

/// `GET api/models`. A config that does not parse lists no favorites; saving them is refused.
pub fn models() -> ModelsReply {
    reply(&crate::site::global_config().unwrap_or_default())
}

/// `PUT api/models/roles`: set or clear one job's favorite. A name that is not a favorite is
/// refused, so a role always names a model a host can run.
pub fn save_role(input: RoleInput) -> Outcome<ModelsReply> {
    let _one = crate::locked(&crate::projects::CONFIG);
    let mut config: GlobalConfig = crate::site::config_or_fault()?;
    let name = input.name.map(|name| name.trim().to_string()).filter(|n| !n.is_empty());
    if let Some(name) = &name {
        if !config
            .agents
            .iter()
            .any(|agent| &agent.name == name && wsx_core::workstream::roles::spec(agent).is_some())
        {
            return Err(Fault::new(400, "role_invalid", format!("{name} is not a favorite")));
        }
    }
    let roles = &mut config.roles;
    let slot = match input.role.as_str() {
        "front" => &mut roles.front,
        "planner" => &mut roles.planner,
        "worker" => &mut roles.worker,
        "advisor" => &mut roles.advisor,
        "stand_in" => &mut roles.stand_in,
        other => {
            return Err(Fault::new(
                400,
                "role_invalid",
                format!("{other}: a role is front, planner, worker, advisor or stand_in"),
            ))
        }
    };
    *slot = name;
    config
        .save()
        .map_err(|error| Fault::new(500, "config_save", format!("{error:#}")))?;
    Ok(reply(&config))
}

fn invalid(message: impl Into<String>) -> Fault {
    Fault::new(400, "favorites_invalid", message)
}

/// `PUT api/models/favorites`: the whole ordered list, refused (409) unless `expected` names the
/// favorites the file holds now, so a page that read an older list cannot drop what another one
/// added. An entry whose name the file holds keeps its other keys (`command`, `may`,
/// `budget_usd_per_day`, `extension`); a new one runs `command = [adapter]`. Entries that are not
/// favorites keep their places, and the favorites fill the favorites' places in the new order.
pub fn save_favorites(expected: &[String], input: Vec<FavoriteInput>) -> Outcome<ModelsReply> {
    if input.len() > MAX_FAVORITES {
        return Err(invalid(format!("at most {MAX_FAVORITES} favorites")));
    }
    let _one = crate::locked(&crate::projects::CONFIG);
    let mut config: GlobalConfig = crate::site::config_or_fault()?;
    let held = config
        .agents
        .iter()
        .filter(|agent| favorite_pair(agent).is_some());
    if !held.map(|agent| &agent.name).eq(expected.iter()) {
        return Err(Fault::new(
            409,
            "favorites_changed",
            "the favorites changed since this page read them; reload them",
        ));
    }
    let mut fresh = Vec::with_capacity(input.len());
    for favorite in input {
        let adapter = favorite.adapter.trim().to_string();
        if !TASK_ADAPTERS.contains(&adapter.as_str()) {
            return Err(invalid(format!(
                "{}: adapter must be one of: {}",
                favorite.name,
                TASK_ADAPTERS.join(", ")
            )));
        }
        let mut tags: Vec<String> = Vec::new();
        for tag in favorite.tags {
            let tag = tag.trim().to_lowercase();
            if !tag.is_empty() && !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        let name = favorite.name.trim().to_string();
        // ^ A name of an entry that is not a favorite stays in its place too, so validation
        // refuses it as declared twice.
        let mut entry = config
            .agents
            .iter()
            .find(|agent| agent.name == name && favorite_pair(agent).is_some())
            .cloned()
            .unwrap_or_else(|| AgentEntry {
                name,
                command: vec![adapter.clone()],
                adapter: None,
                model: None,
                budget_usd_per_day: None,
                extension: None,
                may: None,
                tags: Vec::new(),
                level: None,
                effort: None,
            });
        entry.adapter = Some(adapter);
        entry.model = Some(favorite.model.trim().to_string());
        entry.effort = favorite
            .effort
            .map(|effort| effort.trim().to_string())
            .filter(|effort| !effort.is_empty());
        entry.tags = tags;
        entry.level = favorite.level;
        fresh.push(entry);
    }
    // ^ The favorites go to the old favorites' places, in the new order; the rest at the end.
    let mut fresh = fresh.into_iter();
    let mut agents: Vec<AgentEntry> = config
        .agents
        .iter()
        .filter_map(|agent| match favorite_pair(agent) {
            Some(_) => fresh.next(),
            None => Some(agent.clone()),
        })
        .collect();
    agents.extend(fresh);
    validate_agents(&agents).map_err(invalid)?;
    config.agents = agents;
    // ^ A role whose favorite is gone falls back to its default rather than naming nothing.
    let names: Vec<String> = config.agents.iter().map(|agent| agent.name.clone()).collect();
    for slot in [
        &mut config.roles.front,
        &mut config.roles.planner,
        &mut config.roles.worker,
        &mut config.roles.advisor,
        &mut config.roles.stand_in,
    ] {
        if slot.as_ref().is_some_and(|name| !names.contains(name)) {
            *slot = None;
        }
    }
    config
        .save()
        .map_err(|error| Fault::new(500, "config_save", format!("{error:#}")))?;
    Ok(reply(&config))
}
