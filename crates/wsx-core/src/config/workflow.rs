//! `tasks.workflow.steps` as a file: which file a workflow comes from, and the one change of
//! it, a step's prompt replaced in place so the file's comments and other keys stay.
//! ref: docs/tasks.md "Workflow"

use super::project::{owner_config_path, parse_yaml, read_bounded, MAX_CONFIG_BYTES};
use crate::fs_util::{write_atomic, AtomicWrite};
use crate::model::workspace::WorkflowStep;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use yaml_serde::Value;

/// The longest prompt a step takes.
pub const MAX_PROMPT_BYTES: usize = super::project::MAX_DEFAULT_COMMAND_BYTES;

/// The steps the project at `repo` runs and the file that names them: its own, else the
/// owner's; with no `repo`, the owner's.
pub fn workflow_steps(repo: Option<&Path>) -> Result<(PathBuf, Vec<WorkflowStep>), String> {
    if let Some(repo) = repo {
        let file = project_file(repo);
        let steps = steps_of(&file)?;
        if !steps.is_empty() {
            return Ok((file, steps));
        }
    }
    let file = owner_config_path().ok_or("no home folder for the owner config")?;
    let steps = steps_of(&file)?;
    Ok((file, steps))
}

/// Replace the prompt of step `name` in the project's file, or with no `repo` the owner's.
/// Returns the file. Nothing is written unless the new file differs by that prompt alone.
pub fn set_workflow_prompt(
    repo: Option<&Path>,
    name: &str,
    prompt: &str,
) -> Result<PathBuf, String> {
    let file = match repo {
        Some(repo) => project_file(repo),
        None => owner_config_path().ok_or("no home folder for the owner config")?,
    };
    // ^ The owner may keep their file elsewhere and link it; a repository's link would let it
    // choose which file the host writes.
    let linked = fs::symlink_metadata(&file).is_ok_and(|entry| entry.file_type().is_symlink());
    if linked && repo.is_some() {
        return Err(format!("{} is a link; nothing was written", file.display()));
    }
    let steps = steps_of(&file)?;
    let Some(index) = steps.iter().position(|step| step.name == name) else {
        let names: Vec<&str> = steps.iter().map(|step| step.name.as_str()).collect();
        return Err(match names.is_empty() {
            true if repo.is_some() => format!(
                "{} has no steps of its own: the project runs the owner's (--global changes them); nothing was written",
                file.display()
            ),
            true => format!("{} has no steps; nothing was written", file.display()),
            false => format!(
                "{} has no step {name:?} (steps: {}); nothing was written",
                file.display(),
                names.join(", ")
            ),
        });
    };
    let target = fs::canonicalize(&file).map_err(|error| error.to_string())?;
    let text = read_bounded(&target)?;
    let changed = with_prompt(&text, index, prompt.trim()).ok_or_else(|| {
        format!(
            "cannot change step {name:?} of {} in place: write the step in block style, `- name:` and `prompt:` on their own lines; nothing was written",
            file.display()
        )
    })?;
    // ^ The same reading every task start makes: a prompt it refuses is never stored.
    parse_yaml(&file, &changed)?;
    if changed.len() as u64 > MAX_CONFIG_BYTES {
        return Err(format!(
            "{} would pass {MAX_CONFIG_BYTES} bytes; nothing was written",
            file.display()
        ));
    }
    let mode = fs::metadata(&target)
        .map_err(|error| error.to_string())?
        .permissions()
        .mode();
    write_atomic(
        &target,
        changed.as_bytes(),
        AtomicWrite::replace().mode(mode & 0o7777).durable(true),
    )
    .map_err(|error| format!("cannot write {}: {error}", file.display()))?;
    Ok(file)
}

fn project_file(repo: &Path) -> PathBuf {
    repo.join(super::project::PROJECT_CONFIG_FILE)
}

fn steps_of(file: &Path) -> Result<Vec<WorkflowStep>, String> {
    if !file.exists() {
        return Ok(Vec::new());
    }
    let text =
        read_bounded(file).map_err(|error| format!("cannot read {}: {error}", file.display()))?;
    parse_yaml(file, &text)
        .map(|config| config.tasks.workflow.steps)
        .map_err(|error| format!("cannot parse {}: {error}", file.display()))
}

/// `text` with the prompt of its `index`th step set to `prompt`, written as one quoted line;
/// every other line stays as it is. None when the step is not laid out in block style.
fn with_prompt(text: &str, index: usize, prompt: &str) -> Option<String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let indent = |line: &str| line.len() - line.trim_start_matches(' ').len();
    let says = |line: &str| {
        let line = line.trim();
        !line.is_empty() && !line.starts_with('#')
    };
    // ^ `tasks:` at the margin, then each key among the lines indented under the one before.
    let mut at = 0;
    let mut column = None;
    for key in ["tasks:", "workflow:", "steps:"] {
        let under = column;
        let found = (at..lines.len())
            .filter(|&i| says(lines[i]))
            .take_while(|&i| under.is_none_or(|under| indent(lines[i]) > under))
            .find(|&i| {
                lines[i].trim_start().starts_with(key) && (under.is_some() || indent(lines[i]) == 0)
            })?;
        column = Some(indent(lines[found]));
        at = found + 1;
    }
    let dash = (at..lines.len()).find(|&i| says(lines[i]))?;
    let dash_column = indent(lines[dash]);
    let item = |line: &str| indent(line) == dash_column && line.trim_start().starts_with("- ");
    let start = (dash..lines.len())
        .filter(|&i| says(lines[i]))
        .take_while(|&i| indent(lines[i]) > dash_column || item(lines[i]))
        .filter(|&i| item(lines[i]))
        .nth(index)?;
    let key_column = dash_column + 1 + indent(&lines[start][dash_column + 1..]);
    let key = (start..lines.len())
        .take_while(|&i| i == start || !says(lines[i]) || indent(lines[i]) > dash_column)
        .find(|&i| {
            lines[i]
                .get(key_column..)
                .is_some_and(|rest| rest.starts_with("prompt:"))
        })?;
    let value_at = key_column + "prompt:".len();
    let value = lines[key][value_at..].trim_end();
    // ^ The value's further lines are indented past its key; a `#` among them is text only
    // in a block scalar.
    let block = value.trim_start().starts_with(['|', '>']);
    let mut end = key + 1;
    for (i, line) in lines.iter().enumerate().skip(key + 1) {
        if line.trim().is_empty() {
            continue;
        }
        if indent(line) <= key_column || (!block && !says(line)) {
            break;
        }
        end = i + 1;
    }
    let parsed = |value: &str| yaml_serde::from_str::<String>(value).ok();
    let comment = value
        .match_indices(" #")
        .find(|&(i, _)| parsed(value).is_some() && parsed(&value[..i]) == parsed(value))
        .map_or("", |(i, _)| &value[value[..i].trim_end().len()..]);
    // ^ A JSON string is a YAML double-quoted scalar.
    let quoted = serde_json::to_string(prompt).ok()?;
    let changed = format!(
        "{}{} {quoted}{comment}\n{}",
        lines[..key].concat(),
        &lines[key][..value_at],
        lines[end..].concat()
    );
    // ^ The proof that the lines were read right: the document differs by this prompt alone.
    let mut expected: Value = yaml_serde::from_str(text).ok()?;
    *expected
        .get_mut("tasks")?
        .get_mut("workflow")?
        .get_mut("steps")?
        .get_mut(index)?
        .get_mut("prompt")? = Value::String(prompt.to_string());
    (yaml_serde::from_str::<Value>(&changed).ok()? == expected).then_some(changed)
}

#[cfg(test)]
mod tests {
    use super::with_prompt;

    const FILE: &str = "\
# the owner's file
tasks:
  boundary: { writable: [] }  # kept
  workflow:
    # the turns
    steps:
    - name: build
      prompt: Build it.  # short
    - name: review
      # why
      prompt: |
        Run owner:simplify,
        # not a comment

        then owner:backpressure.

    # after the review
    - name: memo
      prompt: \"Save #1 lessons.\"
  chats: {}
";

    #[test]
    fn a_prompt_changes_in_place_and_comments_and_other_keys_stay() {
        let review = with_prompt(FILE, 1, "Run owner:vet.\nThen \"check\".").expect("review");
        assert_eq!(
            review,
            FILE.replace(
                "      prompt: |\n        Run owner:simplify,\n        # not a comment\n\n        then owner:backpressure.\n",
                "      prompt: \"Run owner:vet.\\nThen \\\"check\\\".\"\n"
            )
        );
        let build = with_prompt(FILE, 0, "Make it.").expect("build");
        assert_eq!(
            build,
            FILE.replace(
                "prompt: Build it.  # short",
                "prompt: \"Make it.\"  # short"
            )
        );
        // ^ A `#` inside the value is not a comment to keep.
        let memo = with_prompt(FILE, 2, "Save.").expect("memo");
        assert!(
            memo.contains("      prompt: \"Save.\"\n  chats: {}\n"),
            "{memo}"
        );
    }

    #[test]
    fn a_step_in_flow_style_is_not_guessed_at() {
        let flow = "tasks:\n  workflow:\n    steps:\n      - {name: build, prompt: x}\n";
        assert_eq!(with_prompt(flow, 0, "y"), None);
    }
}
