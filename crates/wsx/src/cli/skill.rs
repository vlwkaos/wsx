//! `wsx skill`: a project's own skills over `wsx_core::skill`. ref: docs/skills.md

use super::memory::{project_of_folder, projects};
use super::*;
use std::io::Read;
use wsx_core::memory::Error;
use wsx_core::skill::{Draft, Revision, Skill, SkillStore, Usage};

type SkillResult<T> = std::result::Result<T, Error>;

/// Run one command; a failure prints `wsx: <message>` and exits with the code of the memory
/// contract (1 not found, 2 refused, 3 store).
pub(super) fn cmd_skill(command: SkillCmd, scope: Option<String>, json: bool) -> Result<()> {
    if let Err(error) = run_skill(command, scope.as_deref(), json) {
        eprintln!("wsx: {error}");
        std::process::exit(error.code());
    }
    Ok(())
}

#[derive(serde::Serialize)]
struct Row<'a> {
    #[serde(flatten)]
    skill: &'a Skill,
    usage: Usage,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<String>,
}

fn print(value: &impl serde::Serialize) -> SkillResult<()> {
    let line = serde_json::to_string(value).map_err(|e| Error::Store(e.to_string()))?;
    println!("{line}");
    Ok(())
}

fn open(scope: Option<&str>) -> SkillResult<(SkillStore, usize)> {
    let all = projects()?;
    let (id, name, path) = match scope {
        Some(scope) => all
            .iter()
            .find(|(id, ..)| id == scope)
            .ok_or_else(|| Error::Usage(format!("{scope}: no registered project")))?,
        None => project_of_folder(&all, &std::env::current_dir()?)?,
    };
    let settings = load_config()
        .map_err(|e| Error::Store(format!("cannot read the config: {e:#}")))?
        .skills;
    let cap = settings.body_bytes;
    let store = SkillStore::open(
        id,
        name,
        path,
        settings,
        crate::project::owner_skill_names(),
    )?;
    Ok((store, cap))
}

/// The body: a file, or stdin for `-`; one byte over the setting is read so the check refuses it.
fn read_body(source: &str, cap: usize) -> SkillResult<String> {
    let limit = if cap == 0 { 1 << 20 } else { cap as u64 + 1 };
    let mut text = String::new();
    let read = if source == "-" {
        std::io::stdin().take(limit).read_to_string(&mut text)
    } else {
        std::fs::File::open(source).and_then(|file| file.take(limit).read_to_string(&mut text))
    };
    read.map_err(|e| Error::Usage(format!("cannot read the body from {source}: {e}")))?;
    Ok(text)
}

fn say(verb: &str, skill: &Skill, json: bool) -> SkillResult<()> {
    if json {
        return print(skill);
    }
    println!(
        "{verb} {} v{} [{}]",
        skill.name,
        skill.version,
        skill.state.as_str()
    );
    Ok(())
}

fn run_skill(command: SkillCmd, scope: Option<&str>, json: bool) -> SkillResult<()> {
    let (store, cap) = open(scope)?;
    match command {
        SkillCmd::List { state } => {
            let usage = store.usage()?;
            let skills = store.list(state)?;
            let rows: Vec<Row> = skills
                .iter()
                .map(|skill| Row {
                    skill,
                    usage: usage.get(&skill.name).cloned().unwrap_or_default(),
                    text: None,
                })
                .collect();
            if json {
                return print(&rows);
            }
            for row in rows {
                println!(
                    "{} [{}] v{} picks {} reads {} failed {}: {}",
                    row.skill.name,
                    row.skill.state.as_str(),
                    row.skill.version,
                    row.usage.picks,
                    row.usage.reads,
                    row.usage.failed,
                    row.skill.description
                );
            }
        }
        SkillCmd::Get { name, version } => {
            let skill = store.get(&name)?;
            let text = store.text(&name, version.unwrap_or(skill.version))?;
            if json {
                let usage = store.usage()?.remove(&name).unwrap_or_default();
                return print(&Row {
                    skill: &skill,
                    usage,
                    text: Some(text),
                });
            }
            print!("{text}");
        }
        SkillCmd::History { name } => {
            for skill in store.history(&name)? {
                println!(
                    "v{} [{}] {}: {}",
                    skill.version,
                    skill.state.as_str(),
                    skill.updated,
                    skill.reason
                );
            }
        }
        SkillCmd::Evidence => {
            let found = store.evidence();
            if json {
                return print(&found);
            }
            for candidate in found {
                println!(
                    "{}: {}",
                    candidate.sources.join(" "),
                    candidate.steps.join(" > ")
                );
            }
        }
        SkillCmd::Check { body_file } => {
            let body = read_body(&body_file, cap)?;
            store.check_content("check", "dry run", &body, &[], "dry run")?;
            println!("clean");
        }
        SkillCmd::Propose {
            name,
            description,
            body_file,
            memory,
            sources,
            reason,
        } => {
            let body = read_body(&body_file, cap)?;
            let skill = store.propose(Draft {
                name,
                description,
                body,
                memory,
                sources,
                reason,
            })?;
            say("proposed", &skill, json)?;
        }
        SkillCmd::Revise {
            name,
            body_file,
            description,
            memory,
            sources,
            reason,
        } => {
            let body = read_body(&body_file, cap)?;
            let skill = store.revise(
                &name,
                Revision {
                    description,
                    body,
                    memory,
                    sources,
                    reason,
                },
            )?;
            say("revised", &skill, json)?;
        }
        SkillCmd::Activate { name, by } => say("activated", &store.activate(&name, &by)?, json)?,
        SkillCmd::Retire {
            name,
            reason,
            replaced_by,
        } => say(
            "retired",
            &store.retire(&name, &reason, replaced_by.as_deref())?,
            json,
        )?,
        SkillCmd::Restore { name, reason } => {
            say("restored", &store.restore(&name, &reason)?, json)?
        }
        SkillCmd::Sweep => {
            let swept = store.sweep(wsx_core::workspace::now_unix_ms())?;
            if json {
                return print(&swept);
            }
            println!(
                "stale {}, retired {}, refused {}",
                swept.stale.len(),
                swept.retired.len(),
                swept.refused.len()
            );
            for (name, why) in &swept.refused {
                println!("refused {name}: {why}");
            }
        }
    }
    Ok(())
}
