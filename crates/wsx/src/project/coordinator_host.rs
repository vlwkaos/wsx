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
                        "kind": {"type": "string", "enum": ["route", "backlog", "message", "answer"]},
                        "message": {"type": "integer"},
                        "workstream": {"type": "integer"},
                        "group": {"type": "string"},
                        "body": {"type": "string"},
                        "tags": {"type": "array", "items": {"type": "string"}},
                        "files": {"type": "array", "items": {"type": "string"}}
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
     workstream. Prefer continuing an existing matching workstream over creating parallel work. \
     Do not plan the implementation yourself; the worker plans inside its workstream. Use the \
     earlier Front conversation as context, answer only the waiting messages, and keep decisions \
     consistent with what was already said. Always return one JSON object with an answer string and \
     an actions array."
        .into()
}

const TRANSCRIPT_BUDGET_CHARS: usize = 24_000;
const TRANSCRIPT_MESSAGE_CHARS: usize = 4_000;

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
fn front_transcript(state: &ProjectState, pending: &[u64]) -> String {
    let mut rows: Vec<&Message> = state
        .messages
        .iter()
        .filter(|message| {
            message.conversation == Conversation::Front && !pending.contains(&message.id)
        })
        .collect();
    rows.sort_by_key(|message| (message.created_ms, message.id));
    let mut kept = Vec::new();
    let mut used = 0usize;
    for message in rows.iter().rev() {
        let body = clip_chars(message.body.trim(), TRANSCRIPT_MESSAGE_CHARS);
        let mut line = format!(
            "- message {} — {}: {}",
            message.id,
            transcript_author(&message.author),
            body
        );
        if let Some(reply) = message.reply_to {
            line.push_str(&format!(" (reply to #{reply})"));
        }
        if used + line.len() + 1 > TRANSCRIPT_BUDGET_CHARS {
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
        out.push_str(&format!("({omitted} older Front message(s) omitted)\n"));
    }
    for line in kept {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

fn prompt(state: &ProjectState, pending: &[Message], fresh: bool) -> String {
    let mut out = String::new();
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
    }
    let pending_ids: Vec<u64> = pending.iter().map(|message| message.id).collect();
    if fresh {
        let history = front_transcript(state, &pending_ids);
        if !history.is_empty() {
            out.push_str(
                "Earlier Front conversation (for context; this starts a fresh conversation):\n",
            );
            out.push_str(&history);
        }
    }
    out.push_str("Workstreams:\n");
    let mut workstreams: Vec<_> = state.workstreams.iter().collect();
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
        .filter(|item| !matches!(item.placement, wsx_core::workstream::ItemPlacement::Done))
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
    out.push_str(
        "Return JSON only: {\"answer\":\"...\",\"actions\":[{\"kind\":\"route\",\"message\":<id>,\"workstream\":<id>}]}. \
         Action kinds: route (workstream id), backlog (optional group), message (workstream id, body), answer.\n",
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
) -> Result<()> {
    let now = now_ms();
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
        conversation: Conversation::Front,
        author: Author::Lead,
        body: format!("I couldn't answer: {detail}"),
        created_ms: now,
        thread,
        reply_to,
        kind: MessageKind::Chat,
        state: MessageState::Answered,
        attachments: vec![],
    });
    store.save(&mut state, now)?;
    Ok(())
}

pub(crate) fn lead_turn(
    store: &Store,
    project_id: &str,
    project_name: &str,
    project_path: &Path,
    json: bool,
) -> Result<()> {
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
    let mut state = store.load(project_id)?.with_context(|| {
        format!("no workstream state for {project_name}; run the cutover first")
    })?;
    let pending_ids: Vec<u64> = state
        .messages
        .iter()
        .filter(|message| {
            message.conversation == Conversation::Front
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
    if let Some(wait) = state
        .front_context
        .wait
        .clone()
        .filter(|wait| wait.until_ms > now)
    {
        print_lead_waiting(json, &wait)?;
        return Ok(());
    }
    let pending: Vec<Message> = pending_ids
        .iter()
        .filter_map(|id| state.message(*id).cloned())
        .collect();
    let agent = state.settings.default_agent.clone();
    if let Some(wait) = super::turn_support::preflight_wait(&agent.adapter, &agent.model, now) {
        state.front_context.wait = Some(wait.clone());
        for id in &pending_ids {
            if let Some(message) = state.messages.iter_mut().find(|message| message.id == *id) {
                message.state = MessageState::Queued;
            }
        }
        store.save(&mut state, now)?;
        print_lead_waiting(json, &wait)?;
        return Ok(());
    }
    let decision = provider::context_decision(
        provider::for_model(&agent.adapter, &agent.model),
        state.front_context.tokens,
        now.saturating_sub(state.front_context.last_active_ms),
        state.settings.context_limits,
    );
    if state.front_context.session_id.is_some() && decision.action == ContextAction::Renew {
        state.front_context.session_id = None;
        state.front_context.tokens = 0;
        state.front_context.session_cost_micro_usd = 0;
        state.front_context.generation = state.front_context.generation.saturating_add(1);
    }
    state.front_context.wait = None;
    let fresh = state.front_context.session_id.is_none();
    let old_session = state.front_context.session_id.clone();
    let mut prompt = prompt(&state, &pending, fresh);
    if fresh {
        if let Some(context) = super::turn_support::memory_context(
            project_id,
            project_name,
            project_path,
            &["**".to_string()],
            false,
        ) {
            prompt.push_str("\n\n");
            prompt.push_str(&context);
        }
    }
    let lead_folder = store.store_root().join("lead");
    fs::create_dir_all(&lead_folder)?;
    let _ = fs::set_permissions(&lead_folder, fs::Permissions::from_mode(0o700));
    let skills_note =
        super::turn_support::prepare_skills(project_id, project_name, project_path, &lead_folder)
            .unwrap_or_default();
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
    let boundary = Boundary::manager(project_path, &lead_folder, policy)?
        .adapter(&agent.adapter, None)
        .reach(&agent.adapter, &agent.model, &[])
        .skills(Some(&lead_folder));
    let schema = (agent.adapter == "claude").then(schema);
    // Mark the pending messages as being handled before starting the long agent turn, so the
    // page shows working and a concurrent poll cannot queue them again. Reload after the turn
    // before applying its result so user actions, new messages and model switches are kept.
    for id in &pending_ids {
        if let Some(message) = state.messages.iter_mut().find(|message| message.id == *id) {
            message.state = MessageState::Delivered;
        }
    }
    store.save(&mut state, now)?;
    let outcome = match adapter_turn(
        &agent.adapter,
        &agent.model,
        &agent.effort,
        project_path,
        boundary,
        old_session.as_deref(),
        state.front_context.session_cost_micro_usd,
        &prompt,
        schema,
        &format!("{}{}", instructions(), skills_note),
        json,
    ) {
        Ok(outcome) => outcome,
        Err(error) => {
            let detail = format!("{error:#}");
            record_lead_error(store, project_id, &pending_ids, &detail)?;
            return Err(error);
        }
    };
    let finished = now_ms();
    let wait = super::turn_support::turn_wait(&agent.adapter, &agent.model, &outcome, finished)
        .or_else(|| {
            super::turn_support::spend_wait(&agent.adapter, &agent.model, &outcome.usage, finished)
        });
    if outcome.is_error {
        if let Some(wait) = wait {
            let mut latest = store.load(project_id)?.with_context(|| {
                format!("no workstream state for {project_name}; run the cutover first")
            })?;
            for id in &pending_ids {
                if let Some(message) = latest.messages.iter_mut().find(|message| message.id == *id)
                {
                    message.state = MessageState::Queued;
                }
            }
            latest.front_context.wait = Some(wait.clone());
            latest.front_context.last_active_ms = finished;
            store.save(&mut latest, finished)?;
            print_lead_waiting(json, &wait)?;
            return Ok(());
        }
        let detail = format!("the lead agent failed: {}", outcome.text);
        record_lead_error(store, project_id, &pending_ids, &detail)?;
        anyhow::bail!("{detail}");
    }
    let (answer, actions) = parse_plan(&outcome);
    let answer = if answer.trim().is_empty() {
        "Handled.".to_string()
    } else {
        answer
    };
    let mut state = store
        .load(project_id)?
        .context("workstream state disappeared")?;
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
                        strings(action, "tags"),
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
                    state.add_to_backlog(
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
                    applied.push(action.clone());
                }
            }
            "message" => {
                let Some(workstream) = action.get("workstream").and_then(Value::as_u64) else {
                    continue;
                };
                let body = action.get("body").and_then(Value::as_str).unwrap_or("");
                if !body.trim().is_empty() && state.workstream(workstream).is_some() {
                    state.send_peer_message(
                        Conversation::Front,
                        Conversation::Workstream(workstream),
                        "Lead",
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
        conversation: Conversation::Front,
        author: Author::Lead,
        body: answer.clone(),
        created_ms: finished,
        thread,
        reply_to,
        kind: MessageKind::Chat,
        state: MessageState::Answered,
        attachments: vec![],
    });
    state.front_context.session_id = outcome
        .session_id
        .clone()
        .or(state.front_context.session_id.take());
    state.front_context.tokens = outcome.usage.context_tokens.max(outcome.context_tokens);
    state.front_context.session_cost_micro_usd = outcome.usage.session_cost_micro_usd;
    state.front_context.turns = state.front_context.turns.saturating_add(1);
    state.front_context.last_active_ms = finished;
    state.front_context.wait = wait;
    if fresh && state.front_context.session_id.is_none() {
        state.front_context.session_id = old_session;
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
        });
        let next = state.owner_message_front("what did I say?", None, None, 3);
        let waiting = vec![state.message(next).expect("pending message").clone()];
        let rendered = prompt(&state, &waiting, true);
        assert!(rendered.contains("Messages waiting for you"));
        assert!(rendered.contains("what did I say?"));
        assert!(rendered.contains("Earlier Front conversation"));
        assert!(rendered.contains("remember the billing race"));
        assert!(rendered.contains("I will keep the billing race in mind."));
        assert!(rendered.contains("(reply to #1)"));
    }
}
