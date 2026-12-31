//! Small text helpers for the interface.

use chrono::{DateTime, Local, TimeZone};
use ferry_core::naming::{format_bytes, format_duration};
use ferry_core::{DeviceStatus, Episode, Feed, FeedKind};

fn local(unix_secs: i64) -> Option<DateTime<Local>> {
    Local.timestamp_opt(unix_secs, 0).single()
}

/// "Today", "Yesterday", "3 days ago", then a plain date.
pub fn friendly_date(unix_secs: i64) -> String {
    let Some(when) = local(unix_secs) else {
        return String::new();
    };
    let days = (Local::now().date_naive() - when.date_naive()).num_days();
    match days {
        0 => "Today".to_string(),
        1 => "Yesterday".to_string(),
        2..=6 => format!("{days} days ago"),
        _ if when.format("%Y").to_string() == Local::now().format("%Y").to_string() => {
            when.format("%-d %b").to_string()
        }
        _ => when.format("%-d %b %Y").to_string(),
    }
}

/// "5 minutes ago", "2 hours ago", or a date.
pub fn time_ago(unix_secs: i64) -> String {
    let seconds = chrono::Utc::now().timestamp() - unix_secs;
    match seconds {
        i64::MIN..=89 => "just now".to_string(),
        90..=3599 => format!("{} minutes ago", seconds / 60),
        3600..=7199 => "an hour ago".to_string(),
        7200..=86_399 => format!("{} hours ago", seconds / 3600),
        _ => friendly_date(unix_secs).to_lowercase(),
    }
}

/// The grey line under an episode title: who, when, how long.
/// `with_show` adds the show's name, for lists that mix several shows.
pub fn episode_meta(episode: &Episode, with_show: bool) -> String {
    let mut parts = Vec::new();
    // A track is always shown with its artist; an episode with its show
    // only where shows are mixed.
    if episode.is_track() || with_show {
        let by = episode.by();
        if !by.is_empty() {
            parts.push(by.to_string());
        }
    }
    if !episode.is_track()
        && let Some(at) = episode.published_at
    {
        parts.push(friendly_date(at));
    }
    if episode.in_progress() {
        match episode.duration_secs {
            Some(secs) => parts.push(format!(
                "{} / {}",
                format_duration(episode.playback_pos_secs),
                format_duration(secs)
            )),
            None => parts.push(format!(
                "{} played",
                format_duration(episode.playback_pos_secs)
            )),
        }
    } else if let Some(secs) = episode.duration_secs {
        parts.push(format_duration(secs));
    }
    if let Some(bytes) = episode.size_bytes {
        parts.push(format_bytes(bytes));
    }
    parts.join("  ·  ")
}

/// What kind of thing a subscription is, in a word or two.
pub fn kind_label(kind: FeedKind) -> &'static str {
    match kind {
        FeedKind::Podcast => "Podcast",
        FeedKind::YouTube => "YouTube channel",
        FeedKind::Playlist => "Playlist",
        FeedKind::Spotify => "From Spotify",
        FeedKind::Navidrome => "From Navidrome",
        FeedKind::Other => "Feed",
    }
}

/// "episodes" or "tracks", with the number.
pub fn items(kind: FeedKind, n: usize) -> String {
    if kind.is_collection() {
        count(n, "track", "tracks")
    } else {
        count(n, "episode", "episodes")
    }
}

pub fn feed_meta(feed: &Feed, phone: &str) -> String {
    let mut parts = vec![
        kind_label(feed.kind).to_string(),
        items(feed.kind, feed.episode_count as usize),
    ];
    if feed.downloaded_count > 0 {
        parts.push(format!("{} on {phone}", feed.downloaded_count));
    }
    if let Some(at) = feed.last_refreshed {
        parts.push(format!("checked {}", time_ago(at)));
    }
    parts.join("  ·  ")
}

pub fn count(n: usize, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

/// One short line describing the phone.
pub fn device_line(status: &DeviceStatus) -> String {
    match status {
        DeviceStatus::Connected(info) => {
            let how = if info.over_wifi() {
                "On Wi-Fi"
            } else {
                "Connected"
            };
            match info.free_bytes {
                Some(free) => format!("{how}  ·  {} free", format_bytes(free)),
                None => how.to_string(),
            }
        }
        DeviceStatus::Unauthorized => "Tap Allow on the phone".to_string(),
        DeviceStatus::Disconnected => "Not connected".to_string(),
        DeviceStatus::NoAdb => "Phone link not set up".to_string(),
    }
}

pub fn device_name(status: &DeviceStatus) -> String {
    match status {
        DeviceStatus::Connected(info) if !info.model.is_empty() => info.model.clone(),
        _ => "Kompakt".to_string(),
    }
}

/// First letter for a placeholder cover.
pub fn initial(title: &str) -> String {
    title
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_else(|| "·".to_string())
}

pub fn percent(done: u64, total: Option<u64>) -> Option<f32> {
    let total = total.filter(|t| *t > 0)?;
    Some((done as f32 / total as f32 * 100.0).clamp(0.0, 100.0))
}

/// Tooltip text for clicking an episode to open it on its source site.
pub fn open_label(episode: &Episode, url: &str) -> String {
    let host = ferry_core::http::host_of(url).to_ascii_lowercase();
    if host == "music.youtube.com" {
        "Open on YouTube Music".to_string()
    } else if host == "youtube.com" || host.ends_with(".youtube.com") || host == "youtu.be" {
        "Open on YouTube".to_string()
    } else if host == "spotify.com" || host.ends_with(".spotify.com") {
        "Open on Spotify".to_string()
    } else if host == "soundcloud.com" || host.ends_with(".soundcloud.com") {
        "Open on SoundCloud".to_string()
    } else if host == "bandcamp.com" || host.ends_with(".bandcamp.com") {
        "Open on Bandcamp".to_string()
    } else if host == "vimeo.com" {
        "Open on Vimeo".to_string()
    } else if host == "twitch.tv" {
        "Open on Twitch".to_string()
    } else if episode.page_url.is_none() {
        "Open audio in browser".to_string()
    } else if !host.is_empty() {
        format!("Open on {host}")
    } else {
        "Open link".to_string()
    }
}
