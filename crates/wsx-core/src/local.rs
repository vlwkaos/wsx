//! Where an agent's model runs: the one definition of a local agent. A private chat runs only
//! on one (`chats::create`), and its profile reaches no loopback port but the model's.
//! A Pi model `provider/id` is local when its provider's `baseUrl` (the owner's `models.json`,
//! or the floor's, `LOCAL_MODEL_URL`) is on this Mac's loopback; any other adapter and a
//! built-in provider are remote. ref: docs/local-model.md, docs/tasks.md "Private chats"

use crate::config::global::{AgentEntry, GlobalConfig};
use crate::policy::Capability;
use std::path::{Path, PathBuf};

/// The Pi provider name of the local-model floor.
pub const FLOOR_PROVIDER: &str = "llama-wsx";
const FLOOR_URL: &str = "http://127.0.0.1:8090";
/// The floor's name in the registry, and its default model id.
pub const FLOOR_NAME: &str = "local-model";
const FLOOR_MODEL: &str = "lfm3-coding";

/// The floor's endpoint: `LOCAL_MODEL_URL`, else the default of docs/local-model.md.
pub fn floor_url() -> String {
    std::env::var("LOCAL_MODEL_URL")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| FLOOR_URL.into())
        .trim_end_matches('/')
        .into()
}

/// The floor's model id: `LOCAL_MODEL_ID`, else the default of docs/local-model.md.
pub fn floor_model_id() -> String {
    std::env::var("LOCAL_MODEL_ID")
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| FLOOR_MODEL.into())
}

/// The floor as a registry entry: Pi on `llama-wsx/<LOCAL_MODEL_ID or the default>`. It passed
/// the stand-in's `answer`, no more. ref: docs/tasks.md "Agents"
pub fn floor_entry() -> AgentEntry {
    AgentEntry::built_in(
        FLOOR_NAME,
        "pi",
        &format!("{FLOOR_PROVIDER}/{}", floor_model_id()),
        vec![Capability::Answer],
    )
}

/// The agents wsx knows: the owner's global `[[agents]]` and the floor, which a file that runs
/// the same adapter and model replaces. A chat's agent, New chat's list and every host read it,
/// so no entry is needed to use the floor, also for a private chat.
/// ref: docs/tasks.md "Agents", docs/local-model.md
pub fn registry() -> Vec<AgentEntry> {
    let mut agents = GlobalConfig::load()
        .map(|(config, _)| config.agents)
        .unwrap_or_default();
    let floor = floor_entry();
    if !agents
        .iter()
        .any(|agent| agent.adapter == floor.adapter && agent.model == floor.model)
    {
        agents.push(floor);
    }
    agents
}

/// The owner's Pi folder: `PI_CODING_AGENT_DIR` or `~/.pi/agent`.
pub fn pi_dir() -> PathBuf {
    std::env::var_os("PI_CODING_AGENT_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .or_else(|| dirs::home_dir().map(|home| home.join(".pi/agent")))
        .unwrap_or_default()
}

/// `providers.<provider>.baseUrl` of the Pi folder's `models.json`.
pub fn models_json_url(dir: &Path, provider: &str) -> Option<String> {
    let text = std::fs::read_to_string(dir.join("models.json")).ok()?;
    let models: serde_json::Value = serde_json::from_str(&text).ok()?;
    let url = models.get("providers")?.get(provider)?.get("baseUrl")?;
    url.as_str().map(str::to_string)
}

/// The endpoint of Pi model `provider/id` that the owner's file or the floor names; a built-in
/// provider is none (it is a remote one).
pub fn pi_url(pi_dir: &Path, model: &str) -> Option<String> {
    let provider = model.split_once('/').map_or("", |(provider, _)| provider);
    models_json_url(pi_dir, provider).or_else(|| (provider == FLOOR_PROVIDER).then(floor_url))
}

/// Where a base URL points: its host (lowercase, no brackets), port and whether the host is
/// this machine's loopback.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    pub loopback: bool,
}

pub fn endpoint(url: &str) -> Option<Endpoint> {
    let (scheme, rest) = url.split_once("://").unwrap_or(("https", url));
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority.rsplit('@').next().unwrap_or("");
    let (host, port) = match authority.strip_prefix('[') {
        Some(inner) => inner.split_once(']')?,
        None => authority
            .rsplit_once(':')
            .map_or((authority, ""), |(h, p)| (h, p)),
    };
    let port = match port.trim_start_matches(':') {
        "" if scheme == "http" => 80,
        "" => 443,
        port => port.parse().ok()?,
    };
    let loopback =
        host.eq_ignore_ascii_case("localhost") || host == "::1" || host.starts_with("127.");
    (!host.is_empty()).then(|| Endpoint {
        host: host.to_ascii_lowercase(),
        port,
        loopback,
    })
}

/// The loopback port of the model an agent runs, when it runs on this Mac: the one port a
/// private chat's profile reaches.
fn model_port(adapter: &str, model: &str) -> Option<u16> {
    if adapter != "pi" {
        return None;
    }
    let found = endpoint(&pi_url(&pi_dir(), model)?)?;
    found.loopback.then_some(found.port)
}

/// Whether the agent's model runs on this Mac.
pub fn is_local(adapter: &str, model: &str) -> bool {
    model_port(adapter, model).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_endpoint_is_local_on_the_loopback_only() {
        let port = |url: &str| endpoint(url).map(|found| (found.port, found.loopback));
        assert_eq!(port("http://127.0.0.1:8090/v1"), Some((8090, true)));
        assert_eq!(port("http://localhost/v1"), Some((80, true)));
        assert_eq!(port("http://[::1]:11434"), Some((11434, true)));
        assert_eq!(port("https://api.openai.com/v1"), Some((443, false)));
        assert_eq!(port("http://user:pw@10.0.0.5:8080"), Some((8080, false)));
        assert_eq!(port("http://127.0.0.1:x"), None);
    }
}
