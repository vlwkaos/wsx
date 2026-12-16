//! One append-only JSON-lines file with its own lock, in an owner-only folder: the mechanics the
//! `memory` store and the `skill` store share. A caller owns the line format and the fold.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};

/// A log is read whole; a larger one is refused rather than loaded.
const MAX_LOG_BYTES: u64 = 64 * 1024 * 1024;

/// Open `path` owner-only and never through a symlink.
pub fn open_private(path: &Path, options: &mut OpenOptions) -> io::Result<File> {
    options
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
}

#[derive(Debug, Clone)]
pub struct JsonlLog {
    dir: PathBuf,
    log: &'static str,
    lock: &'static str,
}

impl JsonlLog {
    pub fn new(dir: &Path, log: &'static str, lock: &'static str) -> Self {
        Self {
            dir: dir.into(),
            log,
            lock,
        }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn path(&self) -> PathBuf {
        self.dir.join(self.log)
    }

    /// The exclusive lock, held until the file closes. `None` for a read of a folder that does
    /// not exist yet.
    pub fn lock(&self, create: bool) -> io::Result<Option<File>> {
        if create {
            crate::fs_util::private_dir(&self.dir)?;
        } else if !self.dir.is_dir() {
            return Ok(None);
        }
        let file = open_private(
            &self.dir.join(self.lock),
            OpenOptions::new().write(true).create(true),
        )?;
        crate::fs_util::flock(file.as_raw_fd(), false)?;
        Ok(Some(file))
    }

    /// The log's bytes; none when it does not exist yet.
    pub fn read(&self) -> io::Result<Vec<u8>> {
        let mut bytes = Vec::new();
        match open_private(&self.path(), OpenOptions::new().read(true)) {
            Ok(file) => {
                file.take(MAX_LOG_BYTES + 1).read_to_end(&mut bytes)?;
                if bytes.len() as u64 > MAX_LOG_BYTES {
                    return Err(io::Error::other(format!(
                        "{} is too large",
                        self.path().display()
                    )));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        Ok(bytes)
    }

    /// Append `lines`, each a JSON value, in one `write` under the caller's lock. A last line cut
    /// short by a crash gets its newline first, so the new line is not glued to it.
    pub fn append(&self, lines: &[Vec<u8>]) -> io::Result<()> {
        let mut file = open_private(
            &self.path(),
            OpenOptions::new().read(true).append(true).create(true),
        )?;
        let len = file.metadata()?.len();
        let mut bytes = Vec::new();
        if len > 0 {
            let mut last = [0u8; 1];
            file.seek(SeekFrom::Start(len - 1))?;
            file.read_exact(&mut last)?;
            if last[0] != b'\n' {
                bytes.push(b'\n');
            }
        }
        for line in lines {
            bytes.extend(line);
            bytes.push(b'\n');
        }
        file.write_all(&bytes)?;
        file.sync_data()
    }
}
