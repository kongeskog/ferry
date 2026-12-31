//! Finding things by name, for people who have no link to paste.
//!
//! Podcasts and songs come from Apple's public directory (no account
//! needed); YouTube channels and videos come from a yt-dlp search. A song
//! found this way has no address of its own, so it is carried as a
//! [`SongLink`] and fetched like a Spotify track: looked up on YouTube Music
//! by artist, title and length.

use std::path::Path;

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::http::Http;
use crate::proc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum HitKind {
    Podcast,
    Channel,
    Album,
    Playlist,
    Video,
    Song,
}

impl HitKind {
    /// True for things that are followed, false for things fetched once.
    pub fn is_subscription(self) -> bool {
        matches!(
            self,
            HitKind::Podcast | HitKind::Channel | HitKind::Album | HitKind::Playlist
        )
    }
}

/// One search result.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchHit {
    pub kind: HitKind,
    pub title: String,
    /// Who it is by: the publisher, channel or artist.
    pub by: Option<String>,
    /// A short extra: "312 episodes", "5.1M subscribers", "1:02:45".
    pub detail: Option<String>,
    /// What to hand to `Engine::subscribe` or `Engine::add_single`.
    pub link: String,
}

/// A song known only by name. Written as a link so that it can travel the
/// same way as any other single item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SongLink {
    pub artist: String,
    pub title: String,
    pub duration_secs: Option<u32>,
}

const SONG_SCHEME: &str = "ferry-song:?";

impl SongLink {
    pub fn link(&self) -> String {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        query.append_pair("artist", &self.artist);
        query.append_pair("title", &self.title);
        if let Some(secs) = self.duration_secs {
            query.append_pair("secs", &secs.to_string());
        }
        format!("{SONG_SCHEME}{}", query.finish())
    }

    pub fn parse(link: &str) -> Option<Self> {
        let query = link.strip_prefix(SONG_SCHEME)?;
        let mut song = SongLink {
            artist: String::new(),
            title: String::new(),
            duration_secs: None,
        };
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            match key.as_ref() {
                "artist" => song.artist = value.into_owned(),
                "title" => song.title = value.into_owned(),
                "secs" => song.duration_secs = value.parse().ok(),
                _ => {}
            }
        }
        (!song.title.is_empty()).then_some(song)
    }
}

/// True if `text` is something to search for rather than a link.
pub fn is_query(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty()
        && (text.contains(char::is_whitespace) || !text.contains('.'))
        && !text.contains("://")
        && !text.starts_with("spotify:")
}

fn directory(http: &Http, query: &str, media: &str, entity: &str, limit: usize) -> Result<Value> {
    let term: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    let url = format!(
        "https://itunes.apple.com/search?media={media}&entity={entity}&limit={limit}&term={term}"
    );
    let found = http.fetch_ok(&url, 2 * 1024 * 1024)?;
    serde_json::from_slice(&found.body).context("the directory sent something unexpected")
}

pub fn podcasts(http: &Http, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
    Ok(podcast_hits(&directory(
        http, query, "podcast", "podcast", limit,
    )?))
}

pub fn songs(http: &Http, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
    Ok(song_hits(&directory(http, query, "music", "song", limit)?))
}

fn text(value: &Value, key: &str) -> Option<String> {
    let text = value.get(key)?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn results(found: &Value) -> impl Iterator<Item = &Value> {
    found
        .get("results")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn podcast_hits(found: &Value) -> Vec<SearchHit> {
    results(found)
        .filter_map(|show| {
            Some(SearchHit {
                kind: HitKind::Podcast,
                title: text(show, "collectionName")?,
                by: text(show, "artistName"),
                detail: show
                    .get("trackCount")
                    .and_then(Value::as_u64)
                    .filter(|count| *count > 0)
                    .map(|count| format!("{count} episodes")),
                // A show without a public feed cannot be followed.
                link: text(show, "feedUrl")?,
            })
        })
        .collect()
}

fn song_hits(found: &Value) -> Vec<SearchHit> {
    results(found)
        .filter_map(|song| {
            let title = text(song, "trackName")?;
            let artist = text(song, "artistName")?;
            let duration_secs = song
                .get("trackTimeMillis")
                .and_then(Value::as_u64)
                .map(|millis| (millis / 1000) as u32)
                .filter(|secs| *secs > 0);
            let link = SongLink {
                artist: artist.clone(),
                title: title.clone(),
                duration_secs,
            }
            .link();
            Some(SearchHit {
                kind: HitKind::Song,
                title,
                by: Some(artist),
                detail: duration_secs.map(clock),
                link,
            })
        })
        .collect()
}

/// The entries of a yt-dlp search, listed without fetching each result.
fn youtube(ytdlp: &Path, target: &str, limit: usize) -> Result<Value> {
    let mut cmd = proc::command(ytdlp);
    cmd.args(["--ignore-config", "--no-warnings", "--flat-playlist"])
        .arg("--dump-single-json")
        .arg("--playlist-end")
        .arg(limit.to_string())
        .arg("--")
        .arg(target);
    let out = proc::capture(&mut cmd)?;
    if !out.success {
        bail!(
            "the YouTube search failed: {}",
            out.stderr.lines().last().unwrap_or("no reason given")
        );
    }
    serde_json::from_str(out.stdout.trim()).context("yt-dlp sent something unexpected")
}

pub fn videos(ytdlp: &Path, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
    // A few spare, since Shorts are dropped from the results.
    let found = youtube(ytdlp, &format!("ytsearch{}:{query}", limit + 4), limit + 4)?;
    let mut hits = video_hits(&found);
    hits.truncate(limit);
    Ok(hits)
}

pub fn channels(ytdlp: &Path, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
    let term: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    // `sp` is YouTube's own "channels only" filter.
    let page = format!("https://www.youtube.com/results?search_query={term}&sp=EgIQAg%3D%3D");
    Ok(channel_hits(&youtube(ytdlp, &page, limit)?))
}

pub fn playlists(ytdlp: &Path, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
    let term: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    // `sp` is YouTube's own "playlists only" filter.
    let page = format!("https://www.youtube.com/results?search_query={term}&sp=EgIQAw%3D%3D");
    Ok(playlist_hits(&youtube(ytdlp, &page, limit)?))
}

fn entries(found: &Value) -> impl Iterator<Item = &Value> {
    found
        .get("entries")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
}

fn video_hits(found: &Value) -> Vec<SearchHit> {
    entries(found)
        .filter_map(|video| {
            let link = text(video, "url")?;
            if link.contains("/shorts/") || !link.contains("watch?v=") {
                return None;
            }
            Some(SearchHit {
                kind: HitKind::Video,
                title: text(video, "title")?,
                by: text(video, "channel").or_else(|| text(video, "uploader")),
                detail: video
                    .get("duration")
                    .and_then(Value::as_f64)
                    .filter(|secs| *secs >= 1.0)
                    .map(|secs| clock(secs.round() as u32)),
                link,
            })
        })
        .collect()
}

fn channel_hits(found: &Value) -> Vec<SearchHit> {
    entries(found)
        .filter_map(|channel| {
            let link = text(channel, "url")?;
            if !link.contains("/channel/") {
                return None;
            }
            Some(SearchHit {
                kind: HitKind::Channel,
                title: text(channel, "title")?,
                by: None,
                detail: channel
                    .get("channel_follower_count")
                    .and_then(Value::as_u64)
                    .map(|count| format!("{} subscribers", short_count(count))),
                link,
            })
        })
        .collect()
}

fn playlist_hits(found: &Value) -> Vec<SearchHit> {
    entries(found)
        .filter_map(|playlist| {
            let raw_url = text(playlist, "url").or_else(|| {
                text(playlist, "id").map(|id| format!("https://www.youtube.com/playlist?list={id}"))
            })?;
            if !raw_url.contains("list=") {
                return None;
            }
            let detail = playlist
                .get("playlist_count")
                .and_then(Value::as_u64)
                .filter(|count| *count > 0)
                .map(|count| {
                    if count == 1 {
                        "1 track".to_string()
                    } else {
                        format!("{count} tracks")
                    }
                });
            Some(SearchHit {
                kind: HitKind::Playlist,
                title: text(playlist, "title")?,
                by: text(playlist, "channel").or_else(|| text(playlist, "uploader")),
                detail,
                link: raw_url,
            })
        })
        .collect()
}

/// `1:02:45` or `3:07`.
fn clock(secs: u32) -> String {
    let (hours, minutes, seconds) = (secs / 3600, secs / 60 % 60, secs % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// `5.1M`, `6.3K`, `115`.
fn short_count(count: u64) -> String {
    let short = |value: f64, unit: &str| {
        if value >= 100.0 {
            format!("{value:.0}{unit}")
        } else {
            format!("{value:.1}{unit}")
        }
    };
    match count {
        1_000_000.. => short(count as f64 / 1e6, "M"),
        1_000.. => short(count as f64 / 1e3, "K"),
        _ => count.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn tells_a_search_from_a_link() {
        assert!(is_query("lex fridman"));
        assert!(is_query("radiolab"));
        assert!(is_query("  what a wonderful world  "));
        assert!(is_query("mr. scruff get a move on"));
        assert!(!is_query(""));
        assert!(!is_query("https://example.com/feed.xml"));
        assert!(!is_query("example.com/feed"));
        assert!(!is_query("spotify:track:abc"));
    }

    #[test]
    fn a_song_survives_being_a_link() {
        let song = SongLink {
            artist: "Simon & Garfunkel".into(),
            title: "Mrs. Robinson (From \"The Graduate\")".into(),
            duration_secs: Some(244),
        };
        assert_eq!(SongLink::parse(&song.link()), Some(song.clone()));
        let unknown_length = SongLink {
            duration_secs: None,
            ..song
        };
        assert_eq!(
            SongLink::parse(&unknown_length.link()),
            Some(unknown_length)
        );
        assert_eq!(SongLink::parse("https://example.com/?title=x"), None);
        assert_eq!(SongLink::parse("ferry-song:?artist=x"), None);
    }

    #[test]
    fn reads_the_directory() {
        let found = json!({"resultCount": 3, "results": [
            {"collectionName": "The Tide Show", "artistName": "Harbour Radio",
             "feedUrl": "https://example.com/tide.xml", "trackCount": 312},
            {"collectionName": "No Feed Here", "artistName": "Somebody"},
            {"collectionName": "Quiet One", "feedUrl": "https://example.com/q.xml", "trackCount": 0},
        ]});
        let hits = podcast_hits(&found);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].title, "The Tide Show");
        assert_eq!(hits[0].by.as_deref(), Some("Harbour Radio"));
        assert_eq!(hits[0].detail.as_deref(), Some("312 episodes"));
        assert_eq!(hits[0].link, "https://example.com/tide.xml");
        assert_eq!(hits[1].detail, None);

        let found = json!({"results": [
            {"trackName": "Low Water", "artistName": "The Moorings", "trackTimeMillis": 187_400},
            {"trackName": "No Artist"},
        ]});
        let hits = song_hits(&found);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].detail.as_deref(), Some("3:07"));
        let song = SongLink::parse(&hits[0].link).unwrap();
        assert_eq!(
            (
                song.artist.as_str(),
                song.title.as_str(),
                song.duration_secs
            ),
            ("The Moorings", "Low Water", Some(187))
        );
        assert!(podcast_hits(&json!({})).is_empty());
    }

    #[test]
    fn reads_youtube_playlists() {
        let found = json!({"entries": [
            {"id": "PL123", "title": "Chill Beats", "channel": "Lofi Girl", "playlist_count": 42,
             "url": "https://www.youtube.com/playlist?list=PL123"},
            {"id": "abc", "title": "Not a playlist", "url": "https://www.youtube.com/watch?v=abc"},
            {"id": "PL999", "title": "Solo List", "uploader": "DJ", "playlist_count": 1},
        ]});
        let hits = playlist_hits(&found);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].kind, HitKind::Playlist);
        assert!(hits[0].kind.is_subscription());
        assert_eq!(hits[0].title, "Chill Beats");
        assert_eq!(hits[0].by.as_deref(), Some("Lofi Girl"));
        assert_eq!(hits[0].detail.as_deref(), Some("42 tracks"));
        assert_eq!(hits[0].link, "https://www.youtube.com/playlist?list=PL123");
        assert_eq!(hits[1].detail.as_deref(), Some("1 track"));
        assert_eq!(hits[1].link, "https://www.youtube.com/playlist?list=PL999");
    }

    #[test]
    fn reads_a_youtube_search() {
        let found = json!({"_type": "playlist", "entries": [
            {"url": "https://www.youtube.com/watch?v=aaa", "title": "A long talk",
             "duration": 3765.0, "channel": "Harbour Radio"},
            {"url": "https://www.youtube.com/shorts/bbb", "title": "A short", "duration": 41.0},
            {"url": "https://www.youtube.com/watch?v=ccc", "title": "Live now", "duration": null,
             "uploader": "Somebody"},
        ]});
        let hits = video_hits(&found);
        assert_eq!(hits.len(), 2, "Shorts are left out");
        assert_eq!(hits[0].detail.as_deref(), Some("1:02:45"));
        assert_eq!(hits[0].by.as_deref(), Some("Harbour Radio"));
        assert_eq!(hits[1].detail, None);
        assert_eq!(hits[1].by.as_deref(), Some("Somebody"));

        let found = json!({"entries": [
            {"url": "https://www.youtube.com/channel/UCabc", "title": "Harbour Radio",
             "channel_follower_count": 5_070_000},
            {"url": "https://www.youtube.com/channel/UCdef", "title": "Small"},
            {"url": "https://www.youtube.com/watch?v=zzz", "title": "Not a channel"},
        ]});
        let hits = channel_hits(&found);
        assert_eq!(hits.len(), 2);
        assert_eq!(hits[0].detail.as_deref(), Some("5.1M subscribers"));
        assert_eq!(hits[1].detail, None);
    }

    #[test]
    fn short_numbers() {
        assert_eq!(short_count(115), "115");
        assert_eq!(short_count(6_300), "6.3K");
        assert_eq!(short_count(165_000), "165K");
        assert_eq!(short_count(1_650_000), "1.6M");
        assert_eq!(clock(59), "0:59");
    }
}
