//! Reading a Navidrome/Subsonic library: search, albums, playlists and
//! signed stream addresses. Ported from the Android app's integration.

use anyhow::{Context, Result, bail};
use serde_json::Value;
use url::Url;

use crate::http::Http;
use crate::model::{NewEpisode, Settings};
use crate::search::{HitKind, SearchHit};

const API_VERSION: &str = "1.16.1";
const CLIENT_NAME: &str = "ferry";
const MAX_RESPONSE_BYTES: u64 = 16 * 1024 * 1024;
const LINK_PREFIX: &str = "navidrome:";

/// Suffixes the phone and ffmpeg can take untouched. Anything else is asked
/// from the server as MP3.
const PLAYABLE_SUFFIXES: &[&str] = &[
    "mp3", "m4a", "m4b", "aac", "mp4", "flac", "ogg", "oga", "opus", "wav", "mka",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub base_url: String,
    pub user: String,
    pub password: String,
}

impl Config {
    pub fn from_settings(settings: &Settings) -> Option<Self> {
        let config = Config {
            base_url: settings.navidrome_url.trim().to_string(),
            user: settings.navidrome_user.trim().to_string(),
            password: settings.navidrome_password.clone(),
        };
        (!config.base_url.is_empty() && !config.user.is_empty() && !config.password.is_empty())
            .then_some(config)
    }

    /// People type `music.example.org` or a trailing slash. No scheme means
    /// https; plain http is kept only when typed explicitly.
    pub fn normalised_base_url(&self) -> String {
        let trimmed = self.base_url.trim().trim_end_matches('/');
        if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
            trimmed.to_string()
        } else {
            format!("https://{trimmed}")
        }
    }
}

/// A link to something on the configured server, carried inside Ferry the
/// same way as a `ferry-song:` or Spotify link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NavidromeLink {
    Song {
        id: String,
        suffix: Option<String>,
    },
    Album(String),
    Playlist(String),
    /// The whole server library, kept as one subscription on the desktop.
    Library,
}

impl NavidromeLink {
    pub fn parse(link: &str) -> Option<Self> {
        let rest = link.strip_prefix(LINK_PREFIX)?;
        let (kind, query) = rest.split_once('?').unwrap_or((rest, ""));
        if kind == "library" && query.is_empty() {
            return Some(NavidromeLink::Library);
        }
        let mut id = None;
        let mut suffix = None;
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            match key.as_ref() {
                "id" => id = Some(value.into_owned()),
                "suffix" => suffix = Some(value.into_owned()).filter(|s| !s.is_empty()),
                _ => {}
            }
        }
        let id = id.filter(|id| !id.is_empty())?;
        match kind {
            "song" => Some(NavidromeLink::Song { id, suffix }),
            "album" => Some(NavidromeLink::Album(id)),
            "playlist" => Some(NavidromeLink::Playlist(id)),
            _ => None,
        }
    }

    pub fn link(&self) -> String {
        let mut query = url::form_urlencoded::Serializer::new(String::new());
        match self {
            NavidromeLink::Song { id, suffix } => {
                query.append_pair("id", id);
                if let Some(suffix) = suffix {
                    query.append_pair("suffix", suffix);
                }
                format!("{LINK_PREFIX}song?{}", query.finish())
            }
            NavidromeLink::Album(id) => {
                query.append_pair("id", id);
                format!("{LINK_PREFIX}album?{}", query.finish())
            }
            NavidromeLink::Playlist(id) => {
                query.append_pair("id", id);
                format!("{LINK_PREFIX}playlist?{}", query.finish())
            }
            NavidromeLink::Library => format!("{LINK_PREFIX}library"),
        }
    }

    pub fn is_collection(&self) -> bool {
        !matches!(self, NavidromeLink::Song { .. })
    }
}

pub struct Client<'a> {
    http: &'a Http,
    config: Config,
}

impl<'a> Client<'a> {
    pub fn new(http: &'a Http, config: Config) -> Self {
        Client { http, config }
    }

    fn api_url(&self, method: &str, params: &[(&str, &str)]) -> Result<String> {
        let base = self.config.normalised_base_url();
        let mut url = Url::parse(&format!("{base}/rest/{method}"))
            .with_context(|| format!("that doesn't look like a server address: {base}"))?;
        let salt = new_salt();
        let token = md5_hex(&format!("{}{salt}", self.config.password));
        {
            let mut query = url.query_pairs_mut();
            query
                .append_pair("u", &self.config.user)
                .append_pair("t", &token)
                .append_pair("s", &salt)
                .append_pair("v", API_VERSION)
                .append_pair("c", CLIENT_NAME)
                .append_pair("f", "json");
            for (key, value) in params {
                query.append_pair(key, value);
            }
        }
        Ok(url.into())
    }

    fn call(&self, method: &str, params: &[(&str, &str)]) -> Result<Value> {
        let url = self.api_url(method, params)?;
        let fetched = self.http.fetch(&url, &[], MAX_RESPONSE_BYTES)?;
        if !(200..300).contains(&fetched.status) {
            bail!("Navidrome answered with HTTP {}.", fetched.status);
        }
        let json: Value =
            serde_json::from_slice(&fetched.body).context("Navidrome sent something unexpected")?;
        let body = json
            .get("subsonic-response")
            .cloned()
            .context("that address answered, but not like a Navidrome/Subsonic server")?;
        if body.get("status").and_then(Value::as_str) != Some("ok") {
            let error = body.get("error");
            let code = error.and_then(|e| e.get("code")).and_then(Value::as_i64);
            let text = match code {
                Some(40) => "Navidrome refused the username or password.".to_string(),
                Some(50) => "That account is not allowed to read the library.".to_string(),
                _ => error
                    .and_then(|e| e.get("message"))
                    .and_then(Value::as_str)
                    .filter(|m| !m.is_empty())
                    .map(str::to_string)
                    .unwrap_or_else(|| "The server refused the request.".to_string()),
            };
            bail!("{text}");
        }
        Ok(body)
    }

    pub fn ping(&self) -> Result<()> {
        self.call("ping", &[]).map(|_| ())
    }

    /// The signed address of one song. The password never goes on the wire;
    /// a fresh salt and md5(password + salt) do.
    pub fn stream_url(&self, id: &str, suffix: Option<&str>) -> Result<String> {
        let playable = suffix.is_some_and(|s| {
            PLAYABLE_SUFFIXES
                .iter()
                .any(|p| s.eq_ignore_ascii_case(p))
        });
        let format = if playable { "raw" } else { "mp3" };
        self.api_url("stream", &[("id", id), ("format", format)])
    }

    pub fn song(&self, id: &str) -> Result<Option<SongInfo>> {
        let body = self.call("getSong", &[("id", id)])?;
        Ok(body.get("song").and_then(song_from_json))
    }

    pub fn collection(&self, link: &NavidromeLink) -> Result<Collection> {
        match link {
            NavidromeLink::Song { .. } => {
                bail!("that is a single song, not an album or playlist")
            }
            NavidromeLink::Album(id) => {
                let body = self.call("getAlbum", &[("id", id)])?;
                let album = body
                    .get("album")
                    .context("Navidrome did not send that album")?;
                let name = text(album, "name").unwrap_or_else(|| "Album".to_string());
                let artist = text(album, "artist");
                let songs = album
                    .get("song")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let episodes = episodes_from_songs(songs);
                let description = match artist {
                    Some(artist) => format!("Album by {artist} from Navidrome"),
                    None => "Album from Navidrome".to_string(),
                };
                Ok(Collection {
                    title: name,
                    description,
                    episodes,
                })
            }
            NavidromeLink::Library => self.library(),
            NavidromeLink::Playlist(id) => {
                let body = self.call("getPlaylist", &[("id", id)])?;
                let playlist = body
                    .get("playlist")
                    .context("Navidrome did not send that playlist")?;
                let name = text(playlist, "name").unwrap_or_else(|| "Playlist".to_string());
                let songs = playlist
                    .get("entry")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                Ok(Collection {
                    title: name,
                    description: "Playlist from Navidrome".to_string(),
                    episodes: episodes_from_songs(songs),
                })
            }
        }
    }

    /// Every song on the server, for the single library subscription. Uses
    /// Subsonic's empty search in pages of 500; servers that do not answer
    /// that are read album by album.
    pub fn library(&self) -> Result<Collection> {
        let songs = self
            .library_from_search()
            .filter(|songs| !songs.is_empty())
            .or_else(|| self.library_from_albums().ok())
            .unwrap_or_default();
        let host = Url::parse(&self.config.normalised_base_url())
            .ok()
            .and_then(|url| url.host_str().map(str::to_string))
            .unwrap_or_else(|| self.config.base_url.clone());
        Ok(Collection {
            title: format!("Navidrome · {host}"),
            description: format!("{} songs from Navidrome", songs.len()),
            episodes: songs
                .into_iter()
                .enumerate()
                .map(|(index, song)| song_episode(song, Some(index as u32)))
                .collect(),
        })
    }

    fn library_from_search(&self) -> Option<Vec<SongInfo>> {
        let mut seen = std::collections::HashSet::new();
        let mut songs_out = Vec::new();
        let mut offset = 0usize;
        loop {
            let body = self
                .call(
                    "search3",
                    &[
                        ("query", ""),
                        ("artistCount", "0"),
                        ("albumCount", "0"),
                        ("songCount", "500"),
                        ("songOffset", &offset.to_string()),
                    ],
                )
                .ok()?;
            let songs = json_array(body.pointer("/searchResult3/song"));
            let count = songs.len();
            for song in songs {
                if let Some(info) = song_from_json(song)
                    && seen.insert(info.id.clone())
                {
                    songs_out.push(info);
                }
            }
            if count < 500 || offset >= 100_000 {
                break;
            }
            offset += count;
        }
        Some(songs_out)
    }

    fn library_from_albums(&self) -> Result<Vec<SongInfo>> {
        let mut albums = Vec::new();
        let mut offset = 0usize;
        loop {
            let body = self.call(
                "getAlbumList2",
                &[
                    ("type", "alphabeticalByName"),
                    ("size", "500"),
                    ("offset", &offset.to_string()),
                ],
            )?;
            let page = json_array(body.pointer("/albumList2/album"));
            let count = page.len();
            for album in page {
                if let Some(id) = text(album, "id") {
                    albums.push(id);
                }
            }
            if count < 500 || offset >= 100_000 {
                break;
            }
            offset += count;
        }
        let mut seen = std::collections::HashSet::new();
        let mut songs_out = Vec::new();
        for album_id in albums {
            let body = self.call("getAlbum", &[("id", &album_id)])?;
            for song in json_array(body.pointer("/album/song")) {
                if let Some(info) = song_from_json(song)
                    && seen.insert(info.id.clone())
                {
                    songs_out.push(info);
                }
            }
        }
        Ok(songs_out)
    }

    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
        let album_limit = (limit / 2).max(2).to_string();
        let song_limit = limit.to_string();
        let body = self.call(
            "search3",
            &[
                ("query", query),
                ("artistCount", "0"),
                ("albumCount", &album_limit),
                ("songCount", &song_limit),
                ("playlistCount", "0"),
            ],
        )?;
        let mut hits = search_hits(&body);
        if let Ok(body) = self.call("getPlaylists", &[]) {
            let needle = query.trim().to_lowercase();
            for playlist in json_array(body.pointer("/playlists/playlist")) {
                let Some(id) = text(playlist, "id") else {
                    continue;
                };
                let name = text(playlist, "name").unwrap_or_else(|| "Playlist".to_string());
                if !needle.is_empty() && !name.to_lowercase().contains(&needle) {
                    continue;
                }
                let detail = playlist
                    .get("songCount")
                    .and_then(Value::as_u64)
                    .filter(|n| *n > 0)
                    .map(|n| count_detail(n as usize, "track"));
                hits.push(SearchHit {
                    kind: HitKind::Playlist,
                    title: name,
                    by: None,
                    detail,
                    link: NavidromeLink::Playlist(id).link(),
                });
            }
        }
        Ok(hits)
    }
}

#[derive(Debug, Clone)]
pub struct Collection {
    pub title: String,
    pub description: String,
    pub episodes: Vec<NewEpisode>,
}

#[derive(Debug, Clone)]
pub struct SongInfo {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub duration_secs: Option<u32>,
    pub suffix: Option<String>,
}

fn text(value: &Value, key: &str) -> Option<String> {
    let text = value.get(key)?.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_string())
}

fn json_array(value: Option<&Value>) -> &[Value] {
    value
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or(&[])
}

fn song_from_json(song: &Value) -> Option<SongInfo> {
    let id = text(song, "id")?;
    Some(SongInfo {
        id,
        title: text(song, "title").unwrap_or_else(|| "[Untitled]".to_string()),
        artist: text(song, "artist").unwrap_or_else(|| "Unknown artist".to_string()),
        album: text(song, "album"),
        duration_secs: song
            .get("duration")
            .and_then(Value::as_u64)
            .filter(|secs| *secs > 0)
            .map(|secs| secs as u32),
        suffix: text(song, "suffix"),
    })
}

fn episodes_from_songs(songs: &[Value]) -> Vec<NewEpisode> {
    songs
        .iter()
        .filter(|song| song.get("isDir").and_then(Value::as_bool) != Some(true))
        .filter_map(song_from_json)
        .enumerate()
        .map(|(index, song)| song_episode(song, Some(index as u32)))
        .collect()
}

fn song_episode(song: SongInfo, position: Option<u32>) -> NewEpisode {
    let guid = format!("{LINK_PREFIX}song?id={}", url::form_urlencoded::byte_serialize(song.id.as_bytes()).collect::<String>());
    let link = NavidromeLink::Song {
        id: song.id,
        suffix: song.suffix,
    }
    .link();
    NewEpisode {
        guid,
        title: song.title,
        description: song.album.unwrap_or_default(),
        duration_secs: song.duration_secs,
        media_url: Some(link),
        artist: Some(song.artist),
        position,
        ..NewEpisode::default()
    }
}

fn search_hits(body: &Value) -> Vec<SearchHit> {
    let result = body.get("searchResult3");
    let mut hits = Vec::new();
    for album in json_array(result.and_then(|r| r.get("album"))) {
        let Some(id) = text(album, "id") else {
            continue;
        };
        let title = text(album, "name").unwrap_or_else(|| "Album".to_string());
        let by = text(album, "artist");
        let detail = album
            .get("songCount")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
            .map(|n| count_detail(n as usize, "track"))
            .or_else(|| {
                album
                    .get("year")
                    .and_then(Value::as_u64)
                    .filter(|y| *y > 0)
                    .map(|y| y.to_string())
            });
        hits.push(SearchHit {
            kind: HitKind::Album,
            title,
            by,
            detail,
            link: NavidromeLink::Album(id).link(),
        });
    }
    for song in json_array(result.and_then(|r| r.get("song"))) {
        let Some(song) = song_from_json(song) else {
            continue;
        };
        let detail = song.duration_secs.map(clock);
        let link = NavidromeLink::Song {
            id: song.id,
            suffix: song.suffix,
        }
        .link();
        hits.push(SearchHit {
            kind: HitKind::Song,
            title: song.title,
            by: Some(song.artist),
            detail,
            link,
        });
    }
    hits
}

fn count_detail(n: usize, one: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {one}s")
    }
}

fn clock(secs: u32) -> String {
    let (hours, minutes, seconds) = (secs / 3600, secs / 60 % 60, secs % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

/// MD5 as Subsonic's token scheme asks. Kept here so the core needs no
/// extra dependency for the one hash it uses.
fn md5_hex(value: &str) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9,
        14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4,
        11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    let mut message = value.as_bytes().to_vec();
    let bit_len = (message.len() as u64).wrapping_mul(8);
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&bit_len.to_le_bytes());
    let mut state = [0x6745_2301u32, 0xefcd_ab89, 0x98ba_dcfe, 0x1032_5476];
    for chunk in message.chunks_exact(64) {
        let mut words = [0u32; 16];
        for (i, word) in words.iter_mut().enumerate() {
            *word = u32::from_le_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        let [mut a, mut b, mut c, mut d] = state;
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | (!b & d), i),
                16..=31 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let k = (((i + 1) as f64).sin().abs() * 4_294_967_296.0) as u32;
            let temp = f
                .wrapping_add(a)
                .wrapping_add(k)
                .wrapping_add(words[g]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(temp.rotate_left(S[i]));
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
    }
    state
        .iter()
        .flat_map(|word| word.to_le_bytes())
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn new_salt() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{SystemTime, UNIX_EPOCH};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let count = COUNTER.fetch_add(1, Ordering::Relaxed);
    format!("{:016x}", nanos ^ (std::process::id() as u64) << 32 ^ count)
}

pub fn search(http: &Http, config: Config, query: &str, limit: usize) -> Result<Vec<SearchHit>> {
    Client::new(http, config).search(query, limit)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn md5_matches_the_known_vectors() {
        assert_eq!(md5_hex(""), "d41d8cd98f00b204e9800998ecf8427e");
        assert_eq!(md5_hex("abc"), "900150983cd24fb0d6963f7d28e17f72");
        assert_eq!(md5_hex("secret1234"), md5_hex(&format!("secret{}", "1234")));
    }

    #[test]
    fn navidrome_links_round_trip() {
        let song = NavidromeLink::Song {
            id: "s 1&2".into(),
            suffix: Some("flac".into()),
        };
        assert_eq!(NavidromeLink::parse(&song.link()), Some(song));
        let album = NavidromeLink::Album("a/1".into());
        assert_eq!(NavidromeLink::parse(&album.link()), Some(album));
        let playlist = NavidromeLink::Playlist("p1".into());
        assert_eq!(NavidromeLink::parse(&playlist.link()), Some(playlist.clone()));
        assert!(playlist.is_collection());
        assert_eq!(
            NavidromeLink::parse("navidrome:library"),
            Some(NavidromeLink::Library)
        );
        assert!(NavidromeLink::Library.is_collection());
        assert_eq!(NavidromeLink::parse("navidrome:song"), None);
        assert_eq!(NavidromeLink::parse("https://example.com"), None);
        assert_eq!(
            NavidromeLink::parse("navidrome:song?id=7"),
            Some(NavidromeLink::Song {
                id: "7".into(),
                suffix: None
            })
        );
    }

    #[test]
    fn stream_url_is_signed_and_picks_the_format() {
        let http = Http::new();
        let client = Client::new(
            &http,
            Config {
                base_url: "music.example.org/".into(),
                user: "ada".into(),
                password: "secret".into(),
            },
        );
        let raw = client.stream_url("42", Some("flac")).unwrap();
        let url = Url::parse(&raw).unwrap();
        assert_eq!(url.host_str(), Some("music.example.org"));
        assert_eq!(url.path(), "/rest/stream");
        let query: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(query.get("u").map(String::as_str), Some("ada"));
        assert_eq!(query.get("id").map(String::as_str), Some("42"));
        assert_eq!(query.get("format").map(String::as_str), Some("raw"));
        assert_eq!(query.get("v").map(String::as_str), Some(API_VERSION));
        assert_eq!(query.get("c").map(String::as_str), Some(CLIENT_NAME));
        let salt = query.get("s").unwrap();
        assert_eq!(query.get("t").unwrap(), &md5_hex(&format!("secret{salt}")));
        assert!(!raw.contains("secret"));

        let mp3 = client.stream_url("7", Some("wma")).unwrap();
        assert!(mp3.contains("format=mp3"));
        let unknown = client.stream_url("8", None).unwrap();
        assert!(unknown.contains("format=mp3"));
        assert_eq!(
            client.config.normalised_base_url(),
            "https://music.example.org"
        );
        let http_base = Client::new(
            &http,
            Config {
                base_url: "http://192.168.1.10:4533".into(),
                user: "u".into(),
                password: "p".into(),
            },
        );
        assert_eq!(
            http_base.config.normalised_base_url(),
            "http://192.168.1.10:4533"
        );
    }

    #[test]
    fn parses_search_hits() {
        let body = json!({
            "subsonic-response": {
                "status": "ok",
                "searchResult3": {
                    "album": [
                        {"id": "a1", "name": "Lamplight", "artist": "The Lanterns", "songCount": 2, "year": 1999},
                        {"id": "a2", "name": "Second Crossing", "artist": "Tide", "year": 2021}
                    ],
                    "song": [
                        {"id": "s1", "title": "Harbor", "artist": "The Lanterns", "duration": 187, "suffix": "mp3"}
                    ]
                }
            }
        });
        let hits = search_hits(&body["subsonic-response"]);
        assert_eq!(hits.len(), 3);
        assert_eq!(hits[0].kind, HitKind::Album);
        assert_eq!(hits[0].title, "Lamplight");
        assert_eq!(hits[0].detail.as_deref(), Some("2 tracks"));
        assert_eq!(hits[1].detail.as_deref(), Some("2021"));
        assert_eq!(hits[2].kind, HitKind::Song);
        assert_eq!(hits[2].detail.as_deref(), Some("3:07"));
        assert_eq!(
            NavidromeLink::parse(&hits[2].link),
            Some(NavidromeLink::Song {
                id: "s1".into(),
                suffix: Some("mp3".into())
            })
        );
    }

    #[test]
    fn parses_album_and_playlist_songs() {
        let songs = [
            json!({"id": "s1", "title": "Lamplight", "artist": "The Lanterns", "album": "Lamplight", "duration": 3, "suffix": "mp3"}),
            json!({"id": "s2", "title": "Harbor", "artist": "The Lanterns", "duration": 0, "suffix": "flac"}),
        ];
        let episodes = episodes_from_songs(&songs);
        assert_eq!(episodes.len(), 2);
        assert_eq!(episodes[0].title, "Lamplight");
        assert_eq!(episodes[0].duration_secs, Some(3));
        assert_eq!(episodes[0].artist.as_deref(), Some("The Lanterns"));
        assert_eq!(episodes[0].position, Some(0));
        assert_eq!(episodes[1].position, Some(1));
        assert_eq!(
            NavidromeLink::parse(episodes[1].media_url.as_deref().unwrap()),
            Some(NavidromeLink::Song {
                id: "s2".into(),
                suffix: Some("flac".into())
            })
        );
        assert_eq!(episodes[0].guid, "navidrome:song?id=s1");
    }
}
