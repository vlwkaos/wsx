//! Project Coordinator lead turn: processes pending Front owner messages with one Lead agent
//! turn, applies its routing/backlog/message actions through the unified coordinator state, and
//! stores the answer in Front. No old chat host or chat store is involved.

use super::boundary::Boundary;
use super::workstream_host::adapter_turn;
use anyhow::{Context, Result};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use wsx_core::policy::{Policy, Role, Trust};
use wsx_core::provider::{self, ContextAction};
use wsx_core::workstream::migrate::now_ms;
use wsx_core::workstream::{
    Author, ContextWait, Conversation, Message, MessageKind, MessageState, ProjectState, Store,
};

/// Which coordinator conversation a lead turn serves: the project's Front, or one companion
/// (epic) conversation with its own context, goal and owned workstreams.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LeadTarget {
    Front,
    Companion(u64),
}

impl LeadTarget {
    pub(crate) fn conversation(self) -> Conversation {
        match self {
            Self::Front => Conversation::Front,
            Self::Companion(id) => Conversation::Companion(id),
        }
    }

    /// Queue namespace this target sees: None for Front's daily queue.
    fn owner(self) -> Option<u64> {
        match self {
            Self::Front => None,
            Self::Companion(id) => Some(id),
        }
    }
}

fn ctx_of(state: &ProjectState, target: LeadTarget) -> &wsx_core::workstream::ContextState {
    match target {
        LeadTarget::Front => &state.front_context,
        LeadTarget::Companion(id) => {
            &state
                .companion(id)
                .expect("companion checked at turn start")
                .context
        }
    }
}

fn ctx_mut(
    state: &mut ProjectState,
    target: LeadTarget,
) -> &mut wsx_core::workstream::ContextState {
    match target {
        LeadTarget::Front => &mut state.front_context,
        LeadTarget::Companion(id) => {
            &mut state
                .companion_mut(id)
                .expect("companion checked at turn start")
                .context
        }
    }
}

/// Rebuild budget in chars from the model's window: a quarter of the old fixed 24k for a
/// 200k model, up to ~128k chars for a 1M model, instead of one constant for every window.
fn transcript_budget(agent: &wsx_core::workstream::AgentSpec, has_digest: bool) -> usize {
    let window =
        provider::for_model(&agent.adapter, &agent.model).map_or(200_000, |p| p.context_window);
    let base = (window / 8).clamp(24_000, 64_000) as usize;
    if has_digest {
        base.min(24_000)
    } else {
        base
    }
}

/// The digest object inside a checkpoint turn's reply, when it parses.
fn parse_digest(text: &str) -> Option<String> {
    let start = text.find('{')?;
    let end = text.rfind('}')?;
    if end < start {
        return None;
    }
    let value: Value = serde_json::from_str(&text[start..=end]).ok()?;
    value
        .get("digest")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|d| !d.is_empty())
        .map(str::to_string)
}

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "answer": {"type": "string"},
            "actions": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "kind": {"type": "string", "enum": ["route", "backlog", "message", "answer", "spawn"]},
                        "message": {"type": "integer"},
                        "workstream": {"type": "integer"},
                        "group": {"type": "string"},
                        "title": {"type": "string"},
                        "goal": {"type": "string"},
                        "body": {"type": "string"},
                        "tags": {"type": "array", "items": {"type": "string"}},
                        "files": {"type": "array", "items": {"type": "string"}},
                        "model": {"type": "string"},
                        "direct": {"type": "boolean"}
                    },
                    "required": ["kind"]
                }
            }
        },
        "required": ["answer", "actions"]
    })
}

fn instructions() -> String {
    "You are the project Lead of a unified wsx project. Answer the owner briefly and route work. \
     You control no worker directly: use the provided actions. route puts an owner message into an \
     existing workstream's queue; backlog leaves it waiting in a group; message sends a note to a \
     workstream. spawn creates a new workstream (your own queue when you are a companion) and optionally routes the named message into it. Prefer continuing an existing matching workstream over creating parallel work. \
     Do not plan the implementation yourself; the worker plans inside its workstream. Use the \
     earlier Front conversation as context, answer only the waiting messages, and keep decisions \
     consistent with what was already said. Always return one JSON object with an answer string and \
     an actions array."
        .into()
}

fn clip_chars(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

fn transcript_author(author: &Author) -> String {
    match author {
        Author::Owner => "Owner".into(),
        Author::Lead => "Lead".into(),
        Author::Worker { workstream } => format!("Chat #{workstream}"),
        Author::Peer { label } => label.clone(),
        Author::SharedPrivate { workstream } => format!("Shared from #{workstream}"),
        Author::System => "wsx".into(),
    }
}

/// Recent Front messages other than `pending`, oldest first, bounded by characters. Every lead
/// turn gets this context, so switching the Front model or starting a fresh process keeps the
/// conversation coherent without relying on a provider session cache.
fn front_transcript(
    state: &ProjectState,
    pending: &[u64],
    conversation: Conversation,
    budget_chars: usize,
) -> String {
    let message_chars = (budget_chars / 6).clamp(4_000, 32_000);
    let mut rows: Vec<&Message> = state
        .messages
        .iter()
        .filter(|message| message.conversation == conversation && !pending.contains(&message.id))
        .collect();
    rows.sort_by_key(|message| (message.created_ms, message.id));
    let mut kept = Vec::new();
    let mut used = 0usize;
    for message in rows.iter().rev() {
        let body = clip_chars(message.body.trim(), message_chars);
        let mut line = format!(
            "- message {} — {}: {}",
            message.id,
            transcript_author(&message.author),
            body
        );
        if let Some(reply) = message.reply_to {
            line.push_str(&format!(" (reply to #{reply})"));
        }
        if used + line.len() + 1 > budget_chars {
            break;
        }
        used += line.len() + 1;
        kept.push(line);
    }
    kept.reverse();
    if kept.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    let omitted = rows.len().saturating_sub(kept.len());
    if omitted > 0 {
        out.push_str(&format!("({omitted} older message(s) omitted)\n"));
    }
    for line in kept {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

fn prompt(
    state: &ProjectState,
    pending: &[Message],
    fresh: bool,
    target: LeadTarget,
    agent: &wsx_core::workstream::AgentSpec,
) -> String {
    let mut out = String::new();
    if let LeadTarget::Companion(id) = target {
        if let Some(companion) = state.companion(id) {
            out.push_str(&format!(
                "Companion: {}\nGoal: {}\n",
                companion.title, companion.goal
            ));
            if fresh && !companion.notes.trim().is_empty() {
                let notes: String = companion.notes.chars().take(4_000).collect();
                out.push_str(&format!("Companion notes:\n{notes}\n"));
            }
        }
    }
    out.push_str(
        "Messages waiting for you (answer them; use Owner message ids in route/backlog actions):\n",
    );
    for message in pending {
        out.push_str(&format!(
            "- message {} — {}: {}\n",
            message.id,
            transcript_author(&message.author),
            message.body
        ));
        if let Some(parent_id) = message.reply_to {
            if let Some(parent) = state.message(parent_id) {
                let quoted: String = parent.body.chars().take(500).collect();
                out.push_str(&format!("  (quoting message {parent_id}: {quoted})\n"));
            }
        }
    }
    let pending_ids: Vec<u64> = pending.iter().map(|message| message.id).collect();
    // ^ A resumed session did not see what a stand-in answered while it waited: those answers,
    // and what they answered, so it can keep or correct them.
    if !fresh {
        let since = ctx_of(state, target).last_active_ms;
        let mut said = String::new();
        for reply in state.messages.iter().filter(|m| {
            m.stand_in && m.conversation == target.conversation() && m.created_ms > since
        }) {
            if let Some(asked) = reply.reply_to.and_then(|id| state.message(id)) {
                said.push_str(&format!("- message {}: {}\n", asked.id, clip_chars(&asked.body, 500)));
            }
            said.push_str(&format!(
                "  {} answered: {}\n",
                reply.by.as_deref().unwrap_or("a stand-in"),
                clip_chars(&reply.body, 1_500)
            ));
        }
        if !said.is_empty() {
            out.push_str("While you waited, a stand-in answered for you (correct it in your answer when it was wrong):\n");
            out.push_str(&said);
        }
    }
    if fresh {
        let digest = ctx_of(state, target).digest.trim();
        if !digest.is_empty() {
            out.push_str("Checkpoint digest of the earlier conversation:\n");
            out.push_str(&format!("{digest}\n"));
        }
        let history = front_transcript(
            state,
            &pending_ids,
            target.conversation(),
            transcript_budget(agent, !ctx_of(state, target).digest.trim().is_empty()),
        );
        if !history.is_empty() {
            out.push_str(
                "Earlier conversation in this thread (for context; this starts a fresh conversation):\n",
            );
            out.push_str(&history);
        }
    }
    out.push_str("Workstreams:\n");
    let mut workstreams: Vec<_> = state
        .workstreams
        .iter()
        .filter(|ws| ws.owner_companion == target.owner())
        .collect();
    workstreams.sort_by(|a, b| {
        let parked = |ws: &&wsx_core::workstream::Workstream| {
            usize::from(ws.state == wsx_core::workstream::WorkstreamState::Parked)
        };
        parked(a)
            .cmp(&parked(b))
            .then_with(|| b.updated_ms.cmp(&a.updated_ms))
            .then_with(|| b.id.cmp(&a.id))
    });
    const MAX_WORKSTREAMS: usize = 80;
    for ws in workstreams.iter().take(MAX_WORKSTREAMS) {
        out.push_str(&format!(
            "- workstream {} [{}] state {:?} tags {:?} files {:?}: {}\n  goal: {}\n",
            ws.id, ws.title, ws.state, ws.tags, ws.files, ws.title, ws.goal
        ));
        for batch in ws.batches.iter().filter(|batch| !batch.done).take(1) {
            out.push_str(&format!("  running batch {}: {}\n", batch.id, batch.prompt));
        }
    }
    if workstreams.len() > MAX_WORKSTREAMS {
        out.push_str(&format!(
            "({} older parked workstreams omitted; use their ids from earlier conversation when needed)\n",
            workstreams.len() - MAX_WORKSTREAMS
        ));
    }
    let mut waiting: Vec<_> = state
        .items
        .iter()
        .filter(|item| {
            !matches!(item.placement, wsx_core::workstream::ItemPlacement::Done)
                && item.owner_companion == target.owner()
        })
        .collect();
    waiting.sort_by_key(|item| item.updated_ms);
    out.push_str("Queue/backlog items:\n");
    for item in waiting.iter().take(40) {
        out.push_str(&format!(
            "- item {} [{}] placement {:?} target {:?}: {}\n",
            item.id, item.title, item.placement, item.target, item.title
        ));
    }
    if waiting.len() > 40 {
        out.push_str(&format!(
            "({} older queue items omitted)\n",
            waiting.len() - 40
        ));
    }
    // ^ The models the Front may give new work: the owner's favorites with their level.
    let favorites = owner_favorites();
    if !favorites.is_empty() {
        out.push_str("Models you may give a new workstream (spawn's `model`, by name; omit for the default worker):\n");
        for (name, agent) in favorites.iter().take(16) {
            out.push_str(&format!("- {name}: {}/{} level {}\n", agent.adapter, agent.model, agent.level));
        }
        out.push_str("Give hard, risky or design-heavy work a higher level and routine edits a lower one. Mark `direct: true` on route or spawn for a small, clear change that needs no planning turn.\n");
    }
    out.push_str(
        "Return JSON only: {\"answer\":\"...\",\"actions\":[{\"kind\":\"route\",\"message\":<id>,\"workstream\":<id>}]}. \
         Action kinds: route (workstream id), backlog (optional group), message (workstream id, body), spawn (title, goal; optional message to route into it), answer.\n",
    );
    out
}

fn parse_plan(turn: &super::workstream_host::TurnOutcome) -> (String, Vec<Value>) {
    let candidate = turn
        .structured
        .as_ref()
        .filter(|value| value.get("answer").is_some())
        .cloned()
        .or_else(|| {
            let text = turn.text.trim();
            let start = text.find('{')?;
            let end = text.rfind('}')?;
            (end >= start)
                .then(|| serde_json::from_str::<Value>(&text[start..=end]).ok())
                .flatten()
                .filter(|value| value.get("answer").is_some())
        });
    if let Some(value) = candidate {
        let answer = value
            .get("answer")
            .and_then(Value::as_str)
            .unwrap_or("")
            .trim()
            .to_string();
        let actions = value
            .get("actions")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        return (answer, actions);
    }
    // Fake/plain adapters without the schema: use structured summary or the final text as the
    // answer with no automatic actions.
    if let Some(summary) = turn
        .structured
        .as_ref()
        .and_then(|value| value.get("summary"))
        .and_then(Value::as_str)
    {
        return (summary.trim().to_string(), Vec::new());
    }
    (turn.text.trim().to_string(), Vec::new())
}

/// The owner's favorites a spawn may name (`model`), read once per turn.
fn owner_favorites() -> Vec<(String, wsx_core::workstream::AgentSpec)> {
    wsx_core::config::global::GlobalConfig::load()
        .map(|(config, _)| wsx_core::workstream::roles::favorites(&config))
        .unwrap_or_default()
}

/// An action's tags, with `direct` when the Front marked the work as needing no planning.
fn work_tags(action: &Value) -> Vec<String> {
    let mut tags = strings(action, "tags");
    if action.get("direct").and_then(Value::as_bool) == Some(true) {
        tags.push("direct".into());
    }
    tags
}

fn strings(action: &Value, key: &str) -> Vec<String> {
    action
        .get(key)
        .and_then(Value::as_array)
        .map(|values| {
            values
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default()
}

fn print_lead_waiting(json: bool, wait: &ContextWait) -> Result<()> {
    if json {
        crate::runtime_util::print_json(&json!({
            "processed": 0,
            "actions": [],
            "waiting_until_ms": wait.until_ms,
            "wait_reason": wait.reason,
        }))?;
    } else {
        println!("waiting until {}: {}", wait.until_ms, wait.reason);
    }
    Ok(())
}

fn record_lead_error(
    store: &Store,
    project_id: &str,
    pending_ids: &[u64],
    detail: &str,
    target: LeadTarget,
) -> Result<()> {
    let now = now_ms();
    let _lock = store.lock(project_id)?;
    let mut state = store
        .load(project_id)?
        .context("workstream state disappeared")?;
    for id in pending_ids {
        if let Some(message) = state.messages.iter_mut().find(|message| message.id == *id) {
            message.state = MessageState::Answered;
        }
    }
    let (reply_to, thread) = if pending_ids.len() == 1 {
        state
            .message(pending_ids[0])
            .map(|message| (Some(message.id), message.thread))
            .unwrap_or((None, None))
    } else {
        (None, None)
    };
    let reply_id = state.alloc_id();
    state.messages.push(Message {
        id: reply_id,
        conversation: target.conversation(),
        author: Author::Lead,
        body: format!("I couldn't answer: {detail}"),
        created_ms: now,
        thread,
        reply_to,
        kind: MessageKind::Chat,
        state: MessageState::Answered,
        attachments: vec![],
        by: None,
        stand_in: false,
        from: None,
    });
    store.save(&mut state, now)?;
    Ok(())
}

/// The folder a Front's or an epic's agent works from (its skills, staged attachments).
fn lead_folder(store: &Store, target: LeadTarget) -> Result<std::path::PathBuf> {
    let folder = match target {
        LeadTarget::Front => store.store_root().join("lead"),
        LeadTarget::Companion(id) => store.store_root().join("companions").join(id.to_string()),
    };
    fs::create_dir_all(&folder)?;
    let _ = fs::set_permissions(&folder, fs::Permissions::from_mode(0o700));
    Ok(folder)
}

/// One answer by a stand-in while the conversation's own model waits (`roles::stand_in`): a
/// fresh call with no tools of its own beyond the lead's read boundary, given the digest, the
/// recent tail and the waiting messages. Its reply is the conversation's (`stand_in`, `by`), it
/// answers the messages, and it changes nothing else: no route or spawn, no session kept. The
/// own model reads it at its next turn (`prompt`).
fn stand_in_turn(
    store: &Store,
    (project_id, project_path): (&str, &Path),
    target: LeadTarget,
    (state, pending, pending_ids): (&ProjectState, &[Message], &[u64]),
    (waiting, stand_in, wait): (&wsx_core::workstream::AgentSpec, &wsx_core::workstream::AgentSpec, &ContextWait),
    lead_folder: &Path,
    json: bool,
) -> Result<()> {
    let base = super::agent::policy(Role::Lead, &stand_in.adapter, &stand_in.model, &[]);
    let policy = Policy::of(Trust::Untrusted, base.role, None);
    let boundary = Boundary::manager(project_path, lead_folder, policy)?
        .adapter(&stand_in.adapter, None)
        .reach(&stand_in.adapter, &stand_in.model, &[])
        .skills(Some(lead_folder));
    let mut text = prompt(state, pending, true, target, stand_in);
    text.push_str(&format!(
        "\nYou stand in for {} until {} ({}). Answer the waiting messages only; your actions are not applied.\n",
        waiting.model,
        wsx_core::routine::local::local_stamp((wait.until_ms / 1000) as i64).unwrap_or_default(),
        wait.reason
    ));
    let started = now_ms();
    let outcome = adapter_turn(
        &stand_in.adapter,
        &stand_in.model,
        &stand_in.effort,
        project_path,
        boundary,
        None,
        0,
        &text,
        (stand_in.adapter == "claude").then(schema),
        &instructions(),
        json,
        None,
    );
    let finished = now_ms();
    let outcome = match outcome {
        Ok(outcome) if !outcome.is_error => outcome,
        // ^ A stand-in that fails leaves the messages waiting for the own model.
        Ok(outcome) => {
            print_lead_waiting(json, wait)?;
            anyhow::bail!("the stand-in {} failed: {}", stand_in.model, outcome.text);
        }
        Err(error) => {
            print_lead_waiting(json, wait)?;
            return Err(error.context(format!("the stand-in {} failed", stand_in.model)));
        }
    };
    let _ = super::turn_support::spend_wait(
        (project_id, target.conversation()),
        &stand_in.adapter,
        &stand_in.model,
        &outcome.usage,
        finished,
    );
    let (answer, _) = parse_plan(&outcome);
    let reply = store.update(project_id, finished, |latest| {
        for id in pending_ids {
            if let Some(message) = latest.messages.iter_mut().find(|m| m.id == *id) {
                message.state = MessageState::Answered;
            }
        }
        let reply_to = (pending_ids.len() == 1).then(|| pending_ids[0]);
        let id = latest.alloc_id();
        latest.messages.push(Message {
            id,
            conversation: target.conversation(),
            author: Author::Lead,
            body: if answer.trim().is_empty() { "Handled.".into() } else { answer.clone() },
            created_ms: finished,
            thread: None,
            reply_to,
            kind: MessageKind::Chat,
            state: MessageState::Answered,
            attachments: vec![],
            by: Some(format!("{}/{}", stand_in.adapter, stand_in.model)),
            stand_in: true,
            from: None,
        });
        Ok(id)
    })?;
    if json {
        crate::runtime_util::print_json(&json!({
            "processed": pending_ids.len(),
            "answer": answer,
            "reply": reply,
            "stand_in": format!("{}/{}", stand_in.adapter, stand_in.model),
            "started_ms": started,
        }))?;
    } else {
        println!("{answer}");
    }
    Ok(())
}

pub(crate) fn lead_turn(
    store: &Store,
    project_id: &str,
    project_name: &str,
    project_path: &Path,
    json: bool,
    companion: Option<u64>,
) -> Result<()> {
    let target = match companion {
        Some(id) => LeadTarget::Companion(id),
        None => LeadTarget::Front,
    };
    let now = now_ms();
    if wsx_core::project_ops::project_stopped(project_id) {
        if json {
            crate::runtime_util::print_json(
                &json!({"processed": 0, "actions": [], "stopped": true}),
            )?;
        } else {
            println!("the project is stopped; nothing runs until the owner's next message");
        }
        return Ok(());
    }
    // ^ One host per conversation: a second one (a restarted runner, a CLI `lead` beside the
    // web's) leaves the turn to the first.
    let lease_name = match target {
        LeadTarget::Front => "front".to_string(),
        LeadTarget::Companion(id) => format!("epic-{id}"),
    };
    let Some(_lease) = store.try_lease(project_id, &lease_name)? else {
        if json {
            crate::runtime_util::print_json(&json!({"processed": 0, "actions": [], "running": true}))?;
        } else {
            println!("another host answers this conversation now");
        }
        return Ok(());
    };
    let mut state = store.load(project_id)?.with_context(|| {
        format!("no workstream state for {project_name}; run the cutover first")
    })?;
    if let LeadTarget::Companion(id) = target {
        anyhow::ensure!(
            state.companion(id).is_some(),
            "no companion {id} in {project_name}"
        );
    }
    let pending_ids: Vec<u64> = state
        .messages
        .iter()
        .filter(|message| {
            message.conversation == target.conversation()
                && matches!(message.author, Author::Owner | Author::Peer { .. })
                && matches!(
                    message.state,
                    MessageState::Queued | MessageState::Delivered
                )
        })
        .map(|message| message.id)
        .collect();
    if pending_ids.is_empty() {
        if json {
            crate::runtime_util::print_json(&json!({"processed": 0, "actions": []}))?;
        } else {
            println!("no pending Front messages");
        }
        return Ok(());
    }
    let pending: Vec<Message> = pending_ids
        .iter()
        .filter_map(|id| state.message(*id).cloned())
        .collect();
    let agent = match target {
        LeadTarget::Front => state.settings.default_agent.clone(),
        LeadTarget::Companion(id) => state
            .companion(id)
            .map(|c| c.agent.clone())
            .context("companion disappeared")?,
    };
    // ^ The model waits on its account (a wait on record, or one its account holds now): a
    // favorite tagged `fallback` answers meanwhile (`stand_in`), else the messages wait.
    let recorded = ctx_of(&state, target)
        .wait
        .clone()
        .filter(|wait| wait.until_ms > now);
    if let Some(wait) = recorded
        .clone()
        .or_else(|| super::turn_support::preflight_wait(&agent.adapter, &agent.model, now))
    {
        if recorded.is_none() {
            store.update(project_id, now, |latest| {
                ctx_mut(latest, target).wait = Some(wait.clone());
                for id in &pending_ids {
                    if let Some(message) =
                        latest.messages.iter_mut().find(|message| message.id == *id)
                    {
                        message.state = MessageState::Queued;
                    }
                }
                Ok(())
            })?;
        }
        if let Some(stand_in) = wsx_core::workstream::roles::stand_in(&agent, now, false) {
            let lead_folder = lead_folder(store, target)?;
            return stand_in_turn(
                store,
                (project_id, project_path),
                target,
                (&state, &pending, &pending_ids),
                (&agent, &stand_in, &wait),
                &lead_folder,
                json,
            );
        }
        print_lead_waiting(json, &wait)?;
        return Ok(());
    }
    // ^ The context as this host found it: the claim below writes back only what this host
    // changed (a renewal, a handover, a digest), never a field another writer set meanwhile.
    let ctx_start = ctx_of(&state, target).clone();
    let decision = provider::context_decision(
        provider::for_model(&agent.adapter, &agent.model),
        ctx_of(&state, target).tokens,
        now.saturating_sub(ctx_of(&state, target).last_active_ms),
        state.settings.context_limits,
    );
    if ctx_of(&state, target).session_id.is_some() && decision.action == ContextAction::Renew {
        let ctx = ctx_mut(&mut state, target);
        ctx.session_id = None;
        ctx.tokens = 0;
        ctx.session_cost_micro_usd = 0;
        ctx.generation = ctx.generation.saturating_add(1);
    }
    ctx_mut(&mut state, target).wait = None;
    let mut fresh = ctx_of(&state, target).session_id.is_none();
    let mut old_session = ctx_of(&state, target).session_id.clone();
    let mut generation_at_start = ctx_of(&state, target).generation;
    let mut prompt_text = prompt(&state, &pending, fresh, target, &agent);
    if fresh {
        if let Some(context) = super::turn_support::memory_context(
            project_id,
            project_name,
            project_path,
            &["**".to_string()],
            false,
        ) {
            prompt_text.push_str("\n\n");
            prompt_text.push_str(&context);
        }
    }
    let lead_folder = lead_folder(store, target)?;
    let skills_note =
        super::turn_support::prepare_skills(project_id, project_name, project_path, &lead_folder)
            .unwrap_or_default();
    {
        let hashes: Vec<String> = pending
            .iter()
            .flat_map(|m| m.attachments.iter().cloned())
            .collect();
        let section = super::turn_support::stage_attachments(&hashes, &lead_folder);
        if !section.is_empty() {
            prompt_text.push_str(&section);
        }
    }
    // The adapter's trust is authoritative: only Claude on Anthropic's own endpoint may be
    // trusted. LeadSettings still disables direct writing unless the owner opted in.
    let adapter_policy = super::agent::policy(Role::Lead, &agent.adapter, &agent.model, &[]);
    let trusted = adapter_policy.trust == Trust::Trusted
        && state.settings.lead.trusted
        && state.settings.lead.direct_write;
    let policy = Policy::of(
        if trusted {
            Trust::Trusted
        } else {
            Trust::Untrusted
        },
        adapter_policy.role,
        None,
    );
    // ^ Switch handover: a deferred switch kept the old session. Checkpoint it on the OLD
    // agent only when its measured size is bounded (the token-safety guard: never spend a
    // full-context rewrite just to switch), then dispose and renew from digest + tail.
    if ctx_of(&state, target).handover_pending {
        let old_agent = ctx_of(&state, target)
            .handover_from
            .clone()
            .unwrap_or_else(|| agent.clone());
        let ctx_now = ctx_of(&state, target);
        // ^ An old model that waits on its limit or sign-in cannot write the digest: renew from
        // the last digest and the recent tail at once instead of trying it.
        let worth_checkpoint = ctx_now.tokens <= 150_000
            && super::turn_support::preflight_wait(&old_agent.adapter, &old_agent.model, now)
                .is_none();
        let old_session_id = ctx_now.session_id.clone();
        let old_cost = ctx_now.session_cost_micro_usd;
        if worth_checkpoint {
            if let Some(old_id) = old_session_id.clone() {
                let old_policy_base =
                    super::agent::policy(Role::Lead, &old_agent.adapter, &old_agent.model, &[]);
                let old_trusted = old_policy_base.trust == Trust::Trusted
                    && state.settings.lead.trusted
                    && state.settings.lead.direct_write;
                let old_policy = Policy::of(
                    if old_trusted {
                        Trust::Trusted
                    } else {
                        Trust::Untrusted
                    },
                    old_policy_base.role,
                    None,
                );
                let old_boundary = Boundary::manager(project_path, &lead_folder, old_policy)?
                    .adapter(&old_agent.adapter, None)
                    .reach(&old_agent.adapter, &old_agent.model, &[])
                    .skills(Some(&lead_folder));
                let checkpoint = adapter_turn(
                    &old_agent.adapter,
                    &old_agent.model,
                    &old_agent.effort,
                    project_path,
                    old_boundary,
                    Some(&old_id),
                    old_cost,
                    "Checkpoint this conversation now. Return JSON only: {\"digest\":\"...\"} with at most 1500 characters covering decisions made, open loops, the owner's preferences and any file paths that matter. No other text.",
                    None,
                    &format!("{}{}", instructions(), skills_note),
                    json,
                    None,
                );
                if let Ok(outcome) = checkpoint {
                    let _ = super::turn_support::spend_wait(
                        (project_id, target.conversation()),
                        &old_agent.adapter,
                        &old_agent.model,
                        &outcome.usage,
                        now_ms(),
                    );
                    if !outcome.is_error {
                        if let Some(digest) = parse_digest(&outcome.text) {
                            ctx_mut(&mut state, target).digest =
                                digest.chars().take(4_000).collect();
                        }
                    }
                }
            }
        }
        {
            let ctx = ctx_mut(&mut state, target);
            ctx.session_id = None;
            ctx.tokens = 0;
            ctx.session_cost_micro_usd = 0;
            ctx.generation = ctx.generation.saturating_add(1);
            ctx.handover_pending = false;
            ctx.handover_from = None;
            ctx.last_active_ms = now;
        }
        fresh = true;
        old_session = None;
        generation_at_start = ctx_of(&state, target).generation;
        prompt_text = prompt(&state, &pending, fresh, target, &agent);
        if let Some(context) = super::turn_support::memory_context(
            project_id,
            project_name,
            project_path,
            &["**".to_string()],
            false,
        ) {
            prompt_text.push_str("\n\n");
            prompt_text.push_str(&context);
        }
    }
    let make_boundary = || {
        Boundary::manager(project_path, &lead_folder, policy).map(|b| {
            b.adapter(&agent.adapter, None)
                .reach(&agent.adapter, &agent.model, &[])
                .skills(Some(&lead_folder))
        })
    };
    // ^ Soft-threshold checkpoint: while this session's prefix is still cache-warm, ask it
    // for a structured digest (cheap cache reads), store it, and renew from digest + recent
    // tail instead of a raw transcript slice. Any failure falls through to a normal turn.
    if decision.action == ContextAction::Compact
        && old_session.is_some()
        && (ctx_of(&state, target).tokens <= 150_000
            || now.saturating_sub(ctx_of(&state, target).last_active_ms) <= decision.cache_ttl_ms)
    {
        let checkpoint = adapter_turn(
            &agent.adapter,
            &agent.model,
            &agent.effort,
            project_path,
            make_boundary()?,
            old_session.as_deref(),
            ctx_of(&state, target).session_cost_micro_usd,
            "Checkpoint this conversation now. Return JSON only: {\"digest\":\"...\"} with at most 1500 characters covering decisions made, open loops, the owner's preferences and any file paths that matter. No other text.",
            None,
            &format!("{}{}", instructions(), skills_note),
            json,
            None,
        );
        if let Ok(outcome) = checkpoint {
            let _ = super::turn_support::spend_wait(
                (project_id, target.conversation()),
                &agent.adapter,
                &agent.model,
                &outcome.usage,
                now_ms(),
            );
            if !outcome.is_error {
                if let Some(digest) = parse_digest(&outcome.text) {
                    let ctx = ctx_mut(&mut state, target);
                    ctx.digest = digest.chars().take(4_000).collect();
                    ctx.session_id = None;
                    ctx.tokens = 0;
                    ctx.session_cost_micro_usd = 0;
                    ctx.generation = ctx.generation.saturating_add(1);
                    ctx.last_active_ms = now;
                    fresh = true;
                    old_session = None;
                    generation_at_start = ctx.generation;
                    prompt_text = prompt(&state, &pending, fresh, target, &agent);
                    if let Some(context) = super::turn_support::memory_context(
                        project_id,
                        project_name,
                        project_path,
                        &["**".to_string()],
                        false,
                    ) {
                        prompt_text.push_str("\n\n");
                        prompt_text.push_str(&context);
                    }
                }
            }
        }
    }
    let boundary = make_boundary()?;
    let schema = (agent.adapter == "claude").then(schema);
    // Mark the pending messages as being handled before starting the long agent turn, so the
    // page shows working and a concurrent poll cannot queue them again. Reload after the turn
    // before applying its result so user actions, new messages and model switches are kept.
    // ^ Into the state as it is now: this host's context changes (a renewal, a switch handover,
    // a checkpoint digest) and the claim. A model switched meanwhile ends this turn unstarted.
    let ctx_here = ctx_of(&state, target).clone();
    let started = store.update(project_id, now_ms(), |latest| {
        if latest.agent_of(target.conversation()) != Some(&agent) {
            return Ok(false);
        }
        let ctx = ctx_mut(latest, target);
        macro_rules! changed {
            ($($field:ident),*) => {$(
                if ctx_here.$field != ctx_start.$field {
                    ctx.$field = ctx_here.$field.clone();
                }
            )*};
        }
        changed!(
            session_id,
            tokens,
            session_cost_micro_usd,
            generation,
            digest,
            handover_from,
            handover_pending,
            last_active_ms,
            wait
        );
        for id in &pending_ids {
            if let Some(message) = latest.messages.iter_mut().find(|message| message.id == *id) {
                message.state = MessageState::Delivered;
            }
        }
        Ok(true)
    })?;
    if !started {
        if json {
            crate::runtime_util::print_json(&json!({"processed": 0, "actions": [], "switched": true}))?;
        }
        return Ok(());
    }
    let recorder = super::workstream_host::progress_recorder(
        store.clone(),
        project_id.to_string(),
        target.conversation(),
    );
    let outcome = match adapter_turn(
        &agent.adapter,
        &agent.model,
        &agent.effort,
        project_path,
        boundary,
        old_session.as_deref(),
        ctx_of(&state, target).session_cost_micro_usd,
        &prompt_text,
        schema,
        &format!("{}{}", instructions(), skills_note),
        json,
        Some(&recorder),
    ) {
        Ok(outcome) => outcome,
        Err(error) => {
            let detail = format!("{error:#}");
            record_lead_error(store, project_id, &pending_ids, &detail, target)?;
            return Err(error);
        }
    };
    let finished = now_ms();
    let wait = super::turn_support::turn_wait(&agent.adapter, &agent.model, &outcome, finished)
        .or_else(|| {
            super::turn_support::spend_wait(
                (project_id, target.conversation()),
                &agent.adapter,
                &agent.model,
                &outcome.usage,
                finished,
            )
        });
    if outcome.is_error {
        if let Some(wait) = wait {
            store.update(project_id, finished, |latest| {
                for id in &pending_ids {
                    if let Some(message) =
                        latest.messages.iter_mut().find(|message| message.id == *id)
                    {
                        message.state = MessageState::Queued;
                    }
                }
                let ctx = ctx_mut(latest, target);
                ctx.wait = Some(wait.clone());
                ctx.last_active_ms = finished;
                Ok(())
            })?;
            // ^ The limit came in this turn: a stand-in answers now rather than at the next scan.
            if let Some(stand_in) = wsx_core::workstream::roles::stand_in(&agent, finished, false)
            {
                return stand_in_turn(
                    store,
                    (project_id, project_path),
                    target,
                    (&state, &pending, &pending_ids),
                    (&agent, &stand_in, &wait),
                    &lead_folder,
                    json,
                );
            }
            print_lead_waiting(json, &wait)?;
            return Ok(());
        }
        let detail = format!("the lead agent failed: {}", outcome.text);
        record_lead_error(store, project_id, &pending_ids, &detail, target)?;
        anyhow::bail!("{detail}");
    }
    let (answer, actions) = parse_plan(&outcome);
    let answer = if answer.trim().is_empty() {
        "Handled.".to_string()
    } else {
        answer
    };
    let _lock = store.lock(project_id)?;
    let mut state = store
        .load(project_id)?
        .context("workstream state disappeared")?;
    // ^ The owner switched the model while this turn ran: its answer and actions are the old
    // model's, so they are dropped and the messages wait for the new one.
    if let Some(now_agent) = state
        .agent_of(target.conversation())
        .filter(|now_agent| **now_agent != agent)
        .cloned()
    {
        for id in &pending_ids {
            if let Some(message) = state.messages.iter_mut().find(|m| m.id == *id) {
                message.state = MessageState::Queued;
            }
        }
        state.alert(
            target.conversation(),
            format!(
                "Model switched to {}: the answer {} was writing is dropped; {} answers instead.",
                now_agent.model, agent.model, now_agent.model
            ),
            finished,
        );
        store.save(&mut state, finished)?;
        if json {
            crate::runtime_util::print_json(&json!({"processed": 0, "actions": [], "switched": true}))?;
        }
        return Ok(());
    }
    let mut used_messages = HashSet::new();
    let mut applied = Vec::new();
    for action in &actions {
        let kind = action.get("kind").and_then(Value::as_str).unwrap_or("");
        match kind {
            "route" => {
                let Some(message_id) = action.get("message").and_then(Value::as_u64) else {
                    continue;
                };
                let Some(workstream) = action.get("workstream").and_then(Value::as_u64) else {
                    continue;
                };
                let owner_message = state
                    .message(message_id)
                    .is_some_and(|message| message.author == Author::Owner);
                if owner_message
                    && pending_ids.contains(&message_id)
                    && used_messages.insert(message_id)
                    && state.workstream(workstream).is_some()
                {
                    state.route_message_to_workstream(
                        message_id,
                        workstream,
                        work_tags(action),
                        strings(action, "files"),
                        finished,
                    )?;
                    applied.push(action.clone());
                }
            }
            "backlog" => {
                let Some(message_id) = action.get("message").and_then(Value::as_u64) else {
                    continue;
                };
                let owner_message = state
                    .message(message_id)
                    .is_some_and(|message| message.author == Author::Owner);
                if owner_message
                    && pending_ids.contains(&message_id)
                    && used_messages.insert(message_id)
                {
                    let item_id = state.add_to_backlog(
                        message_id,
                        action
                            .get("group")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        strings(action, "tags"),
                        strings(action, "files"),
                        action
                            .get("priority")
                            .and_then(Value::as_i64)
                            .unwrap_or(0)
                            .clamp(i32::MIN as i64, i32::MAX as i64) as i32,
                        finished,
                    )?;
                    if let Some(item) = state.item_mut(item_id) {
                        item.owner_companion = target.owner();
                    }
                    applied.push(action.clone());
                }
            }
            "spawn" => {
                let title = action
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .map(str::to_string)
                    .or_else(|| {
                        action
                            .get("message")
                            .and_then(Value::as_u64)
                            .and_then(|mid| state.message(mid))
                            .map(|m| m.body.lines().next().unwrap_or("").trim().to_string())
                            .filter(|t| !t.is_empty())
                    });
                if let Some(title) = title {
                    let goal = action
                        .get("goal")
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|g| !g.is_empty())
                        .map(str::to_string)
                        .unwrap_or_else(|| title.clone());
                    // ^ The Front may name a favorite for this work (`model`, from the list
                    // its prompt gives); else the project's or the owner's worker model, else
                    // an epic's own. The planner need not do the work.
                    let favorites = owner_favorites();
                    let named = action
                        .get("model")
                        .and_then(Value::as_str)
                        .and_then(|name| favorites.iter().find(|(n, _)| n == name))
                        .map(|(_, agent)| agent.clone());
                    let ws_agent = named.unwrap_or_else(|| match target {
                        LeadTarget::Companion(id) if state.settings.worker_agent.is_none()
                            && wsx_core::workstream::roles::of(wsx_core::workstream::roles::Job::Worker).is_none() =>
                        {
                            state
                                .companion(id)
                                .map(|c| c.agent.clone())
                                .unwrap_or_else(|| state.settings.default_agent.clone())
                        }
                        _ => wsx_core::workstream::roles::worker_for(&state),
                    });
                    let created = state.spawn_workstream(
                        target.owner(),
                        title,
                        goal,
                        ws_agent,
                        wsx_core::workstream::Privacy::Public,
                        strings(action, "tags"),
                        strings(action, "files"),
                        finished,
                    );
                    if let Some(message_id) = action.get("message").and_then(Value::as_u64) {
                        let owner_message = state
                            .message(message_id)
                            .is_some_and(|message| message.author == Author::Owner);
                        if owner_message
                            && pending_ids.contains(&message_id)
                            && used_messages.insert(message_id)
                        {
                            let _ = state.route_message_to_workstream(
                                message_id,
                                created,
                                work_tags(action),
                                strings(action, "files"),
                                finished,
                            );
                        }
                    }
                    applied.push(action.clone());
                }
            }
            "message" => {
                let Some(workstream) = action.get("workstream").and_then(Value::as_u64) else {
                    continue;
                };
                let body = action.get("body").and_then(Value::as_str).unwrap_or("");
                if !body.trim().is_empty() && state.workstream(workstream).is_some() {
                    let label = match target {
                        LeadTarget::Front => "Lead".to_string(),
                        LeadTarget::Companion(id) => state
                            .companion(id)
                            .map(|c| c.title.clone())
                            .unwrap_or_else(|| "Companion".into()),
                    };
                    state.send_peer_message(
                        target.conversation(),
                        Conversation::Workstream(workstream),
                        &label,
                        body,
                        true,
                        strings(action, "tags"),
                        strings(action, "files"),
                        finished,
                    )?;
                    applied.push(action.clone());
                }
            }
            "answer" => {}
            _ => {}
        }
    }
    for id in &pending_ids {
        if let Some(message) = state.messages.iter_mut().find(|m| m.id == *id) {
            message.state = MessageState::Answered;
        }
    }
    let reply_id = state.alloc_id();
    let (reply_to, thread) = if pending_ids.len() == 1 {
        state
            .message(pending_ids[0])
            .map(|message| (Some(message.id), message.thread))
            .unwrap_or((None, None))
    } else {
        (None, None)
    };
    state.messages.push(Message {
        id: reply_id,
        conversation: target.conversation(),
        author: Author::Lead,
        body: answer.clone(),
        created_ms: finished,
        thread,
        reply_to,
        kind: MessageKind::Chat,
        state: MessageState::Answered,
        attachments: vec![],
        by: Some(format!("{}/{}", agent.adapter, agent.model)),
        stand_in: false,
        from: None,
    });
    {
        let ctx = ctx_mut(&mut state, target);
        if ctx.generation == generation_at_start {
            ctx.session_id = outcome.session_id.clone().or(ctx.session_id.take());
            ctx.tokens = outcome.usage.context_tokens.max(outcome.context_tokens);
            ctx.session_cost_micro_usd = outcome.usage.session_cost_micro_usd;
            if fresh && ctx.session_id.is_none() {
                ctx.session_id = old_session.clone();
            }
        }
        // ^ A model switch during the turn bumped the generation and cleared the session in
        // the reloaded state; resurrecting the old session would undo the switch.
        ctx.turns = ctx.turns.saturating_add(1);
        ctx.last_active_ms = finished;
        ctx.wait = wait;
    }
    store.save(&mut state, finished)?;
    if json {
        crate::runtime_util::print_json(&json!({
            "processed": pending_ids.len(),
            "answer": answer,
            "actions": applied,
            "reply": reply_id,
            "session": outcome.session_id,
            "context_tokens": outcome.context_tokens,
            "usage": outcome.usage,
        }))?;
    } else {
        println!("{answer}");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checkpoint_digest_parses_from_a_noisy_reply() {
        assert_eq!(
            parse_digest("Here: {\"digest\":\"decided X; open Y\"} done").as_deref(),
            Some("decided X; open Y")
        );
        assert_eq!(parse_digest("no json"), None);
        assert_eq!(parse_digest("{\"other\":1}"), None);
    }

    #[test]
    fn lead_prompt_includes_recent_front_history_and_only_waits_on_new_messages() {
        let mut state = ProjectState::new("p", "Project");
        let first = state.owner_message_front("remember the billing race", None, None, 1);
        let reply_id = state.alloc_id();
        state.messages.push(Message {
            id: reply_id,
            conversation: Conversation::Front,
            author: Author::Lead,
            body: "I will keep the billing race in mind.".into(),
            created_ms: 2,
            thread: None,
            reply_to: Some(first),
            kind: MessageKind::Chat,
            state: MessageState::Answered,
            attachments: vec![],
            by: None,
            stand_in: false,
            from: None,
        });
        let next = state.owner_message_front("what did I say?", None, None, 3);
        let waiting = vec![state.message(next).expect("pending message").clone()];
        let rendered = prompt(
            &state,
            &waiting,
            true,
            LeadTarget::Front,
            &state.settings.default_agent.clone(),
        );
        assert!(rendered.contains("Messages waiting for you"));
        assert!(rendered.contains("what did I say?"));
        assert!(rendered.contains("Earlier conversation in this thread"));
        assert!(rendered.contains("remember the billing race"));
        assert!(rendered.contains("I will keep the billing race in mind."));
        assert!(rendered.contains("(reply to #1)"));
    }
}
