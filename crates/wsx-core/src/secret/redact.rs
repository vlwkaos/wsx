//! Known values out of a process's output: each current value of [`MIN_REDACT_BYTES`] or more
//! becomes `‹NAME›`, byte for byte, before wsxd stores or relays the output.
//! ref: docs/secrets.md "Redaction"

use super::{Value, MIN_REDACT_BYTES};
use std::io::{self, Write};
use zeroize::Zeroizing;

/// The values to find, longest first, so a value that holds another is replaced whole.
#[derive(Default, Clone)]
pub struct Redactor {
    pairs: Vec<(Zeroizing<Vec<u8>>, Vec<u8>)>,
}

impl Redactor {
    pub fn new(env: &[(String, Value)]) -> Self {
        let mut pairs: Vec<_> = env
            .iter()
            .filter(|(_, value)| value.len() >= MIN_REDACT_BYTES)
            .map(|(name, value)| {
                (
                    Zeroizing::new(value.as_bytes().to_vec()),
                    format!("‹{name}›").into_bytes(),
                )
            })
            .collect();
        pairs.sort_by_key(|(value, _)| std::cmp::Reverse(value.len()));
        Self { pairs }
    }

    pub fn is_empty(&self) -> bool {
        self.pairs.is_empty()
    }

    /// How many bytes of a stream wait for the next read: the longest value less one.
    pub fn holdback(&self) -> usize {
        self.pairs
            .first()
            .map_or(0, |(value, _)| value.len().saturating_sub(1))
    }

    fn at(&self, bytes: &[u8]) -> Option<(usize, &[u8])> {
        self.pairs
            .iter()
            .find(|(value, _)| bytes.starts_with(value))
            .map(|(value, marker)| (value.len(), marker.as_slice()))
    }

    /// Replace in `bytes[..limit]` (a value that starts there may end past it), and say how
    /// far it read.
    fn scan(&self, bytes: &[u8], limit: usize, out: &mut Vec<u8>) -> usize {
        let mut at = 0;
        while at < limit {
            match self.at(&bytes[at..]) {
                Some((length, marker)) => {
                    out.extend_from_slice(marker);
                    at += length;
                }
                None => {
                    out.push(bytes[at]);
                    at += 1;
                }
            }
        }
        at
    }

    pub fn redact(&self, bytes: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len());
        self.scan(bytes, bytes.len(), &mut out);
        out
    }
}

/// A writer that redacts what passes through it. It holds back [`Redactor::holdback`] bytes
/// until the next write or [`RedactingWriter::finish`], so a value split across two writes is
/// still caught.
pub struct RedactingWriter<W: Write> {
    inner: W,
    redactor: Redactor,
    pending: Zeroizing<Vec<u8>>,
}

impl<W: Write> RedactingWriter<W> {
    pub fn new(inner: W, redactor: Redactor) -> Self {
        Self {
            inner,
            redactor,
            pending: Zeroizing::new(Vec::new()),
        }
    }

    fn pass(&mut self, all: bool) -> io::Result<()> {
        let limit = if all {
            self.pending.len()
        } else {
            self.pending.len().saturating_sub(self.redactor.holdback())
        };
        let mut out = Vec::with_capacity(limit);
        let read = self.redactor.scan(&self.pending, limit, &mut out);
        self.pending.drain(..read);
        self.inner.write_all(&out)
    }

    pub fn get_mut(&mut self) -> &mut W {
        &mut self.inner
    }

    /// Write what is held back and give the inner writer back.
    pub fn finish(mut self) -> io::Result<W> {
        self.pass(true)?;
        self.inner.flush()?;
        Ok(self.inner)
    }
}

impl<W: Write> Write for RedactingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if self.redactor.is_empty() {
            return self.inner.write(buf);
        }
        self.pending.extend_from_slice(buf);
        self.pass(false)?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}

/// The last `keep` bytes of `bytes` after redaction. The tail is redacted with the longest
/// value's length more before it, so a value cut by the tail's start is still replaced.
pub fn redact_tail(redactor: &Redactor, bytes: &[u8], keep: usize) -> Vec<u8> {
    let from = bytes.len().saturating_sub(keep + redactor.holdback());
    let mut out = redactor.redact(&bytes[from..]);
    if out.len() > keep {
        out.drain(..out.len() - keep);
    }
    out
}
