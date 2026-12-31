//! Small text helpers for the interface.

use chrono::{DateTime, Local, TimeZone};
use ferry_core::naming::{format_bytes, format_duration};
use ferry_core::{DeviceStatus, Episode, Feed, FeedKind};

use crate::i18n;

fn local(unix_secs: i64) -> Option<DateTime<Local>> {
    Local.timestamp_opt(unix_secs, 0).single()
}

fn german_date(when: &DateTime<Local>, with_year: bool) -> String {
    let months = [
        "Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sept.", "Okt.", "Nov.",
        "Dez.",
    ];
    let month = months
        .get(
            when.format("%m")
                .to_string()
                .parse::<usize>()
                .unwrap_or(1)
                .wrapping_sub(1),
        )
        .copied()
        .unwrap_or("");
    let day = when.format("%-d");
    if with_year {
        format!("{day}. {month} {}", when.format("%Y"))
    } else {
        format!("{day}. {month}")
    }
}

/// "Today", "Yesterday", "3 days ago", then a plain date.
pub fn friendly_date(unix_secs: i64) -> String {
    let Some(when) = local(unix_secs) else {
        return String::new();
    };
    let days = (Local::now().date_naive() - when.date_naive()).num_days();
    let same_year = when.format("%Y").to_string() == Local::now().format("%Y").to_string();
    if i18n::is_de() {
        return match days {
            0 => "Heute".to_string(),
            1 => "Gestern".to_string(),
            2..=6 => format!("vor {days} Tagen"),
            _ => german_date(&when, !same_year),
        };
    }
    match days {
        0 => "Today".to_string(),
        1 => "Yesterday".to_string(),
        2..=6 => format!("{days} days ago"),
        _ if same_year => when.format("%-d %b").to_string(),
        _ => when.format("%-d %b %Y").to_string(),
    }
}

/// "5 minutes ago", "2 hours ago", or a date.
pub fn time_ago(unix_secs: i64) -> String {
    let seconds = chrono::Utc::now().timestamp() - unix_secs;
    if i18n::is_de() {
        return match seconds {
            i64::MIN..=89 => "gerade eben".to_string(),
            90..=119 => "vor 1 Minute".to_string(),
            120..=3599 => format!("vor {} Minuten", seconds / 60),
            3600..=7199 => "vor einer Stunde".to_string(),
            7200..=86_399 => format!("vor {} Stunden", seconds / 3600),
            _ => lowercase_first(&friendly_date(unix_secs)),
        };
    }
    match seconds {
        i64::MIN..=89 => "just now".to_string(),
        90..=3599 => format!("{} minutes ago", seconds / 60),
        3600..=7199 => "an hour ago".to_string(),
        7200..=86_399 => format!("{} hours ago", seconds / 3600),
        _ => friendly_date(unix_secs).to_lowercase(),
    }
}

fn lowercase_first(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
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
            None => parts.push(if i18n::is_de() {
                format!("{} abgespielt", format_duration(episode.playback_pos_secs))
            } else {
                format!("{} played", format_duration(episode.playback_pos_secs))
            }),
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
    if i18n::is_de() {
        return match kind {
            FeedKind::Podcast => "Podcast",
            FeedKind::YouTube => "YouTube-Kanal",
            FeedKind::Playlist => "Playlist",
            FeedKind::Spotify => "Von Spotify",
            FeedKind::Navidrome => "Von Navidrome",
            FeedKind::Other => "Feed",
        };
    }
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
        count(n, "track", "tracks", "Titel", "Titel")
    } else {
        count(n, "episode", "episodes", "Folge", "Folgen")
    }
}

pub fn feed_meta(feed: &Feed, phone: &str) -> String {
    let mut parts = vec![
        kind_label(feed.kind).to_string(),
        items(feed.kind, feed.episode_count as usize),
    ];
    if feed.downloaded_count > 0 {
        parts.push(if i18n::is_de() {
            format!("{} auf {phone}", feed.downloaded_count)
        } else {
            format!("{} on {phone}", feed.downloaded_count)
        });
    }
    if let Some(at) = feed.last_refreshed {
        parts.push(if i18n::is_de() {
            format!("geprüft {}", time_ago(at))
        } else {
            format!("checked {}", time_ago(at))
        });
    }
    parts.join("  ·  ")
}

pub fn count(n: usize, one: &str, many: &str, de_one: &str, de_many: &str) -> String {
    let (one, many) = if i18n::is_de() {
        (de_one, de_many)
    } else {
        (one, many)
    };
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
                i18n::t("On Wi-Fi", "Über WLAN")
            } else {
                i18n::t("Connected", "Verbunden")
            };
            match info.free_bytes {
                Some(free) => {
                    if i18n::is_de() {
                        format!("{how}  ·  {} frei", format_bytes(free))
                    } else {
                        format!("{how}  ·  {} free", format_bytes(free))
                    }
                }
                None => how.to_string(),
            }
        }
        DeviceStatus::Unauthorized => i18n::t(
            "Tap Allow on the phone",
            "Auf dem Telefon „Zulassen“ antippen",
        )
        .to_string(),
        DeviceStatus::Disconnected => i18n::t("Not connected", "Nicht verbunden").to_string(),
        DeviceStatus::NoAdb => i18n::t(
            "Phone link not set up",
            "Telefonverbindung nicht eingerichtet",
        )
        .to_string(),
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
        i18n::t("Open on YouTube Music", "Auf YouTube Music öffnen").to_string()
    } else if host == "youtube.com" || host.ends_with(".youtube.com") || host == "youtu.be" {
        i18n::t("Open on YouTube", "Auf YouTube öffnen").to_string()
    } else if host == "spotify.com" || host.ends_with(".spotify.com") {
        i18n::t("Open on Spotify", "Auf Spotify öffnen").to_string()
    } else if host == "soundcloud.com" || host.ends_with(".soundcloud.com") {
        i18n::t("Open on SoundCloud", "Auf SoundCloud öffnen").to_string()
    } else if host == "bandcamp.com" || host.ends_with(".bandcamp.com") {
        i18n::t("Open on Bandcamp", "Auf Bandcamp öffnen").to_string()
    } else if host == "vimeo.com" {
        i18n::t("Open on Vimeo", "Auf Vimeo öffnen").to_string()
    } else if host == "twitch.tv" {
        i18n::t("Open on Twitch", "Auf Twitch öffnen").to_string()
    } else if episode.page_url.is_none() {
        i18n::t("Open audio in browser", "Audio im Browser öffnen").to_string()
    } else if !host.is_empty() {
        if i18n::is_de() {
            format!("Auf {host} öffnen")
        } else {
            format!("Open on {host}")
        }
    } else {
        i18n::t("Open link", "Link öffnen").to_string()
    }
}
