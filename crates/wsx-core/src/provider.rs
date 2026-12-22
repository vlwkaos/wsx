//! Provider descriptors: one place for a model provider's adapter, endpoints, credential
//! variable, account bucket and context/cache policy.
//!
//! The binary's boundary, fallback/account logic and the workstream scheduler read this table
//! instead of hard-coding provider names. A provider wsx cannot name reaches nothing.

use serde::{Deserialize, Serialize};

/// How a conversation's context is renewed at a batch boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Compaction {
    /// The adapter/provider can compact a live conversation.
    Native,
    /// Renew with a structured handoff into a fresh adapter conversation.
    Handoff,
}

/// A provider reachable through a headless adapter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Provider {
    /// Provider id as it appears before `/` in `provider/model`.
    pub id: &'static str,
    /// Adapter that drives it: `pi` (built-in/custom models), `claude` or `opencode`.
    pub adapter: &'static str,
    /// The provider's primary endpoint.
    pub base_url: &'static str,
    /// Other hosts the provider's sign-in or API may call during one agent process.
    pub extra_hosts: &'static [&'static str],
    /// The environment variable holding its API key, when wsx passes one.
    pub key_env: &'static str,
    /// Whether the model runs on this Mac (loopback) and may serve a private chat.
    pub local: bool,
    /// Default context window when the model catalog has no exact value.
    pub context_window: u64,
    /// Whether a live conversation can be compacted by the adapter.
    pub compaction: Compaction,
    /// How long a parked provider conversation's prompt cache is worth resuming.
    pub cache_ttl_ms: u64,
}

const MINUTE_MS: u64 = 60_000;

/// Built-in providers wsx knows how to reach through Pi or the OpenCode CLI. Providers are data:
/// adding one is a row here, not a match arm in the host or boundary.
pub const PROVIDERS: &[Provider] = &[
    Provider {
        id: "anthropic",
        adapter: "pi",
        base_url: "https://api.anthropic.com",
        extra_hosts: &["https://platform.claude.com"],
        key_env: "ANTHROPIC_API_KEY",
        local: false,
        context_window: 1_000_000,
        compaction: Compaction::Native,
        cache_ttl_ms: 60 * MINUTE_MS,
    },
    Provider {
        id: "openai",
        adapter: "pi",
        base_url: "https://api.openai.com",
        extra_hosts: &[],
        key_env: "OPENAI_API_KEY",
        local: false,
        context_window: 400_000,
        compaction: Compaction::Native,
        cache_ttl_ms: 10 * MINUTE_MS,
    },
    Provider {
        id: "opencode-go",
        adapter: "pi",
        base_url: "https://opencode.ai/inference/go",
        extra_hosts: &["https://opencode.ai"],
        key_env: "OPENCODE_API_KEY",
        local: false,
        context_window: 1_000_000,
        compaction: Compaction::Native,
        cache_ttl_ms: 60 * MINUTE_MS,
    },
    Provider {
        id: "opencode",
        adapter: "pi",
        base_url: "https://opencode.ai/inference",
        extra_hosts: &["https://opencode.ai"],
        key_env: "OPENCODE_API_KEY",
        local: false,
        context_window: 1_000_000,
        compaction: Compaction::Native,
        cache_ttl_ms: 60 * MINUTE_MS,
    },
    Provider {
        id: "opencode-go",
        adapter: "opencode",
        base_url: "https://opencode.ai/inference/go",
        extra_hosts: &["https://opencode.ai"],
        key_env: "OPENCODE_API_KEY",
        local: false,
        context_window: 1_000_000,
        compaction: Compaction::Native,
        cache_ttl_ms: 60 * MINUTE_MS,
    },
    Provider {
        id: "opencode",
        adapter: "opencode",
        base_url: "https://opencode.ai/inference",
        extra_hosts: &["https://opencode.ai"],
        key_env: "OPENCODE_API_KEY",
        local: false,
        context_window: 1_000_000,
        compaction: Compaction::Native,
        cache_ttl_ms: 60 * MINUTE_MS,
    },
    Provider {
        id: "openrouter",
        adapter: "pi",
        base_url: "https://openrouter.ai/api/v1",
        extra_hosts: &["https://openrouter.ai"],
        key_env: "OPENROUTER_API_KEY",
        local: false,
        context_window: 200_000,
        compaction: Compaction::Native,
        cache_ttl_ms: 10 * MINUTE_MS,
    },
];

/// Provider id of a model written `provider/model`, or the provider implied by an adapter/model.
pub fn id_of(adapter: &str, model: &str) -> String {
    match adapter {
        "claude" => "anthropic".into(),
        "pi" => model
            .split_once('/')
            .map(|(provider, _)| provider.to_string())
            .unwrap_or_else(|| "custom".into()),
        other => {
            if let Some((provider, _)) = model.split_once('/') {
                provider.to_string()
            } else {
                other.to_string()
            }
        }
    }
}

/// Descriptor for an adapter/model pair. `None` for a custom or local provider wsx cannot name;
/// such an agent reaches no remote endpoint and keeps no provider key.
pub fn for_model(adapter: &str, model: &str) -> Option<&'static Provider> {
    let id = id_of(adapter, model);
    PROVIDERS
        .iter()
        .find(|provider| provider.id == id && (provider.adapter == adapter || adapter == "claude"))
}

/// The OpenCode CLI binary: `WSX_OPENCODE_BIN`, else `~/.opencode/bin/opencode`, else the
/// first `opencode` on `PATH`, else the bare name (the spawn reports it missing).
pub fn opencode_bin() -> Option<std::path::PathBuf> {
    if let Some(configured) = std::env::var_os("WSX_OPENCODE_BIN").filter(|path| !path.is_empty()) {
        return Some(std::path::PathBuf::from(configured));
    }
    let home = dirs::home_dir().map(|home| home.join(".opencode/bin/opencode"));
    if let Some(path) = home.filter(|path| path.is_file()) {
        return Some(path);
    }
    let found = std::env::var_os("PATH").and_then(|path| {
        std::env::split_paths(&path)
            .map(|dir| dir.join("opencode"))
            .find(|path| path.is_file())
    });
    found.or_else(|| Some(std::path::PathBuf::from("opencode")))
}

/// Descriptor by provider id (used by boundaries that already know the provider).
pub fn by_id(id: &str) -> Option<&'static Provider> {
    PROVIDERS.iter().find(|provider| provider.id == id)
}

/// The account bucket a model's usage limits, sign-in state and daily budget belong to. All
/// models that share a subscription share one bucket: `claude`, or `<adapter>-<provider>` for a
/// `provider/model`; an unprefixed model stays on its adapter's own bucket.
pub fn account(adapter: &str, model: &str) -> String {
    match model.split_once('/') {
        Some((provider, _)) if adapter != "claude" => format!("{adapter}-{provider}"),
        _ => adapter.to_string(),
    }
}

/// Whose plan or key pays for a turn, as the Usage screen splits spend: `account` without the
/// adapter, so one provider key (`opencode-go` through Pi or OpenCode) is one subscription.
pub fn subscription(adapter: &str, model: &str) -> String {
    match model.split_once('/') {
        Some((provider, _)) if adapter != "claude" => provider.to_string(),
        _ => adapter.to_string(),
    }
}

/// A subscription's name on screen.
pub fn subscription_label(id: &str) -> String {
    match id {
        "claude" => "Claude",
        "anthropic" => "Anthropic API",
        "openai" => "OpenAI",
        "opencode-go" => "OpenCode Go",
        "opencode" => "OpenCode",
        "openrouter" => "OpenRouter",
        "pi" => "Pi",
        other => other,
    }
    .to_string()
}

/// Whether a model is known to run off this Mac. Custom/unrecognized providers are treated as
/// remote here; the local floor keeps its own loopback check.
pub fn is_remote(adapter: &str, model: &str) -> bool {
    for_model(adapter, model).is_some_and(|provider| !provider.local)
}

/// What switching a conversation's adapter/model does to its cached prefix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheImpact {
    /// True only when the exact adapter/model pair is unchanged, so a resumed conversation's
    /// provider cache prefix stays valid.
    pub preserves_cache: bool,
    /// Plain-language explanation of why the cache survives or will be rebuilt.
    pub reason: String,
}

/// Whether a model may run a private workstream. Named providers carry their locality; the
/// built-in local-model floor uses the `llama-wsx/` namespace.
pub fn is_local(adapter: &str, model: &str) -> bool {
    for_model(adapter, model).is_some_and(|provider| provider.local)
        || (adapter == "pi" && model.starts_with("llama-wsx/"))
}

/// The context impact of switching from one adapter/model to another.
pub fn switch_impact(
    from_adapter: &str,
    from_model: &str,
    to_adapter: &str,
    to_model: &str,
) -> CacheImpact {
    if from_adapter == to_adapter && from_model == to_model {
        return CacheImpact {
            preserves_cache: true,
            reason: "same adapter and model; the cached conversation is kept".into(),
        };
    }
    let from_provider = id_of(from_adapter, from_model);
    let to_provider = id_of(to_adapter, to_model);
    let reason = if from_adapter == to_adapter && from_provider == to_provider {
        format!(
            "model changed from {from_model} to {to_model} within provider {to_provider}; provider prompt caches are keyed by model, so the cached prefix will be rebuilt"
        )
    } else {
        format!(
            "provider changed from {from_adapter}/{from_provider} to {to_adapter}/{to_provider}; cached prefixes are provider-specific and will not be reused"
        )
    };
    CacheImpact {
        preserves_cache: false,
        reason,
    }
}

/// Limits used to turn a provider's context window into concrete renewal thresholds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextLimits {
    pub soft_cap: u64,
    pub hard_cap: u64,
    /// Numerator/denominator so the values serialize and compare exactly.
    pub soft_window_frac: (u64, u64),
    pub hard_window_frac: (u64, u64),
    pub output_reserve: u64,
}

impl Default for ContextLimits {
    fn default() -> Self {
        Self {
            soft_cap: 500_000,
            hard_cap: 800_000,
            soft_window_frac: (3, 5),
            hard_window_frac: (4, 5),
            output_reserve: 32_000,
        }
    }
}

/// What the workstream host does to a conversation before the next batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ContextAction {
    /// Continue the same adapter conversation; its cache prefix stays valid.
    Keep,
    /// Compact the live conversation (provider-native) before the next batch.
    Compact,
    /// Start a fresh adapter conversation with the workstream's structured handoff.
    Renew,
}

/// Concrete thresholds and the action for a measured context size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContextDecision {
    pub window: u64,
    pub soft: u64,
    pub hard: u64,
    pub cache_ttl_ms: u64,
    pub compaction: Compaction,
    pub action: ContextAction,
}

/// The one context-policy rule. `tokens`: last measured main-conversation context. `idle_ms`:
/// time since the conversation last ran. Thresholds are per provider/model window and capped by
/// `limits`; renewal/compaction only happens at a batch boundary, called by the coordinator.
pub fn context_decision(
    provider: Option<&Provider>,
    tokens: u64,
    idle_ms: u64,
    limits: ContextLimits,
) -> ContextDecision {
    let window = provider.map_or(200_000, |provider| provider.context_window);
    let compaction = provider.map_or(Compaction::Handoff, |provider| provider.compaction);
    let cache_ttl_ms = provider.map_or(10 * MINUTE_MS, |provider| provider.cache_ttl_ms);
    let fraction = |(num, den): (u64, u64)| {
        window
            .saturating_mul(num)
            .checked_div(den.max(1))
            .unwrap_or(0)
            .saturating_sub(limits.output_reserve)
    };
    let soft = limits.soft_cap.min(fraction(limits.soft_window_frac));
    let hard = limits
        .hard_cap
        .min(fraction(limits.hard_window_frac))
        .max(soft);
    let action = if tokens >= hard {
        ContextAction::Renew
    } else if tokens >= soft {
        // ^ Idle expiry never forces Renew: a resumed cold cache rewrites the same prefix a
        // renewal would, but keeps the whole context. Renewal is for the hard limit only.
        let _ = idle_ms;
        if compaction == Compaction::Native {
            ContextAction::Compact
        } else {
            ContextAction::Keep
        }
    } else {
        ContextAction::Keep
    };
    ContextDecision {
        window,
        soft,
        hard,
        cache_ttl_ms,
        compaction,
        action,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opencode_go_is_a_named_pi_provider() {
        let provider = for_model("pi", "opencode-go/kimi-k3.1-pro").unwrap();
        assert_eq!(provider.id, "opencode-go");
        assert_eq!(provider.key_env, "OPENCODE_API_KEY");
        assert_eq!(account("pi", "opencode-go/kimi-k3.1-pro"), "pi-opencode-go");
        assert_eq!(
            account("pi", "opencode-go/deepseek-v4-pro"),
            "pi-opencode-go"
        );
        assert_eq!(account("pi", "gpt-5"), "pi");
        assert_eq!(account("claude", "opus"), "claude");
        assert!(is_remote("pi", "opencode-go/kimi-k3.1-pro"));
        let opencode = for_model("opencode", "opencode-go/deepseek-v4.1-flash").unwrap();
        assert_eq!(opencode.id, "opencode-go");
        assert_eq!(opencode.adapter, "opencode");
        assert_eq!(
            account("opencode", "opencode-go/deepseek-v4.1-flash"),
            "opencode-opencode-go"
        );
        assert!(is_remote("opencode", "opencode-go/deepseek-v4.1-flash"));
    }

    #[test]
    fn context_thresholds_scale_with_the_window_and_cap() {
        let limits = ContextLimits::default();
        let big = by_id("anthropic").unwrap();
        let small = Provider {
            context_window: 200_000,
            ..*by_id("openai").unwrap()
        };
        let big = context_decision(Some(big), 0, 0, limits);
        assert_eq!(big.soft, 500_000);
        assert_eq!(big.hard, 768_000);
        let small = context_decision(Some(&small), 0, 0, limits);
        assert_eq!(small.soft, 88_000);
        assert_eq!(small.hard, 128_000);
    }

    #[test]
    fn context_action_renews_at_hard_and_compacts_at_soft() {
        let limits = ContextLimits::default();
        let provider = by_id("opencode-go").unwrap();
        assert_eq!(
            context_decision(Some(provider), 10_000, 0, limits).action,
            ContextAction::Keep
        );
        assert_eq!(
            context_decision(Some(provider), 600_000, 0, limits).action,
            ContextAction::Compact
        );
        assert_eq!(
            context_decision(Some(provider), 900_000, 0, limits).action,
            ContextAction::Renew
        );
        assert_eq!(
            context_decision(Some(provider), 600_000, 61 * MINUTE_MS, limits).action,
            ContextAction::Compact
        );
    }
    #[test]
    fn switching_models_preserves_cache_only_for_the_same_pair() {
        let same = switch_impact(
            "pi",
            "opencode-go/kimi-k3.1-pro",
            "pi",
            "opencode-go/kimi-k3.1-pro",
        );
        assert!(same.preserves_cache);
        let model = switch_impact(
            "pi",
            "opencode-go/kimi-k3.1-pro",
            "pi",
            "opencode-go/deepseek-v4-pro",
        );
        assert!(!model.preserves_cache);
        assert!(model.reason.contains("within provider opencode-go"));
        let provider = switch_impact("claude", "opus", "pi", "opencode-go/kimi-k3.1-pro");
        assert!(!provider.preserves_cache);
        assert!(provider.reason.contains("provider changed"));
        assert!(is_local("pi", "llama-wsx/lfm3-coding"));
        assert!(!is_local("pi", "opencode-go/kimi-k3.1-pro"));
    }
}
