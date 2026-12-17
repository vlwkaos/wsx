//! The turn gate is one queue for the whole Mac, so `tasks.turns` is the owner's: every project's
//! turns read the owner config's numbers, and a project that names its own is refused (as
//! `tasks.boundary` is). Real files in temp config folders. ref: docs/design/scheduler.md "Turns"

use std::fs;
use wsx_core::config::project::load_task_config;

#[test]
fn the_owner_config_sets_the_gate_for_every_project_and_a_project_cannot() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("turns-config-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("config/wsx")).unwrap();
    let root = root.canonicalize().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe {
        std::env::remove_var("WSX_HOME");
        std::env::set_var("XDG_CONFIG_HOME", root.join("config"));
    }
    fs::write(
        root.join("config/wsx/wsx.config.yml"),
        "tasks:\n  turns: { max: 4, headroom: 0.5 }\n",
    )
    .unwrap();
    let project = |name: &str, yaml: &str| {
        let dir = root.join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("wsx.config.yml"), yaml).unwrap();
        dir
    };

    // ^ Two projects share one queue and one set of numbers: the owner's.
    for name in ["a", "b"] {
        let turns = load_task_config(&project(name, "tasks: {}\n"))
            .unwrap()
            .turns;
        assert_eq!((turns.max, turns.headroom), (4, 0.5), "{name}");
    }
    // ^ A project's own numbers would make two `max` values open different slot files.
    let own = load_task_config(&project("c", "tasks:\n  turns: { max: 8 }\n"));
    assert!(own
        .unwrap_err()
        .contains("tasks.turns is read only from the owner config"));
    let _ = fs::remove_dir_all(&root);
}
