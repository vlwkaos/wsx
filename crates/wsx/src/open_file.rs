//! The one way chat mode opens a file of its own in the system's viewer: a media item (`o`) and
//! an image a message shows (a click or Enter on its line). wsx opens files, never web addresses,
//! and only pictures, PDFs, sound and video: an agent writes the path, and opening runs nothing.
//! ref: docs/tasks.md "Media", "TUI"
use crate::attach::is_media;
use std::{
    path::Path,
    process::{Command, Stdio},
};

/// The opener picks the program by the name, so only these names reach it: a `.command`, `.jar`,
/// `.desktop` or `.html` file would run code.
const NAMES: [&str; 12] = [
    "png", "jpg", "jpeg", "gif", "webp", "pdf", "mp3", "wav", "m4a", "mp4", "mov", "webm",
];

/// The system's opener: `open` on macOS, `xdg-open` elsewhere.
fn opener() -> &'static str {
    if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    }
}

/// Open `path` in the system's viewer; the words of the failure when it cannot start.
pub fn file(path: &Path) -> Result<(), String> {
    with(opener(), path)
}

/// `file` with the program that opens it, so a test names its own.
fn with(program: &str, path: &Path) -> Result<(), String> {
    let mut child = start(program, path)?;
    // ^ The viewer is its own process: wait for it off this thread, so no zombie is left.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// The opener's process for `path`, once the path is a media file of a known name.
fn start(program: &str, path: &Path) -> Result<std::process::Child, String> {
    // ^ The opener follows a symlink and goes by the target's name, so the target is checked.
    let path = path
        .canonicalize()
        .ok()
        .filter(|target| target.is_file())
        .ok_or_else(|| format!("{} is gone", path.display()))?;
    let named = path
        .extension()
        .and_then(|name| name.to_str())
        .is_some_and(|name| NAMES.contains(&name.to_ascii_lowercase().as_str()));
    if !(named && is_media(&path)) {
        return Err("not opened: not a picture, PDF, sound or video file".into());
    }
    Command::new(program)
        .arg(&path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("{program}: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\n";

    /// The opener gets the file's path as its one argument; a missing file or opener is words.
    #[test]
    fn the_opener_gets_the_path_and_a_failure_is_words() {
        let dir = std::env::temp_dir().join(format!("wsx-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (shot, record, opener) = (dir.join("a.png"), dir.join("argv"), dir.join("opener.sh"));
        std::fs::write(&shot, PNG).unwrap();
        std::fs::write(
            &opener,
            format!("#!/bin/sh\nprintf '%s' \"$1\" > '{}'\n", record.display()),
        )
        .unwrap();
        std::fs::set_permissions(&opener, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
        // ^ Waits on the opener itself: a poll with a time limit failed on a loaded host.
        start(opener.to_str().unwrap(), &shot)
            .unwrap()
            .wait()
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(&record).unwrap(),
            shot.canonicalize().unwrap().to_str().unwrap()
        );
        assert!(with(opener.to_str().unwrap(), &dir.join("gone.png"))
            .unwrap_err()
            .contains("is gone"));
        assert!(with("/no/such/opener", &shot)
            .unwrap_err()
            .contains("/no/such/opener"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A name that runs code is refused whatever its bytes are, also behind a picture's name;
    /// so is a picture's name over other bytes.
    #[test]
    fn only_a_media_name_over_media_bytes_reaches_the_opener() {
        let dir = std::env::temp_dir().join(format!("wsx-open-refused-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for (name, bytes) in [
            ("run.command", &b"#!/bin/sh\n"[..]),
            ("shot.command", PNG),
            ("page.html", b"<script></script>"),
            ("script.png", b"#!/bin/sh\n"),
        ] {
            std::fs::write(dir.join(name), bytes).unwrap();
        }
        std::os::unix::fs::symlink(dir.join("shot.command"), dir.join("link.png")).unwrap();
        for name in [
            "run.command",
            "shot.command",
            "page.html",
            "script.png",
            "link.png",
        ] {
            // ^ An opener that does not exist: reaching it would be a different error.
            let error = with("/no/such/opener", &dir.join(name)).unwrap_err();
            assert!(error.starts_with("not opened"), "{name}: {error}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
