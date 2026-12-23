//! Settings > Usage (docs/web-client-tasks.md "Usage"): a worker turn and a Front turn through the
//! fake Claude each add a line to the project's usage ledger, the append keeps the ledger bounded
//! (lines past 40 days and the oldest past the size cap go), and `GET /api/usage` sums the lines
//! per day, harness and model, per subscription, with Claude's limit windows.

// ^ Its turns run a real agent host, which runs only inside the macOS Seatbelt boundary.
#![cfg(target_os = "macos")]

mod common;

use common::{web, Fixture};
use serde_json::{json, Value};
use std::fs;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::time::{SystemTime, UNIX_EPOCH};

const DAY_MS: u64 = 86_400_000;

fn line(
    at_ms: u64,
    role: &str,
    adapter: &str,
    model: &str,
    subscription: &str,
    cost: u64,
) -> Value {
    json!({
        "at_ms": at_ms, "role": role, "adapter": adapter, "model": model,
        "subscription": subscription, "cost_micro_usd": cost, "input_tokens": 100,
        "cache_read_tokens": 2000, "cache_creation_tokens": 30, "output_tokens": 40,
    })
}

fn tokens(turn: &Value) -> u64 {
    [
        "input_tokens",
        "cache_read_tokens",
        "cache_creation_tokens",
        "output_tokens",
    ]
    .iter()
    .map(|name| turn[*name].as_u64().unwrap())
    .sum()
}

fn get(site: &web::Site, path: &str) -> Value {
    let (status, _, body) = site.request("GET", path, None);
    assert_eq!(status, 200, "{path}: {body}");
    serde_json::from_str(&body).unwrap()
}

#[test]
fn turns_fill_a_bounded_ledger_that_the_usage_screen_sums() {
    let fixture = Fixture::new();
    let project = fixture.root.join("project");
    let project_id = wsx_core::workspace::project_id("demo", &project);
    let cutover = fixture.json(&["workstream", "cutover", "--apply", "--json"]);
    assert_eq!(cutover["migrated"], false, "{cutover}");
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_millis() as u64;

    // ^ What an older run left: a line past the 40 days, filler past the size cap from 39 days
    // ago (no period of the screen reaches it), the last two days' turns on two subscriptions,
    // and a line a crash cut short.
    let runtime = fixture.root.join("state/wsx/workstreams/runtime");
    let dir = runtime.join(&project_id);
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&dir)
        .unwrap();
    let ledger = dir.join("usage.jsonl");
    let gone = line(
        now - 45 * DAY_MS,
        "worker",
        "claude",
        "gone-model",
        "claude",
        9,
    );
    let filler = line(now - 39 * DAY_MS, "worker", "pi", "filler", "pi", 1);
    let history = [
        line(
            now - DAY_MS,
            "worker",
            "pi",
            "deepseek-v4.1-flash",
            "opencode-go",
            25_000,
        ),
        line(
            now - 2 * DAY_MS,
            "lead",
            "claude",
            "claude-opus-5-5",
            "claude",
            40_000,
        ),
        line(
            now - 2 * DAY_MS,
            "worker",
            "opencode",
            "deepseek-v4.1-flash",
            "opencode-go",
            700,
        ),
    ];
    let mut bytes = format!("{gone}\n").into_bytes();
    let filler_line = format!("{filler}\n");
    while bytes.len() as u64 <= wsx_core::usage::MAX_BYTES {
        bytes.extend(filler_line.as_bytes());
    }
    for turn in &history {
        bytes.extend(format!("{turn}\n").as_bytes());
    }
    bytes.extend(b"{\"at_ms\": 12");
    fs::write(&ledger, &bytes).unwrap();
    fs::set_permissions(&ledger, fs::Permissions::from_mode(0o600)).unwrap();

    let store = wsx_core::workstream::Store::open_existing(fixture.root.join("state/wsx")).unwrap();
    let mut state = wsx_core::workstream::ProjectState::new(project_id.clone(), "demo");
    state.settings.default_agent.adapter = "claude".into();
    state.settings.default_agent.model = "fake-model".into();
    state.settings.default_agent.effort = "".into();
    // ^ A trusted lead may write beside the project: the fake keeps its trace there.
    state.settings.lead = wsx_core::workstream::LeadSettings {
        direct_write: true,
        trusted: true,
    };
    let agent = state.settings.default_agent.clone();
    let ws = state.create_workstream(
        "Usage",
        "One worker turn",
        agent,
        wsx_core::workstream::Privacy::Public,
        1,
    );
    state
        .owner_message_workstream(ws, "WORK hello.txt", None, None, vec![], vec![], 2)
        .unwrap();
    state.owner_message_front("hello there", None, None, 3);
    store.save(&mut state, 3).unwrap();
    let run = fixture.json(&["workstream", "run", "--json"]);
    assert_eq!(run["state"], "ready", "{run}");
    let lead = fixture.json(&["workstream", "lead", "--json"]);
    assert_eq!(lead["processed"], 1, "{lead}");

    // The appends kept every line of the 40 days but the oldest past the cap, and dropped the
    // 45-day line and the cut one.
    let text = fs::read_to_string(&ledger).unwrap();
    assert!(
        text.len() as u64 <= wsx_core::usage::MAX_BYTES,
        "{} bytes",
        text.len()
    );
    let turns: Vec<Value> = text
        .lines()
        .map(|line| serde_json::from_str(line).expect("every kept line parses"))
        .collect();
    assert!(turns.iter().all(|turn| turn["model"] != "gone-model"));
    assert!(turns
        .iter()
        .all(|turn| turn["at_ms"].as_u64().unwrap() + 40 * DAY_MS >= now));
    let fillers = turns
        .iter()
        .filter(|turn| turn["model"] == "filler")
        .count();
    assert!(
        fillers > 0 && fillers < (bytes.len() / filler_line.len()),
        "{fillers}"
    );
    let tail = &turns[fillers..];
    assert_eq!(&tail[..3], &history[..], "the newest lines stay, in order");
    let real = &tail[3..];
    assert_eq!(real.len(), 2, "{real:?}");
    let (worker, front) = (&real[0], &real[1]);
    assert_eq!(worker["role"], "worker");
    assert_eq!(worker["workstream"], ws);
    assert_eq!(front["role"], "lead");
    assert!(front.get("companion").is_none() && front.get("workstream").is_none());
    for turn in real {
        assert_eq!(turn["adapter"], "claude");
        assert_eq!(turn["model"], "fake-model");
        assert_eq!(turn["subscription"], "claude");
        assert!(turn["at_ms"].as_u64().unwrap() >= now);
    }
    // ^ The fake reports no tokens and no cost for a workstream or Front turn; each still counts
    // as a turn (a local model's turn costs nothing either).

    // ^ Claude's newest limit record, as `agent::note_rate_limit` keeps it at a Claude turn.
    let resets = now / 1000 + 7_200;
    let rate = json!({ "unix_ms": now, "info": { "status": "allowed_warning", "unifiedWindows": {
        "five_hour": { "status": "allowed_warning", "utilization": 0.82, "resetsAt": resets },
        "seven_day": { "status": "allowed", "utilization": 0.3, "resetsAt": resets + 3 * 86_400 },
        "overage": { "status": "rejected", "resetsAt": now / 1000 - 60 },
    }}});
    let agents = runtime.join("agents");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&agents)
        .unwrap();
    fs::write(agents.join("claude.rate.json"), rate.to_string()).unwrap();

    // ^ The web server finds the granted projects through the fixture's wsxd, which this starts.
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let (_server, site) = web::serve(&fixture);
    let week = get(&site, "/api/usage");
    assert_eq!(week["days"], 7);
    let in_week: Vec<&Value> = history.iter().chain(real).collect();
    let cost = |turns: &[&Value]| -> u64 {
        turns
            .iter()
            .map(|turn| turn["cost_micro_usd"].as_u64().unwrap())
            .sum()
    };
    let of_role = |role: &str| -> Vec<&Value> {
        in_week
            .iter()
            .copied()
            .filter(|turn| turn["role"] == role)
            .collect()
    };
    assert_eq!(week["total"]["cost_micro_usd"], cost(&in_week), "{week}");
    assert_eq!(week["total"]["turns"], 5);
    assert_eq!(week["lead"]["cost_micro_usd"], cost(&of_role("lead")));
    assert_eq!(week["workers"]["cost_micro_usd"], cost(&of_role("worker")));
    assert_eq!(week["lead"]["turns"], 2);

    // Each harness and model, the dearest first, lead and workers apart.
    let models: Vec<(String, String, u64, u64)> = week["models"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["adapter"].as_str().unwrap().to_string(),
                row["model"].as_str().unwrap().to_string(),
                row["lead"]["cost_micro_usd"].as_u64().unwrap(),
                row["workers"]["cost_micro_usd"].as_u64().unwrap(),
            )
        })
        .collect();
    let fake = (cost(&[front]), cost(&[worker]));
    assert_eq!(
        models[..2],
        [
            ("claude".into(), "claude-opus-5-5".into(), 40_000, 0),
            ("pi".into(), "deepseek-v4.1-flash".into(), 0, 25_000),
        ]
    );
    assert!(models[2..].contains(&("claude".into(), "fake-model".into(), fake.0, fake.1)));
    assert!(models[2..].contains(&("opencode".into(), "deepseek-v4.1-flash".into(), 0, 700)));
    assert_eq!(models.len(), 4);

    // Seven days, newest first; each day's cost and tokens split by the series' models.
    let daily = week["daily"].as_array().unwrap();
    assert_eq!(daily.len(), 7);
    let series: Vec<&str> = week["series"]
        .as_array()
        .unwrap()
        .iter()
        .map(|each| each["key"].as_str().unwrap())
        .collect();
    for (index, day) in daily.iter().enumerate() {
        let start = day["day_ms"].as_u64().unwrap();
        let end = if index == 0 {
            u64::MAX
        } else {
            daily[index - 1]["day_ms"].as_u64().unwrap()
        };
        let on_day: Vec<&Value> = in_week
            .iter()
            .copied()
            .filter(|turn| (start..end).contains(&turn["at_ms"].as_u64().unwrap()))
            .collect();
        for (part, key) in series.iter().enumerate() {
            let of_model: Vec<&Value> = on_day
                .iter()
                .copied()
                .filter(|turn| {
                    format!(
                        "{}/{}",
                        turn["adapter"].as_str().unwrap(),
                        turn["model"].as_str().unwrap()
                    ) == *key
                })
                .collect();
            assert_eq!(day["cost"][part], cost(&of_model), "{key} on {start}");
            let sum: u64 = of_model.iter().map(|turn| tokens(turn)).sum();
            assert_eq!(day["tokens"][part], sum, "{key} on {start}");
        }
    }

    // Every subscription of the period is a tab whatever the filter; Claude's windows that have
    // not reset come with All and Claude only.
    let tabs: Vec<&str> = week["subscriptions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tab| tab["id"].as_str().unwrap())
        .collect();
    assert_eq!(tabs, ["claude", "opencode-go"]);
    let limit = &week["limits"][0];
    assert_eq!(limit["as_of_ms"], now);
    let windows: Vec<(&str, f64, u64)> = limit["windows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|w| {
            (
                w["kind"].as_str().unwrap(),
                w["utilization"].as_f64().unwrap(),
                w["resets_ms"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        windows,
        [
            ("five_hour", 0.82, resets * 1000),
            ("seven_day", 0.3, (resets + 3 * 86_400) * 1000)
        ]
    );

    let go = get(&site, "/api/usage?days=30&subscription=opencode-go");
    assert_eq!(go["total"]["cost_micro_usd"], 25_700, "{go}");
    assert_eq!(go["workers"]["turns"], 2);
    assert_eq!(go["daily"].as_array().unwrap().len(), 30);
    assert_eq!(go["limits"], json!([]));
    assert_eq!(go["subscriptions"], week["subscriptions"]);

    let today = get(&site, "/api/usage?days=1&subscription=claude");
    assert_eq!(
        today["total"]["cost_micro_usd"],
        cost(real.iter().collect::<Vec<_>>().as_slice())
    );
    assert_eq!(today["total"]["turns"], 2);
    assert_eq!(today["limits"][0]["windows"].as_array().unwrap().len(), 2);
}
