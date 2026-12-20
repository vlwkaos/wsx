//! Per-site, content-addressed media store: the one owner of `<state dir>/media`. `wsx web
//! serve` and the TUI both go through it. See docs/web-client.md "Media".
//! ^ A URL names the SHA-256 of the bytes, so a browser may cache it as immutable.
//! ^ The index on disk is the only truth: no process keeps a copy of it, and every write and
//! cleanup takes the store's lock and reads it again, so processes can share one store.
use crate::fs_util::{flock, write_atomic, AtomicWrite};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    os::{
        fd::AsRawFd,
        unix::fs::{DirBuilderExt, OpenOptionsExt},
    },
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
    time::Duration,
};

const MAX_TEXT_BYTES: u64 = 1024 * 1024;
const INDEX: &str = "index.json";
const LOCK: &str = "index.lock";
/// A file no entry lists is a stray once untouched this long. A younger one may be another
/// process's upload or copy in the making, which each end far sooner.
const STRAY_AGE: Duration = Duration::from_secs(3600);

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Limits {
    pub max_file_bytes: u64,
    pub quota_bytes: u64,
    pub ttl_seconds: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_file_bytes: 25 * 1024 * 1024,
            quota_bytes: 1024 * 1024 * 1024,
            ttl_seconds: 7 * 24 * 3600,
        }
    }
}

/// The compact copy of one entry. `files` are names in the media directory; the first one is
/// what the prompt names.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Compact {
    pub files: Vec<String>,
    /// What the copy holds, as the prompt line says it.
    pub summary: String,
    /// When the original is worth opening.
    pub original_for: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub hash: String,
    pub ext: String,
    pub mime: String,
    pub name: String,
    pub size: u64,
    pub created_unix: u64,
    /// The compact copy an agent reads first (wsx-web's `compact.rs`); freed with the entry.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub compact: Option<Compact>,
    /// This process is making the copy now (never stored: a restart loses the job).
    #[serde(skip)]
    pub preparing: bool,
}

impl Entry {
    pub fn file_name(&self) -> String {
        format!("{}.{}", self.hash, self.ext)
    }
    /// Bytes on disk: the original and its compact copy, as the quota counts them.
    fn stored_bytes(&self) -> u64 {
        self.size + self.compact.as_ref().map_or(0, |compact| compact.size)
    }
    /// Every file the entry keeps in the media directory: the original, then its compact
    /// copy's.
    fn files(&self) -> impl Iterator<Item = String> + '_ {
        std::iter::once(self.file_name()).chain(
            self.compact
                .iter()
                .flat_map(|copy| copy.files.iter().cloned()),
        )
    }
    pub fn is_image(&self) -> bool {
        self.mime.starts_with("image/")
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum MediaError {
    TooLarge,
    UnsupportedType,
    Io,
}

pub struct Media {
    dir: PathBuf,
    limits: Limits,
    /// The copies this process is making: a claim, not part of the index.
    preparing: Mutex<HashSet<String>>,
}

/// One in-progress upload. Dropping it removes the partial file.
pub struct Upload {
    path: PathBuf,
    file: Option<File>,
    hasher: Sha256,
    size: u64,
    head: Vec<u8>,
    limit: u64,
}

impl Upload {
    pub fn write(&mut self, chunk: &[u8]) -> Result<(), MediaError> {
        self.size += chunk.len() as u64;
        if self.size > self.limit {
            return Err(MediaError::TooLarge);
        }
        if self.head.len() < 64 {
            let take = (64 - self.head.len()).min(chunk.len());
            self.head.extend_from_slice(&chunk[..take]);
        }
        self.hasher.update(chunk);
        self.file
            .as_mut()
            .ok_or(MediaError::Io)?
            .write_all(chunk)
            .map_err(|_| MediaError::Io)
    }
}

impl Drop for Upload {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

impl Media {
    pub fn open(state_dir: &Path, limits: Limits) -> io::Result<Self> {
        let dir = state_dir.join("media");
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)?;
        let media = Self {
            dir,
            limits,
            preparing: Mutex::default(),
        };
        media.sweep();
        Ok(media)
    }

    pub fn path(&self, entry: &Entry) -> PathBuf {
        self.dir.join(entry.file_name())
    }

    pub fn ttl_seconds(&self) -> u64 {
        self.limits.ttl_seconds
    }

    pub fn max_file_bytes(&self) -> u64 {
        self.limits.max_file_bytes
    }

    /// The index as it is on disk now. One that cannot be read is an error, never an empty
    /// store: a cleanup would then take every file for a stray.
    fn read(&self) -> io::Result<Vec<Entry>> {
        match fs::read(self.dir.join(INDEX)) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(io::Error::from),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
            Err(error) => Err(error),
        }
    }

    fn entries(&self) -> Vec<Entry> {
        let mut index = self.read().unwrap_or_default();
        let preparing = self.claims();
        for entry in &mut index {
            entry.preparing = preparing.contains(&entry.hash);
        }
        index
    }

    fn claims(&self) -> MutexGuard<'_, HashSet<String>> {
        self.preparing
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// The only way to write: under the store's lock, on the index just read.
    fn change<T>(&self, edit: impl FnOnce(&mut Vec<Entry>) -> T) -> io::Result<T> {
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .mode(0o600)
            .open(self.dir.join(LOCK))?;
        flock(lock.as_raw_fd(), false)?;
        let mut index = self.read()?;
        let before = serde_json::to_vec(&index)?;
        let answer = edit(&mut index);
        let after = serde_json::to_vec(&index)?;
        if after != before {
            let options = AtomicWrite::replace().mode(0o600);
            write_atomic(&self.dir.join(INDEX), &after, options)?;
        }
        Ok(answer)
    }

    fn delete(&self, name: &str) {
        let path = self.dir.join(name);
        if path.is_dir() {
            let _ = fs::remove_dir_all(path);
        } else {
            let _ = fs::remove_file(path);
        }
    }

    fn remove(&self, index: &mut Vec<Entry>, position: usize) {
        for name in index.remove(position).files() {
            self.delete(&name);
        }
    }

    /// Inside `change`: expired entries, entries whose file is gone, copies with a missing
    /// file (the original stays) and old strays go.
    fn clean(&self, index: &mut Vec<Entry>) {
        let cutoff = now_unix().saturating_sub(self.limits.ttl_seconds);
        while let Some(position) = index.iter().position(|entry| entry.created_unix <= cutoff) {
            self.remove(index, position);
        }
        index.retain(|entry| self.path(entry).is_file());
        for entry in index.iter_mut() {
            let broken = entry
                .compact
                .as_ref()
                .is_some_and(|copy| copy.files.iter().any(|name| !self.dir.join(name).exists()));
            if broken {
                for name in entry.compact.take().iter().flat_map(|copy| &copy.files) {
                    self.delete(name);
                }
            }
        }
        let listed: HashSet<String> = index.iter().flat_map(Entry::files).collect();
        for item in fs::read_dir(&self.dir).into_iter().flatten().flatten() {
            let name = item.file_name().to_string_lossy().into_owned();
            let old = item
                .metadata()
                .and_then(|metadata| metadata.modified())
                .is_ok_and(|at| at.elapsed().is_ok_and(|age| age >= STRAY_AGE));
            if old && name != INDEX && name != LOCK && !listed.contains(&name) {
                self.delete(&name);
            }
        }
    }

    /// Remove what is expired or stray. Called by the server's sweeper and on open.
    pub fn sweep(&self) {
        let _ = self.change(|index| self.clean(index));
    }

    pub fn begin(&self) -> Result<Upload, MediaError> {
        let mut nonce = [0u8; 8];
        File::open("/dev/urandom")
            .and_then(|mut source| source.read_exact(&mut nonce))
            .map_err(|_| MediaError::Io)?;
        let path = self.dir.join(format!("upload-{}.part", hex(&nonce)));
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&path)
            .map_err(|_| MediaError::Io)?;
        Ok(Upload {
            path,
            file: Some(file),
            hasher: Sha256::new(),
            size: 0,
            head: Vec::new(),
            limit: self.limits.max_file_bytes,
        })
    }

    pub fn finish(&self, upload: Upload, name: &str) -> Result<Entry, MediaError> {
        self.finish_if(upload, name, |_| true)
    }

    /// `finish` for a file whose sniffed mime `accept` takes; another type is refused and the
    /// upload's partial file goes with it.
    fn finish_if(
        &self,
        mut upload: Upload,
        name: &str,
        accept: impl Fn(&str) -> bool,
    ) -> Result<Entry, MediaError> {
        let file = upload.file.take().ok_or(MediaError::Io)?;
        file.sync_all().map_err(|_| MediaError::Io)?;
        drop(file);
        if upload.size == 0 {
            return Err(MediaError::UnsupportedType);
        }
        let name = clean_name(name);
        let (ext, mime) = match sniff(&upload.head) {
            Some(kind) => kind,
            None => {
                // No binary signature: accept only bounded, valid UTF-8 text.
                let text = upload.size <= MAX_TEXT_BYTES
                    && fs::read(&upload.path)
                        .ok()
                        .and_then(|bytes| String::from_utf8(bytes).ok())
                        .is_some_and(|text| !text.contains('\0'));
                if !text {
                    return Err(MediaError::UnsupportedType);
                }
                ("txt", "text/plain; charset=utf-8")
            }
        };
        if !accept(mime) {
            return Err(MediaError::UnsupportedType);
        }
        let hash = hex(&upload.hasher.clone().finalize());
        self.change(|index| {
            self.clean(index);
            // The same bytes again: keep the entry and restart its TTL, so a file that
            // was just attached is not removed moments later.
            if let Some(existing) = index.iter_mut().find(|entry| entry.hash == hash) {
                existing.created_unix = now_unix();
                return Ok(existing.clone());
            }
            self.make_room(index, upload.size, "");
            let entry = Entry {
                hash,
                ext: ext.to_owned(),
                mime: mime.to_owned(),
                name,
                size: upload.size,
                created_unix: now_unix(),
                compact: None,
                preparing: false,
            };
            fs::rename(&upload.path, self.path(&entry)).map_err(|_| MediaError::Io)?;
            index.push(entry.clone());
            Ok(entry)
        })
        .map_err(|_| MediaError::Io)?
    }

    /// Oldest first (never `keep`) until `extra` more bytes fit. `max_file_bytes <=
    /// quota_bytes` is validated.
    fn make_room(&self, index: &mut Vec<Entry>, extra: u64, keep: &str) {
        while index.iter().map(Entry::stored_bytes).sum::<u64>() + extra > self.limits.quota_bytes {
            let oldest = (0..index.len())
                .filter(|position| index[*position].hash != keep)
                .min_by_key(|position| index[*position].created_unix);
            match oldest {
                Some(oldest) => self.remove(index, oldest),
                None => break,
            }
        }
    }

    /// Claim the making of an entry's compact copy: the entry when `handles` its type, it has
    /// no copy and this process makes none. The claimer then calls `prepare`, which ends it.
    pub fn claim_prepare(&self, hash: &str, handles: impl Fn(&str) -> bool) -> Option<Entry> {
        let mut row = self.by_hash(hash)?;
        if row.compact.is_some() || !handles(&row.ext) || !self.claims().insert(hash.to_owned()) {
            return None;
        }
        row.preparing = true;
        Some(row)
    }

    /// Make the entry's compact copy in the media directory outside the lock (a tool can take
    /// minutes), then record it and end the claim, with or without a copy. An entry removed
    /// meanwhile takes its new copy with it. The claim ends also when `make` panics, or the
    /// page would ask `media_state` for ever.
    pub fn prepare(
        &self,
        hash: &str,
        make: impl FnOnce(&Path) -> Option<Compact>,
    ) -> Option<Entry> {
        struct EndClaim<'a>(&'a Media, &'a str);
        impl Drop for EndClaim<'_> {
            fn drop(&mut self) {
                self.0.claims().remove(self.1);
            }
        }
        let _claim = EndClaim(self, hash);
        let copy = make(&self.dir);
        self.change(|index| {
            let Some(row) = index.iter_mut().find(|row| row.hash == hash) else {
                copy.iter()
                    .flat_map(|copy| &copy.files)
                    .for_each(|name| self.delete(name));
                return None;
            };
            // ^ A maker that failed keeps the copy another process recorded meanwhile.
            row.compact = copy.or(row.compact.take());
            let entry = row.clone();
            self.make_room(index, 0, hash);
            Some(entry)
        })
        .ok()
        .flatten()
    }

    /// The prompt line of an attachment: `path (name)`; with a compact copy that path
    /// first and the original after it.
    pub fn prompt_line(&self, entry: &Entry) -> String {
        let original = self.path(entry);
        let Some((copy, first)) =
            (entry.compact.as_ref()).and_then(|copy| copy.files.first().map(|first| (copy, first)))
        else {
            return format!("{} ({})", original.display(), entry.name);
        };
        format!(
            "{} ({}: {}) original: {} (open it only for {})",
            self.dir.join(first).display(),
            entry.name,
            copy.summary,
            original.display(),
            copy.original_for
        )
    }

    /// Copy an already opened file into the store (agent-produced files, files a message
    /// shows); `accept` takes the sniffed mime.
    pub fn ingest(
        &self,
        mut source: File,
        name: &str,
        accept: impl Fn(&str) -> bool,
    ) -> Result<Entry, MediaError> {
        let mut upload = self.begin()?;
        let mut buffer = vec![0u8; 64 * 1024];
        loop {
            let read = source.read(&mut buffer).map_err(|_| MediaError::Io)?;
            if read == 0 {
                break;
            }
            upload.write(&buffer[..read])?;
        }
        self.finish_if(upload, name, accept)
    }

    /// Look up `<hash>.<ext>`. Returns the entry and the seconds it has left.
    pub fn get(&self, file_name: &str) -> Option<(Entry, u64)> {
        let entry = self
            .entries()
            .into_iter()
            .find(|entry| entry.file_name() == file_name)?;
        let age = now_unix().saturating_sub(entry.created_unix);
        (age < self.limits.ttl_seconds).then(|| (entry, self.limits.ttl_seconds - age))
    }

    pub fn by_hash(&self, hash: &str) -> Option<Entry> {
        let cutoff = now_unix().saturating_sub(self.limits.ttl_seconds);
        self.entries()
            .into_iter()
            .find(|entry| entry.hash == hash && entry.created_unix > cutoff)
    }

    /// The entry a prompt line names (`prompt_line`): the stored path of the original,
    /// after `original:` when the line also names a compact copy.
    pub fn by_line(&self, line: &str) -> Option<Entry> {
        let rest = line
            .split_once(") original: ")
            .map_or(line, |(_, rest)| rest);
        let name = rest.strip_prefix(self.dir.to_str()?)?.strip_prefix('/')?;
        self.get(name.split_once(" (").map_or(name, |(name, _)| name))
            .map(|(entry, _)| entry)
    }
}

fn clean_name(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = base
        .chars()
        .filter(|character| !character.is_control() && !matches!(character, '"' | '<' | '>'))
        .take(120)
        .collect();
    if cleaned.trim_matches(['.', ' ']).is_empty() {
        "file".to_owned()
    } else {
        cleaned
    }
}

/// Allowlist by content signature. The upload's own name and Content-Type are ignored.
pub fn sniff(head: &[u8]) -> Option<(&'static str, &'static str)> {
    let at = |offset: usize, magic: &[u8]| head.get(offset..offset + magic.len()) == Some(magic);
    if at(0, b"\x89PNG\r\n\x1a\n") {
        Some(("png", "image/png"))
    } else if at(0, b"\xff\xd8\xff") {
        Some(("jpg", "image/jpeg"))
    } else if at(0, b"GIF87a") || at(0, b"GIF89a") {
        Some(("gif", "image/gif"))
    } else if at(0, b"RIFF") && at(8, b"WEBP") {
        Some(("webp", "image/webp"))
    } else if at(0, b"RIFF") && at(8, b"WAVE") {
        Some(("wav", "audio/wav"))
    } else if at(0, b"%PDF-") {
        Some(("pdf", "application/pdf"))
    } else if at(4, b"ftyp") && (at(8, b"M4A ") || at(8, b"M4B ") || at(8, b"M4P ")) {
        Some(("m4a", "audio/mp4"))
    } else if at(4, b"ftyp") {
        Some(("mp4", "video/mp4"))
    } else if at(0, b"\x1a\x45\xdf\xa3") {
        Some(("webm", "video/webm"))
    } else if at(0, b"ID3") || mp3_frame(head) {
        Some(("mp3", "audio/mpeg"))
    } else {
        None
    }
}

/// Whether a browser shows a file of this type in place: a picture, a video or a sound. Any other
/// type is saved (served as an attachment); a grant for a message takes only these.
pub fn shows_inline(mime: &str) -> bool {
    ["image/", "video/", "audio/"]
        .iter()
        .any(|shown| mime.starts_with(shown))
}

/// An MP3 with no ID3 tag starts at a frame: 11 sync bits, then a layer other than "reserved".
fn mp3_frame(head: &[u8]) -> bool {
    matches!(head, [0xff, second, ..] if second & 0xe0 == 0xe0 && second & 0x06 != 0 && second & 0x18 != 0x08)
}

fn now_unix() -> u64 {
    crate::workspace::now_unix_ms() / 1000
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{catch_unwind, AssertUnwindSafe};

    /// The sound types by their content: an m4a is no mp4 video, an MP3 needs no ID3 tag.
    #[test]
    fn sound_is_told_by_its_signature() {
        let sniffed = |head: &[u8]| sniff(head).map(|(ext, _)| ext);
        assert_eq!(sniffed(b"RIFF\0\0\0\0WAVEfmt "), Some("wav"));
        assert_eq!(sniffed(b"ID3\x04\0\0\0\0\0\0"), Some("mp3"));
        assert_eq!(sniffed(&[0xff, 0xfb, 0x90, 0x00]), Some("mp3"));
        assert_eq!(sniffed(b"\0\0\0\x20ftypM4A \0\0\0\0"), Some("m4a"));
        assert_eq!(sniffed(b"\0\0\0\x20ftypisom\0\0\0\0"), Some("mp4"));
        assert_eq!(sniffed(&[0xff, 0xd8, 0xff, 0xe0]), Some("jpg"));
        assert_eq!(sniffed(&[0xff, 0xe0, 0x00]), None);
    }

    /// A copy that fails, one that panics and one with no files all end the claim, so the
    /// chip stops polling; the prompt line of the empty copy names the original.
    #[test]
    fn a_failed_or_panicking_copy_clears_preparing() {
        let _tmp_root = tempfile::tempdir().unwrap();
        let root = _tmp_root.path().to_path_buf();
        let media = Media::open(&root, Limits::default()).unwrap();
        let mut upload = media.begin().unwrap();
        upload.write(b"%PDF-1.4 a real enough file").unwrap();
        let entry = media.finish(upload, "doc.pdf").unwrap();
        let preparing = || media.by_hash(&entry.hash).unwrap().preparing;
        let claim = || media.claim_prepare(&entry.hash, |ext| ext == "pdf");

        assert!(claim().is_some());
        assert!(preparing());
        assert!(claim().is_none(), "one maker at a time");
        assert!(media.prepare(&entry.hash, |_| None).is_some());
        assert!(!preparing());

        assert!(claim().is_some());
        let panicked = catch_unwind(AssertUnwindSafe(|| {
            media.prepare(&entry.hash, |_| panic!("whisper died"))
        }));
        assert!(panicked.is_err());
        assert!(!preparing());

        assert!(claim().is_some());
        let empty = Compact {
            files: Vec::new(),
            summary: "none".to_owned(),
            original_for: "all".to_owned(),
            size: 0,
        };
        let entry = media.prepare(&entry.hash, |_| Some(empty)).unwrap();
        assert!(!preparing());
        assert_eq!(
            media.prompt_line(&entry),
            format!("{} (doc.pdf)", media.path(&entry).display())
        );
    }
}
