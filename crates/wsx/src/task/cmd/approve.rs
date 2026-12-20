//! The owner's approvals: a request, `approve` and `deny` (docs/tasks.md "Approvals").

use crate::runtime_util::print_json;
use crate::task::actor;
use anyhow::{bail, Result};
use serde_json::json;
use std::path::Path;
use wsx_core::task::chat_host::{ApprovalAction, ApprovalLine};
use wsx_core::task::ledger::default_ref;
use wsx_core::task::owner::{self, action_name};
use wsx_core::task::{
    copy, now_unix_ms,
    store::{self},
    TaskRecord,
};

/// A request for `action`; `ask_owner` and `ask_covering` record it.
pub(crate) fn request_of(
    action: ApprovalAction,
    task: Option<&TaskRecord>,
    commit: Option<&str>,
    lease: Option<&str>,
) -> ApprovalLine {
    ApprovalLine::Request {
        id: String::new(),
        action,
        task: task.map(|record| record.id),
        revision: task.map(|record| record.revision),
        commit: commit.map(str::to_string),
        lease: lease.map(str::to_string),
        tasks: Vec::new(),
        commits: None,
        path: None,
        url: None,
        after: None,
        said: None,
        chat: actor().chat().map(str::to_string),
        run: None,
        unix_ms: now_unix_ms(),
    }
}

/// `request` as an action the owner approved that runs when task `after` lands (`--after`).
pub(crate) fn after_landing(mut request: ApprovalLine, after: Option<u32>) -> ApprovalLine {
    if let ApprovalLine::Request { after: wait, .. } = &mut request {
        *wait = after;
    }
    request
}

pub(crate) fn ask_covering(
    main: &Path,
    project_id: &str,
    request: ApprovalLine,
    owner_said: Option<u64>,
    json: bool,
) -> Result<bool> {
    let covered = covered_requests(main, project_id, &request)?;
    let (id, asked) = submit(project_id, request, owner_said, json)?;
    for old in covered {
        if let Err(error) = owner::drop_request(project_id, &old, &format!("replaced by {id}")) {
            eprintln!("cannot drop approval {old}: {error:#}");
        }
    }
    Ok(asked)
}

/// The ids of the waiting requests that `new` covers: the same
/// path for a project add; for a push, deploy or release, a commit that `new`'s commit
/// contains (no commit: the default branch tip). A push with a lease covers a push without one, not the other way round.
pub(crate) fn covered_requests(
    main: &Path,
    project_id: &str,
    new: &ApprovalLine,
) -> Result<Vec<String>> {
    let ApprovalLine::Request {
        action,
        commit,
        lease,
        path,
        run,
        ..
    } = new
    else {
        return Ok(Vec::new());
    };
    let lines = store::read_approvals(project_id)?;
    let default = default_ref(main);
    let resolve = |commit: &Option<String>| {
        copy::resolve_commit(main, commit.as_deref().unwrap_or(&default)).ok()
    };
    let newest = resolve(commit);
    Ok(wsx_core::task::chat_host::open_requests(&lines)
        .into_iter()
        .filter_map(|old| {
            let ApprovalLine::Request {
                id,
                action: old_action,
                commit: old_commit,
                lease: old_lease,
                path: old_path,
                run: old_run,
                ..
            } = old
            else {
                return None;
            };
            let covers = old_action == action
                && match action {
                    ApprovalAction::Push | ApprovalAction::Deploy | ApprovalAction::Release => {
                        (old_lease.is_none() || lease.is_some())
                            && matches!((resolve(old_commit), &newest), (Some(old), Some(new))
                                if copy::is_ancestor(main, &old, new).unwrap_or(false))
                    }
                    ApprovalAction::Project => path.is_some() && old_path == path,
                    // ^ The same command in the same folder, asked again.
                    ApprovalAction::Run => run.is_some() && old_run == run,
                    ApprovalAction::Land | ApprovalAction::Discard => false,
                };
            covers.then(|| id.clone())
        })
        .collect())
}

/// Record `request`, or, with `owner_said`, record it approved. Returns its id and whether the
/// owner was asked or it waits for its `after` task.
pub(crate) fn submit(
    project_id: &str,
    request: ApprovalLine,
    owner_said: Option<u64>,
    json: bool,
) -> Result<(String, bool)> {
    if let (
        Some(said),
        ApprovalLine::Request {
            after: Some(after), ..
        },
    ) = (owner_said, &request)
    {
        let after = *after;
        let id = owner::approve_after(project_id, request, said)?;
        let message = format!(
            "{id}: approved by owner message {said}; it runs when #{after} lands, and its result comes as an event"
        );
        if json {
            print_json(
                &json!({ "ok": true, "approval": id, "waiting_for": after, "message": message }),
            )?;
        } else {
            println!("{message}");
        }
        return Ok((id, true));
    }
    if let Some(said) = owner_said {
        let id = owner::approve_by_message(project_id, request, said)?;
        if !json {
            println!("{id}: approved by owner message {said}");
        }
        return Ok((id, false));
    }
    let ApprovalLine::Request {
        action,
        task,
        revision,
        path,
        ..
    } = &request
    else {
        bail!("only a request is asked");
    };
    let (action, target) = (
        *action,
        match (task, revision, path) {
            (Some(task), Some(revision), ..) => format!(" #{task} r{revision}"),
            (.., Some(path)) => format!(" {path}"),
            _ => String::new(),
        },
    );
    let line = store::append_approval(project_id, request)?;
    let id = line.id();
    let message = format!(
        "{}{target} needs the owner's approval; the owner was asked ({id}). Do not retry it",
        action_name(action)
    );
    if json {
        print_json(&json!({ "ok": true, "approval": id, "message": message }))?;
    } else {
        println!("{message}");
    }
    Ok((id.to_string(), true))
}
