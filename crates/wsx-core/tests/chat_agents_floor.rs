//! The agents a chat may run on with no `[[agents]]` in the config: the built-in local-model
//! floor is listed, runs on this Mac, and a private chat is made on it. Real files in temp
//! config and state folders. ref: docs/local-model.md, docs/tasks.md "Private chats"

use wsx_core::task::{chats, local};

const PROJECT: &str = "demo-0a1b2c3d";

#[test]
fn the_floor_is_a_chat_agent_with_no_entry_and_a_private_chat_runs_on_it() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("floor-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let root = root.canonicalize().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe {
        for name in ["LOCAL_MODEL_URL", "LOCAL_MODEL_ID", "PI_CODING_AGENT_DIR"] {
            std::env::remove_var(name);
        }
        std::env::set_var("HOME", root.join("home"));
        std::env::set_var("XDG_CONFIG_HOME", root.join("config"));
        std::env::set_var("XDG_STATE_HOME", root.join("state"));
    }

    // ^ No config at all: the floor is the one agent, local, as New chat lists it.
    let agents = chats::agent_entries();
    let floor = agents
        .iter()
        .find(|(name, _)| name == local::FLOOR_NAME)
        .unwrap_or_else(|| panic!("no floor in {agents:?}"))
        .1
        .clone();
    assert_eq!(
        (floor.adapter.as_str(), floor.model.as_str()),
        ("pi", "llama-wsx/lfm3-coding")
    );
    assert!(local::is_local(&floor.adapter, &floor.model));
    for (name, agent) in &agents {
        eprintln!(
            "{name}: {} {} local={}",
            agent.adapter,
            agent.model,
            local::is_local(&agent.adapter, &agent.model)
        );
    }

    // ^ A private chat is never the project's first (main) chat, and it runs on the floor.
    let said = chats::create(PROJECT, "secret", None, Some(local::FLOOR_NAME), true)
        .unwrap_err()
        .to_string();
    assert!(said.contains("main chat"), "{said}");
    chats::create(PROJECT, "main", None, None, false).unwrap();
    let dir = chats::create(PROJECT, "secret", None, Some(local::FLOOR_NAME), true).unwrap();
    assert!(chats::is_private(&dir));
    assert_eq!(chats::agent(&dir), Some(floor));
}
