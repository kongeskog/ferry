//! Telling audio, video and "something else" apart from a content type or URL.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaClass {
    Audio,
    Video,
    Unknown,
}

const AUDIO_EXTENSIONS: [&str; 12] = [
    "mp3", "m4a", "m4b", "aac", "ogg", "oga", "opus", "flac", "wav", "wma", "aif", "aiff",
];
const VIDEO_EXTENSIONS: [&str; 7] = ["mp4", "m4v", "mov", "webm", "mkv", "avi", "mpg"];

/// Lower-case extension of the path part of a URL.
pub fn url_extension(url: &str) -> Option<String> {
    let path = match url::Url::parse(url) {
        Ok(parsed) => parsed.path().to_string(),
        Err(_) => url.split(['?', '#']).next().unwrap_or(url).to_string(),
    };
    let name = path.rsplit('/').next()?;
    let (_, ext) = name.rsplit_once('.')?;
    if ext.is_empty() || ext.len() > 5 || !ext.chars().all(|c| c.is_ascii_alphanumeric()) {
        return None;
    }
    Some(ext.to_ascii_lowercase())
}

pub fn classify(content_type: Option<&str>, url: &str) -> MediaClass {
    if let Some(content_type) = content_type {
        let essence = content_type
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        if essence.starts_with("audio/") {
            return MediaClass::Audio;
        }
        if essence.starts_with("video/") {
            return MediaClass::Video;
        }
    }
    match url_extension(url).as_deref() {
        Some(ext) if AUDIO_EXTENSIONS.contains(&ext) => MediaClass::Audio,
        Some(ext) if VIDEO_EXTENSIONS.contains(&ext) => MediaClass::Video,
        _ => MediaClass::Unknown,
    }
}

/// True when the bytes at the start of a file look like MP3 (an ID3 tag or
/// an MPEG audio frame header).
pub fn looks_like_mp3(head: &[u8]) -> bool {
    if head.len() >= 3 && &head[..3] == b"ID3" {
        return true;
    }
    // Frame sync (11 bits), MPEG version not "reserved", layer III.
    head.len() >= 2 && head[0] == 0xFF && (head[1] & 0xE0) == 0xE0 && (head[1] & 0x06) == 0x02
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extension_ignores_query_strings() {
        assert_eq!(
            url_extension("https://a.example/secure/ALLIN-E297_Ch.mp3?dest-id=1928300").as_deref(),
            Some("mp3")
        );
        assert_eq!(url_extension("https://a.example/watch?v=abc.def"), None);
        assert_eq!(url_extension("https://a.example/"), None);
    }

    #[test]
    fn content_type_wins_over_extension() {
        assert_eq!(
            classify(Some("audio/mpeg"), "https://x/y"),
            MediaClass::Audio
        );
        assert_eq!(
            classify(Some("video/mp4; codecs=avc1"), "https://x/y.mp3"),
            MediaClass::Video
        );
        assert_eq!(classify(None, "https://x/y.M4A"), MediaClass::Audio);
        assert_eq!(
            classify(
                Some("application/x-shockwave-flash"),
                "https://www.youtube.com/v/abc?version=3"
            ),
            MediaClass::Unknown
        );
        assert_eq!(
            classify(Some("text/html"), "https://x/page"),
            MediaClass::Unknown
        );
    }

    #[test]
    fn mp3_sniffing() {
        assert!(looks_like_mp3(b"ID3\x04\x00"));
        assert!(looks_like_mp3(&[0xFF, 0xFB, 0x90, 0x00]));
        assert!(!looks_like_mp3(b"\x00\x00\x00\x20ftypM4A "));
        assert!(!looks_like_mp3(b"<!DOCTYPE html>"));
    }
}
