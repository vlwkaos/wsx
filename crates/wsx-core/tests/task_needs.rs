//! The one rule for "the owner is needed" (`needs::own_ask`): each state and wait of a task gives
//! one answer, and the counts, the push and the list band read that answer and no rule of their
//! own. Real records in a temp state folder, read through the store. ref: docs/tasks.md "Status"

use serde_json::{json, Value};
use std::fs;
use wsx_core::config::project::load_task_config;
use wsx_core::model::workspace::OwnerReminderConfig;
use wsx_core::task::chains::{Band, Chains};
use wsx_core::task::needs::{self, AskKind, Word};
use wsx_core::task::stall;
use wsx_core::task::store::{self, TaskDir, RECORD_FILE};
use wsx_core::task::view;
use wsx_core::task::{chat, chats, status, DeployKind, DeployRecord, LogEvent, WaitOn};

/// What the case is, its state, its creator, extra record fields, its kind of need, whether it pushes.
type Case = (
    &'static str,
    &'static str,
    &'static str,
    Value,
    Option<AskKind>,
    bool,
);

const PROJECT: &str = "demo-0a1b2c3d";

/// A record of `state` made by `by`, with `extra` fields (`waiting`, `after`, `hold`) merged in.
fn record(id: u32, state: &str, by: &str, extra: Value) -> Value {
    let mut record = json!({
        "id": id, "project": "demo", "project_id": PROJECT, "project_path": "/p",
        "default_branch": "main", "base": "abc", "branch": format!("wsx/t{id}"),
        "working_copy": "/p-t", "pane_id": null, "adapter": "claude", "model": "m",
        "checks": [], "agent_session": null, "state": state, "revision": 0,
        "created_by": by, "created_unix_ms": 1, "updated_unix_ms": 2,
        "topic": format!("message-{}", 100 + id),
    });
    record
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().cloned().unwrap_or_default());
    record
}

fn waiting(on: &str) -> Value {
    json!({ "waiting": { "on": on, "reason": "because" } })
}

#[test]
fn one_rule_decides_the_stage_the_counts_the_push_and_the_band() {
    let state = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../.work")
        .join(format!("needs-{}", std::process::id()));
    let _ = fs::remove_dir_all(&state);
    fs::create_dir_all(&state).unwrap();
    let state = state.canonicalize().unwrap();
    // SAFETY: this file has one test; nothing else reads the environment meanwhile.
    unsafe { std::env::set_var("XDG_STATE_HOME", &state) };

    let after =
        json!({ "after": { "task": 9999, "text": "go", "since_unix_ms": 1, "because": "needs" } });
    let mut with_after = waiting("owner");
    with_after
        .as_object_mut()
        .unwrap()
        .extend(after.as_object().unwrap().clone());
    let held = json!({ "hold": "the owner tries it first" });
    use AskKind::{Fix, Land, Question, Stopped};
    let cases: Vec<Case> = vec![
        ("an agent turn", "working", "owner", json!({}), None, false),
        ("checks run", "checking", "owner", json!({}), None, false),
        (
            "waits for an answer",
            "waiting",
            "owner",
            waiting("owner"),
            Some(Question),
            true,
        ),
        (
            "waits for disk",
            "waiting",
            "owner",
            waiting("disk"),
            Some(Fix),
            true,
        ),
        (
            "waits for the limit",
            "waiting",
            "owner",
            waiting("limit"),
            None,
            false,
        ),
        (
            "the owner works by hand",
            "waiting",
            "owner",
            waiting("hand"),
            None,
            false,
        ),
        // ^ A plan is the owner's to answer; a worker that waits on its check-run is not
        // (docs/tasks.md "Status", "Check-run").
        (
            "a plan",
            "waiting",
            "owner",
            waiting("plan"),
            Some(Question),
            true,
        ),
        (
            "waits on its check-run",
            "waiting",
            "chat:plans",
            waiting("check_run"),
            None,
            false,
        ),
        (
            "waits for another task",
            "waiting",
            "owner",
            with_after,
            None,
            false,
        ),
        (
            "ready, an owner task",
            "ready",
            "owner",
            json!({}),
            Some(Land),
            false,
        ),
        // ^ Without auto land no review job runs: a chat's ready task is the owner's to land too.
        (
            "ready, a chat's task",
            "ready",
            "chat:plans",
            json!({}),
            Some(Land),
            false,
        ),
        (
            "ready, the result asks",
            "ready",
            "chat:plans",
            waiting("asks"),
            Some(Land),
            false,
        ),
        (
            "ready, landing stopped",
            "ready",
            "chat:plans",
            waiting("land_stopped"),
            Some(Land),
            false,
        ),
        (
            "ready, held",
            "ready",
            "chat:plans",
            held,
            Some(Land),
            false,
        ),
        ("failed", "failed", "owner", json!({}), Some(Stopped), false),
        ("landed", "landed", "owner", json!({}), None, false),
        ("closed", "closed", "owner", json!({}), None, false),
    ];
    let mut ids = Vec::new();
    for (_, task_state, by, extra, _, _) in &cases {
        let dir = TaskDir::allocate(PROJECT).unwrap();
        let body = record(dir.id, task_state, by, extra.clone());
        fs::write(
            dir.file(RECORD_FILE),
            serde_json::to_vec_pretty(&body).unwrap(),
        )
        .unwrap();
        ids.push(dir.id);
    }

    let tasks = view::project_tasks(PROJECT).unwrap();
    let chains = Chains::of(&tasks, false);
    for ((name, _, _, _, kind, pushes), id) in cases.iter().zip(&ids) {
        let (dir, record) = tasks.iter().find(|(dir, _)| dir.id == *id).unwrap();
        let record = record.as_ref().unwrap();
        let own = needs::own_ask(dir, record, false);
        assert_eq!(own, *kind, "{name}");
        assert_eq!(needs::pushes(own), *pushes, "{name}");
        if record.state.is_open() {
            let band = chains.place(*id).unwrap().band;
            // ^ A chain that waits for the owner is Waiting: the For you list holds it.
            assert!(
                kind.is_none() || band == Band::Waiting,
                "{name}: band {band:?}"
            );
        }
    }
    // ^ A ready task whose result asks the owner waits on the owner: the 4 h reminder (one push,
    // then one a day) reaches it as it reaches a task that waits for an answer.
    for (name, _, _, _, _, _) in cases
        .iter()
        .filter(|case| case.0.starts_with("ready, the result"))
    {
        let id = ids[cases.iter().position(|case| case.0 == *name).unwrap()];
        let (dir, record) = tasks.iter().find(|(dir, _)| dir.id == id).unwrap();
        let reminder = stall::owner_wait(
            dir,
            record.as_ref().unwrap(),
            &Default::default(),
            10 * 24 * 3_600_000,
        )
        .unwrap_or_else(|| panic!("{name}: no reminder"));
        assert!(
            reminder.words.starts_with("waits on you for 9 d"),
            "{}",
            reminder.words
        );
        // ^ The project's `tasks.ownerReminder` sets the first delay, the repeat and on or off.
        let step = |set: &OwnerReminderConfig, hours: u64| {
            let now = reminder.since_unix_ms + hours * 3_600_000;
            stall::owner_wait(dir, record.as_ref().unwrap(), set, now).map(|due| due.step)
        };
        let mut set = OwnerReminderConfig {
            enabled: true,
            first_hours: 2,
            every_hours: 6,
        };
        assert_eq!(
            [1, 2, 7, 8, 14].map(|hours| step(&set, hours)),
            [None, Some(0), Some(0), Some(1), Some(2)]
        );
        set.enabled = false;
        assert_eq!(step(&set, 1000), None);
    }
    // ^ A limit wait pushes once its account's failed sign-in is the owner's to fix: a host's own
    // refresh failed first. Between two tries (the retry time past, no success yet) it still
    // does, and a failed retry keeps the first failure's start, so a reader pushes it once.
    let limited = ids[cases
        .iter()
        .position(|case| case.0 == "waits for the limit")
        .unwrap()];
    let (dir, record) = tasks.iter().find(|(dir, _)| dir.id == limited).unwrap();
    let record = record.as_ref().unwrap();
    let pushes = || needs::pushes(needs::own_ask(dir, record, false));
    store::mark_sign_in_failed("claude", 1_000).unwrap();
    assert!(!pushes(), "no push while the host may refresh the sign-in");
    store::note_sign_in_refresh("claude", false, 2_000).unwrap();
    assert!(
        pushes(),
        "a sign-in no refresh fixed pushes, also past its retry time"
    );
    store::mark_sign_in_failed("claude", 9_000).unwrap();
    assert_eq!(needs::sign_in_asks_owner(record), Some(1_000));
    store::clear_sign_in_failed("claude");
    assert!(!pushes() && needs::sign_in_asks_owner(record).is_none());
    // ^ A turn that fails after a refresh is the owner's to fix, and stays so on a later retry,
    // once the refresh is older than the retry period.
    store::mark_sign_in_failed("claude", 10_000).unwrap();
    store::note_sign_in_refresh("claude", true, 10_001).unwrap();
    store::mark_sign_in_failed("claude", 10_002).unwrap();
    assert_eq!(needs::sign_in_asks_owner(record), Some(10_000));
    store::mark_sign_in_failed("claude", 10_002 + store::sign_in_retry_ms()).unwrap();
    assert_eq!(needs::sign_in_asks_owner(record), Some(10_000));
    a_stop_is_never_nobodys_move();
    each_state_wait_and_ask_has_one_word(&state);
    let _ = fs::remove_dir_all(&state);
}

/// The faults of the old rule, each as its own record (docs/design/owner-state/README.md): a
/// stop is the lead's until the lead tried it or asks, then it is the owner's, and what the
/// owner reads says what to do.
fn a_stop_is_never_nobodys_move() {
    const STOPS: &str = "stops-0a1b2c3d";
    let chat = chats::create(STOPS, "stops", None, None, false).unwrap();
    let now = wsx_core::task::now_unix_ms();
    let said = |event: Value| chat.append(serde_json::from_value(event).unwrap()).unwrap();
    // ^ A task of this chat that entered `state` at `since`, with the events of its log.
    let made = |state: &str, since: u64, extra: Value, log: Vec<LogEvent>| {
        let dir = TaskDir::allocate(STOPS).unwrap();
        let mut body = record(dir.id, state, &format!("chat:{}", chat.name()), extra);
        body["project_id"] = json!(STOPS);
        body["state_unix_ms"] = json!(since);
        fs::write(dir.file(RECORD_FILE), serde_json::to_vec(&body).unwrap()).unwrap();
        for event in log {
            dir.append(event).unwrap();
        }
        dir
    };
    let held = |dir: &TaskDir| {
        let record = dir.read_record().unwrap();
        let on = status::waits_on(dir, &record, false).unwrap().kind;
        let need = needs::own_ask(dir, &record, false);
        (on, need, status::wakes_its_chat(dir, &record))
    };
    let row = |dir: &TaskDir| {
        needs::Attention::read(STOPS, false)
            .asks
            .into_iter()
            .find(|need| need.task == Some(dir.id))
            .unwrap_or_else(|| panic!("#{} has no row", dir.id))
    };
    // ^ The task's event reaches the chat, and the lead answers it with `words`.
    let mut next = 0;
    let mut answered = |dir: &TaskDir, words: &str, asks: bool| {
        next += 2;
        said(
            json!({ "kind": "message", "id": next - 1, "from": "events", "text": "it stopped",
            "short": [{ "text": "waiting", "task": dir.id }] }),
        );
        said(
            json!({ "kind": "reply", "id": next, "answers": [next - 1], "text": words, "asks": asks,
            "thread": format!("message-{}", 100 + dir.id) }),
        );
        next
    };
    let blocked = || LogEvent::Blocked { denials: vec![] };
    let orphan = || LogEvent::Orphan {
        reason: "no run is out".into(),
    };
    let after = |since: u64| {
        let mut extra = waiting("owner");
        extra["after"] =
            json!({ "task": 9999, "text": "go", "since_unix_ms": since, "because": "needs" });
        extra
    };
    use status::Holder::{Lead, Owner, Task};

    // ^ A question of a task that already waited for another reaches the lead; a task parked
    // after its question was answered by the park.
    let asking = made("waiting", now - 1_000, after(1), vec![blocked()]);
    assert_eq!(held(&asking), (Lead, None, true));
    let parked = made("waiting", now - 1_000, after(now), vec![blocked()]);
    assert_eq!(held(&parked), (Task, None, false));
    answered(&parked, &format!("#{} Which one?", parked.id), true);
    assert_eq!(held(&parked), (Owner, Some(AskKind::Question), false));

    // ^ A failed task is the lead's first; once it replied and the task is still failed, it is
    // `Stopped`, and reads why, what the lead said and what to do.
    let failed = made("failed", now - 1_000, json!({}), vec![]);
    assert_eq!(held(&failed), (Lead, None, true));
    answered(&failed, "I cannot fix this one.", false);
    assert_eq!(held(&failed), (Owner, Some(AskKind::Stopped), true));
    let read = row(&failed);
    assert_eq!(read.line, format!("#{}: stopped: it failed", failed.id));
    assert!(read.text.contains("Its chat said: I cannot fix this one."));
    assert_eq!(read.options, ["Try again", "Close it"]);

    // ^ A dismissed question leaves the task with the owner, not with nobody: an orphan is
    // `Stopped`, a worker's question stays its question.
    let dismissed = made("waiting", now - 1_000, waiting("owner"), vec![orphan()]);
    let ask = answered(&dismissed, &format!("#{} Go on?", dismissed.id), true);
    assert_eq!(held(&dismissed).1, Some(AskKind::Question));
    chat::dismiss(&chat, ask, wsx_core::task::now_unix_ms()).unwrap();
    assert_eq!(held(&dismissed), (Owner, Some(AskKind::Stopped), true));

    // ^ A worker that stopped to ask keeps its question and choices when the lead did not
    // answer in time: never Try again and Close it (wsx #619).
    let mut extra = waiting("owner");
    extra["waiting"]["reason"] = json!("Pick one\n\n- A\n- Keep it");
    let question = made("waiting", 1, extra, vec![blocked()]);
    assert_eq!(held(&question), (Owner, Some(AskKind::Question), true));
    assert_eq!(row(&question).options, ["A", "Keep it"]);

    // ^ Past `CHAT_ANSWERS` stops the lead still holds it (kaos #9: one blocked, five orphans).
    let log = vec![blocked(), orphan(), orphan(), orphan(), orphan(), orphan()];
    let stuck = made("waiting", now - 1_000, waiting("owner"), log);
    assert_eq!(held(&stuck), (Lead, None, true));
    let record = stuck.read_record().unwrap();
    assert_eq!(status::stops(&stuck, &record), 6);

    // ^ A lead that does not answer within the reminder's first hours leaves it to the owner.
    let silent = made("waiting", 1, waiting("owner"), vec![orphan()]);
    assert_eq!(held(&silent).1, Some(AskKind::Stopped));
    let read = row(&silent);
    assert!(
        read.text.ends_with("Its chat has not answered."),
        "{}",
        read.text
    );

    // ^ An interrupted turn is the lead's to resume; a stop someone asked for is `Stopped`.
    let stop = |reason: &str| LogEvent::Stopped {
        reason: reason.into(),
    };
    let interrupted = made(
        "waiting",
        now - 1_000,
        waiting("owner"),
        vec![stop("the host restarted")],
    );
    assert_eq!(held(&interrupted), (Lead, None, true));
    let asked_for = made(
        "waiting",
        now - 1_000,
        waiting("owner"),
        vec![stop(status::STOPPED_BY_REQUEST)],
    );
    assert_eq!(held(&asked_for), (Owner, Some(AskKind::Stopped), false));
    // ^ Nobody asked the lead to try a stop someone chose: it is not said to be silent.
    let chosen = made(
        "waiting",
        1,
        waiting("owner"),
        vec![stop(status::STOPPED_BY_REQUEST)],
    );
    let read = row(&chosen).text;
    assert!(!read.contains("Its chat"), "{read}");

    // ^ No row of the owner's is empty of what to do.
    for need in needs::Attention::read(STOPS, false).asks {
        assert!(
            !need.text.is_empty() || need.kind == AskKind::Land,
            "{need:?}"
        );
    }
}

/// The word the owner reads, over every state, wait and open ask (docs/tasks.md "Words"), a
/// record written before `asks` became `owner`, and `Live` where the project deploys.
fn each_state_wait_and_ask_has_one_word(state: &std::path::Path) {
    const WORDS: &str = "words-0a1b2c3d";
    // ^ The sign-in the cases above failed would make a limit wait the owner's to fix.
    store::clear_sign_in_failed("claude");
    use Word::{Closed, InProgress, Live, Stopped, YourTurn};
    let cases: [(&str, Option<&str>, Word); 15] = [
        ("working", None, InProgress),
        ("checking", None, InProgress),
        ("waiting", Some("owner"), YourTurn),
        ("waiting", Some("plan"), YourTurn),
        ("waiting", Some("disk"), YourTurn),
        ("waiting", Some("load"), InProgress),
        ("waiting", Some("limit"), InProgress),
        ("waiting", Some("check_run"), InProgress),
        ("waiting", Some("hand"), InProgress),
        ("ready", None, YourTurn),
        ("ready", Some("asks"), YourTurn),
        ("ready", Some("land_stopped"), YourTurn),
        ("failed", None, Stopped),
        ("landed", None, Live),
        ("closed", None, Closed),
    ];
    let made = |task_state: &str, extra: Value, project_path: &str| {
        let dir = TaskDir::allocate(WORDS).unwrap();
        let mut body = record(dir.id, task_state, "owner", extra);
        body["project_id"] = json!(WORDS);
        body["project_path"] = json!(project_path);
        fs::write(dir.file(RECORD_FILE), serde_json::to_vec(&body).unwrap()).unwrap();
        dir
    };
    let dirs: Vec<TaskDir> = cases
        .iter()
        .map(|(task_state, on, _)| made(task_state, on.map_or(json!({}), waiting), "/p"))
        .collect();
    let words = needs::Attention::read(WORDS, false).words;
    for ((task_state, on, word), dir) in cases.iter().zip(&dirs) {
        let name = format!("{task_state} {on:?}");
        assert_eq!(words[&dir.id], *word, "{name}");
        // ^ Any open ask of the task makes it the owner's turn, whatever else holds it.
        let record = dir.read_record().unwrap();
        let own = needs::own_ask(dir, &record, false);
        let ask = needs::Ask {
            task: Some(dir.id),
            kind: AskKind::Look,
            ..Default::default()
        };
        let asked = needs::word(&record, own, &[ask], &Default::default());
        assert_eq!(asked, YourTurn, "{name} with an ask");
        if *on == Some("asks") {
            assert!(record.waits_on(WaitOn::Owner), "an old record reads");
        }
    }

    // ^ Where the project has a deploy command, a landed task is live once a deploy names it.
    let project = state.join("deploys-here");
    fs::create_dir_all(&project).unwrap();
    fs::write(
        project.join("wsx.config.yml"),
        "tasks:\n  deploy:\n    command: \"true\"\n",
    )
    .unwrap();
    let settings = load_task_config(&project).unwrap();
    let changed = |at: u64, paths: u32| {
        let dir = made(
            "landed",
            json!({ "state_unix_ms": at, "paths_total": paths }),
            "/p",
        );
        dir.read_record().unwrap()
    };
    let landed = |at: u64| changed(at, 1);
    let (early, late) = (landed(1_000), landed(9_000));
    let delivered = changed(1_000, 0);
    let live = |record| needs::Live::read(WORDS, &settings).has(record);
    assert!(!live(&early), "nothing deployed yet");
    assert!(live(&delivered), "a delivered task has nothing to deploy");
    let deploy = |unix_ms: u64, named: Option<Vec<u32>>| {
        let record = DeployRecord {
            kind: DeployKind::Deploy,
            commit: "abc".into(),
            exit: Some(0),
            unix_ms,
            duration_ms: 100,
            output: None,
            live: named,
            since: None,
        };
        store::append_deploy(WORDS, &record).unwrap();
    };
    deploy(500, Some(vec![]));
    deploy(2_000, Some(vec![early.id]));
    assert!(
        live(&early) && !live(&late),
        "the record names what is live"
    );
    // ^ A record from before it names tasks has what had landed when it started.
    deploy(10_000, None);
    assert!(live(&late));
}
