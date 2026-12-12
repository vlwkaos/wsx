//! `tasks.ownerReminder` of the owner config as one number of hours, for Settings: 0 is off, N
//! reminds after N hours and again every N. The one change of the file is made in place, so its
//! comments and other keys stay (the way `workflow` changes a step's prompt).
//! ref: docs/tasks.md "Chat host" (Owner reminders)

use super::project::{owner_config_path, parse_yaml, read_bounded, read_tasks, MAX_CONFIG_BYTES};
use crate::fs_util::{write_atomic, AtomicWrite};
use crate::model::workspace::OwnerReminderConfig;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

fn owner_file() -> Result<PathBuf, String> {
    owner_config_path().ok_or_else(|| "no home folder for the owner config".to_string())
}

/// The owner's reminder: hours until the first one and between the rest, 0 when off.
pub fn owner_reminder_hours() -> Result<u64, String> {
    hours_in(&owner_file()?)
}

/// Set the owner's reminder (0: off). Returns the file written.
pub fn set_owner_reminder(hours: u64) -> Result<PathBuf, String> {
    let file = owner_file()?;
    set_in(&file, hours)?;
    Ok(file)
}

fn hours_in(file: &Path) -> Result<u64, String> {
    let set = read_tasks(file)?.owner_reminder;
    Ok(if set.enabled { set.first_hours } else { 0 })
}

fn set_in(file: &Path, hours: u64) -> Result<(), String> {
    let max = OwnerReminderConfig::MAX_HOURS;
    if hours > max {
        return Err(format!("the reminder must be 0 (off) or 1..={max} hours"));
    }
    let text = if file.exists() {
        read_bounded(file).map_err(|error| format!("cannot read {}: {error}", file.display()))?
    } else {
        String::new()
    };
    let value = match hours {
        0 => "{ enabled: false }".to_string(),
        n => format!("{{ enabled: true, firstHours: {n}, everyHours: {n} }}"),
    };
    let changed = with_reminder(&text, &value).ok_or_else(|| {
        format!(
            "cannot change tasks.ownerReminder of {} in place: write `tasks:` in block style; nothing was written",
            file.display()
        )
    })?;
    // ^ The same reading every task start makes: a file it would refuse is never written.
    parse_yaml(file, &changed)?;
    if changed.len() as u64 > MAX_CONFIG_BYTES {
        return Err(format!(
            "{} would pass {MAX_CONFIG_BYTES} bytes; nothing was written",
            file.display()
        ));
    }
    // ^ The owner may keep their file elsewhere and link it: the link's target is changed.
    let target = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    // ^ A file that exists keeps its mode; a new one is the owner's alone.
    let mode = fs::metadata(&target).map_or(0o600, |meta| meta.permissions().mode() & 0o7777);
    write_atomic(
        &target,
        changed.as_bytes(),
        AtomicWrite::replace().mode(mode).durable(true),
    )
    .map_err(|error| format!("cannot write {}: {error}", file.display()))
}

/// `text` with `tasks.ownerReminder` set to `value`: the key's line replaced (and its block-style
/// lines dropped), else added under `tasks:`, else a `tasks:` block added. None when `tasks:` has
/// a value of its own on its line.
fn with_reminder(text: &str, value: &str) -> Option<String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let indent = |line: &str| line.len() - line.trim_start_matches(' ').len();
    let says = |line: &str| !line.trim().is_empty() && !line.trim_start().starts_with('#');
    let Some(tasks) = lines
        .iter()
        .position(|line| says(line) && indent(line) == 0 && line.starts_with("tasks:"))
    else {
        let gap = if text.is_empty() || text.ends_with('\n') {
            ""
        } else {
            "\n"
        };
        return Some(format!("{text}{gap}tasks:\n  ownerReminder: {value}\n"));
    };
    let rest = lines[tasks]["tasks:".len()..].trim();
    if !rest.is_empty() && !rest.starts_with('#') {
        return None;
    }
    let end = (tasks + 1..lines.len())
        .find(|&i| says(lines[i]) && indent(lines[i]) == 0)
        .unwrap_or(lines.len());
    let child = (tasks + 1..end)
        .find(|&i| says(lines[i]))
        .map_or(2, |i| indent(lines[i]));
    let pad = " ".repeat(child);
    let new = format!("{pad}ownerReminder: {value}\n");
    let mut out: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
    match (tasks + 1..end).find(|&i| {
        says(lines[i])
            && indent(lines[i]) == child
            && lines[i].trim_start().starts_with("ownerReminder:")
    }) {
        Some(at) => {
            let mut stop = at + 1;
            while stop < end && (!says(lines[stop]) || indent(lines[stop]) > child) {
                stop += 1;
            }
            // ^ Comments after the block stay: only its own lines go.
            while stop > at + 1 && !says(lines[stop - 1]) {
                stop -= 1;
            }
            out.splice(at..stop, [new]);
        }
        None => {
            if !lines[tasks].ends_with('\n') {
                out[tasks].push('\n');
            }
            out.insert(tasks + 1, new);
        }
    }
    Some(out.concat())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("wsx-reminder-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir.join("wsx.config.yml")
    }

    #[test]
    fn the_number_round_trips_and_zero_turns_reminders_off() {
        let file = scratch("round");
        assert_eq!(hours_in(&file), Ok(4), "no file: the default");
        for hours in [12, 1, 720, 0, 6] {
            set_in(&file, hours).unwrap();
            assert_eq!(hours_in(&file), Ok(hours));
            let set = read_tasks(&file).unwrap().owner_reminder;
            assert_eq!(set.enabled, hours > 0);
            if hours > 0 {
                assert_eq!((set.first_hours, set.every_hours), (hours, hours));
            }
        }
        assert!(set_in(&file, 721).unwrap_err().contains("1..=720"));
        assert_eq!(hours_in(&file), Ok(6), "a refused number writes nothing");
    }

    #[test]
    fn the_edit_keeps_comments_and_other_keys() {
        let file = scratch("keep");
        let before = "# mine\ntasks:\n  # how long\n  ownerReminder:\n    firstHours: 9\n    everyHours: 9\n  workflow:\n    steps:\n      - name: a\n        prompt: b\nhooks:\n  postCreate: make\n";
        fs::write(&file, before).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
        set_in(&file, 3).unwrap();
        assert_eq!(
            fs::metadata(&file).unwrap().permissions().mode() & 0o777,
            0o640
        );
        let after = fs::read_to_string(&file).unwrap();
        assert_eq!(
            after,
            before.replace(
                "  ownerReminder:\n    firstHours: 9\n    everyHours: 9\n",
                "  ownerReminder: { enabled: true, firstHours: 3, everyHours: 3 }\n"
            )
        );
        fs::write(&file, "tasks:\n  checks: [a]\n").unwrap();
        set_in(&file, 0).unwrap();
        assert_eq!(
            fs::read_to_string(&file).unwrap(),
            "tasks:\n  ownerReminder: { enabled: false }\n  checks: [a]\n"
        );
        fs::write(&file, "tasks: {}\n").unwrap();
        assert!(set_in(&file, 2)
            .unwrap_err()
            .contains("nothing was written"));
        fs::write(&file, "hooks:\n  postCreate: make").unwrap();
        set_in(&file, 2).unwrap();
        assert_eq!(hours_in(&file), Ok(2));
    }
}
