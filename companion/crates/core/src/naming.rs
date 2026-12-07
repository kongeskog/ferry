//! File and folder names that are safe on Windows, Android and FAT SD cards.

use std::path::{Path, PathBuf};

/// Turn arbitrary text into a single path component.
pub fn sanitize(text: &str, max_chars: usize) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last_space = true;
    for ch in text.chars() {
        let mapped = match ch {
            '<' | '>' | '"' | '|' | '?' | '*' => ' ',
            ':' | '/' | '\\' => '-',
            c if c.is_control() => ' ',
            c if c.is_whitespace() => ' ',
            c => c,
        };
        if mapped == ' ' {
            if !last_space {
                out.push(' ');
            }
            last_space = true;
        } else {
            out.push(mapped);
            last_space = false;
        }
    }
    let mut name: String = out
        .trim_matches([' ', '.'])
        .chars()
        .take(max_chars)
        .collect();
    // Truncating can leave a trailing space or dot, which Windows rejects.
    name.truncate(name.trim_end_matches([' ', '.']).len());

    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    let stem = name.split('.').next().unwrap_or("");
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        name.insert(0, '_');
    }
    if name.is_empty() {
        name.push_str("untitled");
    }
    name
}

/// `2026-11-14` for a Unix timestamp.
pub fn date_stamp(unix_secs: i64) -> Option<String> {
    chrono::DateTime::from_timestamp(unix_secs, 0).map(|d| d.format("%Y-%m-%d").to_string())
}

/// File name for an episode of a show: `2026-11-14 Title.mp3`.
pub fn episode_file_name(published_at: Option<i64>, title: &str, ext: &str) -> String {
    let title = sanitize(title, 110);
    match published_at.and_then(date_stamp) {
        Some(date) => format!("{date} {title}.{ext}"),
        None => format!("{title}.{ext}"),
    }
}

/// File name for a one-off download: `Artist - Title.mp3`.
pub fn single_file_name(artist: &str, title: &str, ext: &str) -> String {
    let title = sanitize(title, 110);
    let artist = sanitize(artist, 60);
    if artist == "untitled" || title.to_lowercase().starts_with(&artist.to_lowercase()) {
        format!("{title}.{ext}")
    } else {
        format!("{artist} - {title}.{ext}")
    }
}

/// A path in `dir` that does not exist yet, adding ` (2)`, ` (3)`… if needed.
pub fn unique_path(dir: &Path, file_name: &str) -> PathBuf {
    let candidate = dir.join(file_name);
    if !candidate.exists() {
        return candidate;
    }
    let (stem, ext) = match file_name.rsplit_once('.') {
        Some((stem, ext)) => (stem, format!(".{ext}")),
        None => (file_name, String::new()),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .expect("an unused file name exists")
}

/// `1:24:55` or `24:55`.
pub fn format_duration(secs: u32) -> String {
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// `117 MB`, `1.4 GB`.
pub fn format_bytes(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b >= KB * KB * KB {
        format!("{:.1} GB", b / (KB * KB * KB))
    } else if b >= KB * KB {
        format!("{:.0} MB", b / (KB * KB))
    } else if b >= KB {
        format!("{:.0} KB", b / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_characters_windows_rejects() {
        assert_eq!(
            sanitize("E297: AI / Markets? \"Yes\"", 100),
            "E297- AI - Markets Yes"
        );
        assert_eq!(sanitize("  trailing dots...  ", 100), "trailing dots");
        assert_eq!(sanitize("a\tb\nc", 100), "a b c");
        assert_eq!(sanitize("", 100), "untitled");
        assert_eq!(sanitize("???", 100), "untitled");
    }

    #[test]
    fn avoids_reserved_device_names() {
        assert_eq!(sanitize("CON", 100), "_CON");
        assert_eq!(sanitize("nul.txt", 100), "_nul.txt");
        assert_eq!(sanitize("Conference", 100), "Conference");
    }

    #[test]
    fn truncates_on_character_boundaries() {
        assert_eq!(sanitize("héllo wörld", 5), "héllo");
        assert_eq!(sanitize("abc . def", 5), "abc");
    }

    #[test]
    fn episode_names_sort_by_date() {
        // 2026-11-14 02:52:01 UTC
        assert_eq!(
            episode_file_name(Some(1_794_624_721), "Big: Episode", "mp3"),
            "2026-11-14 Big- Episode.mp3"
        );
        assert_eq!(episode_file_name(None, "No date", "mp3"), "No date.mp3");
    }

    #[test]
    fn single_names_do_not_repeat_the_artist() {
        assert_eq!(
            single_file_name("Artist", "Song", "mp3"),
            "Artist - Song.mp3"
        );
        assert_eq!(
            single_file_name("Artist", "Artist - Song", "mp3"),
            "Artist - Song.mp3"
        );
        assert_eq!(single_file_name("", "Song", "mp3"), "Song.mp3");
    }

    #[test]
    fn unique_path_adds_a_counter() {
        let dir = std::env::temp_dir().join(format!("ferry-naming-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.mp3"), b"x").unwrap();
        assert_eq!(unique_path(&dir, "a.mp3"), dir.join("a (2).mp3"));
        assert_eq!(unique_path(&dir, "b.mp3"), dir.join("b.mp3"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn formats_for_display() {
        assert_eq!(format_duration(5095), "1:24:55");
        assert_eq!(format_duration(65), "1:05");
        assert_eq!(format_bytes(122_274_471), "117 MB");
        assert_eq!(format_bytes(1_500_000_000), "1.4 GB");
    }
}
