//! YouTube transcript entities.

use crate::error::{DomainError, DomainResult};

/// ID video YouTube (11 karakter).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VideoId(String);

impl VideoId {
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Ekstrak video ID dari URL `youtube.com/watch?v=`, `youtu.be/`, atau `shorts/`.
    ///
    /// Menggantikan tiga regex di `yt-ts.js` tanpa crate regex.
    pub fn from_url(input: &str) -> DomainResult<Self> {
        const MARKERS: [&str; 3] = ["v=", "youtu.be/", "shorts/"];

        for marker in MARKERS {
            if let Some(idx) = input.find(marker) {
                let after = &input[idx + marker.len()..];
                let candidate: String = after
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                    .collect();
                if candidate.len() == 11 {
                    return Ok(Self(candidate));
                }
            }
        }

        Err(DomainError::InvalidVideoId(input.to_string()))
    }
}

/// Transcript video.
#[derive(Debug, Clone)]
pub struct Transcript {
    pub video_id: VideoId,
    pub text: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_watch_url() {
        let id = VideoId::from_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ").unwrap();
        assert_eq!(id.as_str(), "dQw4w9WgXcQ");
    }

    #[test]
    fn extracts_short_url() {
        let id = VideoId::from_url("https://youtu.be/dQw4w9WgXcQ").unwrap();
        assert_eq!(id.as_str(), "dQw4w9WgXcQ");
    }

    #[test]
    fn extracts_shorts_url() {
        let id = VideoId::from_url("https://youtube.com/shorts/dQw4w9WgXcQ").unwrap();
        assert_eq!(id.as_str(), "dQw4w9WgXcQ");
    }

    #[test]
    fn rejects_invalid() {
        assert!(VideoId::from_url("https://example.com").is_err());
    }
}
