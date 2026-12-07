//! Extended M3U (`.m3u8`) playlist formatting and parsing for the phone.
//!
//! Playlists live under `/storage/emulated/0/Music/Playlists/<Name>.m3u8` and
//! reference each track's single canonical MP3 path on the phone, so a song
//! in multiple playlists is never duplicated.

use std::collections::HashSet;

use crate::device;
use crate::model::Episode;
use crate::naming;

/// Folder on the phone where `.m3u8` playlists are stored (relative to internal
/// storage).
pub const PLAYLISTS_DIR: &str = "Music/Playlists";

/// File name for a playlist: `<sanitized-name>.m3u8`.
pub fn playlist_file_name(name: &str) -> String {
    format!("{}.m3u8", naming::sanitize(name, 80))
}

/// Full path on the phone for a playlist's `.m3u8` file.
pub fn remote_playlist_path(name: &str) -> String {
    device::remote_path(PLAYLISTS_DIR, None, &playlist_file_name(name))
}

/// Full path of the playlists directory on the phone.
pub fn remote_playlists_dir() -> String {
    format!("{}/{PLAYLISTS_DIR}", device::STORAGE_ROOT)
}

/// Format an Extended M3U8 file for the tracks of `episodes` that are currently
/// on the phone (and not marked for removal). Duplicate device paths are
/// skipped while preserving track order.
pub fn render_m3u8(episodes: &[Episode]) -> String {
    let mut out = String::from("#EXTM3U\n");
    let mut seen: HashSet<&str> = HashSet::new();
    for episode in episodes {
        if episode.remove_pending {
            continue;
        }
        let Some(path) = episode.device_path.as_deref() else {
            continue;
        };
        if path.is_empty() || !seen.insert(path) {
            continue;
        }
        let secs = episode.duration_secs.map(|s| s as i64).unwrap_or(-1);
        let artist = episode.by().trim();
        let title = episode.title.trim();
        let label = if artist.is_empty() || artist.eq_ignore_ascii_case(title) {
            title.replace(['\r', '\n'], " ")
        } else {
            format!("{artist} - {title}").replace(['\r', '\n'], " ")
        };
        out.push_str(&format!("#EXTINF:{secs},{label}\n{path}\n"));
    }
    out
}

/// Parse non-comment path lines from an `.m3u8` file.
pub fn parse_m3u8(text: &str) -> Vec<String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .map(str::to_string)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::EpisodeState;

    fn ep(id: i64, title: &str, artist: Option<&str>, path: Option<&str>) -> Episode {
        Episode {
            id,
            feed_id: None,
            show: "Show".into(),
            guid: format!("g-{id}"),
            title: title.into(),
            description: String::new(),
            published_at: None,
            duration_secs: Some(215),
            media_url: None,
            media_type: None,
            page_url: None,
            size_bytes: None,
            state: EpisodeState::Available,
            local_path: None,
            error: None,
            device_path: path.map(str::to_string),
            is_new: false,
            artist: artist.map(str::to_string),
            feed_kind: None,
            image_path: None,
            remove_pending: false,
            stale_device_path: None,
            downloaded_at: None,
            listened: false,
            playback_pos_secs: 0,
        }
    }

    #[test]
    fn renders_and_parses_m3u8_without_duplicates() {
        let mut pending_rm = ep(
            3,
            "Gone",
            Some("A"),
            Some("/storage/emulated/0/Music/gone.mp3"),
        );
        pending_rm.remove_pending = true;
        let episodes = vec![
            ep(
                1,
                "Song One",
                Some("Artist A"),
                Some("/storage/emulated/0/Music/a.mp3"),
            ),
            ep(2, "Not On Phone", Some("Artist B"), None),
            pending_rm,
            // Duplicate path should only appear once in the playlist file.
            ep(
                4,
                "Song One Copy",
                Some("Artist A"),
                Some("/storage/emulated/0/Music/a.mp3"),
            ),
            ep(
                5,
                "Song Two",
                Some("Artist C"),
                Some("/storage/emulated/0/Music/c.mp3"),
            ),
        ];
        let text = render_m3u8(&episodes);
        assert!(text.starts_with("#EXTM3U\n"));
        assert!(text.contains("#EXTINF:215,Artist A - Song One\n"));
        assert_eq!(
            parse_m3u8(&text),
            vec![
                "/storage/emulated/0/Music/a.mp3",
                "/storage/emulated/0/Music/c.mp3",
            ]
        );
    }

    #[test]
    fn sanitizes_playlist_file_names() {
        assert_eq!(
            playlist_file_name("Road Trip: 2026!"),
            "Road Trip- 2026!.m3u8"
        );
        assert_eq!(
            remote_playlist_path("Chill"),
            "/storage/emulated/0/Music/Playlists/Chill.m3u8"
        );
    }
}
