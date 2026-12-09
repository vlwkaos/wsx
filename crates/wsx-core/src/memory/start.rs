//! The start set: what a worker's first prompt holds from the memory, area briefs then rules.
//! Nothing is cut silently. ref: docs/memory.md "Start set"

use super::manage::{by_age, clip_to, decided};
use super::record::Kind;
use super::store::{inside, Store};
use crate::task::view::meet;
use std::cmp::Reverse;
use std::collections::HashSet;
use std::io::Read;
use std::path::{Component, Path};

pub const BUDGET_BYTES: usize = 4 * 1024;
/// Kept for the line that names what is not shown.
const RESERVE: usize = 320;
/// The least of a brief worth a cut.
const MIN_CUT: usize = 200;
const MAX_BRIEF_BYTES: u64 = 8 * 1024;
const NAMES_SHOWN: usize = 8;

/// The task's `--files`, and the project's `memory.areas` as `(glob, brief file)`.
pub struct Start<'a> {
    pub files: &'a [String],
    pub areas: &'a [(String, String)],
}

struct Piece {
    name: String,
    text: String,
    /// A rule is shown whole or named, as half a rule misleads.
    cuttable: bool,
}

pub fn block(store: &Store, start: &Start, budget: usize) -> String {
    let mut seen = HashSet::new();
    let mut pieces: Vec<Piece> = start
        .areas
        .iter()
        .filter(|(glob, file)| start.files.iter().any(|f| meet(glob, f)) && seen.insert(file))
        .map(|(glob, file)| area(store.root(), glob, file))
        .collect();
    pieces.extend(rules(store, start.files));
    let mut room = budget.saturating_sub(RESERVE);
    let (mut out, mut left) = (Vec::new(), Vec::new());
    for piece in pieces {
        match fit(&piece, room) {
            Some(text) => {
                room = room.saturating_sub(text.len() + 1);
                out.push(text);
            }
            None => left.push(piece.name),
        }
    }
    if !left.is_empty() {
        let more = left.len().saturating_sub(NAMES_SHOWN);
        left.truncate(NAMES_SHOWN);
        let mut names = left.join(", ");
        if more > 0 {
            names += &format!(" and {more} more");
        }
        out.push(format!(
            "Not shown, over the {budget}-byte start budget: {names}."
        ));
    }
    out.join("\n")
}

fn fit(piece: &Piece, room: usize) -> Option<String> {
    if piece.text.len() < room {
        return Some(piece.text.clone());
    }
    let (len, name) = (piece.text.len(), &piece.name);
    let note = format!("\n[cut: {len} bytes of {name}; read {name}]");
    let keep = room.checked_sub(note.len());
    let keep = keep.filter(|keep| piece.cuttable && *keep >= MIN_CUT)?;
    Some(clip_to(&piece.text, keep) + &note)
}

fn area(root: &Path, glob: &str, file: &str) -> Piece {
    let text = match read_brief(root, file) {
        Ok(body) => format!("Area brief {file} (files {glob}):\n{}", body.trim_end()),
        Err(why) => format!("Area brief {file} (files {glob}) could not be read: {why}"),
    };
    Piece {
        name: file.into(),
        text,
        cuttable: true,
    }
}

/// The rules whose `paths` meet one of `files`, newest decision first.
fn rules(store: &Store, files: &[String]) -> Vec<Piece> {
    if files.is_empty() {
        return Vec::new();
    }
    let records = match store.records() {
        Ok(records) => records,
        Err(why) => {
            return vec![Piece {
                name: "rules".into(),
                text: format!("Rules could not be read: {why}"),
                cuttable: false,
            }]
        }
    };
    let mut found = by_age(&records, |r| {
        r.kind == Kind::Rule
            && r.paths
                .iter()
                .any(|glob| files.iter().any(|f| meet(glob, f)))
    });
    // ^ A stable sort, so equal dates stay by slug.
    found.sort_by_key(|r| Reverse(decided(r)));
    found
        .into_iter()
        .map(|r| {
            let said = r.words.as_deref();
            let said = said.map_or(String::new(), |w| format!(", the owner's words: \"{w}\""));
            let (slug, paths) = (&r.slug, r.paths.join(", "));
            Piece {
                name: slug.clone(),
                text: format!("Rule {slug} (paths {paths}){said}\n{}", r.text.trim_end()),
                cuttable: false,
            }
        })
        .collect()
}

/// A brief stays inside the project folder.
fn read_brief(root: &Path, file: &str) -> Result<String, String> {
    let plain = !file.is_empty()
        && Path::new(file)
            .components()
            .all(|c| matches!(c, Component::Normal(_)));
    let path = plain
        .then(|| inside(root, file))
        .flatten()
        .ok_or("no such file in the project")?;
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_BRIEF_BYTES).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}
