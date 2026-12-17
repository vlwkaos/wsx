//! A language's edit loop as data (docs/tasks.md "Profiles"): how a tree is recognised, the
//! cheap check a worker runs after an edit, and the test command for the parts it touched.
//! Nothing here knows a language: Rust's is `profiles.yml`, another is a project's
//! `tasks.profiles` entry.

use crate::git::{git_cmd, output_with_timeout_limit};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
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
    pub fn patch(&mut self, other: Profile) {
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

/// The profiles whose `detect` matches a tracked path of `repo`; none when git cannot list it.
pub fn detect<'a>(
    repo: &Path,
    profiles: &'a BTreeMap<String, Profile>,
) -> Vec<(&'a str, &'a Profile)> {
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
fn read_key(file: &Path, key: &str) -> Option<String> {
    std::fs::read_to_string(file)
        .ok()?
        .lines()
        .find_map(|line| {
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

fn shell_safe(c: char) -> bool {
    c.is_ascii_alphanumeric() || "._-/@+".contains(c)
}

/// The `unit.arg` of each part the changed `paths` fall in, sorted. A path under no marker, or
/// whose marker has no name, belongs to no part.
pub fn units(profile: &Profile, repo: &Path, paths: &[String]) -> Vec<String> {
    let Some(unit) = &profile.unit else {
        return Vec::new();
    };
    let mut found = BTreeSet::new();
    for path in paths {
        let Some(dir) = Path::new(path)
            .ancestors()
            .skip(1)
            .find(|dir| repo.join(dir).join(&unit.marker).is_file())
        else {
            continue;
        };
        let name = match unit.name.is_empty() {
            true => String::new(),
            false => match read_key(&repo.join(dir).join(&unit.marker), &unit.name) {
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
/// that differ from `base` in the working tree, one line each.
pub fn scoped_lines(
    repo: &Path,
    profiles: &BTreeMap<String, Profile>,
    base: &str,
) -> Result<String> {
    let mut changed = paths(repo, &["diff", "--name-only", "-z", "--no-renames", base])?;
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
