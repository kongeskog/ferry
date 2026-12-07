//! Pulling the audio out of a video page with yt-dlp.

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use anyhow::{Result, bail};
use serde::Deserialize;

use crate::proc;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JsRuntime {
    Deno(PathBuf),
    Node(PathBuf),
}

impl JsRuntime {
    fn argument(&self) -> String {
        match self {
            JsRuntime::Deno(path) => format!("deno:{}", path.display()),
            JsRuntime::Node(path) => format!("node:{}", path.display()),
        }
    }

    pub fn label(&self) -> &'static str {
        match self {
            JsRuntime::Deno(_) => "Deno",
            JsRuntime::Node(_) => "Node.js",
        }
    }
}

pub struct Request<'a> {
    pub ytdlp: &'a Path,
    pub ffmpeg: Option<&'a Path>,
    pub js_runtime: Option<&'a JsRuntime>,
    pub url: &'a str,
    /// Folder for the result and yt-dlp's temporary files.
    pub out_dir: &'a Path,
    /// File name without extension.
    pub stem: &'a str,
    pub vbr_quality: u8,
    /// When `url` is a search, how to choose among its results.
    pub pick: Option<Pick>,
}

/// Take the first of the first few search results that fits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pick {
    /// How many results to consider.
    pub among: u32,
    /// Acceptable length in seconds, if the wanted length is known.
    pub duration: Option<(u32, u32)>,
}

/// A YouTube Music search for songs, as a URL yt-dlp understands.
pub fn music_search_url(query: &str) -> String {
    let encoded: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
    format!("https://music.youtube.com/search?q={encoded}#songs")
}

/// The range of lengths that count as "the same recording" as one of
/// `seconds`: a few seconds either way, a little more for long pieces.
pub fn duration_window(seconds: u32) -> (u32, u32) {
    let slack = (seconds / 25).max(6);
    (seconds.saturating_sub(slack), seconds + slack)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Downloading { done: u64, total: Option<u64> },
    Converting,
}

/// What yt-dlp learned about the item.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Info {
    pub title: Option<String>,
    /// Artist if the site knows one, otherwise the uploader or channel.
    pub artist: Option<String>,
    pub album: Option<String>,
    pub duration_secs: Option<u32>,
    pub published_at: Option<i64>,
}

#[derive(Deserialize, Default)]
struct RawInfo {
    title: Option<String>,
    track: Option<String>,
    artist: Option<String>,
    artists: Option<Vec<String>>,
    album: Option<String>,
    uploader: Option<String>,
    channel: Option<String>,
    duration: Option<f64>,
    timestamp: Option<f64>,
    upload_date: Option<String>,
}

const PROGRESS_PREFIX: &str = "FERRY-DL";

/// Download `url` and leave `<out_dir>/<stem>.mp3` behind.
pub fn extract_audio(
    request: &Request<'_>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<(PathBuf, Info)> {
    std::fs::create_dir_all(request.out_dir)?;
    let template = request.out_dir.join(format!("{}.%(ext)s", request.stem));

    let mut cmd = proc::command(request.ytdlp);
    cmd.args(["--ignore-config", "--newline", "--no-colors", "--no-mtime"])
        .args(["--force-overwrites", "--no-warnings"])
        .args(["-f", "bestaudio/best", "-x", "--audio-format", "mp3"])
        .arg("--audio-quality")
        .arg(request.vbr_quality.to_string())
        .args(["--embed-metadata", "--embed-thumbnail"])
        .args(["--convert-thumbnails", "jpg"])
        .args(["--write-info-json", "--no-write-playlist-metafiles"])
        .arg("--progress-template")
        .arg(format!(
            "download:{PROGRESS_PREFIX} %(progress.downloaded_bytes)s \
             %(progress.total_bytes)s %(progress.total_bytes_estimate)s"
        ));
    match request.pick {
        // Go through the results and stop at the first one that is taken.
        Some(pick) => {
            cmd.arg("--playlist-end").arg(pick.among.to_string());
            cmd.args(["--max-downloads", "1"]);
            if let Some((shortest, longest)) = pick.duration {
                cmd.arg("--match-filter")
                    .arg(format!("duration>={shortest} & duration<={longest}"));
            }
        }
        None => {
            cmd.arg("--no-playlist");
        }
    }
    if let Some(ffmpeg) = request.ffmpeg {
        cmd.arg("--ffmpeg-location").arg(ffmpeg);
    }
    if let Some(runtime) = request.js_runtime {
        cmd.arg("--js-runtimes").arg(runtime.argument());
    }
    cmd.arg("-o").arg(&template).arg("--").arg(request.url);

    let result = proc::run_streaming(cmd, cancel, |line| {
        if let Some(update) = parse_progress_line(line) {
            progress(update);
        }
    });

    let info_path = request.out_dir.join(format!("{}.info.json", request.stem));
    let info = read_info(&info_path);
    let _ = std::fs::remove_file(&info_path);

    let finished = match result {
        Ok(finished) => finished,
        Err(err) => {
            remove_leftovers(request.out_dir, request.stem, None);
            return Err(err);
        }
    };

    let output = request.out_dir.join(format!("{}.mp3", request.stem));
    // With `--max-downloads` yt-dlp reports "stopped early" even though it
    // did what was asked, so the file is the evidence that counts.
    let succeeded = output.is_file() && (finished.success || request.pick.is_some());
    if !succeeded {
        remove_leftovers(request.out_dir, request.stem, None);
        if request.pick.is_some() && finished.success {
            return Err(NoMatch.into());
        }
        bail!("{}", explain_failure(&finished.tail));
    }
    remove_leftovers(request.out_dir, request.stem, Some(&output));
    Ok((output, info))
}

/// Marker error: a search finished without any result that fitted.
#[derive(Debug)]
pub struct NoMatch;

impl std::fmt::Display for NoMatch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Couldn't find a matching recording.")
    }
}

impl std::error::Error for NoMatch {}

/// One item of a playlist, as listed without downloading anything.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ListedItem {
    pub id: String,
    pub url: String,
    pub title: String,
    pub duration_secs: Option<u32>,
    /// Channel or uploader.
    pub by: Option<String>,
    pub thumbnail: Option<String>,
    /// Publication time; approximate ("3 weeks ago") when it comes from a
    /// channel listing.
    pub timestamp: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Listing {
    pub title: String,
    pub by: Option<String>,
    pub description: String,
    pub thumbnail: Option<String>,
    pub items: Vec<ListedItem>,
    /// How many the source says there are (the listing may be cut short).
    pub total: Option<usize>,
}

#[derive(Deserialize, Default)]
struct RawThumbnail {
    url: Option<String>,
    width: Option<u32>,
}

#[derive(Deserialize, Default)]
struct RawListed {
    id: Option<String>,
    url: Option<String>,
    title: Option<String>,
    duration: Option<f64>,
    channel: Option<String>,
    uploader: Option<String>,
    timestamp: Option<f64>,
    #[serde(default)]
    thumbnails: Vec<RawThumbnail>,
}

#[derive(Deserialize, Default)]
struct RawListing {
    #[serde(rename = "_type")]
    kind: Option<String>,
    title: Option<String>,
    channel: Option<String>,
    uploader: Option<String>,
    description: Option<String>,
    playlist_count: Option<usize>,
    #[serde(default)]
    thumbnails: Vec<RawThumbnail>,
    #[serde(default)]
    entries: Vec<Option<RawListed>>,
}

/// The thumbnail closest to (and preferably at least) `wanted` pixels wide.
fn pick_thumbnail(thumbnails: &[RawThumbnail], wanted: u32) -> Option<String> {
    let usable = || thumbnails.iter().filter(|t| t.url.is_some());
    usable()
        .filter(|t| t.width.is_some_and(|w| w >= wanted))
        .min_by_key(|t| t.width)
        .or_else(|| usable().max_by_key(|t| t.width.unwrap_or(0)))
        .and_then(|t| t.url.clone())
}

/// List what a playlist (or channel tab, or search) contains, without
/// downloading. `Ok(None)` means the page is a single item, not a list.
pub fn list_playlist(
    ytdlp: &Path,
    url: &str,
    limit: usize,
    approximate_dates: bool,
) -> Result<Option<Listing>> {
    let mut cmd = proc::command(ytdlp);
    cmd.args(["--ignore-config", "--no-warnings", "--flat-playlist"])
        .arg("--dump-single-json")
        .arg("--playlist-end")
        .arg(limit.to_string());
    if approximate_dates {
        cmd.args(["--extractor-args", "youtubetab:approximate_date"]);
    }
    cmd.arg("--").arg(url);
    let out = proc::capture(&mut cmd)?;
    if !out.success {
        let tail: Vec<String> = out.stderr.lines().map(str::to_string).collect();
        bail!("{}", explain_failure(&tail));
    }
    parse_listing(&out.stdout)
}

fn parse_listing(json: &str) -> Result<Option<Listing>> {
    let raw: RawListing = serde_json::from_str(json.trim())
        .map_err(|_| anyhow::anyhow!("yt-dlp returned something unexpected for that link."))?;
    if raw.kind.as_deref() != Some("playlist") {
        return Ok(None);
    }
    let clean = |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let items: Vec<ListedItem> = raw
        .entries
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let url = clean(entry.url)?;
            let title = clean(entry.title)?;
            // Deleted and private videos stay in playlists as stubs.
            if matches!(title.as_str(), "[Deleted video]" | "[Private video]") {
                return None;
            }
            Some(ListedItem {
                id: clean(entry.id).unwrap_or_else(|| url.clone()),
                url,
                title,
                duration_secs: entry.duration.map(|d| d.round() as u32).filter(|d| *d > 0),
                by: clean(entry.channel).or_else(|| clean(entry.uploader)),
                thumbnail: pick_thumbnail(&entry.thumbnails, 240),
                timestamp: entry.timestamp.map(|t| t as i64),
            })
        })
        .collect();
    Ok(Some(Listing {
        title: clean(raw.title).unwrap_or_else(|| "Playlist".to_string()),
        by: clean(raw.channel).or_else(|| clean(raw.uploader)),
        description: clean(raw.description).unwrap_or_default(),
        thumbnail: pick_thumbnail(&raw.thumbnails, 400)
            .or_else(|| items.first().and_then(|item| item.thumbnail.clone())),
        total: raw.playlist_count,
        items,
    }))
}

/// Delete temporary files yt-dlp left next to the result (thumbnails,
/// partial downloads), keeping `keep`.
fn remove_leftovers(dir: &Path, stem: &str, keep: Option<&Path>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let prefix = format!("{stem}.");
    for entry in entries.flatten() {
        let path = entry.path();
        let ours = entry.file_name().to_string_lossy().starts_with(&prefix);
        if ours && Some(path.as_path()) != keep {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn read_info(path: &Path) -> Info {
    let raw: RawInfo = std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default();
    info_from_raw(raw)
}

fn info_from_raw(raw: RawInfo) -> Info {
    let clean = |s: Option<String>| s.map(|s| s.trim().to_string()).filter(|s| !s.is_empty());
    let artist = clean(raw.artist)
        .or_else(|| raw.artists.and_then(|a| clean(a.into_iter().next())))
        .or_else(|| clean(raw.channel))
        .or_else(|| clean(raw.uploader))
        // YouTube Music's auto-generated channels are named "Artist - Topic".
        .map(|a| a.strip_suffix(" - Topic").map(str::to_string).unwrap_or(a));
    let published_at = raw.timestamp.map(|t| t as i64).or_else(|| {
        let date = chrono::NaiveDate::parse_from_str(raw.upload_date.as_deref()?, "%Y%m%d").ok()?;
        Some(date.and_hms_opt(12, 0, 0)?.and_utc().timestamp())
    });
    Info {
        title: clean(raw.track).or_else(|| clean(raw.title)),
        artist,
        album: clean(raw.album),
        duration_secs: raw.duration.map(|d| d.round() as u32).filter(|d| *d > 0),
        published_at,
    }
}

pub fn parse_progress_line(line: &str) -> Option<Progress> {
    let line = line.trim();
    if let Some(rest) = line.strip_prefix(PROGRESS_PREFIX) {
        let mut fields = rest.split_whitespace().map(|f| f.parse::<f64>().ok());
        let done = fields.next()??;
        let total = fields.next().flatten().or_else(|| fields.next().flatten());
        return Some(Progress::Downloading {
            done: done as u64,
            total: total.map(|t| t as u64).filter(|t| *t > 0),
        });
    }
    if line.starts_with("[ExtractAudio]") {
        return Some(Progress::Converting);
    }
    None
}

/// Turn yt-dlp's last words into something worth showing.
pub fn explain_failure(tail: &[String]) -> String {
    let error = tail
        .iter()
        .rev()
        .find(|line| line.trim_start().starts_with("ERROR:"))
        .map(|line| {
            line.trim_start()
                .trim_start_matches("ERROR:")
                .trim()
                .to_string()
        });
    let Some(error) = error else {
        return "The download didn't finish. Try again; if it keeps failing, update yt-dlp in \
                Settings."
            .to_string();
    };
    let lower = error.to_lowercase();
    if lower.contains("unsupported url") {
        "Couldn't find any audio or video on that page.".to_string()
    } else if lower.contains("not a bot") || lower.contains("sign in to confirm") {
        "The site wants a sign-in for this one (a bot check). Try again later.".to_string()
    } else if lower.contains("private video") || lower.contains("members-only") {
        "This video is private or for members only.".to_string()
    } else if lower.contains("video unavailable") || lower.contains("has been removed") {
        "This video is no longer available.".to_string()
    } else if lower.contains("not available in your country") || lower.contains("geo") {
        "This one isn't available in your region.".to_string()
    } else if lower.contains("ffmpeg") && lower.contains("not found") {
        "ffmpeg is missing. Open Settings and run the tool setup.".to_string()
    } else if lower.contains("http error 403") || lower.contains("unable to extract") {
        format!(
            "The site refused the download. Updating yt-dlp in Settings usually fixes this. ({})",
            shorten(&error)
        )
    } else if lower.contains("getaddrinfo")
        || lower.contains("timed out")
        || lower.contains("connection")
    {
        "Couldn't reach the site. Check your internet connection.".to_string()
    } else {
        shorten(&error)
    }
}

fn shorten(message: &str) -> String {
    // yt-dlp prefixes messages with "[extractor] id: ".
    let message = match message.split_once("] ") {
        Some((head, rest)) if head.starts_with('[') => match rest.split_once(": ") {
            Some((id, text)) if !id.contains(' ') => text,
            _ => rest,
        },
        _ => message,
    };
    let mut text: String = message.chars().take(220).collect();
    if message.chars().count() > 220 {
        text.push('…');
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_template_lines() {
        assert_eq!(
            parse_progress_line("FERRY-DL 1048576 4194304 NA"),
            Some(Progress::Downloading {
                done: 1_048_576,
                total: Some(4_194_304)
            })
        );
        assert_eq!(
            parse_progress_line("FERRY-DL 2048 NA 8000.5"),
            Some(Progress::Downloading {
                done: 2048,
                total: Some(8000)
            })
        );
        assert_eq!(
            parse_progress_line("FERRY-DL 2048 NA NA"),
            Some(Progress::Downloading {
                done: 2048,
                total: None
            })
        );
        assert_eq!(
            parse_progress_line("[ExtractAudio] Destination: 12.mp3"),
            Some(Progress::Converting)
        );
        assert_eq!(
            parse_progress_line("[youtube] abc: Downloading webpage"),
            None
        );
        assert_eq!(parse_progress_line("FERRY-DL NA NA NA"), None);
    }

    #[test]
    fn info_prefers_music_metadata() {
        let raw: RawInfo = serde_json::from_str(
            r#"{"title": "Artist - Song (Official Video)", "track": "Song",
                "artists": ["Artist", "Other"], "album": "Album", "uploader": "ArtistVEVO",
                "duration": 213.4, "upload_date": "20240131", "formats": [{"x": 1}]}"#,
        )
        .unwrap();
        let info = info_from_raw(raw);
        assert_eq!(info.title.as_deref(), Some("Song"));
        assert_eq!(info.artist.as_deref(), Some("Artist"));
        assert_eq!(info.album.as_deref(), Some("Album"));
        assert_eq!(info.duration_secs, Some(213));
        assert_eq!(
            crate::naming::date_stamp(info.published_at.unwrap()).as_deref(),
            Some("2024-01-31")
        );
    }

    #[test]
    fn info_falls_back_to_the_channel() {
        let raw: RawInfo = serde_json::from_str(
            r#"{"title": "A talk", "channel": "Some Artist - Topic", "uploader": "x", "timestamp": 1700000000}"#,
        )
        .unwrap();
        let info = info_from_raw(raw);
        assert_eq!(info.title.as_deref(), Some("A talk"));
        assert_eq!(info.artist.as_deref(), Some("Some Artist"));
        assert_eq!(info.published_at, Some(1_700_000_000));
        assert_eq!(info_from_raw(RawInfo::default()), Info::default());
    }

    #[test]
    fn playlists_are_listed_from_yt_dlp_json() {
        let json = r#"{"_type": "playlist", "title": "Videos", "channel": "Some Channel",
            "playlist_count": 216,
            "thumbnails": [{"url": "https://x/avatar.jpg", "width": 900}],
            "entries": [
              {"_type": "url", "id": "abc", "url": "https://www.youtube.com/watch?v=abc",
               "title": "First", "duration": 2667.0, "channel": "Some Channel", "timestamp": 1794614400,
               "thumbnails": [{"url": "https://x/s.jpg", "width": 168}, {"url": "https://x/m.jpg", "width": 246},
                              {"url": "https://x/l.jpg", "width": 336}]},
              null,
              {"id": "gone", "url": "https://www.youtube.com/watch?v=gone", "title": "[Deleted video]"},
              {"id": "def", "url": "https://www.youtube.com/watch?v=def", "title": "Second",
               "duration": null, "uploader": "Uploader", "thumbnails": []}
            ]}"#;
        let listing = parse_listing(json).unwrap().unwrap();
        assert_eq!(listing.title, "Videos");
        assert_eq!(listing.by.as_deref(), Some("Some Channel"));
        assert_eq!(listing.total, Some(216));
        assert_eq!(listing.items.len(), 2, "stubs and gaps are skipped");
        let first = &listing.items[0];
        assert_eq!(first.id, "abc");
        assert_eq!(first.duration_secs, Some(2667));
        assert_eq!(first.timestamp, Some(1_794_614_400));
        assert_eq!(
            first.thumbnail.as_deref(),
            Some("https://x/m.jpg"),
            "smallest that is big enough"
        );
        assert_eq!(listing.items[1].by.as_deref(), Some("Uploader"));
        assert_eq!(listing.items[1].duration_secs, None);

        // A single video is not a list.
        assert_eq!(
            parse_listing(r#"{"_type": "video", "id": "x", "title": "One"}"#).unwrap(),
            None
        );
        assert!(parse_listing("not json").is_err());
    }

    #[test]
    fn searches_and_length_windows() {
        assert_eq!(
            music_search_url("Björk & Friends: It's Oh So Quiet"),
            "https://music.youtube.com/search?q=Bj%C3%B6rk+%26+Friends%3A+It%27s+Oh+So+Quiet#songs"
        );
        assert_eq!(duration_window(208), (200, 216));
        assert_eq!(duration_window(60), (54, 66));
        assert_eq!(duration_window(3), (0, 9));
    }

    #[test]
    fn failures_are_explained() {
        let tail = |s: &str| vec!["[generic] Extracting URL".to_string(), s.to_string()];
        assert_eq!(
            explain_failure(&tail("ERROR: Unsupported URL: https://example.com/")),
            "Couldn't find any audio or video on that page."
        );
        assert!(
            explain_failure(&tail("ERROR: [youtube] abc: Private video. Sign in"))
                .contains("private")
        );
        assert_eq!(
            explain_failure(&tail("ERROR: [vimeo] 123: Something odd happened")),
            "Something odd happened"
        );
        assert!(explain_failure(&[]).contains("didn't finish"));
    }
}
