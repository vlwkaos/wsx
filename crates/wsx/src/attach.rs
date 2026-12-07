//! The files the next chat message carries: a file dropped on the terminal or a long paste,
//! kept in the web site's media store as a browser's upload is, so the web shows them too.
//! ref: wsx-core `media_store`, docs/tasks.md "TUI"
use anyhow::{anyhow, Context, Result};
use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
};
use wsx_core::{
    config::global::GlobalConfig,
    media_store::{sniff, Entry, Media, MediaError},
    task::{media::ATTACHMENT_HEADER, now_unix_ms},
};

/// A text paste past this is a file, as the web's composer decides (chat.js `LONG_PASTE`).
const LONG_CHARS: usize = 2000;
const LONG_LINES: usize = 30;
const LONG_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct Attached {
    /// What the message line shows.
    pub label: String,
    hash: String,
}

fn store() -> Result<Media> {
    wsx_web::media_store(GlobalConfig::load()?.0.chat.site.as_deref())
}

fn refused(error: MediaError) -> anyhow::Error {
    anyhow!(match error {
        MediaError::TooLarge => "over the site's file size limit",
        MediaError::UnsupportedType => "the media store takes no file of this type",
        MediaError::Io => "the media store failed",
    })
}

/// The files a paste attaches, or `None` when it is text for the message line.
pub fn from_paste(text: &str) -> Option<Result<Vec<Attached>>> {
    let paths = dropped(text);
    if !paths.is_empty() {
        return Some(paths.iter().map(|path| keep_file(path)).collect());
    }
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let lines = text.lines().count();
    let long = text.chars().count() > LONG_CHARS || lines > LONG_LINES;
    (long && text.len() <= LONG_BYTES).then(|| keep_text(&text, lines).map(|file| vec![file]))
}

fn keep_text(text: &str, lines: usize) -> Result<Attached> {
    let media = store()?;
    let mut upload = media.begin().map_err(refused)?;
    upload.write(text.as_bytes()).map_err(refused)?;
    let name = format!("pasted-{}.txt", now_unix_ms() / 1000);
    let entry = media.finish(upload, &name).map_err(refused)?;
    Ok(Attached {
        label: format!("pasted text, {lines} lines"),
        hash: entry.hash,
    })
}

fn keep_file(path: &Path) -> Result<Attached> {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let file = File::open(path).with_context(|| format!("cannot open {name}"))?;
    let Entry { hash, size, .. } = store()?.ingest(file, &name, |_| true).map_err(refused)?;
    Ok(Attached {
        label: format!("{name} ({} KB)", size.div_ceil(1024)),
        hash,
    })
}

/// The pictures, PDFs, sound and video a paste names, when it is nothing but their absolute
/// paths: what a terminal pastes for files dropped on it. Any other path stays text, so the
/// agent reads, and edits, that file itself.
fn dropped(text: &str) -> Vec<PathBuf> {
    let whole = PathBuf::from(text.trim());
    if is_media(&whole) {
        return vec![whole];
    }
    let paths: Vec<PathBuf> = words(text).into_iter().map(PathBuf::from).collect();
    match paths.iter().all(|path| is_media(path)) {
        true => paths,
        false => Vec::new(),
    }
}

/// A file whose first bytes are a picture, PDF, sound or video.
pub(crate) fn is_media(path: &Path) -> bool {
    // ^ `is_file` first: opening a FIFO would wait for a writer.
    if !path.is_absolute() || !path.is_file() {
        return false;
    }
    let mut head = Vec::new();
    File::open(path)
        .and_then(|file| file.take(64).read_to_end(&mut head))
        .is_ok_and(|_| sniff(&head).is_some())
}

/// Shell words, as a terminal quotes a dropped path: backslash escapes and quotes.
fn words(text: &str) -> Vec<String> {
    let (mut words, mut word, mut quote) = (Vec::new(), String::new(), None);
    let mut chars = text.chars();
    while let Some(next) = chars.next() {
        match (quote, next) {
            (Some(open), _) if next == open => quote = None,
            (Some('\''), _) => word.push(next),
            (_, '\\') => word.extend(chars.next()),
            (Some(_), _) => word.push(next),
            (None, '\'' | '"') => quote = Some(next),
            (None, _) if next.is_whitespace() => {
                if !word.is_empty() {
                    words.push(std::mem::take(&mut word));
                }
            }
            (None, _) => word.push(next),
        }
    }
    words.extend(Some(word).filter(|word| !word.is_empty()));
    words
}

/// What a message ends with for these files, as the web writes it; empty without files.
pub fn block(files: &[Attached]) -> Result<String> {
    if files.is_empty() {
        return Ok(String::new());
    }
    let media = store()?;
    let mut block = format!("\n\n{ATTACHMENT_HEADER}");
    for file in files {
        let entry = media
            .by_hash(&file.hash)
            .with_context(|| format!("{} expired; paste it again", file.label))?;
        let entry = wsx_web::quick_copy(&media, entry);
        block.push_str(&format!("\n{}", media.prompt_line(&entry)));
    }
    Ok(block)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_paste_attaches_dropped_media_or_long_text_and_leaves_the_rest() {
        let root = std::env::temp_dir().join(format!("wsx-paste-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let (shot, code) = (root.join("a shot.png"), root.join("main.rs"));
        std::fs::write(&shot, b"\x89PNG\r\n\x1a\n").unwrap();
        std::fs::write(&code, "fn main() {}").unwrap();
        let escaped = shot.display().to_string().replace(' ', "\\ ");
        for text in [
            format!("{}", shot.display()),
            format!("{escaped} "),
            format!("'{}' {escaped}", shot.display()),
        ] {
            assert!(
                dropped(&text).iter().all(|path| *path == shot) && !dropped(&text).is_empty(),
                "{text}"
            );
        }
        for text in [
            code.display().to_string(),
            format!("look at {escaped}"),
            "a short line".to_string(),
            String::new(),
        ] {
            assert!(from_paste(&text).is_none(), "{text}");
        }
        let _ = std::fs::remove_dir_all(root);
    }
}
