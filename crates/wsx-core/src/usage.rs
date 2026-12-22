//! What the agents spent: each project's usage ledger (`workstreams/runtime/<project-id>/usage.jsonl`,
//! one JSON line per Front, companion or worker turn) and the sums the web's Usage screen shows,
//! with Claude's subscription limit windows. ref: docs/web-client-tasks.md "Usage"

use crate::jsonl_log::JsonlLog;
use crate::workspace::{project_runtime_root, validate_project_id};
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::io::Read;
use std::path::Path;

const DAY_MS: u64 = 86_400_000;
/// A ledger line older than this many days goes at the next append that finds one.
pub const KEEP_DAYS: u64 = 40;
/// A ledger past this size drops its oldest lines at the next append, down to `KEEP_BYTES`.
/// About 300 bytes a line: some 900 turns a day over 30 days.
pub const MAX_BYTES: u64 = 8 * 1024 * 1024;
const KEEP_BYTES: usize = 6 * 1024 * 1024;
/// The longest adapter, model or subscription name a line keeps.
const MAX_NAME: usize = 120;
/// The longest period the Usage screen asks for, in days.
pub const MAX_DAYS: u32 = 31;
/// The stacked parts of a day's bar: the dearest models, then `other` (the theme's
/// `--color-series-1` to `-7`).
const SERIES: usize = 7;

/// Who ran a turn: the project's lead (Front or a companion) or a workstream's worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    Lead,
    Worker,
}

/// One ledger line: one agent turn and what it cost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turn {
    pub at_ms: u64,
    pub role: Role,
    /// The worker's workstream.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workstream: Option<u64>,
    /// The companion a lead turn ran for; none for Front.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub companion: Option<u64>,
    pub adapter: String,
    pub model: String,
    /// Whose plan or key paid (`provider::subscription`).
    pub subscription: String,
    #[serde(default)]
    pub cost_micro_usd: u64,
    #[serde(default)]
    pub input_tokens: u64,
    #[serde(default)]
    pub cache_read_tokens: u64,
    #[serde(default)]
    pub cache_creation_tokens: u64,
    #[serde(default)]
    pub output_tokens: u64,
}

fn clip(name: &mut String) {
    if name.len() > MAX_NAME {
        let mut end = MAX_NAME;
        while !name.is_char_boundary(end) {
            end -= 1;
        }
        name.truncate(end);
    }
}

/// One project's ledger.
pub struct Ledger {
    log: JsonlLog,
}

impl Ledger {
    /// The ledger in `dir`, a project's runtime folder.
    pub fn at(dir: &Path) -> Self {
        Self {
            log: JsonlLog::new(dir, "usage.jsonl", "usage.lock"),
        }
    }

    /// The ledger of the project with this store id.
    pub fn project(project_id: &str) -> Result<Self> {
        validate_project_id(project_id)?;
        Ok(Self::at(&project_runtime_root().join(project_id)))
    }

    /// Append `turn` under the ledger's lock. When the oldest line is past `KEEP_DAYS` or the
    /// file past `MAX_BYTES`, the kept lines are written again first, so the file stays bounded
    /// without any other job.
    pub fn record(&self, turn: &Turn, now_ms: u64) -> Result<()> {
        let mut turn = turn.clone();
        for name in [&mut turn.adapter, &mut turn.model, &mut turn.subscription] {
            clip(name);
        }
        let _lock = self.log.lock(true)?;
        // ^ A trim that fails (a full disk) never costs the new line: the next append tries again.
        if let Err(error) = self.trim(now_ms) {
            eprintln!("wsx: cannot trim the usage ledger: {error:#}");
        }
        self.log.append(&[serde_json::to_vec(&turn)?])?;
        Ok(())
    }

    fn trim(&self, now_ms: u64) -> Result<()> {
        let path = self.log.path();
        let Ok(meta) = std::fs::metadata(&path) else {
            return Ok(());
        };
        let cutoff = now_ms.saturating_sub(KEEP_DAYS * DAY_MS);
        // ^ Lines are appended as turns end, so the first is the oldest; one that does not parse
        // (a write a crash cut short) goes too.
        let mut head = Vec::new();
        crate::jsonl_log::open_private(&path, std::fs::OpenOptions::new().read(true))?
            .take(4096)
            .read_to_end(&mut head)?;
        let first = head.split(|byte| *byte == b'\n').next().unwrap_or_default();
        let stale = !first.is_empty()
            && serde_json::from_slice::<Turn>(first).map_or(true, |turn| turn.at_ms < cutoff);
        if meta.len() <= MAX_BYTES && !stale {
            return Ok(());
        }
        let bytes = self.log.read()?;
        let mut kept: Vec<&[u8]> = bytes
            .split(|byte| *byte == b'\n')
            .filter(|line| {
                serde_json::from_slice::<Turn>(line).is_ok_and(|turn| turn.at_ms >= cutoff)
            })
            .collect();
        let mut size: usize = kept.iter().map(|line| line.len() + 1).sum();
        let mut drop = 0;
        while size > KEEP_BYTES && drop < kept.len() {
            size -= kept[drop].len() + 1;
            drop += 1;
        }
        kept.drain(..drop);
        let mut out = Vec::with_capacity(size);
        for line in kept {
            out.extend_from_slice(line);
            out.push(b'\n');
        }
        crate::fs_util::write_atomic(
            &path,
            &out,
            crate::fs_util::AtomicWrite::replace().mode(0o600),
        )
        .with_context(|| format!("cannot trim {}", path.display()))
    }

    /// Every turn on record, oldest first; a line that does not parse is skipped.
    pub fn turns(&self) -> Result<Vec<Turn>> {
        Ok(self
            .log
            .read()?
            .split(|byte| *byte == b'\n')
            .filter_map(|line| serde_json::from_slice(line).ok())
            .collect())
    }
}

/// What some turns cost.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "UsageSum"))]
pub struct Sum {
    pub cost_micro_usd: u64,
    pub input_tokens: u64,
    pub cache_read_tokens: u64,
    pub cache_creation_tokens: u64,
    pub output_tokens: u64,
    pub turns: u64,
}

impl Sum {
    fn add(&mut self, turn: &Turn) {
        self.cost_micro_usd += turn.cost_micro_usd;
        self.input_tokens += turn.input_tokens;
        self.cache_read_tokens += turn.cache_read_tokens;
        self.cache_creation_tokens += turn.cache_creation_tokens;
        self.output_tokens += turn.output_tokens;
        self.turns += 1;
    }

    /// Every token: input, cache read, cache write and output.
    pub fn tokens(&self) -> u64 {
        self.input_tokens + self.cache_read_tokens + self.cache_creation_tokens + self.output_tokens
    }
}

/// Which turns a report counts.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Filter {
    /// Days back from this machine's midnight, today included: 1 is today. 7 when absent;
    /// clamped to 1..=`MAX_DAYS`.
    pub days: Option<u32>,
    /// One subscription (`claude`, `opencode-go`); all when absent.
    pub subscription: Option<String>,
}

/// One stacked part of the day bars: a model (`adapter/model`) or `other`.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "UsageSeries"))]
pub struct Series {
    pub key: String,
    pub label: String,
}

/// One day, from its local midnight: each series' cost and tokens, in `series` order.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "UsageDay"))]
pub struct DayRow {
    pub day_ms: u64,
    pub cost: Vec<u64>,
    pub tokens: Vec<u64>,
}

/// One harness and model in the period: its lead and worker turns apart.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "UsageModel"))]
pub struct ModelRow {
    pub adapter: String,
    pub model: String,
    pub subscription: String,
    pub lead: Sum,
    pub workers: Sum,
}

/// A subscription that ran a turn in the period or has a limit on record: one tab.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct SubscriptionTab {
    pub id: String,
    pub label: String,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ProjectCost {
    pub name: String,
    pub cost_micro_usd: u64,
}

/// A subscription's newest limit record: what wsx saw at its last turn there.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct LimitState {
    pub subscription: String,
    pub as_of_ms: u64,
    pub status: String,
    pub windows: Vec<LimitWindow>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct LimitWindow {
    /// `five_hour`, `seven_day`, or another kind Claude names.
    pub kind: String,
    pub status: String,
    /// 0 to 1, when Claude says.
    pub utilization: Option<f64>,
    pub resets_ms: u64,
}

/// The Usage screen's reply: the filter's period over the granted projects.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "UsageReport"))]
pub struct Report {
    /// The period's length in days, as clamped.
    pub days: u32,
    pub total: Sum,
    pub lead: Sum,
    pub workers: Sum,
    pub series: Vec<Series>,
    /// Newest first, one per day of the period, a day with no turn included.
    pub daily: Vec<DayRow>,
    /// The dearest first, then the most tokens.
    pub models: Vec<ModelRow>,
    /// The dearest first; a project that spent nothing has no row.
    pub projects: Vec<ProjectCost>,
    /// Every subscription of the period, whatever the filter's, by name.
    pub subscriptions: Vec<SubscriptionTab>,
    /// The limit records of the filter's subscriptions.
    pub limits: Vec<LimitState>,
}

/// Sum `projects` (name, ledger turns) over `filter`'s period at `now_ms`, with `limits`.
pub fn report(
    projects: &[(String, Vec<Turn>)],
    now_ms: u64,
    filter: &Filter,
    limits: Vec<LimitState>,
) -> Report {
    let days = filter.days.unwrap_or(7).clamp(1, MAX_DAYS);
    let mut starts = vec![crate::agent::local_midnight_ms(now_ms)];
    while starts.len() < days as usize {
        let last = starts[starts.len() - 1];
        starts.push(crate::agent::local_midnight_ms(last.saturating_sub(1)));
    }
    let since = starts[starts.len() - 1];
    let wanted = |turn: &Turn| {
        filter
            .subscription
            .as_deref()
            .is_none_or(|id| turn.subscription == id)
    };
    let in_period = || {
        projects.iter().flat_map(|(name, turns)| {
            turns
                .iter()
                .filter(move |turn| turn.at_ms >= since && turn.at_ms <= now_ms)
                .map(move |turn| (name, turn))
        })
    };
    let mut tabs: BTreeSet<&str> = BTreeSet::new();
    let mut total = Sum::default();
    let (mut lead, mut workers) = (Sum::default(), Sum::default());
    let mut models: BTreeMap<(&str, &str), (&str, Sum, Sum)> = BTreeMap::new();
    let mut costs: HashMap<&String, u64> = HashMap::new();
    for (name, turn) in in_period() {
        tabs.insert(turn.subscription.as_str());
        if !wanted(turn) {
            continue;
        }
        total.add(turn);
        *costs.entry(name).or_default() += turn.cost_micro_usd;
        let row = models
            .entry((turn.adapter.as_str(), turn.model.as_str()))
            .or_insert((turn.subscription.as_str(), Sum::default(), Sum::default()));
        if turn.role == Role::Lead {
            lead.add(turn);
            row.1.add(turn);
        } else {
            workers.add(turn);
            row.2.add(turn);
        }
    }
    let mut models: Vec<ModelRow> = models
        .into_iter()
        .map(
            |((adapter, model), (subscription, lead, workers))| ModelRow {
                adapter: adapter.into(),
                model: model.into(),
                subscription: subscription.into(),
                lead,
                workers,
            },
        )
        .collect();
    let spent = |row: &ModelRow| {
        (
            row.lead.cost_micro_usd + row.workers.cost_micro_usd,
            row.lead.tokens() + row.workers.tokens(),
        )
    };
    models.sort_by_key(|row| std::cmp::Reverse(spent(row)));
    // ^ The dearest models each have a part; past the colors the rest share `other`.
    let named = if models.len() <= SERIES {
        models.len()
    } else {
        SERIES - 1
    };
    let key = |adapter: &str, model: &str| format!("{adapter}/{model}");
    let mut series: Vec<Series> = models[..named]
        .iter()
        .map(|row| Series {
            key: key(&row.adapter, &row.model),
            label: row.model.clone(),
        })
        .collect();
    if named < models.len() {
        series.push(Series {
            key: "other".into(),
            label: "Other models".into(),
        });
    }
    let part = |turn: &Turn| {
        let own = key(&turn.adapter, &turn.model);
        series
            .iter()
            .position(|each| each.key == own)
            .unwrap_or(series.len().saturating_sub(1))
    };
    let mut daily: Vec<DayRow> = starts
        .iter()
        .map(|day_ms| DayRow {
            day_ms: *day_ms,
            cost: vec![0; series.len()],
            tokens: vec![0; series.len()],
        })
        .collect();
    for (_, turn) in in_period().filter(|(_, turn)| wanted(turn)) {
        let Some(day) = starts.iter().position(|start| turn.at_ms >= *start) else {
            continue;
        };
        let part = part(turn);
        daily[day].cost[part] += turn.cost_micro_usd;
        let mut one = Sum::default();
        one.add(turn);
        daily[day].tokens[part] += one.tokens();
    }
    let mut projects: Vec<ProjectCost> = costs
        .into_iter()
        .filter(|(_, cost)| *cost > 0)
        .map(|(name, cost_micro_usd)| ProjectCost {
            name: name.clone(),
            cost_micro_usd,
        })
        .collect();
    projects.sort_by(|a, b| {
        b.cost_micro_usd
            .cmp(&a.cost_micro_usd)
            .then_with(|| a.name.cmp(&b.name))
    });
    for limit in &limits {
        tabs.insert(limit.subscription.as_str());
    }
    let mut subscriptions: Vec<SubscriptionTab> = tabs
        .into_iter()
        .map(|id| SubscriptionTab {
            id: id.into(),
            label: crate::provider::subscription_label(id),
        })
        .collect();
    // ^ By name, so a tab keeps its place when the period changes what each spent.
    subscriptions.sort_by(|a, b| a.label.cmp(&b.label));
    let limits = limits
        .into_iter()
        .filter(|limit| {
            filter
                .subscription
                .as_deref()
                .is_none_or(|id| limit.subscription == id)
        })
        .collect();
    Report {
        days,
        total,
        lead,
        workers,
        series,
        daily,
        models,
        projects,
        subscriptions,
        limits,
    }
}

/// Claude's newest limit record (`agent::rate_limit` of the `claude` account; no other adapter
/// reports one): each window `{kind, status, utilization, resets_ms}` that has not reset by
/// `now_ms`. None with no record or no window left.
pub fn claude_limits(now_ms: u64) -> Option<LimitState> {
    let record = crate::agent::rate_limit("claude", now_ms)?;
    let info = &record["info"];
    let window = |kind: &str, each: &Value| {
        let resets_ms = each["resetsAt"].as_u64()?.checked_mul(1000)?;
        (resets_ms > now_ms).then(|| LimitWindow {
            kind: kind.to_string(),
            status: each["status"].as_str().unwrap_or("").to_string(),
            utilization: each["utilization"].as_f64(),
            resets_ms,
        })
    };
    // ^ Claude Code 2.1.316 names each window in `unifiedWindows`; an older line names one.
    let windows: Vec<LimitWindow> = match info["unifiedWindows"].as_object() {
        Some(each) => each
            .iter()
            .filter_map(|(kind, each)| window(kind, each))
            .collect(),
        None => info["rateLimitType"]
            .as_str()
            .and_then(|kind| window(kind, info))
            .into_iter()
            .collect(),
    };
    (!windows.is_empty()).then(|| LimitState {
        subscription: "claude".into(),
        as_of_ms: record["unix_ms"].as_u64().unwrap_or(0),
        status: info["status"].as_str().unwrap_or("").to_string(),
        windows,
    })
}
