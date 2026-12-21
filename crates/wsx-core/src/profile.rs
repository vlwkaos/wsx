//! A language's edit loop as data (docs/tasks.md "Profiles"): how a tree is recognised, the
//! cheap check a worker runs after an edit, and the test command for the parts it touched.
//! Nothing here knows a language: Rust's is `profiles.yml`, another is a project's
//! `tasks.profiles` entry.

use crate::git::{git_cmd, output_with_timeout_limit};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// One language's profile. Every field may be left out; a project's entry replaces the field
/// of the same name in the shipped one (`env` merges by variable).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Profile {
    /// Globs matched against the tree's tracked paths: `Cargo.toml` is the root's,
    /// `**/go.mod` any folder's. None or empty: the profile never applies.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detect: Option<Vec<String>>,
    /// Set for the worker's commands and the checks, under `tasks.env`.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// The check after each edit.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub quick: String,
    /// The tests of the touched parts; `{units}` is their `unit.arg`s.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub scoped: String,
    /// How a changed path names its part.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<Unit>,
    /// The folders its build leaves in the copy, from the root (`target`). The host removes them
    /// when the last check passed (docs/tasks.md "Build output").
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub output: Vec<String>,
}

/// A path belongs to the part of the nearest folder above it that holds `marker`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Unit {
    /// The file that marks a part's folder, such as `Cargo.toml`.
    pub marker: String,
    /// The key in `marker` that names the part (`name = "x"`, `name: x`, `module x`); none
    /// when `arg` needs only the folder.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// What the part adds to `{units}`: `{name}` is the key's value, `{dir}` the folder from
    /// the root (`.`, `./sub/dir`).
    pub arg: String,
}

impl Profile {
    /// `other`'s fields over this one's.
    pub(crate) fn patch(&mut self, other: Profile) {
        if other.detect.is_some() {
            self.detect = other.detect;
        }
        self.env.extend(other.env);
        if !other.quick.is_empty() {
            self.quick = other.quick;
        }
        if !other.scoped.is_empty() {
            self.scoped = other.scoped;
        }
        if other.unit.is_some() {
            self.unit = other.unit;
        }
        if !other.output.is_empty() {
            self.output = other.output;
        }
    }
}

/// The profiles wsx ships.
pub fn builtin() -> BTreeMap<String, Profile> {
    yaml_serde::from_str(include_str!("profiles.yml")).expect("profiles.yml is valid")
}

const GIT_TIMEOUT: Duration = Duration::from_secs(60);
const GIT_LIMIT: usize = 8 * 1024 * 1024;

fn paths(repo: &Path, args: &[&str]) -> Result<Vec<String>> {
    let output = output_with_timeout_limit(git_cmd(repo).args(args), GIT_TIMEOUT, GIT_LIMIT)
        .with_context(|| format!("cannot run git {}", args.join(" ")))?;
    if !output.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|path| !path.is_empty())
        .map(|path| String::from_utf8_lossy(path).into_owned())
        .collect())
}

fn super_fork_point(repo: &Path, default_branch: &str) -> Result<String> {
    let output = git_cmd(repo)
        .args(["merge-base", "HEAD", default_branch])
        .output()
        .with_context(|| format!("cannot run git merge-base for {default_branch}"))?;
    if !output.status.success() {
        bail!(
            "git merge-base failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// The profiles whose `detect` matches a tracked path of `repo`; none when git cannot list it.
fn detect<'a>(repo: &Path, profiles: &'a BTreeMap<String, Profile>) -> Vec<(&'a str, &'a Profile)> {
    let Ok(tree) = paths(repo, &["ls-files", "-z"]) else {
        return Vec::new();
    };
    profiles
        .iter()
        .filter(|(_, profile)| {
            profile.detect.iter().flatten().any(|glob| {
                glob::Pattern::new(glob).is_ok_and(|glob| tree.iter().any(|p| glob.matches(p)))
            })
        })
        .map(|(name, profile)| (name.as_str(), profile))
        .collect()
}

/// `tasks.env` over the env of every profile that applies to `repo`.
pub fn task_env(
    repo: &Path,
    profiles: &BTreeMap<String, Profile>,
    tasks_env: BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut env: BTreeMap<String, String> = detect(repo, profiles)
        .into_iter()
        .flat_map(|(_, profile)| profile.env.clone())
        .collect();
    env.extend(tasks_env);
    env
}

/// The build output folders of the profiles that apply to `repo`, as paths from its root. A name
/// that is absolute, holds `..`, is the root itself or lies below a link is left out: the host
/// removes what this names.
pub fn outputs(repo: &Path, profiles: &BTreeMap<String, Profile>) -> Vec<PathBuf> {
    let found: BTreeSet<PathBuf> = detect(repo, profiles)
        .into_iter()
        .flat_map(|(_, profile)| profile.output.iter())
        .map(PathBuf::from)
        .filter(|path| {
            path.components().next().is_some()
                && path
                    .components()
                    .all(|part| matches!(part, std::path::Component::Normal(_)))
                // ^ The worker controls the copy: a folder above the output that is a link would
                // lead the removal out of it.
                && path.ancestors().skip(1).all(|above| {
                    above.as_os_str().is_empty()
                        || !std::fs::symlink_metadata(repo.join(above))
                            .is_ok_and(|metadata| metadata.file_type().is_symlink())
                })
        })
        .collect();
    found.into_iter().collect()
}

/// The unified workstream worker's edit-loop note: the detected profiles' quick check to run
/// after each edit, and the host's full checks after its result. Unlike `note`, it never
/// refers to the retired `wsx task` broker commands.
pub fn edit_loop_note(repo: &Path, profiles: &BTreeMap<String, Profile>) -> String {
    let lines: Vec<String> = detect(repo, profiles)
        .into_iter()
        .map(|(name, profile)| {
            let quick = if profile.quick.is_empty() {
                String::new()
            } else {
                format!("after each edit run `{}`. ", profile.quick)
            };
            format!("Edit loop ({name}): {quick}")
        })
        .collect();
    match lines.is_empty() {
        true => String::new(),
        false => format!(
            "{}Leave the full build and all the checks to the host: it runs the project's configured checks once after your result. ",
            lines.concat()
        ),
    }
}

/// What a worker is told about the profiles that apply to its copy; empty when none does.
pub fn note(repo: &Path, profiles: &BTreeMap<String, Profile>) -> String {
    let lines: Vec<String> = detect(repo, profiles)
        .into_iter()
        .filter(|(_, profile)| !profile.quick.is_empty() || !profile.scoped.is_empty())
        .map(|(name, profile)| {
            let quick = match profile.quick.is_empty() {
                true => String::new(),
                false => format!("after each edit run `{}`. ", profile.quick),
            };
            let scoped = match profile.scoped.is_empty() {
                true => String::new(),
                false => "To test what you touched run `wsx task scoped` and then the command \
                          it prints. "
                    .into(),
            };
            format!("Edit loop ({name}): {quick}{scoped}")
        })
        .collect();
    match lines.is_empty() {
        true => String::new(),
        false => format!(
            "{}Leave the full build and all the checks to the host: it runs them once after \
             your result. ",
            lines.concat()
        ),
    }
}

/// The value of `key` in a marker file: `key = "x"`, `key: x` or `key x`; the first one.
fn read_key(text: &str, key: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let rest = line.trim().strip_prefix(key)?;
        if !rest.starts_with(|c: char| c.is_whitespace() || c == '=' || c == ':') {
            return None;
        }
        let rest = rest.trim_start();
        let value = rest.strip_prefix(['=', ':']).unwrap_or(rest).trim();
        let value = match value.strip_prefix(['"', '\'']) {
            Some(quoted) => quoted.split(['"', '\'']).next()?,
            None => value.split_whitespace().next()?,
        };
        (!value.is_empty()).then(|| value.to_string())
    })
}

/// The most a marker file may hold; a larger one names no part.
const MARKER_LIMIT: u64 = 64 * 1024;

/// The text of `repo/dir/marker`, read as the worker's copy holds it: none when the marker or a
/// folder above it inside `repo` is a link, it is no plain file, or it is over `MARKER_LIMIT`.
/// The host reads it, and the worker controls the copy.
fn marker_text(repo: &Path, dir: &Path, marker: &str) -> Option<String> {
    let mut folder = repo.to_path_buf();
    for part in dir.components() {
        folder.push(part);
        if std::fs::symlink_metadata(&folder)
            .ok()?
            .file_type()
            .is_symlink()
        {
            return None;
        }
    }
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(folder.join(marker))
        .ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(MARKER_LIMIT + 1).read_to_end(&mut bytes).ok()?;
    (bytes.len() as u64 <= MARKER_LIMIT)
        .then(|| String::from_utf8(bytes).ok())
        .flatten()
}

fn shell_safe(c: char) -> bool {
    c.is_ascii_alphanumeric() || "._-/@+".contains(c)
}

/// The `unit.arg` of each part the changed `paths` fall in, sorted. A path under no marker, or
/// whose marker has no name, belongs to no part.
fn units(profile: &Profile, repo: &Path, paths: &[String]) -> Vec<String> {
    let Some(unit) = &profile.unit else {
        return Vec::new();
    };
    let mut found = BTreeSet::new();
    for path in paths {
        let Some(dir) = Path::new(path)
            .ancestors()
            .skip(1)
            .find(|dir| std::fs::symlink_metadata(repo.join(dir).join(&unit.marker)).is_ok())
        else {
            continue;
        };
        let Some(text) = marker_text(repo, dir, &unit.marker) else {
            continue;
        };
        let name = match unit.name.is_empty() {
            true => String::new(),
            false => match read_key(&text, &unit.name) {
                Some(name) => name,
                None => continue,
            },
        };
        let dir = match dir.as_os_str().is_empty() {
            true => ".".to_string(),
            false => format!("./{}", dir.display()),
        };
        // ^ The worker runs the printed line in a shell: a name or folder with a shell
        // character is no part.
        if [&name, &dir]
            .iter()
            .all(|text| text.chars().all(shell_safe))
        {
            found.insert(unit.arg.replace("{name}", &name).replace("{dir}", &dir));
        }
    }
    found.into_iter().collect()
}

/// `wsx task scoped`: for each profile that applies, its `scoped` command over the parts
/// that differ in the working tree from its fork point off `default_branch`, one line each. The
/// fork point is worked out here, per call: a rebase onto a newer main moves it.
pub fn scoped_lines(
    repo: &Path,
    profiles: &BTreeMap<String, Profile>,
    default_branch: &str,
) -> Result<String> {
    let base = super_fork_point(repo, default_branch)?;
    let mut changed = paths(repo, &["diff", "--name-only", "-z", "--no-renames", &base])?;
    changed.extend(paths(
        repo,
        &["ls-files", "-z", "--others", "--exclude-standard"],
    )?);
    let lines: Vec<String> = detect(repo, profiles)
        .into_iter()
        .filter(|(_, profile)| !profile.scoped.is_empty())
        .filter_map(|(_, profile)| {
            let units = units(profile, repo, &changed);
            (!units.is_empty()).then(|| profile.scoped.replace("{units}", &units.join(" ")))
        })
        .collect();
    Ok(match lines.is_empty() {
        true => "no touched part has tests to run with `scoped`\n".into(),
        false => lines.join("\n") + "\n",
    })
}
