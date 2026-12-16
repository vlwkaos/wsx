//! Which skills a workflow step gets (docs/design/skill-routing/README.md): the index of the
//! installed skills, the routing from files and step, a renamed or removed skill, and the flow
//! a clean landing leaves in the project's memory.

use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use wsx_core::memory::Store;
use wsx_core::model::workspace::WorkflowStep;
use wsx_core::task::skills::{self, Index, Routed, Stage};
use wsx_core::task::store::{TaskDir, RECORD_FILE};

const OWNER: [(&str, &str); 6] = [
    ("recall", "Loads broad project context: architecture, conventions, prior decisions and domain knowledge."),
    ("develop", "The engineering loop for any code implementation job: features, fixes, refactors; plans, builds and then vets the change."),
    ("vet", "The one review loop for a finished change: correctness, simplification, conventions and tests of the diff."),
    ("simplify", "Entry to the vet review loop for the working diff, before a commit."),
    ("ui-view-standards", "Design and review usable TUI, web and desktop views. Load before ANY change a person sees: component files (.tsx, .vue), layout, panels, buttons, UI text."),
    ("write-test", "Create or audit verification through real scenarios. Use for regressions, tests and lifecycle coverage."),
];

fn scratch(name: &str) -> PathBuf {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.canonicalize().unwrap()
}

fn owner_skills(name: &str) -> (PathBuf, Index) {
    let dir = scratch(name);
    for (skill, description) in OWNER {
        let folder = dir.join(skill);
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("SKILL.md"),
            format!("---\nname: {skill}\ndescription: \"{description}\"\n---\n# {skill}\n"),
        )
        .unwrap();
    }
    fs::create_dir_all(dir.join("no-skill-file")).unwrap();
    let index = Index::scan(&dir);
    (dir, index)
}

fn step(name: &str, prompt: &str) -> WorkflowStep {
    WorkflowStep {
        name: name.into(),
        prompt: prompt.into(),
    }
}

fn names(routed: &Routed) -> Vec<&str> {
    routed.picks.iter().map(|p| p.skill.as_str()).collect()
}

fn paths(list: &[&str]) -> Vec<String> {
    list.iter().map(|p| p.to_string()).collect()
}

#[test]
fn files_and_the_step_decide_the_skills_and_each_pick_says_why() {
    let (_dir, index) = owner_skills("skills-route");
    assert_eq!(
        index.len(),
        OWNER.len(),
        "a folder with no SKILL.md is no skill"
    );
    let ui = paths(&["crates/wsx-web/web/home.js", "crates/wsx/src/ui/home.rs"]);
    let core = paths(&["crates/wsx-core/src/stale.rs"]);
    let route = |name: &str, files: &[String]| skills::route(&index, &step(name, "x"), files, &[]);
    assert_eq!(names(&route("context", &ui)), ["recall"]);
    assert_eq!(
        names(&route("build", &ui)),
        ["develop", "ui-view-standards"]
    );
    assert_eq!(names(&route("review", &ui)), ["vet", "ui-view-standards"]);
    assert!(
        route("memo", &ui).picks.is_empty(),
        "the kind of work joins build and review only"
    );
    assert_eq!(names(&route("review", &core)), ["vet"]);
    let tests = paths(&["crates/wsx/tests/task_check_run.rs"]);
    assert_eq!(names(&route("review", &tests)), ["vet", "write-test"]);
    assert_eq!(
        skills::kinds(&paths(&["docs/design/ui/a.md"])),
        Vec::<&str>::new()
    );
    // ^ A skill that writes `.tsx` takes the files that end so, under any directory.
    let tsx = route("build", &paths(&["app/Home.tsx"]));
    assert!(tsx.picks.iter().any(|p| p.skill == "ui-view-standards"));
    let why = &route("review", &ui).picks[1].why;
    assert!(why.starts_with("ui work: "), "{why}");
    // ^ A step that names a skill the owner lacks is no refusal: it is left out and routing goes on.
    let routed = skills::route(&index, &step("review", "Run owner:gone."), &ui, &[]);
    assert_eq!(
        routed.notices,
        ["step \"review\" names /gone, which is not installed: left out"]
    );
    assert_eq!(names(&routed), ["vet", "ui-view-standards"]);
    let named = skills::route(&index, &step("review", "Run owner:simplify."), &[], &[]);
    assert_eq!(
        names(&named),
        ["simplify"],
        "a skill the step names is its choice"
    );
    assert_eq!(
        Stage::of(&step("work", "Implement the plan.")),
        Stage::Build
    );
}

/// A project with `n` landed tasks, and its memory store.
fn landed_tasks(home: &Path, n: usize) -> (Store, Vec<u32>) {
    // SAFETY: this file has one test that reads the environment.
    unsafe { std::env::set_var("WSX_HOME", home) };
    const PROJECT: &str = "demo-0a1b2c3d";
    let ids = (0..n)
        .map(|_| {
            let dir = TaskDir::allocate(PROJECT).unwrap();
            let record = json!({
                "id": dir.id, "project": "demo", "project_id": PROJECT, "project_path": "/p",
                "default_branch": "main", "base": "abc", "branch": "wsx/t1", "working_copy": "/p-t",
                "pane_id": null, "adapter": "claude", "model": "m", "checks": [],
                "agent_session": null, "state": "landed", "revision": 1,
                "created_unix_ms": 1, "updated_unix_ms": 2,
            });
            fs::write(dir.file(RECORD_FILE), serde_json::to_vec(&record).unwrap()).unwrap();
            dir.id
        })
        .collect();
    (
        Store::project(PROJECT, "demo", home)
            .unwrap()
            .without_rules(),
        ids,
    )
}

#[test]
fn clean_landings_leave_their_skills_in_memory_and_a_renamed_or_removed_skill_still_routes() {
    let home = scratch("skills-flow");
    let (dir, index) = owner_skills("skills-flow-owner");
    let (store, tasks) = landed_tasks(&home, 3);
    let read = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    for task in &tasks {
        let ran = read(&["write-test", "gone", "write-test"]);
        skills::record_flow(&store, &index, *task, &["ui"], Stage::Review, &ran).unwrap();
    }
    skills::record_flow(&store, &index, tasks[0], &["ui"], Stage::Review, &[]).unwrap();
    let lines = skills::flows(Some(&store), &["ui"], Stage::Review);
    assert_eq!(
        lines.len(),
        3,
        "one line per landing; a skill the index lacks is not recorded"
    );
    assert!(skills::flows(Some(&store), &[], Stage::Review).is_empty());
    let (review, ui) = (step("review", "x"), paths(&["a/ui/b.rs"]));
    let routed = skills::route(&index, &review, &ui, &lines);
    assert_eq!(names(&routed), ["vet", "ui-view-standards", "write-test"]);
    assert_eq!(routed.picks[2].why, "it ran here in 3 clean landings");
    // ^ The owner renames the skill: its description is still the same skill.
    fs::rename(dir.join("write-test"), dir.join("verify")).unwrap();
    let routed = skills::route(&Index::scan(&dir), &review, &ui, &lines);
    assert_eq!(
        names(&routed),
        ["vet", "ui-view-standards", "verify"],
        "{routed:?}"
    );
    assert!(routed.notices.is_empty());
    // ^ Removed: dropped with a notice; the step keeps its other picks.
    fs::remove_dir_all(dir.join("verify")).unwrap();
    let routed = skills::route(&Index::scan(&dir), &review, &ui, &lines);
    assert_eq!(names(&routed), ["vet", "ui-view-standards"]);
    assert_eq!(
        routed.notices,
        ["skill /write-test is gone: left out of the flows"]
    );
}

/// A project's own skills (`wsx_core::skill`, copied into the task folder) join the owner's:
/// routed by the same words, told from their own folder, and never over an owner's skill of the
/// same name.
/// ref: docs/skills.md "Delivery"
#[test]
fn a_project_skill_is_routed_and_told_from_its_own_folder() {
    let (owner, index) = owner_skills("skills-project-owner");
    let project = scratch("skills-project-own");
    for (name, description) in [
        ("cut-release", "Cut a release of the demo app: bump the version, run the locked checks, tag the commit."),
        ("vet", "A project skill that tries to take the owner's name."),
    ] {
        let folder = project.join(name);
        fs::create_dir_all(&folder).unwrap();
        fs::write(
            folder.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: \"{description}\"\n---\nbody\n"),
        )
        .unwrap();
    }
    let index = index.with_project(&project);
    assert_eq!(index.len(), OWNER.len() + 1, "the owner's `vet` wins");
    assert!(!index.get("vet").unwrap().project);

    let routed = skills::route(
        &index,
        &step("ship", "Cut a release: bump the version and tag the commit"),
        &[],
        &[],
    );
    let release = routed
        .picks
        .iter()
        .find(|p| p.skill == "cut-release")
        .expect("the project skill is picked by its words");
    assert!(release.project);
    let note = skills::note(&owner, &project, &routed.picks).unwrap();
    assert!(
        note.contains(&format!("{}/cut-release/SKILL.md", project.display())),
        "{note}"
    );
    assert!(
        !note.contains(&format!("{}/cut-release", owner.display())),
        "{note}"
    );
}
