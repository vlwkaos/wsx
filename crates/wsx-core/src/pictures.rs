//! Small shared image helpers kept for the web UI.

/// The width and height a PNG says in its IHDR; `None` for anything else.
/// ^ The web sizes a picture's box before the image arrives.
pub fn png_size(bytes: &[u8]) -> Option<(u32, u32)> {
    let number = |at: usize| Some(u32::from_be_bytes(bytes.get(at..at + 4)?.try_into().ok()?));
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") || bytes.get(12..16) != Some(b"IHDR") {
        return None;
    }
    Some((number(16)?, number(20)?))
}
