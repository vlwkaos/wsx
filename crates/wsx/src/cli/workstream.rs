//! `wsx workstream`: the unified Front/workstream/batch/proposal CLI.
//! ref: docs/design/unified-workstreams.md

use crate::project::Common;
use crate::runtime_util::print_json;
use anyhow::{bail, Context, Result};
use serde_json::json;
use std::time::{Duration, Instant};
use wsx_core::workstream::coordinator::{BatchResult, LandTarget};
use wsx_core::workstream::migrate::now_ms;
use wsx_core::workstream::{legacy_orchestration_session, ProjectState, SchemaState, Store};
use wsx_core::{ops, runtime};

fn hidden_sessions(snapshot: &runtime::Snapshot) -> Vec<(runtime::SessionId, String)> {
    snapshot
        .sessions
        .iter()
        .filter_map(|session| {
            let provider = snapshot
                .panes
                .iter()
                .filter(|pane| pane.session_id == session.id)
                .find_map(|pane| pane.agent.as_ref().map(|agent| agent.provider.as_str()));
            legacy_orchestration_session(&session.label, provider)
                .then(|| (session.id, session.label.clone()))
        })
        .collect()
}

fn cmd_cutover(apply: bool, json: bool) -> Result<()> {
    let state_dir = wsx_core::folders::state_dir();
    let plan = Store::plan(&state_dir, now_ms())?;
    let client = runtime::Client::local();
    let snapshot = ops::runtime_snapshot(&client);
    let hidden = snapshot.as_ref().map(hidden_sessions).unwrap_or_default();
    if !apply {
        if json {
            print_json(&json!({
                "plan": plan,
                "hidden_sessions": hidden.iter().map(|(_, label)| label).collect::<Vec<_>>(),
                "applied": false,
            }))?;
        } else {
            println!(
                "schema {:?}; legacy {}; {} task(s), {} chat(s), {} project(s); {} hidden orchestration session(s) would be closed",
                plan.schema,
                plan.legacy_exists,
                plan.tasks,
                plan.chats,
                plan.projects.len(),
                hidden.len()
            );
            for (_, label) in &hidden {
                println!("  close {label}");
            }
        }
        return Ok(());
    }
    if plan.schema == SchemaState::Current {
        if json {
            print_json(&json!({"migrated": false, "already_current": true}))?;
        } else {
            println!("workstream store is already at the current schema");
        }
        return Ok(());
    }
    // Quiesce only hidden old orchestration sessions; owner terminals and shells stay.
    if let Ok(_snapshot) = &snapshot {
        for (session, label) in &hidden {
            ops::kill_session(&client, *session)
                .with_context(|| format!("cannot close old orchestration session {label}"))?;
        }
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            let snapshot = ops::runtime_snapshot(&client)?;
            if hidden_sessions(&snapshot).is_empty() {
                break;
            }
            if Instant::now() >= deadline {
                bail!(
                    "old orchestration sessions did not close: {}",
                    hidden_sessions(&snapshot)
                        .iter()
                        .map(|(_, label)| label.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let (_store, report) = Store::cutover(&state_dir, now_ms())?;
    if json {
        print_json(&json!({
            "migrated": report.migrated,
            "backup": report.backup,
            "projects": report.projects,
            "tasks": report.tasks,
            "chats": report.chats,
            "closed_sessions": hidden.len(),
        }))?;
    } else {
        println!(
            "cutover complete: {} project(s), {} task(s), {} chat(s){}",
            report.projects,
            report.tasks,
            report.chats,
            report
                .backup
                .map(|path| format!("; legacy archived at {}", path.display()))
                .unwrap_or_default()
        );
    }
    Ok(())
}

pub(super) fn cmd_workstream(common: Common, command: super::WorkstreamCmd) -> Result<()> {
    let json = common.json;
    match command {
        super::WorkstreamCmd::Plan => {
            let plan = Store::plan(wsx_core::folders::state_dir(), now_ms())?;
            if json {
                print_json(&plan)?;
            } else {
                println!(
                    "schema {:?}; legacy {}; {} task(s), {} chat(s), {} project(s)",
                    plan.schema,
                    plan.legacy_exists,
                    plan.tasks,
                    plan.chats,
                    plan.projects.len()
                );
            }
            return Ok(());
        }
        super::WorkstreamCmd::Cutover { apply } => return cmd_cutover(apply, json),
        _ => {}
    }
    let (_name, path) = crate::project::project_entry(common.project.as_deref())?;
    let project_id = wsx_core::workspace::project_id(&_name, &path);
    let store = Store::open_existing(wsx_core::folders::state_dir())?;
    match command {
        super::WorkstreamCmd::Plan | super::WorkstreamCmd::Cutover { .. } => unreachable!(),
        super::WorkstreamCmd::Run {
            batch,
            skip_migrated,
        } => {
            return crate::project::workstream_host::run_batch(
                &store,
                &project_id,
                &_name,
                &path,
                batch,
                skip_migrated,
                json,
            )
        }
        super::WorkstreamCmd::Lead { companion } => {
            return crate::project::coordinator_host::lead_turn(
                &store,
                &project_id,
                &_name,
                &path,
                json,
                companion,
            )
        }
        super::WorkstreamCmd::SwitchModel {
            workstream,
            companion,
            lead,
            adapter,
            model,
            effort,
            level,
        } => {
            let targets = usize::from(lead)
                + usize::from(workstream.is_some())
                + usize::from(companion.is_some());
            if targets != 1 {
                bail!("pass exactly one of --workstream <id>, --companion <id> or --lead");
            }
            let now = now_ms();
            let mut state = load_existing(&store, &project_id, &_name)?;
            let outcome = if lead {
                let mut next = state.settings.default_agent.clone();
                next.adapter = adapter;
                next.model = model;
                if let Some(effort) = effort {
                    next.effort = effort;
                }
                if let Some(level) = level {
                    next.level = level;
                }
                state.switch_lead_agent(next, now)?
            } else if let Some(id) = companion {
                let mut next = state
                    .companion(id)
                    .context("unknown companion")?
                    .agent
                    .clone();
                next.adapter = adapter;
                next.model = model;
                if let Some(effort) = effort {
                    next.effort = effort;
                }
                if let Some(level) = level {
                    next.level = level;
                }
                state.switch_companion_agent(id, next, now)?
            } else {
                let id = workstream.context("missing workstream id")?;
                let mut next = state
                    .workstream(id)
                    .context("unknown workstream")?
                    .agent
                    .clone();
                next.adapter = adapter;
                next.model = model;
                if let Some(effort) = effort {
                    next.effort = effort;
                }
                if let Some(level) = level {
                    next.level = level;
                }
                state.switch_workstream_agent(id, next, now)?
            };
            store.save(&mut state, now)?;
            if json {
                print_json(&outcome)?;
            } else {
                let target = match outcome.workstream {
                    Some(id) => format!("workstream #{id}"),
                    None => "lead".into(),
                };
                println!(
                    "{target}: {}/{} -> {}/{} ({:?})",
                    outcome.previous.adapter,
                    outcome.previous.model,
                    outcome.current.adapter,
                    outcome.current.model,
                    outcome.context_action
                );
                if let Some(warning) = &outcome.warning {
                    println!("warning: {warning}");
                }
            }
        }
        super::WorkstreamCmd::Status => {
            let Some(state) = store.load(&project_id)? else {
                if json {
                    print_json(&json!({
                        "project_id": project_id,
                        "workstreams": [],
                        "items": [],
                        "proposals": [],
                        "messages": [],
                    }))?;
                } else {
                    println!("{project_id}: no workstream state");
                }
                return Ok(());
            };
            if json {
                print_json(&serde_json::to_value(&state)?)?;
            } else {
                println!(
                    "{}: {} workstream(s), {} queued/backlog item(s), {} proposal(s), active {:?}",
                    project_id,
                    state.workstreams.len(),
                    state.items.len(),
                    state.proposals.len(),
                    state.active
                );
                for ws in &state.workstreams {
                    println!(
                        "  ws {} {:?} {} ({})",
                        ws.id, ws.state, ws.title, ws.agent.model
                    );
                }
                for proposal in &state.proposals {
                    println!(
                        "  proposal #{} {:?} ws {}: {}",
                        proposal.id, proposal.state, proposal.workstream, proposal.title
                    );
                }
            }
        }
        super::WorkstreamCmd::Say {
            text,
            workstream,
            companion,
            files,
            tags,
        } => {
            let now = now_ms();
            let mut state = match store.load(&project_id)? {
                Some(state) => state,
                None => ProjectState::new(project_id.clone(), _name.clone()),
            };
            let _ = wsx_core::project_ops::set_project_stopped(&project_id, false);
            let (message, item, target) = if let Some(companion) = companion {
                let message = state.owner_message_companion(companion, &text, None, now)?;
                (message, None, None)
            } else if let Some(workstream) = workstream {
                let (message, item) = state
                    .owner_message_workstream(workstream, &text, None, None, tags, files, now)?;
                (message, Some(item), Some(workstream))
            } else {
                (
                    state.owner_message_front(&text, None, None, now),
                    None,
                    None,
                )
            };
            store.save(&mut state, now)?;
            if json {
                print_json(&json!({
                    "message": message,
                    "item": item,
                    "workstream": target,
                }))?;
            } else {
                println!(
                    "message {message}{}",
                    item.map_or(String::new(), |id| format!(" (item {id})"))
                );
            }
        }
        super::WorkstreamCmd::Dispatch => {
            let now = now_ms();
            let mut state = load_existing(&store, &project_id, &_name)?;
            let (lane_limit, hard_max, wait_ms) =
                crate::project::workstream_host::lane_admission(&state, &path);
            let (outcome, prompt) =
                state.dispatch_batch_with_limit(now, lane_limit, hard_max, wait_ms);
            store.save(&mut state, now)?;
            if json {
                print_json(&json!({
                    "outcome": format!("{outcome:?}"),
                    "prompt": prompt,
                }))?;
            } else {
                match (&outcome, &prompt) {
                    (
                        wsx_core::workstream::DispatchOutcome::Started {
                            workstream,
                            batch,
                            context_action,
                            ..
                        },
                        Some(prompt),
                    ) => {
                        println!("batch {batch} on workstream {workstream} ({context_action:?})\n{prompt}");
                    }
                    _ => println!("{outcome:?}"),
                }
            }
        }
        super::WorkstreamCmd::Complete {
            batch,
            summary,
            title,
            files,
            tokens,
            session,
            failed,
        } => {
            let now = now_ms();
            let mut state = load_existing(&store, &project_id, &_name)?;
            let completion = state.complete_batch(
                batch,
                BatchResult {
                    title,
                    summary,
                    checks: vec![],
                    evidence: vec![],
                    files,
                    commits: 0,
                    handoff: None,
                    knowledge: vec![],
                    context_tokens: tokens,
                    session_id: session,
                    session_cost_micro_usd: 0,
                    wait: None,
                    failed,
                    skills_read: vec![],
                    skills_picked: vec![],
                    blocked: None,
                },
                now,
            )?;
            store.save(&mut state, now)?;
            if json {
                print_json(&serde_json::to_value(&completion)?)?;
            } else {
                println!(
                    "proposal #{} for workstream {}: {:?}{}",
                    completion.proposal,
                    completion.workstream,
                    completion.state,
                    if completion.needs_review {
                        " (pending review)"
                    } else {
                        ""
                    }
                );
            }
        }
        super::WorkstreamCmd::Land { proposal, main, pr } => {
            if !main && pr.is_none() {
                bail!("pass --main or --pr <URL>");
            }
            let now = now_ms();
            let target = if pr.is_some() {
                LandTarget::Pr
            } else {
                LandTarget::Main
            };
            let outcome = wsx_core::workstream::land::land(
                &store,
                &project_id,
                &path,
                proposal,
                target,
                pr,
                now,
            )?;
            if outcome.proposal.state == wsx_core::workstream::ProposalState::Landed {
                match wsx_core::workstream::land::cleanup_worktree(
                    &store,
                    &project_id,
                    &path,
                    outcome.proposal.workstream,
                    now,
                ) {
                    Ok(Some(note)) => eprintln!("wsx: {note}"),
                    Ok(None) => {}
                    Err(error) => eprintln!("wsx: worktree cleanup: {error:#}"),
                }
            }
            let applied = if outcome.proposal.state == wsx_core::workstream::ProposalState::Landed {
                match wsx_core::workstream::knowledge::apply_landed(
                    &project_id,
                    &_name,
                    &path,
                    &outcome.proposal,
                ) {
                    Ok(report) => {
                        for failure in &report.failed {
                            eprintln!("wsx: workstream knowledge: {failure}");
                        }
                        report.applied
                    }
                    Err(error) => {
                        eprintln!("wsx: workstream knowledge: {error:#}");
                        Vec::new()
                    }
                }
            } else {
                Vec::new()
            };
            if json {
                print_json(&json!({
                    "proposal": outcome.proposal,
                    "knowledge": outcome.knowledge,
                    "knowledge_applied": applied,
                }))?;
            } else {
                println!(
                    "proposal #{}: {:?}",
                    outcome.proposal.id, outcome.proposal.state
                );
            }
        }
        super::WorkstreamCmd::Epic {
            title,
            goal,
            adapter,
            model,
            effort,
        } => {
            if adapter.is_some() != model.is_some() {
                bail!("pass both --adapter and --model, or neither");
            }
            let now = now_ms();
            let mut state = match store.load(&project_id)? {
                Some(state) => state,
                None => ProjectState::new(project_id.clone(), _name.clone()),
            };
            let mut agent = state.settings.default_agent.clone();
            if let (Some(adapter), Some(model)) = (adapter, model) {
                agent.adapter = adapter;
                agent.model = model;
                if let Some(effort) = effort {
                    agent.effort = effort;
                }
            }
            let goal = if goal.trim().is_empty() {
                title.clone()
            } else {
                goal
            };
            let id = state.create_companion(title, goal, agent, now);
            store.save(&mut state, now)?;
            if json {
                print_json(&json!({"companion": id}))?;
            } else {
                println!("companion #{id}");
            }
        }
        super::WorkstreamCmd::Maintain => {
            let now = now_ms();
            let config = wsx_core::config::project::load_project_config(&path);
            let notes = wsx_core::workstream::land::cleanup_all(
                &store,
                &project_id,
                &path,
                &config.tasks.profiles,
                now,
            )?;
            if json {
                print_json(&json!({"cleaned": notes}))?;
            } else {
                for note in &notes {
                    println!("{note}");
                }
                if notes.is_empty() {
                    println!("nothing to clean");
                }
            }
        }
        super::WorkstreamCmd::Review {
            proposal,
            level,
            accept,
            reject,
        } => {
            if accept == reject {
                bail!("pass exactly one of --accept or --reject");
            }
            let now = now_ms();
            let mut state = load_existing(&store, &project_id, &_name)?;
            let proposal = state.review_proposal(proposal, level, accept, now)?;
            let closed_ws = (proposal.state == wsx_core::workstream::ProposalState::Closed)
                .then_some(proposal.workstream);
            store.save(&mut state, now)?;
            if let Some(ws) = closed_ws {
                if let Ok(Some(note)) = wsx_core::workstream::land::cleanup_worktree(
                    &store,
                    &project_id,
                    &path,
                    ws,
                    now,
                ) {
                    eprintln!("wsx: {note}");
                }
            }
            if json {
                print_json(&serde_json::to_value(&proposal)?)?;
            } else {
                println!("proposal #{}: {:?}", proposal.id, proposal.state);
            }
        }
    }
    Ok(())
}

fn load_existing(store: &Store, project_id: &str, name: &str) -> Result<ProjectState> {
    store
        .load(project_id)?
        .with_context(|| format!("no workstream state for {name}; use `wsx workstream say` first"))
}
