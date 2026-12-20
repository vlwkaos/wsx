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
use wsx_core::task::policy::{Policy, Role, Trust};
use wsx_core::workstream::migrate::now_ms;
use wsx_core::workstream::{
    Author, Conversation, Message, MessageKind, MessageState, ProjectState, Store,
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
     Do not plan the implementation yourself; the worker plans inside its workstream. \
     Always return one JSON object with an answer string and an actions array."
        .into()
}

fn prompt(state: &ProjectState, pending: &[&Message]) -> String {
    let mut out = String::new();
    out.push_str("Owner messages waiting for you (use their ids in actions):\n");
    for message in pending {
        out.push_str(&format!("- message {}: {}\n", message.id, message.body));
    }
    out.push_str("Workstreams:\n");
    for ws in &state.workstreams {
        out.push_str(&format!(
            "- workstream {} [{}] state {:?} tags {:?} files {:?}: {}\n  goal: {}\n",
            ws.id, ws.title, ws.state, ws.tags, ws.files, ws.title, ws.goal
        ));
        for batch in ws.batches.iter().filter(|batch| !batch.done).take(1) {
            out.push_str(&format!("  running batch {}: {}\n", batch.id, batch.prompt));
        }
    }
    let waiting: Vec<_> = state
        .items
        .iter()
        .filter(|item| !matches!(item.placement, wsx_core::workstream::ItemPlacement::Done))
        .collect();
    out.push_str("Queue/backlog items:\n");
    for item in waiting {
        out.push_str(&format!(
            "- item {} [{}] placement {:?} target {:?}: {}\n",
            item.id, item.title, item.placement, item.target, item.title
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

pub(crate) fn lead_turn(
    store: &Store,
    project_id: &str,
    project_name: &str,
    project_path: &Path,
    json: bool,
) -> Result<()> {
    let now = now_ms();
    let mut state = store.load(project_id)?.with_context(|| {
        format!("no workstream state for {project_name}; run the cutover first")
    })?;
    let pending_ids: Vec<u64> = state
        .messages
        .iter()
        .filter(|message| {
            message.conversation == Conversation::Front
                && message.author == Author::Owner
                && message.state == MessageState::Queued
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
    let pending: Vec<&Message> = pending_ids
        .iter()
        .filter_map(|id| state.message(*id))
        .collect();
    let prompt = prompt(&state, &pending);
    let agent = state.settings.default_agent.clone();
    let lead_folder = store.store_root().join("lead");
    fs::create_dir_all(&lead_folder)?;
    let _ = fs::set_permissions(&lead_folder, fs::Permissions::from_mode(0o700));
    let trusted = state.settings.lead.trusted && state.settings.lead.direct_write;
    let policy = Policy::of(
        if trusted {
            Trust::Trusted
        } else {
            Trust::Untrusted
        },
        Role::Lead,
        None,
    );
    let boundary = Boundary::manager(project_path, &lead_folder, policy)?
        .adapter(&agent.adapter, None)
        .reach(&agent.adapter, &agent.model, &[])
        .skills(None);
    let schema = (agent.adapter == "claude").then(schema);
    let turn = adapter_turn(
        &agent.adapter,
        &agent.model,
        &agent.effort,
        project_path,
        boundary,
        None,
        &prompt,
        schema,
        &instructions(),
        json,
    )?;
    if turn.is_error {
        anyhow::bail!("the lead agent failed: {}", turn.text);
    }
    let (answer, actions) = parse_plan(&turn);
    let answer = if answer.trim().is_empty() {
        "Handled.".to_string()
    } else {
        answer
    };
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
                if pending_ids.contains(&message_id)
                    && used_messages.insert(message_id)
                    && state.workstream(workstream).is_some()
                {
                    state.route_message_to_workstream(
                        message_id,
                        workstream,
                        strings(action, "tags"),
                        strings(action, "files"),
                        now,
                    )?;
                    applied.push(action.clone());
                }
            }
            "backlog" => {
                let Some(message_id) = action.get("message").and_then(Value::as_u64) else {
                    continue;
                };
                if pending_ids.contains(&message_id) && used_messages.insert(message_id) {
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
                        now,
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
                        now,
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
        created_ms: now,
        thread,
        reply_to,
        kind: MessageKind::Chat,
        state: MessageState::Answered,
        attachments: vec![],
    });
    store.save(&mut state, now)?;
    if json {
        crate::runtime_util::print_json(&json!({
            "processed": pending_ids.len(),
            "answer": answer,
            "actions": applied,
            "reply": reply_id,
            "session": turn.session_id,
            "context_tokens": turn.context_tokens,
        }))?;
    } else {
        println!("{answer}");
    }
    Ok(())
}
