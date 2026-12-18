//! A task's workflow steps (docs/tasks.md "Workflow"): the owner's own steps apply to a project that
//! names none, the host sends each step as its own turn and runs the checks after the last;
//! `--skip` and `--size` leave steps out; the first turn opens with the start set of the task's
//! files (docs/memory.md "Start set"); every worker reads the owner's skills by path, and a full
//! task that never read the skill its review step names is sent back once (docs/tasks.md "Skills"). Real host
//! binary, fake Claude and Pi (`scripts/fake-claude-stream.py`, `scripts/fake-pi-rpc.py`).

#![cfg(target_os = "macos")]

mod common;

use common::{chat_runs_in, owner_steps, Fixture};
use serde_json::Value;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

/// The summaries of the task's turns, one per `result` entry.
fn turns(fixture: &Fixture, task: &Value) -> Vec<String> {
    fixture
        .entries(task)
        .iter()
        .filter(|entry| entry["kind"] == "result")
        .map(|entry| entry["summary"].as_str().unwrap_or_default().to_string())
        .collect()
}

fn step_names(task: &Value) -> Vec<String> {
    task["record"]["steps"]
        .as_array()
        .expect("steps")
        .iter()
        .map(|step| step["name"].as_str().unwrap().to_string())
        .collect()
}

fn new_id(fixture: &Fixture, args: &[&str]) -> String {
    let mut all = vec!["task", "new"];
    all.extend(args);
    all.push("--json");
    fixture.json(&all)["id"]
        .as_u64()
        .expect("task id")
        .to_string()
}

fn ready(fixture: &Fixture, id: &str) -> Value {
    let task = fixture.wait_task(id, "the task settles", |task| {
        matches!(task["state"].as_str(), Some("ready" | "failed")).then(|| task.clone())
    });
    assert_eq!(task["state"], "ready", "{}", fixture.log(&task));
    task
}

fn launch_effort(fixture: &Fixture) -> Value {
    fixture
        .traces()
        .iter()
        .rev()
        .find(|trace| !trace["launch"].is_null())
        .map(|trace| trace["effort"].clone())
        .expect("a launch")
}

fn ledger_effort(fixture: &Fixture, id: &str) -> Value {
    let ledger = fixture.json(&["chat", "ledger", "--json"]);
    ledger["open"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"].as_u64() == id.parse().ok())
        .map(|row| row["agent"]["effort"].clone())
        .expect("the task in the ledger")
}

/// The host runs every check once, after the last step's result: a bare `check-run` before it is
/// refused with the cheap path, and the last step's is answered.
// ref: docs/design/check-first.md "Why workers ran full check-runs"
#[test]
fn a_bare_check_run_is_answered_only_in_the_last_step() {
    let fixture = Fixture::with_tasks_config("  checks: [\"true\"]\n");
    owner_steps(
        &fixture,
        &[
            ("look", "CHECKRUN_TWICE"),
            ("build", "WORK s.txt CHECKRUN_TWICE"),
        ],
    );
    let id = new_id(&fixture, &["BGRESULT NOOP"]);
    ready(&fixture, &id);
    let rounds: Vec<Value> = fixture
        .traces()
        .iter()
        .filter_map(|trace| trace.get("check_run_twice").cloned())
        .collect();
    assert_eq!(rounds.len(), 2, "{rounds:?}");
    for answer in rounds[0].as_array().expect("answers") {
        assert_ne!(answer[0], 0, "{answer}");
        assert!(
            answer[1]
                .as_str()
                .is_some_and(|text| text.contains("after your last step's result")),
            "{answer}"
        );
    }
    assert!(
        rounds[1]
            .as_array()
            .expect("answers")
            .iter()
            .all(|answer| answer[0] == 0),
        "{}",
        rounds[1]
    );
}

/// The scenarios a change touches start after the last step's result, not after the step that
/// made the commit: a scenario builds, and the steps after it change nothing it could prove.
// ref: docs/tasks.md "Scenarios"
#[test]
fn the_touched_scenarios_start_after_the_last_steps_result() {
    let fixture = Fixture::with_tasks_config(
        "  scenarios:\n    gate: \"true\"\n  scenarioPaths:\n    gate: [gate.txt]\n",
    );
    owner_steps(
        &fixture,
        &[("look", "WORK gate.txt"), ("build", "NOOP second step")],
    );
    let id = new_id(&fixture, &["BGRESULT NOOP"]);
    ready(&fixture, &id);
    let task = fixture.wait_task(&id, "the scenario ran", |task| {
        fixture
            .log(task)
            .contains("\"kind\":\"check_run\"")
            .then(|| task.clone())
    });
    let kinds: Vec<String> = fixture
        .entries(&task)
        .iter()
        .map(|entry| entry["kind"].as_str().unwrap_or_default().to_string())
        .collect();
    let at = |kind: &str| kinds.iter().rposition(|found| found == kind);
    let first_run = kinds.iter().position(|kind| kind == "check_run").unwrap();
    assert_eq!(
        kinds.iter().filter(|kind| *kind == "result").count(),
        2,
        "{kinds:?}"
    );
    assert!(
        first_run > at("result").unwrap(),
        "the scenario started before the last step's result: {kinds:?}"
    );
}

// ref: docs/tasks.md "Workflow"
#[test]
fn each_step_is_its_own_turn_and_skip_leaves_a_step_out() {
    let fixture = Fixture::with_tasks_config("  checks: [\"test -f s.txt\"]\n");
    owner_steps(&fixture, &[("plan", "PLAN only"), ("build", "WORK s.txt")]);
    let stepped = new_id(&fixture, &["BGRESULT NOOP"]);
    let done = ready(&fixture, &stepped);
    assert_eq!(done["record"]["step"], 1);
    assert_eq!(step_names(&done), ["plan", "build"]);
    let said = turns(&fixture, &done);
    assert_eq!(said.len(), 2, "{said:?}");
    assert!(
        said[0].contains("Step 1 of 2, plan: PLAN only"),
        "{}",
        said[0]
    );
    assert!(
        said[1].contains("Step 2 of 2, build: WORK s.txt"),
        "{}",
        said[1]
    );
    // ^ Each step asks to end its background jobs first; the last asks for the memo too, so no
    // step of its own writes it.
    assert!(said
        .iter()
        .all(|turn| turn.contains("wait for or stop each background job")));
    assert!(said[1].contains("return your final result, with its memo"));
    // ^ A result while a job still runs is logged once: its notice wakes another turn.
    let early = fixture
        .entries(&done)
        .iter()
        .filter(|e| {
            e["kind"] == "agent"
                && e["text"]
                    .as_str()
                    .is_some_and(|t| t.contains("the result came while 1 background job(s) run"))
        })
        .count();
    assert_eq!(early, 1);

    // ^ `--skip` leaves a step out for a prompt that carries its plan; the model goes with it.
    let skipped = new_id(&fixture, &["--skip", "plan", "--model", "sonnet", "NOOP"]);
    let done = ready(&fixture, &skipped);
    assert_eq!(done["record"]["model"], "sonnet");
    assert!(
        fixture.traces().iter().any(|t| t["model"] == "sonnet"),
        "the worker did not start on sonnet"
    );
    assert_eq!(step_names(&done), ["build"]);
    let said = turns(&fixture, &done);
    assert!(
        said.len() == 1 && said[0].contains("Step 1 of 1, build: WORK s.txt"),
        "{said:?}"
    );
    assert!(fixture
        .refusal(&["task", "new", "--skip", "review", "NOOP"])
        .contains("has no such step (steps: plan, build)"));
    assert!(fixture
        .refusal(&["task", "new", "--skip", "plan", "--skip", "build", "NOOP"])
        .contains("--skip leaves no step"));
}

// ref: docs/memory.md "Start set"
/// The launches of the worker (model, resumed session), in order.
fn launches(fixture: &Fixture) -> Vec<(Value, bool, Value)> {
    fixture
        .traces()
        .iter()
        .filter(|trace| trace["launch"] == true && trace["manager"] == false)
        .filter(|trace| {
            trace["schema_required"]
                .as_array()
                .is_some_and(|r| r.iter().any(|f| f == "status"))
        })
        .map(|trace| {
            (
                trace["model"].clone(),
                trace["resume"] == true,
                trace["session"].clone(),
            )
        })
        .collect()
}

/// A plan-only model (`tasks.agent.planOnlyModels`, default `fable`) runs the plan step only: the
/// build step starts the agent again on `tasks.agent.model`, resuming the same session. A task on
/// any other model keeps it for every step, and `[]` keeps a plan-only one too.
#[test]
fn a_plan_only_model_plans_and_the_worker_model_builds_in_the_same_session() {
    let fixture =
        Fixture::with_tasks_config("  agent: { model: sonnet }\n  checks: [\"test -f s.txt\"]\n");
    owner_steps(&fixture, &[("plan", "PLAN only"), ("build", "WORK s.txt")]);
    let id = new_id(&fixture, &["--model", "fable", "BGRESULT NOOP"]);
    let done = ready(&fixture, &id);
    assert_eq!(
        done["record"]["model"], "fable",
        "the record keeps what was asked"
    );
    let ran = launches(&fixture);
    assert_eq!(ran.len(), 2, "{ran:?}");
    assert_eq!(
        (&ran[0].0, ran[0].1),
        (&Value::from("fable"), false),
        "{ran:?}"
    );
    assert_eq!(
        (&ran[1].0, ran[1].1),
        (&Value::from("sonnet"), true),
        "{ran:?}"
    );
    assert_eq!(ran[0].2, ran[1].2, "the same conversation resumes");
    // ^ The shown agent is the current step's model.
    assert_eq!(
        fixture.json(&["task", "show", &id, "--json"])["agent"]["model"],
        "sonnet"
    );

    // ^ An id of the model matches as the alias does; a task on sonnet never restarts.
    let by_id = new_id(&fixture, &["--model", "claude-fable-5-2", "NOOP"]);
    ready(&fixture, &by_id);
    let plain = new_id(&fixture, &["--model", "sonnet", "NOOP"]);
    ready(&fixture, &plain);
    let ran = launches(&fixture);
    assert_eq!(ran.len(), 5, "{ran:?}");
    assert_eq!(
        (&ran[2].0, ran[2].1),
        (&Value::from("claude-fable-5-2"), false),
        "{ran:?}"
    );
    assert_eq!(
        (&ran[3].0, ran[3].1),
        (&Value::from("sonnet"), true),
        "{ran:?}"
    );
    assert_eq!(
        (&ran[4].0, ran[4].1),
        (&Value::from("sonnet"), false),
        "{ran:?}"
    );
}

#[test]
fn an_empty_plan_only_list_keeps_the_asked_model_for_every_step() {
    let fixture = Fixture::with_tasks_config(
        "  agent: { model: sonnet, planOnlyModels: [] }\n  checks: [\"test -f s.txt\"]\n",
    );
    owner_steps(&fixture, &[("plan", "PLAN only"), ("build", "WORK s.txt")]);
    let id = new_id(&fixture, &["--model", "fable", "NOOP"]);
    ready(&fixture, &id);
    let ran = launches(&fixture);
    assert_eq!(ran.len(), 1, "{ran:?}");
    assert_eq!(ran[0].0, "fable");
}

#[test]
fn context_and_memo_steps_fold_and_the_first_turn_opens_with_the_start_set() {
    let fixture = Fixture::with_tasks_config("  checks: [\"test -f s.txt\"]\n");
    owner_steps(
        &fixture,
        &[
            ("context", "CTX recall"),
            ("plan", "PLAN only"),
            ("build", "WORK s.txt"),
            ("memo", "MEMO words"),
        ],
    );
    // ^ A `context` step folds into the first other step and a `memo` step into the one before it:
    // no turn of their own. The first turn opens with the host's task context: the files and the
    // open tasks that share them.
    let wait_file = fixture.root.join("release-13b");
    let sharer = new_id(
        &fixture,
        &[
            "--files",
            "s.txt",
            "--title",
            "Sharer",
            &format!("WAIT {}", wait_file.display()),
        ],
    );
    // ^ The area brief whose glob meets s.txt reaches the prompt; an area brief of another glob and
    // every fact record (here about s.txt too) do not.
    let project = fixture.root.join("project");
    let config = project.join("wsx.config.yml");
    let plain = fs::read_to_string(&config).unwrap();
    fs::create_dir_all(project.join("briefs")).unwrap();
    fs::write(
        project.join("briefs/s.md"),
        "Area brief: s.txt keeps the flag; do not rename it.\n",
    )
    .unwrap();
    fs::write(
        &config,
        format!(
            "{plain}memory:\n  areas:\n    \"s.*\": briefs/s.md\n    \"zz/**\": briefs/zz.md\n"
        ),
    )
    .unwrap();
    let memory = |kind: &str, slug: &str, path: &str, text: &str, more: &[&str]| {
        let file = fixture.root.join(format!("{slug}.txt"));
        fs::write(&file, text).unwrap();
        let mut args = vec![
            "memory",
            "add",
            "--kind",
            kind,
            "--slug",
            slug,
            "--text-file",
            file.to_str().unwrap(),
            "--paths",
            path,
        ];
        args.extend(more);
        let output = fixture.wsx(&args);
        assert!(output.status.success(), "{output:?}");
    };
    // ^ A verified fact (its commit is HEAD): one that still never reaches the first prompt.
    let head = fixture.git(&["rev-parse", "HEAD"]);
    for (slug, path, text) in [
        ("start-s", "s.txt", "The fixture flag lives in s.txt."),
        ("start-other", "other.rs", "other.rs is unrelated."),
    ] {
        memory(
            "fact",
            slug,
            path,
            text,
            &[
                "--source",
                "task:1",
                "--verified-by",
                "wsx.config.yml",
                "--commit",
                &head,
            ],
        );
    }
    for (slug, path, text) in [
        ("gate-s", "s.txt", "Keep the s.txt flag as it is."),
        ("gate-other", "other.rs", "Rename other.rs freely."),
    ] {
        memory(
            "rule",
            slug,
            path,
            text,
            &["--source", "msg:1", "--verified-by", "owner:1"],
        );
    }

    let folded = new_id(&fixture, &["--files", "s.txt", "NOOP"]);
    let done = ready(&fixture, &folded);
    assert_eq!(step_names(&done), ["plan", "build"]);
    assert_eq!(done["record"]["effort"], "high");
    assert_eq!(ledger_effort(&fixture, &folded), "high");
    assert_eq!(launch_effort(&fixture), "high");
    let said = turns(&fixture, &done);
    assert_eq!(said.len(), 2, "{said:?}");
    let first = &said[0];
    assert!(
        first.contains("Task context from the host:\nFiles: s.txt"),
        "{first}"
    );
    assert!(
        first.contains(&format!(
            "Open task #{sharer} \"Sharer\" (working) shares: s.txt"
        )),
        "{first}"
    );
    assert!(
        !first.contains("start-s") && !first.contains("The fixture flag lives in s.txt."),
        "{first}"
    );
    assert!(
        !first.contains("start-other") && !first.contains("zz.md"),
        "{first}"
    );
    assert!(
        first.contains("Area brief briefs/s.md (files s.*):\nArea brief: s.txt keeps the flag; do not rename it."),
        "{first}"
    );
    // ^ A rule whose paths meet the files reaches the prompt; one for other files does not.
    assert!(
        first.contains("Rule gate-s (paths s.txt)\nKeep the s.txt flag as it is.")
            && !first.contains("gate-other"),
        "{first}"
    );
    assert!(!first.contains("data from earlier work"), "{first}");
    assert!(
        first.contains("PLAN only\n\nIf the task context above is not enough: CTX recall"),
        "{first}"
    );
    assert!(
        said[1].contains("WORK s.txt\n\nFor the memo: MEMO words"),
        "{}",
        said[1]
    );

    // ^ `--size small` runs only the build step, with the folded words, on the small model; the
    // effort goes with the size; `--model` still wins, and `--skip` does not go with it.
    let small = new_id(&fixture, &["--size", "small", "NOOP"]);
    let done = ready(&fixture, &small);
    assert_eq!(done["record"]["model"], "sonnet");
    assert_eq!(step_names(&done), ["build"]);
    assert_eq!(done["record"]["effort"], "high");
    assert_eq!(ledger_effort(&fixture, &small), "high");
    assert_eq!(launch_effort(&fixture), "high");
    let said = turns(&fixture, &done);
    assert!(
        said.len() == 1 && said[0].contains("If the task context above is not enough: CTX recall"),
        "{said:?}"
    );
    assert!(said[0].contains("For the memo: MEMO words"), "{}", said[0]);
    let chosen = new_id(&fixture, &["--size", "small", "--model", "haiku", "NOOP"]);
    assert_eq!(
        fixture.json(&["task", "show", &chosen, "--json"])["record"]["model"],
        "haiku"
    );
    assert!(fixture
        .refusal(&["task", "new", "--size", "small", "--skip", "plan", "NOOP"])
        .contains("cannot be used with"));
    // ^ Neither task may outlive the test: the sharer still waits on its file.
    for id in [&sharer, &chosen] {
        fixture.json(&["task", "close", id, "--discard", "--json"]);
    }
}

/// The owner's skills folder `<home>/.claude/skills` with these skills, and nothing about
/// skills in any config.
fn owner_skills(folder: &Path, names: &[&str]) {
    for name in names {
        fs::create_dir_all(folder.join(name)).expect("skill folder");
        fs::write(
            folder.join(name).join("SKILL.md"),
            format!("---\nname: {name}\ndescription: fixture\n---\nThe {name} rule.\n"),
        )
        .expect("write the skill");
    }
}

/// How often the host sent the task back to run the review skill.
fn sent_back(fixture: &Fixture, task: &Value) -> usize {
    fixture
        .entries(task)
        .iter()
        .filter(|entry| entry["kind"] == "result" && entry["trigger"] == "review_skill")
        .count()
}

/// A message's `/vet` reaches the chat's agent as typed: its instructions name the skill `vet`,
/// the one name there is for it (no agent loads a plugin that would prefix it).
// ref: docs/tasks.md "Skills"
#[test]
fn a_skill_word_in_a_message_reaches_the_chat_agent_by_its_bare_name() {
    let fixture = Fixture::new();
    owner_skills(&fixture.root.join("home/.claude/skills"), &["vet"]);
    let made = fixture.wsx(&["chat", "new", "alpha"]);
    assert!(made.status.success(), "{made:?}");
    chat_runs_in(&fixture, "alpha", "/vet this");
    let turns: String = fs::read_dir(fixture.root.join("home/.claude/fake-sessions"))
        .expect("the agent's turns")
        .map(|entry| fs::read_to_string(entry.expect("entry").path()).expect("turns"))
        .collect();
    // ^ One JSON line per turn: the message under its heading.
    assert!(
        turns.contains("):\\n/vet this") && !turns.contains("owner:vet"),
        "{turns}"
    );
    let instructions = fixture
        .traces()
        .into_iter()
        .find(|trace| trace["actor"] == "chat:alpha" && trace["instructions"].is_string())
        .expect("the chat's launch");
    assert!(
        instructions["instructions"]
            .as_str()
            .is_some_and(|text| text.contains("/<name>/SKILL.md` when one fits. Skills: vet. ")),
        "{instructions}"
    );
}

// ref: docs/tasks.md "Skills", "Workflow"
#[test]
fn a_worker_reads_the_owners_skills_by_path_and_a_missed_review_skill_goes_back_once() {
    let fixture = Fixture::new();
    owner_skills(
        &fixture.root.join("home/.claude/skills"),
        &["simplify", "scribe"],
    );
    owner_steps(
        &fixture,
        &[
            ("build", "Build it."),
            ("review", "Run owner:simplify on your diff."),
        ],
    );
    let missed = new_id(&fixture, &["WORK a.txt"]);
    let missed = ready(&fixture, &missed);
    assert_eq!(sent_back(&fixture, &missed), 1);
    assert_eq!(missed["record"]["review_asked"], true);
    let read = new_id(&fixture, &["SIMPLIFY WORK b.txt"]);
    let read = ready(&fixture, &read);
    assert_eq!(sent_back(&fixture, &read), 0);
    assert_eq!(read["record"]["reviewed"], true);

    let launch = fixture
        .traces()
        .into_iter()
        .find(|t| {
            t["launch"] == true
                && t["instructions"]
                    .as_str()
                    .is_some_and(|text| text.starts_with("You are a task worker"))
        })
        .expect("a worker launch");
    let instructions = launch["instructions"].as_str().unwrap();
    assert!(
        instructions.contains(
            "/skills-plugin/skills/<name>/SKILL.md` when one fits. Skills: scribe, simplify. "
        ),
        "{instructions}"
    );
    let argv: Vec<&str> = launch["argv"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(
        argv.contains(&"--disable-slash-commands") && !argv.contains(&"--plugin-dir"),
        "{argv:?}"
    );
}

/// The review step names the skill the owner has: a renamed skill moves the check with it, and
/// a name the owner does not have is left out with a line in the task's log.
// ref: docs/tasks.md "Workflow"
#[test]
fn the_review_check_follows_the_skill_the_review_step_names() {
    let fixture = Fixture::new();
    owner_skills(
        &fixture.root.join("home/.claude/skills"),
        &["simplify", "vet"],
    );
    owner_steps(
        &fixture,
        &[
            ("build", "Build it."),
            ("review", "Run owner:simplify, then owner:vet post."),
        ],
    );
    // ^ Any one of the skills the step names counts.
    let read = new_id(&fixture, &["SKILL vet WORK c.txt"]);
    let read = ready(&fixture, &read);
    assert_eq!(sent_back(&fixture, &read), 0);
    assert_eq!(read["record"]["reviewed"], true);
    owner_steps(
        &fixture,
        &[("build", "Build it."), ("review", "Run owner:vet.")],
    );
    let other = new_id(&fixture, &["SIMPLIFY WORK d.txt"]);
    let other = ready(&fixture, &other);
    assert_eq!(
        sent_back(&fixture, &other),
        1,
        "simplify is not the review skill now"
    );
    let none = new_id(&fixture, &["WORK e.txt"]);
    let none = ready(&fixture, &none);
    assert_eq!(sent_back(&fixture, &none), 1);
    owner_steps(
        &fixture,
        &[
            ("build", "Build it."),
            (
                "review",
                "Run owner:simplify, then owner:backpressure post.",
            ),
        ],
    );
    // ^ A step naming a skill the owner lacks makes no refusal: the task runs, the log says the
    // name was left out, and the skill it still names keeps the review check.
    let lacking = new_id(&fixture, &["WORK f.txt"]);
    let lacking = ready(&fixture, &lacking);
    assert_eq!(sent_back(&fixture, &lacking), 1);
    let log = fixture
        .entries(&lacking)
        .iter()
        .map(Value::to_string)
        .collect::<String>();
    assert!(
        log.contains("step \\\"review\\\" names /backpressure, which is not installed: left out")
            && log.contains("skills for step review: /simplify"),
        "{log}"
    );
    // ^ A step left out is not checked.
    let skipped = new_id(&fixture, &["--skip", "review", "WORK g.txt"]);
    assert_eq!(
        ready(&fixture, &skipped)["record"]["review_asked"],
        serde_json::Value::Null
    );
}

/// Steps that name no skill get the skills wsx picks from the task's files: a UI file adds the
/// UI standards to build and review, and the review check follows the picked skill.
// ref: docs/design/skill-routing/README.md
#[test]
fn steps_get_the_skills_wsx_picks_from_the_task_files() {
    let fixture = Fixture::new();
    let skills = fixture.root.join("home/.claude/skills");
    for (name, description) in [
        ("vet", "The one review loop for a finished change: correctness and the diff."),
        ("ui-view-standards", "Design and review usable views. Load before ANY change a person sees: layout, panels, UI text."),
    ] {
        fs::create_dir_all(skills.join(name)).expect("skill folder");
        fs::write(
            skills.join(name).join("SKILL.md"),
            format!("---\nname: {name}\ndescription: \"{description}\"\n---\nThe {name} rule.\n"),
        )
        .expect("write the skill");
    }
    owner_steps(
        &fixture,
        &[("build", "Build it."), ("review", "Review your diff.")],
    );
    let ui = new_id(
        &fixture,
        &["--files", "crates/wsx/src/ui/home.rs", "WORK a.txt"],
    );
    let ui = ready(&fixture, &ui);
    let log = fixture
        .entries(&ui)
        .iter()
        .map(Value::to_string)
        .collect::<String>();
    assert!(
        log.contains("skills for step review: /vet (review step: "),
        "{log}"
    );
    assert!(log.contains("/ui-view-standards (ui work: "), "{log}");
    // ^ The picked skills are the review's proof: this worker read none, so it went back once.
    assert_eq!(sent_back(&fixture, &ui), 1);
    // ^ A skill of the work's kind that the build read is no review: vet is still owed.
    let kind = new_id(
        &fixture,
        &[
            "--files",
            "crates/wsx/src/ui/home.rs",
            "SKILL ui-view-standards WORK d.txt",
        ],
    );
    let kind = ready(&fixture, &kind);
    assert_eq!(sent_back(&fixture, &kind), 1);
    assert_ne!(kind["record"]["reviewed"], true);
    let own = new_id(
        &fixture,
        &[
            "--files",
            "crates/wsx/src/ui/home.rs",
            "SKILL vet WORK e.txt",
        ],
    );
    let own = ready(&fixture, &own);
    assert_eq!(sent_back(&fixture, &own), 0);
    assert_eq!(own["record"]["reviewed"], true);
    let plain = new_id(
        &fixture,
        &["--files", "crates/wsx-core/src/stale.rs", "WORK c.txt"],
    );
    let plain = ready(&fixture, &plain);
    let log = fixture
        .entries(&plain)
        .iter()
        .map(Value::to_string)
        .collect::<String>();
    assert!(log.contains("skills for step review: /vet ("), "{log}");
    assert!(!log.contains("/ui-view-standards"), "{log}");
}

/// Two clean landings of one kind of work leave a flow that routes the third task: saved under
/// the kinds each step was routed with, not the landed diff's (its files hold no `ui` path).
// ref: docs/design/skill-routing/README.md "Flow"
#[test]
fn clean_landings_route_the_next_task_of_the_same_kind_of_work() {
    let fixture = Fixture::new();
    let skills = fixture.root.join("home/.claude/skills");
    owner_skills(&skills, &["scribe"]);
    fs::create_dir_all(skills.join("vet")).expect("skill folder");
    fs::write(
        skills.join("vet/SKILL.md"),
        "---\nname: vet\ndescription: \"The one review loop for a finished change: the diff.\"\n---\nvet\n",
    )
    .expect("write the skill");
    owner_steps(
        &fixture,
        &[("build", "Build it."), ("review", "Review your diff.")],
    );
    // ^ A project's memory lives with its tasks: state/wsx/tasks/<project>/memory.
    let memory = fixture.root.join("state/wsx/tasks");
    let saved = || {
        let mut dirs = vec![memory.clone()];
        while let Some(dir) = dirs.pop() {
            for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
                match entry.path().is_dir() {
                    true => dirs.push(entry.path()),
                    false if entry.path().to_string_lossy().contains("/memory/") => {
                        let text = fs::read_to_string(entry.path()).unwrap_or_default();
                        if text.contains("skill-flow-ui-build") {
                            return true;
                        }
                    }
                    false => {}
                }
            }
        }
        false
    };
    for file in ["f1.txt", "f2.txt"] {
        let id = new_id(
            &fixture,
            &[
                "--files",
                "crates/wsx/src/ui/home.rs",
                &format!("SKILL scribe SKILL vet WORK {file}"),
            ],
        );
        ready(&fixture, &id);
        let landed = fixture.json(&["task", "land", &id, "--json"]);
        assert_eq!(landed["state"], "landed", "{landed}");
        fixture.wait_task(&id, "the flow is saved", |_| saved().then_some(()));
    }
    let third = new_id(
        &fixture,
        &["--files", "crates/wsx/src/ui/home.rs", "WORK f3.txt"],
    );
    let third = ready(&fixture, &third);
    let log = fixture
        .entries(&third)
        .iter()
        .map(Value::to_string)
        .collect::<String>();
    assert!(
        log.contains("/scribe (it ran here in 2 clean landings)"),
        "{log}"
    );
}

/// `project workflow step` changes one prompt of the owner's file in place, also one that names a
/// skill the owner lacks, and a chat runs it only on the owner's message.
// ref: docs/tasks.md "Workflow"
#[test]
fn a_workflow_step_is_changed_in_place_by_the_owner_or_on_the_owners_word() {
    let fixture = Fixture::new();
    owner_skills(&fixture.root.join("home/.claude/skills"), &["vet"]);
    let file = fixture.root.join("config/wsx/wsx.config.yml");
    let written = "# mine\ntasks:\n  workflow:\n    steps:\n      - name: build\n        prompt: Build it.\n      \
                   # the review\n      - name: review\n        prompt: Run owner:backpressure.  # old\n";
    fs::create_dir_all(file.parent().unwrap()).expect("owner config folder");
    fs::write(&file, written).expect("write the owner config");
    let read = || fs::read_to_string(&file).expect("read the owner config");

    let step = ["project", "workflow", "step", "review"];
    // ^ The project names no step of its own, so there is none of its to change.
    let refused = fixture.refusal(&[&step[..], &["Run owner:vet."]].concat());
    assert!(refused.contains("--global"), "{refused}");
    assert_eq!(read(), written);

    let changed = fixture.wsx(&[&step[..], &["Run owner:gone.", "--global"]].concat());
    assert!(changed.status.success(), "{changed:?}");
    let changed = fixture.wsx(&[&step[..], &["Run owner:vet.", "--global"]].concat());
    assert!(changed.status.success(), "{changed:?}");
    let vetted = written.replace("Run owner:backpressure.", "\"Run owner:vet.\"");
    assert_eq!(read(), vetted);
    // ^ The owner types and reads `/vet`; the file keeps `owner:vet`.
    let changed = fixture.wsx(&[&step[..], &["Run /vet.", "--global"]].concat());
    assert!(changed.status.success(), "{changed:?}");
    assert_eq!(read(), vetted);
    let shown = fixture.wsx(&["project", "workflow", "show", "--global"]);
    let shown = String::from_utf8_lossy(&shown.stdout);
    assert!(
        shown.contains("review:\nRun /vet.") && !shown.contains("owner:"),
        "{shown}"
    );

    let command = "wsx project workflow step build 'Make it.' --global -p demo";
    let reply = chat_runs_in(&fixture, "demo", &format!("RUN {command}"));
    assert!(reply.contains("--owner-said"), "{reply}");
    assert_eq!(read(), vetted);
    // ^ The host would read a path outside the chat's boundary: only its own shell opens a file.
    let reply = chat_runs_in(
        &fixture,
        "demo",
        "change the build step\nRUN wsx project workflow step build --prompt-file /etc/hosts --global \
         --owner-said OWNER_SAID -p demo",
    );
    assert!(reply.contains("on standard input"), "{reply}");
    assert_eq!(read(), vetted);
    let reply = chat_runs_in(
        &fixture,
        "demo",
        "change the build step\nRUN echo 'Make it.' | wsx project workflow step build --prompt-file - \
         --global --owner-said OWNER_SAID -p demo",
    );
    assert!(reply.contains("-> 0 changed step build"), "{reply}");
    assert_eq!(read(), vetted.replace("Build it.", "\"Make it.\""));
}

/// A strict profile hides `~/.claude`; the skills folder in it stays readable, to the profile
/// and to the lean runner's policy, the rest does not, and a skills folder turned into a link
/// to a secret opens nothing.
/// ref: docs/tasks.md "Permissions", "Skills"
#[test]
fn a_strict_pi_worker_reads_the_owners_skills_inside_its_boundary() {
    let fixture = Fixture::new();
    let home = fixture.root.join("home");
    let claude = home.join(".claude");
    // ^ One skill is a real folder under `~/.claude`; the other's folder is a link out of it, as
    // a skill manager installs one.
    owner_skills(&claude.join("skills"), &["scribe"]);
    owner_skills(&home.join("agents"), &["simplify"]);
    symlink(home.join("agents/simplify"), claude.join("skills/simplify")).expect("link the skill");
    fs::write(claude.join("settings.json"), "{}").expect("write a private file");
    owner_skills(&home.join(".ssh"), &["simplify"]);
    symlink(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fake-pi-rpc.py"),
        fixture.root.join("bin/pi"),
    )
    .expect("link the fake pi");
    // ^ The entry loads the lean runner (`-e`), which the fake pi stands in for.
    let runner = fixture.root.join("runner.js");
    fs::write(&runner, "").expect("write the runner");
    let registry = home.join("Library/Application Support/wsx/config-v2.toml");
    let mut config = fs::read_to_string(&registry).expect("read the wsx config");
    config += &format!(
        "\n[[agents]]\nname = \"runner\"\ncommand = [\"pi\"]\nadapter = \"pi\"\nmodel = \"fake/pi-model\"\nextension = {runner:?}\n"
    );
    fs::write(&registry, config).expect("add the agent entry");
    // ^ A strict agent writes `TMPDIR` and not the fixture's folder, where the fakes trace by default.
    let trace = fixture.root.join("t/pi.trace");
    fs::write(
        fixture.root.join("project/wsx.config.yml"),
        format!(
            "tasks:\n  minFreeGb: 0\n  land: {{ auto: false }}\n  agent: {{ adapter: pi, model: fake/pi-model }}\n  env: {{ FAKE_CLAUDE_TRACE: {trace:?} }}\n"
        ),
    )
    .expect("write the project config");
    owner_steps(
        &fixture,
        &[("build", "Build it."), ("review", "Run owner:simplify.")],
    );
    // ^ The skill by the path the task's folder lists, then a file beside the skills folder.
    let probe = fixture.root.join("probe.py");
    fs::write(
        &probe,
        "import glob, json, os, sys\n\
         def read(path):\n\
         \x20   try:\n\
         \x20       return open(path).read()\n\
         \x20   except OSError as error:\n\
         \x20       return type(error).__name__\n\
         task = os.getcwd().rsplit('-t', 1)[1]\n\
         listed = glob.glob(sys.argv[1] + '/state/wsx/tasks/*/' + task + '/skills-plugin')[0]\n\
         json.dump({'skill': read(listed + '/skills/simplify/SKILL.md'),\n\
         \x20          'real': read(listed + '/skills/scribe/SKILL.md'),\n\
         \x20          'asked': listed + '/skills/scribe/SKILL.md',\n\
         \x20          'private': read(sys.argv[1] + '/home/.claude/settings.json')}, open(sys.argv[2], 'w'))\n",
    )
    .expect("write the probe");
    // ^ A task that runs the probe: what it read, and the fake's trace so far.
    let probed = |name: &str| {
        let id = new_id(
            &fixture,
            &[&format!(
                "SIMPLIFY WORK {name}.txt FORBID {} {} {}",
                probe.display(),
                fixture.root.display(),
                fixture.root.join(format!("t/{name}.json")).display()
            )],
        );
        let task = ready(&fixture, &id);
        let traces: Vec<Value> = fs::read_to_string(&trace)
            .expect("the fake pi's trace")
            .lines()
            .map(|line| serde_json::from_str(line).expect("a trace line"))
            .collect();
        let answer = traces
            .iter()
            .filter_map(|t| t.get("forbid"))
            .next_back()
            .unwrap_or_else(|| panic!("no probe answer: {traces:?}"))
            .clone();
        (task, answer, traces)
    };
    let (task, answer, traces) = probed("lent");
    assert!(
        answer["skill"]
            .as_str()
            .unwrap()
            .contains("The simplify rule."),
        "{answer}"
    );
    assert!(
        answer["real"]
            .as_str()
            .unwrap()
            .contains("The scribe rule."),
        "{answer}"
    );
    assert_eq!(answer["private"], "PermissionError", "{answer}");
    let launch = traces
        .iter()
        .find(|t| t["launch"] == true && t["worker"] == true)
        .expect("a Pi worker launch");
    assert_eq!(launch["skills"], "scribe, simplify", "{launch}");
    assert_eq!(launch["runner"]["ok"], true, "{launch}");
    let secrets: Vec<&str> = launch["runner"]["policy"]["secrets"]
        .as_array()
        .expect("the runner's secrets")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    // ^ The runner's own match: Node's `path.matchesGlob`, on the path as asked and the real one.
    let secret = |path: &Path| {
        let out = std::process::Command::new("node")
            .args(["-p", "const [path, ...globs] = process.argv.slice(1); globs.some(glob => require('path').matchesGlob(path, glob))"])
            .arg(path)
            .args(&secrets)
            .output()
            .expect("node matches the runner's globs");
        match String::from_utf8_lossy(&out.stdout).trim() {
            "true" => true,
            "false" => false,
            _ => panic!("{}", String::from_utf8_lossy(&out.stderr)),
        }
    };
    let real = |path: &Path| fs::canonicalize(path).expect("a real path");
    let asked = Path::new(answer["asked"].as_str().unwrap());
    assert!(
        !secret(asked) && !secret(&real(asked)),
        "{asked:?} {secrets:?}"
    );
    assert!(secret(&real(&claude.join("settings.json"))), "{secrets:?}");
    assert!(
        !launch["argv"]
            .as_array()
            .unwrap()
            .contains(&"--skill".into()),
        "{launch}"
    );
    // ^ Pi's `read` of the file counts as Claude's `Read` does.
    assert_eq!(task["record"]["reviewed"], true);
    assert_eq!(sent_back(&fixture, &task), 0);

    // ^ Whoever writes `~/.claude` chooses where a link there leads: the next launch follows
    // it nowhere a strict agent may not read.
    fs::rename(claude.join("skills"), claude.join("skills.was")).expect("move the skills");
    symlink(home.join(".ssh"), claude.join("skills")).expect("turn the skills into a link");
    let (_, answer, _) = probed("turned");
    assert_eq!(answer["skill"], "PermissionError", "{answer}");
}

/// The host writes the skills link outside the boundary: a folder of the task's that its agent
/// turned into a link is replaced, never followed. ref: docs/tasks.md "Skills"
#[test]
fn a_link_the_agent_put_in_its_task_folder_is_never_followed_by_the_host() {
    let fixture = Fixture::new();
    let skills = fixture.root.join("home/.claude/skills");
    owner_skills(&skills, &["scribe"]);
    let victim = fixture.root.join("victim");
    fs::create_dir_all(victim.join("skills")).expect("the victim");
    fs::write(victim.join("skills/keep"), "keep").expect("the victim's file");
    let id = new_id(
        &fixture,
        &[&format!("WAIT {}", fixture.root.join("never").display())],
    );
    let task = fixture.wait_task(&id, "the worker runs", |task| {
        fixture
            .traces()
            .iter()
            .any(|t| t["launch"] == true && t["manager"] == false)
            .then(|| task.clone())
    });
    let folder = Path::new(task["log"].as_str().expect("the log")).with_file_name("skills-plugin");
    fixture.json(&["task", "stop", &id, "--json"]);
    fs::remove_dir_all(&folder).expect("remove the link's folder");
    symlink(&victim, &folder).expect("turn it into a link");
    fixture.json(&["task", "add", &id, "NOOP", "--json"]);
    ready(&fixture, &id);
    assert!(
        victim.join("skills/keep").is_file(),
        "the host deleted through the link"
    );
    assert_eq!(
        fs::read_link(folder.join("skills")).expect("the new link"),
        skills
    );
}
