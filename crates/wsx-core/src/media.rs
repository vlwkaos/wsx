//! Media type helpers shared by the web server: the attachment marker an owner message uses and
//! the media kind of a file name. The legacy chat/task media archive is retired; web media
//! entries and uploads come from the unified session/exchange stores.

use serde::Serialize;
use std::path::Path;

/// The line that starts the list of attached files in an owner message (the web writes it).
pub const ATTACHMENT_HEADER: &str = "[attached files]";
const IMAGE_EXTENSIONS: [&str; 5] = ["jpg", "jpeg", "png", "webp", "gif"];
const VIDEO_EXTENSIONS: [&str; 2] = ["mp4", "webm"];
const AUDIO_EXTENSIONS: [&str; 3] = ["mp3", "wav", "m4a"];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Image,
    Video,
    Audio,
}

impl Kind {
    pub fn parse(word: &str) -> Option<Self> {
        match word {
            "image" => Some(Self::Image),
            "video" => Some(Self::Video),
            "audio" => Some(Self::Audio),
            _ => None,
        }
    }

    /// The kind a file name's extension shows; none for any other type.
    pub fn of(name: &str) -> Option<Self> {
        let extension = Path::new(name).extension()?.to_str()?.to_ascii_lowercase();
        if IMAGE_EXTENSIONS.contains(&extension.as_str()) {
            Some(Self::Image)
        } else if VIDEO_EXTENSIONS.contains(&extension.as_str()) {
            Some(Self::Video)
        } else if AUDIO_EXTENSIONS.contains(&extension.as_str()) {
            Some(Self::Audio)
        } else {
            None
        }
    }
}
