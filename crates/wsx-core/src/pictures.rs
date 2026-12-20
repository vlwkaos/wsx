//! The pictures of a look (`Look`): a worker's images and short videos kept in the task's
//! folder as `captures/`, which the chat's look message points at. ref: docs/tasks.md "Looks"

use crate::task::store::{
    create_private_dir, open_nofollow, read_bounded, TaskDir, HELD_LOOK_FILE,
};
use crate::task::view;
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::fs::OpenOptions;
use std::io::Read;
use std::path::Path;

const MAX_IMAGE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_VIDEO_BYTES: u64 = 25 * 1024 * 1024;
const CAPTURES: &str = "captures";

/// A worker's picture read from its working copy, not yet kept.
pub struct Loaded {
    ext: &'static str,
    bytes: Vec<u8>,
}

/// Read a worker's picture: a PNG, JPEG or WebP image of at most 2 MiB or an MP4 video of at
/// most 25 MiB inside the working copy.
pub fn load(working_copy: &Path, path: &str) -> Result<Loaded> {
    let root = working_copy.canonicalize()?;
    let source = root
        .join(path)
        .canonicalize()
        .with_context(|| format!("no file {path} in the working copy"))?;
    if !source.starts_with(&root) {
        bail!("{path} is outside the working copy");
    }
    let bytes = read_bounded(&source, MAX_VIDEO_BYTES)?;
    let Some((ext, _)) = kind(&bytes) else {
        bail!("{path} is not a PNG, JPEG or WebP image or an MP4 video");
    };
    if bytes.len() as u64 > limit(ext) {
        bail!("{path} is larger than {} bytes", limit(ext));
    }
    Ok(Loaded { ext, bytes })
}

/// One part of a look in the order the owner reads it: the worker's words, or a kept picture
/// right after them. Stored with the look when it is written (`Short::parts`); nothing works the
/// order out when the look is read. ref: docs/tasks.md "Looks"
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Part {
    Text { text: String },
    Picture { name: String },
}

/// A look's words as ordered parts. A marker `![](<path or file name>)` in `say` that names one
/// of the worker's pictures (`named`: the path the worker gave and the name wsx kept it as) puts
/// that picture there, after the words before it; a marker that names none stays as words. A
/// picture no marker names goes at the end, in the order given, as a look without markers has it.
pub fn parts(say: &str, named: &[(String, String)]) -> Vec<Part> {
    let file = |path: &str| path.rsplit('/').next().unwrap_or(path).to_string();
    let mut unused: Vec<&(String, String)> = named.iter().collect();
    let mut parts = Vec::new();
    let text = |parts: &mut Vec<Part>, words: &str| {
        if !words.trim().is_empty() {
            parts.push(Part::Text {
                text: words.trim().to_string(),
            });
        }
    };
    let (mut start, mut at) = (0, 0);
    while let Some(open) = say[at..].find("![").map(|found| found + at) {
        let target = say[open..].find("](").and_then(|mid| {
            let from = open + mid + 2;
            say[from..].find(')').map(|end| (from, from + end))
        });
        let hit = target.and_then(|(from, end)| {
            let target = say[from..end].trim().trim_start_matches("./");
            let nth = unused
                .iter()
                .position(|(path, _)| path == target || file(path) == file(target))?;
            Some((nth, end))
        });
        match hit {
            Some((nth, end)) => {
                text(&mut parts, &say[start..open]);
                parts.push(Part::Picture {
                    name: unused.remove(nth).1.clone(),
                });
                (start, at) = (end + 1, end + 1);
            }
            None => at = open + 2,
        }
    }
    text(&mut parts, &say[start..]);
    parts.extend(
        unused
            .into_iter()
            .map(|(_, name)| Part::Picture { name: name.clone() }),
    );
    parts
}

/// The words of `parts` with the pictures left out, one paragraph apart.
pub fn words(parts: &[Part]) -> String {
    let words: Vec<&str> = parts
        .iter()
        .filter_map(|part| match part {
            Part::Text { text } => Some(text.as_str()),
            Part::Picture { .. } => None,
        })
        .collect();
    words.join("\n\n")
}

/// The names of the pictures in `parts`, in order.
pub fn names(parts: &[Part]) -> Vec<String> {
    parts
        .iter()
        .filter_map(|part| match part {
            Part::Picture { name } => Some(name.clone()),
            Part::Text { .. } => None,
        })
        .collect()
}

/// The newest look of a round that the host has not posted yet: kept in the task's folder so a host
/// that restarts in the middle of the round still posts it when the round ends.
/// ref: docs/tasks.md "Looks"
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Held {
    pub signature: u64,
    pub parts: Vec<Part>,
}

/// Keep `held` as the round's look, in place of an older one.
pub fn hold(dir: &TaskDir, held: &Held) -> Result<()> {
    dir.write_held_look(&serde_json::to_vec(held)?)
}

/// The held look a host that restarted finds; none when there is none or it does not parse.
pub fn held(dir: &TaskDir) -> Option<Held> {
    let bytes = dir.read_file(HELD_LOOK_FILE, 1 << 20).ok()??;
    serde_json::from_slice(&bytes).ok()
}

/// The held look is posted or dropped: forget it.
pub fn release(dir: &TaskDir) {
    let _ = std::fs::remove_file(dir.file(HELD_LOOK_FILE));
}

/// What a look is, for telling a repeat from a new look: the bytes of each picture, so a picture
/// written over the same path is a new look, and the same pictures with other words are a repeat.
pub fn signature(loaded: &[Loaded]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    for picture in loaded {
        picture.bytes.hash(&mut hasher);
    }
    hasher.finish()
}

/// Keep a loaded picture in the task folder as `captures/l<unix_ms>-<k>.<ext>` (the look's
/// `k`-th picture). Returns the kept name.
pub fn save(dir: &TaskDir, unix_ms: u64, k: usize, picture: &Loaded) -> Result<String> {
    create_private_dir(&dir.file(CAPTURES))?;
    let name = format!("{CAPTURES}/l{unix_ms}-{k}.{}", picture.ext);
    dir.write_file(&name, &picture.bytes)?;
    Ok(name)
}

/// A kept picture's bytes and media type. Only names `save` writes are read.
pub fn read(dir: &TaskDir, name: &str) -> Result<(Vec<u8>, &'static str)> {
    let bytes = read_bounded(&path_of(dir, name)?, MAX_VIDEO_BYTES)?;
    let (_, media) = kind(&bytes)
        .filter(|(ext, _)| bytes.len() as u64 <= limit(ext))
        .context("the picture is not an image or a video")?;
    Ok((bytes, media))
}

/// Whether a kept picture has gone: the budget sweep removed it.
pub fn removed(dir: &TaskDir, name: &str) -> bool {
    path_of(dir, name).is_ok_and(|path| !path.exists())
}

/// Keep the project's picture files within `budget_bytes`: while they take more, remove the
/// files of the oldest task that has ended (landed or closed); an open task's are never
/// removed. Returns how many files went. ref: docs/tasks.md "Looks"
pub fn prune(project_id: &str, budget_bytes: u64) -> Result<usize> {
    let mut total = 0;
    // ^ (when its task ended, its picture files with their sizes), of the tasks that ended.
    let mut ended: Vec<(u64, Vec<(std::path::PathBuf, u64)>)> = Vec::new();
    for (dir, record) in view::project_tasks(project_id)? {
        let Ok(record) = record else { continue };
        let files = files(&dir);
        total += files.iter().map(|file| file.1).sum::<u64>();
        if !record.state.is_open() {
            ended.push((record.state_unix_ms, files));
        }
    }
    ended.sort_by_key(|task| task.0);
    let mut removed = 0;
    for (_, files) in ended {
        if total <= budget_bytes {
            break;
        }
        for (path, size) in files {
            if std::fs::remove_file(path).is_ok() {
                removed += 1;
                total = total.saturating_sub(size);
            }
        }
    }
    Ok(removed)
}

/// The files kept in a task's `captures/` with their sizes: what wsx sent the owner for it.
pub fn files(dir: &TaskDir) -> Vec<(std::path::PathBuf, u64)> {
    std::fs::read_dir(dir.file(CAPTURES))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| Some((entry.path(), entry.metadata().ok()?.len())))
        .collect()
}

/// The file of a kept picture name: only `captures/<file>` with a plain file name.
fn path_of(dir: &TaskDir, name: &str) -> Result<std::path::PathBuf> {
    let file = name
        .strip_prefix(CAPTURES)
        .and_then(|rest| rest.strip_prefix('/'))
        .filter(|file| {
            !file.is_empty()
                && file
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.')
                && !file.starts_with('.')
        })
        .with_context(|| format!("{name} is not a kept picture"))?;
    Ok(dir.file(CAPTURES).join(file))
}

/// The width and height of a kept PNG, read from its first bytes only.
pub fn size(dir: &TaskDir, name: &str) -> Option<(u32, u32)> {
    let mut head = [0; 24];
    open_nofollow(&path_of(dir, name).ok()?, OpenOptions::new().read(true))
        .ok()?
        .read_exact(&mut head)
        .ok()?;
    png_size(&head)
}

/// The width and height a PNG says in its IHDR; `None` for anything else.
/// ^ The web sizes a picture's box before the image arrives.
pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let number = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.get(12..16) != Some(b"IHDR") {
        return None;
    }
    Some((number(16)?, number(20)?))
}

/// The longest picture of the type: an image 2 MiB, a video 25 MiB.
fn limit(ext: &str) -> u64 {
    if ext == "mp4" {
        MAX_VIDEO_BYTES
    } else {
        MAX_IMAGE_BYTES
    }
}

/// The picture's type by its first bytes.
fn kind(head: &[u8]) -> Option<(&'static str, &'static str)> {
    let at = |offset: usize, magic: &[u8]| head.get(offset..offset + magic.len()) == Some(magic);
    if at(0, b"\x89PNG\r\n\x1a\n") {
        Some(("png", "image/png"))
    } else if at(0, b"\xff\xd8\xff") {
        Some(("jpg", "image/jpeg"))
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        Some(("webp", "image/webp"))
    } else if at(4, b"ftyp") {
        // ^ ISO BMFF: the first box is `ftyp` (ISO/IEC 14496-12 4.3).
        Some(("mp4", "video/mp4"))
    } else {
        None
    }
}
