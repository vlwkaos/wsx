//! The owner's favorite models (docs/web-client-tasks.md "Models"): `PUT api/models/favorites`
//! writes the ordered list into the global `[[agents]]` and `GET api/models` reads it back. An
//! entry the file already holds keeps its own keys, entries that are not favorites keep their
//! places, and a refused list (a bad entry, a stale page, a site that does not manage projects)
//! leaves the file as it was. Real `wsx web serve` over the fixture's config file.

#![cfg(target_os = "macos")]

mod common;

use common::{
    web::{serve, serve_site, Site},
    Fixture,
};
use serde_json::{json, Value};
use std::fs;

// ^ The session agent sits between the two favorites, so a merge that moves it shows.
const SEEDED: &str = r#"
[[agents]]
name = "pi-lean"
command = ["pi", "-m"]
adapter = "pi"
model = "anthropic/claude-sonnet"
budget_usd_per_day = 5
may = ["answer"]

[[agents]]
name = "shell-only"
command = ["codex"]

[[agents]]
name = "claude-opus"
command = ["claude", "--verbose"]
adapter = "claude"
model = "opus"
"#;

fn names(reply: &Value, list: &str) -> Vec<String> {
    reply[list]
        .as_array()
        .expect("a list")
        .iter()
        .map(|row| row["name"].as_str().expect("a name").to_string())
        .collect()
}

fn get(site: &Site) -> Value {
    let (status, _, body) = site.request("GET", "/api/models", None);
    assert_eq!(status, 200, "{body}");
    serde_json::from_str(&body).unwrap()
}

fn put(site: &Site, expected: &[&str], favorites: Value) -> (u16, Value) {
    let body = json!({ "expected": expected, "favorites": favorites });
    let (status, _, text) = site.request("PUT", "/api/models/favorites", Some(&body));
    (status, serde_json::from_str(&text).unwrap_or(Value::Null))
}

fn agents(config: &std::path::Path) -> Vec<toml::Value> {
    let file: toml::Value = toml::from_str(&fs::read_to_string(config).unwrap()).unwrap();
    file["agents"].as_array().expect("agents").clone()
}

fn list(value: &toml::Value) -> Vec<&str> {
    value
        .as_array()
        .expect("a list")
        .iter()
        .map(|item| item.as_str().unwrap())
        .collect()
}

#[test]
fn favorites_round_trip_into_the_agents_and_keep_what_the_file_holds() {
    let fixture = Fixture::new();
    let config = fixture
        .root
        .join("home/Library/Application Support/wsx/config-v2.toml");
    let mut text = fs::read_to_string(&config).unwrap();
    text.push_str(SEEDED);
    fs::write(&config, text).unwrap();
    let opus = json!({ "name": "claude-opus", "adapter": "claude", "model": "opus", "effort": "high",
                       "tags": ["Plan"], "level": 5 });
    let haiku = json!({ "name": "claude-haiku", "adapter": "claude", "model": "haiku",
                        "tags": ["work", "fast"], "level": 3 });
    let pi = json!({ "name": "pi-lean", "adapter": "pi", "model": "anthropic/claude-sonnet",
                     "tags": ["fallback"], "level": 4 });

    // ^ A site granted one project reads the favorites but never writes the owner's agents.
    {
        let (_server, narrow) = serve(&fixture);
        let read = get(&narrow);
        assert_eq!(names(&read, "favorites"), ["pi-lean", "claude-opus"]);
        let seeded = fs::read(&config).unwrap();
        let (status, refused) = put(&narrow, &["pi-lean", "claude-opus"], json!([opus]));
        assert_eq!(status, 403, "{refused}");
        assert_eq!(fs::read(&config).unwrap(), seeded);
    }

    let (_server, site) = serve_site(
        &fixture,
        "[\"chat\", \"terminal\"]",
        "\"all\"",
        ", \"terminal_view\", \"terminal_input\"",
        "",
    );
    let before = get(&site);
    assert!(
        !names(&before, "suggestions").contains(&"claude-opus".to_string()),
        "a favorite is not suggested again: {before}"
    );
    let harnesses: Vec<&str> = before["harnesses"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["adapter"].as_str().unwrap())
        .collect();
    assert_eq!(harnesses, ["claude", "opencode", "pi"]);

    let (status, saved) = put(&site, &["pi-lean", "claude-opus"], json!([opus, haiku, pi]));
    assert_eq!(status, 200, "{saved}");
    let after = get(&site);
    assert_eq!(
        names(&after, "favorites"),
        ["claude-opus", "claude-haiku", "pi-lean"]
    );
    assert_eq!(after["favorites"][0]["tags"], json!(["plan"]));
    assert_eq!(after["favorites"][0]["level"], 5);
    assert_eq!(after["favorites"][0]["effort"], "high");

    let file = agents(&config);
    let agent = |name: &str| -> &toml::Value {
        file.iter()
            .find(|agent| agent["name"].as_str() == Some(name))
            .unwrap_or_else(|| panic!("no agent {name}: {file:?}"))
    };
    let order: Vec<&str> = file.iter().map(|a| a["name"].as_str().unwrap()).collect();
    assert_eq!(
        order,
        ["claude-opus", "shell-only", "claude-haiku", "pi-lean"],
        "the favorites fill the favorites' places; the session agent keeps its own"
    );
    assert_eq!(list(&agent("shell-only")["command"]), ["codex"]);
    assert_eq!(
        list(&agent("claude-opus")["command"]),
        ["claude", "--verbose"]
    );
    assert_eq!(agent("claude-opus")["level"].as_integer(), Some(5));
    assert_eq!(list(&agent("claude-haiku")["command"]), ["claude"]);
    assert_eq!(list(&agent("claude-haiku")["tags"]), ["work", "fast"]);
    let lean = agent("pi-lean");
    assert_eq!(list(&lean["command"]), ["pi", "-m"]);
    assert_eq!(lean["budget_usd_per_day"].as_integer(), Some(5));
    assert_eq!(list(&lean["may"]), ["answer"]);
    assert_eq!(lean["level"].as_integer(), Some(4));

    let now = ["claude-opus", "claude-haiku", "pi-lean"];
    let kept = fs::read(&config).unwrap();
    for (case, expected, favorites, code) in [
        (
            "level 9",
            &now[..],
            json!([{ "name": "x", "adapter": "claude", "model": "opus", "level": 9 }]),
            400,
        ),
        (
            "level 0",
            &now[..],
            json!([{ "name": "x", "adapter": "claude", "model": "opus", "level": 0 }]),
            400,
        ),
        (
            "adapter codex",
            &now[..],
            json!([{ "name": "x", "adapter": "codex", "model": "gpt" }]),
            400,
        ),
        (
            "a name twice",
            &now[..],
            json!([
                { "name": "x", "adapter": "claude", "model": "opus" },
                { "name": "x", "adapter": "claude", "model": "sonnet" },
            ]),
            400,
        ),
        (
            "a tag with a space",
            &now[..],
            json!([{ "name": "y", "adapter": "claude", "model": "opus", "tags": ["Bad tag"] }]),
            400,
        ),
        (
            "the name of the session agent",
            &now[..],
            json!([{ "name": "shell-only", "adapter": "claude", "model": "opus" }]),
            400,
        ),
        (
            "a page that read the list before the last save",
            &["pi-lean", "claude-opus"][..],
            json!([opus]),
            409,
        ),
    ] {
        let (status, refused) = put(&site, expected, favorites);
        assert_eq!(status, code, "{case}: {refused}");
        assert_eq!(fs::read(&config).unwrap(), kept, "{case} changed the file");
    }

    // ^ Removing a favorite removes its entry and nothing else.
    let (status, removed) = put(&site, &now, json!([opus, pi]));
    assert_eq!(status, 200, "{removed}");
    let order: Vec<String> = agents(&config)
        .iter()
        .map(|a| a["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(order, ["claude-opus", "shell-only", "pi-lean"]);
}

/// A picked favorite's level reaches the chat: a new work chat starts on it (and keeps it as the
/// level its work needs), the next new chat's model carries it, and a model switch sets it.
#[test]
fn a_picked_level_reaches_new_chats_the_next_chats_model_and_a_switch() {
    let fixture = Fixture::new();
    fixture.json(&["workstream", "cutover", "--apply", "--json"]);
    // ^ wsxd learns the project from a client's sync.
    let synced = fixture.wsx(&["status", "--json"]);
    assert!(synced.status.success(), "{synced:?}");
    let (_server, site) = serve(&fixture);
    let project = site.project_id("demo");
    let post = |path: &str, body: Value| -> Value {
        let (status, _, text) = site.request(
            "POST",
            &format!("/api/workstreams/{project}/{path}"),
            Some(&body),
        );
        assert_eq!(status, 200, "{path}: {text}");
        serde_json::from_str(&text).unwrap()
    };

    let created = post(
        "workstreams",
        json!({ "title": "Plan", "goal": "plan", "adapter": "claude", "model": "opus",
                "effort": "high", "level": 5 }),
    );
    let id = created["workstream"].as_u64().expect("a new chat");
    let chat = created["state"]["workstreams"]
        .as_array()
        .unwrap()
        .iter()
        .find(|ws| ws["id"] == id)
        .expect("the chat")
        .clone();
    assert_eq!(chat["agent"]["level"], 5, "{chat}");
    assert_eq!(chat["agent"]["effort"], "high");
    // ^ The level its work needs is kept in the store, not sent to the page.
    let store = wsx_core::workstream::Store::open_existing(fixture.root.join("state/wsx")).unwrap();
    let project_id = wsx_core::workspace::project_id("demo", &fixture.root.join("project"));
    let state = store
        .load(&project_id)
        .unwrap()
        .expect("the project's state");
    assert_eq!(state.workstream(id).expect("the chat").required_level, 5);

    let lanes = post(
        "lanes",
        json!({ "worker": { "adapter": "claude", "model": "haiku", "level": 3 } }),
    );
    assert_eq!(lanes["state"]["settings"]["worker_agent"]["level"], 3);

    let switched = post(
        "model",
        json!({ "adapter": "claude", "model": "sonnet", "level": 4 }),
    );
    assert_eq!(switched["state"]["settings"]["default_agent"]["level"], 4);
}

#[test]
fn a_role_names_a_favorite_and_goes_when_its_favorite_goes() {
    let fixture = Fixture::new();
    let config = fixture
        .root
        .join("home/Library/Application Support/wsx/config-v2.toml");
    let mut text = fs::read_to_string(&config).unwrap();
    text.push_str(SEEDED);
    fs::write(&config, text).unwrap();
    let (_server, site) = serve_site(
        &fixture,
        "[\"chat\", \"terminal\"]",
        "\"all\"",
        ", \"terminal_view\", \"terminal_input\"",
        "",
    );
    let role = |role: &str, name: Value| {
        let (status, _, body) = site.request(
            "PUT",
            "/api/models/roles",
            Some(&json!({ "role": role, "name": name })),
        );
        (status, serde_json::from_str::<Value>(&body).unwrap_or(Value::Null))
    };
    let (status, set) = role("planner", json!("claude-opus"));
    assert_eq!(status, 200, "{set}");
    assert_eq!(set["roles"]["planner"], "claude-opus");
    assert_eq!(get(&site)["roles"]["planner"], "claude-opus");
    let saved = fs::read_to_string(&config).unwrap();
    assert!(saved.contains("[roles]") && saved.contains("planner = \"claude-opus\""), "{saved}");

    // ^ Only a favorite: a session-only agent or an unknown name is refused, the file unchanged.
    for (job, name) in [("planner", "shell-only"), ("advisor", "nobody"), ("boss", "claude-opus")] {
        let before = fs::read(&config).unwrap();
        let (status, refused) = role(job, json!(name));
        assert_eq!(status, 400, "{job} {name}: {refused}");
        assert_eq!(fs::read(&config).unwrap(), before);
    }

    // ^ The planner's favorite leaves the list: the planner falls back to none.
    let (status, kept) = put(
        &site,
        &["pi-lean", "claude-opus"],
        json!([{ "name": "pi-lean", "adapter": "pi", "model": "anthropic/claude-sonnet" }]),
    );
    assert_eq!(status, 200, "{kept}");
    assert!(kept["roles"]["planner"].is_null(), "{kept}");
    assert!(!fs::read_to_string(&config).unwrap().contains("planner ="));

    let (status, cleared) = role("stand_in", Value::Null);
    assert_eq!(status, 200, "{cleared}");
}
