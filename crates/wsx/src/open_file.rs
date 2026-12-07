//! The one way chat mode opens a file of its own in the system's viewer: a media item (`o`) and
//! an image a message shows (a click or Enter on its line). wsx opens files, never web addresses.
//! ref: docs/tasks.md "Media", "TUI"
use std::{
    path::Path,
    process::{Command, Stdio},
};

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
    if !path.is_file() {
        return Err(format!("{} is gone", path.display()));
    }
    let mut child = Command::new(program)
        .arg(path)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("{program}: {error}"))?;
    // ^ The viewer is its own process: wait for it off this thread, so no zombie is left.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The opener gets the file's path as its one argument; a missing file or opener is words.
    #[test]
    fn the_opener_gets_the_path_and_a_failure_is_words() {
        let dir = std::env::temp_dir().join(format!("wsx-open-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (shot, record, opener) = (dir.join("a.png"), dir.join("argv"), dir.join("opener.sh"));
        std::fs::write(&shot, b"png").unwrap();
        std::fs::write(
            &opener,
            format!("#!/bin/sh\nprintf '%s' \"$1\" > '{}'\n", record.display()),
        )
        .unwrap();
        std::fs::set_permissions(&opener, std::os::unix::fs::PermissionsExt::from_mode(0o755))
            .unwrap();
        with(opener.to_str().unwrap(), &shot).unwrap();
        for _ in 0..100 {
            if record.exists()
                && std::fs::read_to_string(&record).is_ok_and(|text| !text.is_empty())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        assert_eq!(
            std::fs::read_to_string(&record).unwrap(),
            shot.to_str().unwrap()
        );
        assert!(with(opener.to_str().unwrap(), &dir.join("gone.png"))
            .unwrap_err()
            .contains("is gone"));
        assert!(with("/no/such/opener", &shot)
            .unwrap_err()
            .contains("/no/such/opener"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
