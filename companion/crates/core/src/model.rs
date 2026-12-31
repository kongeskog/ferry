//! Plain data types shared by the engine and the UI.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

pub type FeedId = i64;
pub type EpisodeId = i64;
pub type PlaylistId = i64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Playlist {
    pub id: PlaylistId,
    pub name: String,
    pub track_count: u32,
    pub on_device_count: u32,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedKind {
    /// A feed whose items carry audio (or video) files directly.
    Podcast,
    /// A YouTube channel; audio comes through yt-dlp.
    YouTube,
    /// A playlist listed with yt-dlp (YouTube, SoundCloud, Bandcamp…).
    Playlist,
    /// A Spotify playlist or album. Spotify supplies the track list; the
    /// audio is found on YouTube Music.
    Spotify,
    /// An album or playlist from a Navidrome/Subsonic server.
    Navidrome,
    /// Anything else: items only link to web pages.
    Other,
}

impl FeedKind {
    pub fn as_str(self) -> &'static str {
        match self {
            FeedKind::Podcast => "podcast",
            FeedKind::YouTube => "youtube",
            FeedKind::Playlist => "playlist",
            FeedKind::Spotify => "spotify",
            FeedKind::Navidrome => "navidrome",
            FeedKind::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "podcast" => FeedKind::Podcast,
            "youtube" => FeedKind::YouTube,
            "playlist" => FeedKind::Playlist,
            "spotify" => FeedKind::Spotify,
            "navidrome" => FeedKind::Navidrome,
            _ => FeedKind::Other,
        }
    }
}

impl FeedKind {
    /// A fixed list of tracks, as opposed to a show that publishes episodes.
    pub fn is_collection(self) -> bool {
        matches!(self, FeedKind::Playlist | FeedKind::Spotify | FeedKind::Navidrome)
    }
}

#[derive(Debug, Clone)]
pub struct Feed {
    pub id: FeedId,
    pub url: String,
    pub title: String,
    pub description: String,
    pub site_url: Option<String>,
    pub image_url: Option<String>,
    /// Small local thumbnail of the cover art, if it has been fetched.
    pub image_path: Option<PathBuf>,
    pub kind: FeedKind,
    pub last_refreshed: Option<i64>,
    pub last_error: Option<String>,
    pub episode_count: u32,
    pub new_count: u32,
    pub downloaded_count: u32,
}

impl Feed {
    /// The sidebar-sized version of the cover thumbnail.
    pub fn small_image_path(&self) -> Option<PathBuf> {
        let small = crate::feeds::small_artwork_path(self.image_path.as_deref()?);
        small.is_file().then_some(small)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EpisodeState {
    /// Known, not on this computer.
    Available,
    /// Waiting for a download slot.
    Queued,
    Downloading,
    /// Downloaded; being converted or tagged.
    Processing,
    Downloaded,
    Failed,
}

impl EpisodeState {
    pub fn as_str(self) -> &'static str {
        match self {
            EpisodeState::Available => "available",
            EpisodeState::Queued => "queued",
            EpisodeState::Downloading => "downloading",
            EpisodeState::Processing => "processing",
            EpisodeState::Downloaded => "downloaded",
            EpisodeState::Failed => "failed",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "queued" => EpisodeState::Queued,
            "downloading" => EpisodeState::Downloading,
            "processing" => EpisodeState::Processing,
            "downloaded" => EpisodeState::Downloaded,
            "failed" => EpisodeState::Failed,
            _ => EpisodeState::Available,
        }
    }

    /// True while the engine is working on the episode.
    pub fn is_busy(self) -> bool {
        matches!(
            self,
            EpisodeState::Queued | EpisodeState::Downloading | EpisodeState::Processing
        )
    }
}

#[derive(Debug, Clone)]
pub struct Episode {
    pub id: EpisodeId,
    /// `None` for one-off downloads and for episodes kept after unsubscribing.
    pub feed_id: Option<FeedId>,
    /// Show or artist name: the feed title, or what yt-dlp reported.
    pub show: String,
    pub guid: String,
    pub title: String,
    pub description: String,
    /// Unix seconds.
    pub published_at: Option<i64>,
    pub duration_secs: Option<u32>,
    /// Direct link to an audio/video file, when the feed provides one.
    pub media_url: Option<String>,
    pub media_type: Option<String>,
    /// Web page for the item (used with yt-dlp when there is no media file).
    pub page_url: Option<String>,
    pub size_bytes: Option<u64>,
    pub state: EpisodeState,
    pub local_path: Option<PathBuf>,
    pub error: Option<String>,
    /// Where the file is on the phone, once it has been sent.
    pub device_path: Option<String>,
    pub is_new: bool,
    /// The performer, for a track in a playlist.
    pub artist: Option<String>,
    /// What kind of subscription this belongs to, if any.
    pub feed_kind: Option<FeedKind>,
    /// Small local thumbnail, once fetched.
    pub image_path: Option<PathBuf>,
    /// The user asked for this to be taken off the phone while it was
    /// unplugged; it happens the next time the phone is connected.
    pub remove_pending: bool,
    /// An outdated copy on the phone, replaced at the next send.
    pub stale_device_path: Option<String>,
    /// Unix seconds when this episode was last downloaded by Ferry.
    pub downloaded_at: Option<i64>,
    /// Marked listened in Kompakt Music on the phone.
    pub listened: bool,
    /// Saved playback position in seconds from Kompakt Music on the phone.
    pub playback_pos_secs: u32,
}

impl Episode {
    pub fn on_device(&self) -> bool {
        self.device_path.is_some()
    }

    pub fn in_progress(&self) -> bool {
        !self.listened && self.playback_pos_secs > 0
    }

    /// True for podcasts, talk shows, YouTube episodes, and audiobooks
    /// (as opposed to music tracks played on repeat).
    pub fn is_podcast_like(&self) -> bool {
        if let Some(path) = self.device_path.as_deref() {
            if path.contains("/Podcasts/") || path.contains("/Audiobooks/") {
                return true;
            }
            if path.contains("/Music/") {
                return false;
            }
        }
        match self.feed_kind {
            Some(FeedKind::Podcast | FeedKind::YouTube | FeedKind::Other) => true,
            Some(FeedKind::Spotify | FeedKind::Playlist | FeedKind::Navidrome) => false,
            None => self.duration_secs.is_some_and(|secs| secs >= 20 * 60),
        }
    }

    /// On this computer and not yet on the phone.
    pub fn waiting_for_device(&self) -> bool {
        self.state == EpisodeState::Downloaded && self.device_path.is_none()
    }

    /// Who it is by: the track's artist, or the show.
    pub fn by(&self) -> &str {
        self.artist
            .as_deref()
            .filter(|a| !a.is_empty())
            .unwrap_or(&self.show)
    }

    /// True for a track of a playlist or album.
    pub fn is_track(&self) -> bool {
        self.feed_kind.is_some_and(FeedKind::is_collection)
    }

    /// Web address to open this item on its source site (YouTube, Spotify,
    /// podcast page…), if one is known.
    pub fn open_url(&self) -> Option<String> {
        if let Some(page) = self.page_url.as_deref() {
            if let Some(song) = crate::search::SongLink::parse(page) {
                let query = if song.artist.is_empty() {
                    song.title
                } else {
                    format!("{} {}", song.artist, song.title)
                };
                return Some(crate::ytdlp::music_search_url(&query));
            }
            if let Some(spotify) = crate::spotify::SpotifyLink::parse(page) {
                return Some(spotify.url());
            }
            if page.starts_with("http://") || page.starts_with("https://") {
                return Some(page.to_string());
            }
        }
        self.media_url
            .as_deref()
            .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
            .map(str::to_string)
    }
}

/// An episode as read from a feed, before it is stored.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewEpisode {
    pub guid: String,
    pub title: String,
    pub description: String,
    pub published_at: Option<i64>,
    pub duration_secs: Option<u32>,
    pub media_url: Option<String>,
    pub media_type: Option<String>,
    pub page_url: Option<String>,
    pub size_bytes: Option<u64>,
    pub artist: Option<String>,
    /// Address of a thumbnail for this item.
    pub image_url: Option<String>,
    /// Place in a playlist (0-based); `None` for dated episodes.
    pub position: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AudioQuality {
    High,
    Standard,
    Compact,
}

impl AudioQuality {
    /// LAME VBR quality (`-q:a` / yt-dlp `--audio-quality`): lower is better.
    pub fn vbr(self) -> u8 {
        match self {
            AudioQuality::High => 0,
            AudioQuality::Standard => 3,
            AudioQuality::Compact => 6,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            AudioQuality::High => "High (about 245 kbps)",
            AudioQuality::Standard => "Standard (about 175 kbps)",
            AudioQuality::Compact => "Compact (about 115 kbps)",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeChoice {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Where downloaded audio is kept on this computer.
    pub library_dir: PathBuf,
    /// Folder on the phone, relative to its internal storage.
    pub device_dir: String,
    /// Put each show in its own folder on the phone.
    pub device_subfolders: bool,
    /// Sort what goes to the phone into its Music and Podcasts folders,
    /// instead of putting everything under `device_dir`.
    pub device_categories: bool,
    /// Keep the audio on this computer after it has reached the phone.
    /// Off by default: the computer is only a stop on the way.
    pub keep_local_copy: bool,
    /// Send to the phone as soon as a download finishes, or as soon as the
    /// phone is plugged in.
    pub auto_send: bool,
    /// Put the date in front of episode titles and file names.
    pub date_prefix_titles: bool,
    /// Leave YouTube Shorts out of channel subscriptions.
    pub skip_shorts: bool,
    /// Reach the phone over Wi-Fi when the cable is not plugged in.
    pub wifi: bool,
    /// Quality used when audio has to be converted to MP3.
    pub quality: AudioQuality,
    pub theme: ThemeChoice,
    /// Navidrome/Subsonic server address, username and password. Empty when
    /// no server is set up.
    pub navidrome_url: String,
    pub navidrome_user: String,
    pub navidrome_password: String,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            library_dir: PathBuf::new(),
            device_dir: "Music".into(),
            device_subfolders: true,
            device_categories: true,
            keep_local_copy: false,
            auto_send: true,
            date_prefix_titles: false,
            skip_shorts: true,
            wifi: false,
            quality: AudioQuality::Standard,
            theme: ThemeChoice::System,
            navidrome_url: String::new(),
            navidrome_user: String::new(),
            navidrome_password: String::new(),
        }
    }
}

/// What the phone connection looks like right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceStatus {
    /// adb itself could not be found.
    NoAdb,
    Disconnected,
    /// Plugged in, but the "Allow USB debugging?" prompt has not been accepted.
    Unauthorized,
    Connected(DeviceInfo),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub serial: String,
    pub model: String,
    pub free_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
}

impl DeviceInfo {
    /// True when the phone is reached over the network, not the cable.
    /// adb names such a connection by its address (`192.168.1.20:5555`) or,
    /// for Android's own wireless debugging, by a `._adb-tls-connect` name.
    pub fn over_wifi(&self) -> bool {
        self.serial.contains(':') || self.serial.contains("._adb")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Downloading,
    Converting,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeKind {
    Info,
    Success,
    Error,
}

/// Result of looking at a link the user pasted.
#[derive(Debug, Clone)]
pub enum Resolved {
    Feed(FeedPreview),
    Media(MediaPreview),
}

#[derive(Debug, Clone)]
pub struct FeedPreview {
    pub url: String,
    pub title: String,
    pub description: String,
    pub image_url: Option<String>,
    pub kind: FeedKind,
    pub episode_count: usize,
    pub latest_title: Option<String>,
    pub already_subscribed: bool,
    /// Something worth knowing before subscribing.
    pub note: Option<String>,
}

#[derive(Debug, Clone)]
pub struct MediaPreview {
    pub url: String,
    /// Human-readable source, such as "youtube.com".
    pub source: String,
    /// True when the link points straight at an audio/video file.
    pub direct: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ToolsStatus {
    pub ytdlp: Option<String>,
    pub ffmpeg: bool,
    pub js_runtime: Option<String>,
    pub adb: bool,
}

impl ToolsStatus {
    /// Everything needed to pull audio out of video sites is present.
    pub fn media_ready(&self) -> bool {
        self.ytdlp.is_some() && self.ffmpeg && self.js_runtime.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolsActivity {
    Idle,
    /// Downloading or unpacking a tool.
    Working {
        label: String,
        done: u64,
        total: Option<u64>,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TransferState {
    pub active: bool,
    pub current: Option<EpisodeId>,
    /// 1-based position of the current file.
    pub index: usize,
    pub count: usize,
    pub done_bytes: u64,
    pub total_bytes: u64,
}

/// Messages from the engine to whoever is listening (the UI or `ferryctl`).
#[derive(Debug, Clone)]
pub enum Event {
    /// The list of feeds, or their counters, changed.
    FeedsChanged,
    /// Playlists or their tracks changed.
    PlaylistsChanged,
    /// A new subscription was added.
    Subscribed(FeedId),
    /// Episodes were added or removed; lists should be reloaded.
    EpisodesChanged,
    /// One episode's stored fields changed.
    EpisodeChanged(EpisodeId),
    Progress {
        id: EpisodeId,
        phase: Phase,
        done: u64,
        total: Option<u64>,
    },
    /// Number of feeds currently being refreshed.
    Refreshing(usize),
    Device(DeviceStatus),
    Transfer(TransferState),
    Tools {
        status: ToolsStatus,
        activity: ToolsActivity,
    },
    /// Some results of a search by name. They arrive a source at a time;
    /// `done` marks the last (possibly empty) batch.
    Searched {
        request_id: u64,
        hits: Vec<crate::search::SearchHit>,
        done: bool,
    },
    Resolved {
        request_id: u64,
        result: Result<Resolved, String>,
    },
    Notice {
        kind: NoticeKind,
        message: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stub_episode(page_url: Option<&str>, media_url: Option<&str>) -> Episode {
        Episode {
            id: 1,
            feed_id: None,
            show: String::new(),
            guid: "g".into(),
            title: "T".into(),
            description: String::new(),
            published_at: None,
            duration_secs: None,
            media_url: media_url.map(str::to_string),
            media_type: None,
            page_url: page_url.map(str::to_string),
            size_bytes: None,
            state: EpisodeState::Available,
            local_path: None,
            error: None,
            device_path: None,
            is_new: false,
            artist: None,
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
    fn open_urls_cover_youtube_spotify_songs_and_podcasts() {
        assert_eq!(
            stub_episode(Some("https://www.youtube.com/watch?v=abc"), None)
                .open_url()
                .as_deref(),
            Some("https://www.youtube.com/watch?v=abc")
        );
        assert_eq!(
            stub_episode(Some("spotify:track:37i9dQZF1DXcBWIGoYBM5M"), None)
                .open_url()
                .as_deref(),
            Some("https://open.spotify.com/track/37i9dQZF1DXcBWIGoYBM5M")
        );
        assert_eq!(
            stub_episode(
                Some("https://open.spotify.com/track/37i9dQZF1DXcBWIGoYBM5M"),
                None
            )
            .open_url()
            .as_deref(),
            Some("https://open.spotify.com/track/37i9dQZF1DXcBWIGoYBM5M")
        );
        assert_eq!(
            stub_episode(Some("ferry-song:?artist=Bazzi&title=Mine&secs=131"), None)
                .open_url()
                .as_deref(),
            Some("https://music.youtube.com/search?q=Bazzi+Mine#songs")
        );
        assert_eq!(
            stub_episode(
                Some("https://lexfridman.com/ep"),
                Some("https://cdn.example/ep.mp3")
            )
            .open_url()
            .as_deref(),
            Some("https://lexfridman.com/ep")
        );
        assert_eq!(
            stub_episode(None, Some("https://cdn.example/ep.mp3"))
                .open_url()
                .as_deref(),
            Some("https://cdn.example/ep.mp3")
        );
        assert_eq!(stub_episode(None, None).open_url(), None);
    }
}
