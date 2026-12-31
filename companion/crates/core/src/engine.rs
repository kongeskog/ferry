//! The engine ties everything together. The UI calls its methods (which
//! return immediately) and listens for [`Event`]s; all slow work happens on
//! the engine's own threads.
//!
//! The phone is where audio is meant to end up. A download is fetched to
//! this computer, sent on as soon as the phone is connected, and (unless the
//! user asked to keep copies) removed here once it has arrived. What is on
//! the phone is remembered while it is unplugged and checked against the
//! phone itself each time it is plugged in.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use async_channel::{Receiver, Sender};

use crate::device::{self, Adb};
use crate::feeds::{self, FetchedFeed};
use crate::http::Http;
use crate::media::looks_like_mp3;
use crate::model::*;
use crate::naming;
use crate::navidrome::{self, Client as NavidromeClient, Config as NavidromeConfig, NavidromeLink};
use crate::paths::Paths;
use crate::playlist;
use crate::proc::is_cancelled;
use crate::resolve::{self, Found};
use crate::search::{self, SearchHit, SongLink};
use crate::spotify::{self, SpotifyKind, SpotifyLink};
use crate::store::{FeedMeta, Store};
use crate::tags::{self, TagInfo};
use crate::tools::Tools;
use crate::ytdlp::{self, JsRuntime};
use crate::{convert, download};

const MAX_DOWNLOADS: usize = 2;
const REFRESH_WORKERS: usize = 4;
const THUMBNAIL_WORKERS: usize = 4;
const DEVICE_POLL: Duration = Duration::from_secs(3);
/// How often to retry syncing while the phone is connected but not yet ready
/// (for instance, still locked after a restart).
const SYNC_RETRY: Duration = Duration::from_secs(5);
/// How often to try the phone's Wi-Fi address while it is not attached.
const WIFI_RETRY: Duration = Duration::from_secs(20);
/// Key under which the phone's Wi-Fi address is remembered.
const WIFI_ADDRESS: &str = "wifi_address";
/// Key under which Ferry remembers the `.m3u8` filenames it manages on the phone.
const MANAGED_PLAYLISTS: &str = "managed_playlists";
/// Playback progress and listened snapshot mirrored by Kompakt Music.
const PLAYBACK_STATE_REMOTE: &str = "/storage/emulated/0/Music/.kompakt-music-state.json";
/// Publication/upload dates pushed by Ferry so Kompakt Music shows real release dates
/// even for previously synced audio files.
const FERRY_METADATA_REMOTE: &str = "/storage/emulated/0/Music/.ferry-metadata.json";
const AUTO_REFRESH: Duration = Duration::from_secs(30 * 60);
/// Room left untouched on the phone.
const DEVICE_HEADROOM: u64 = 64 * 1024 * 1024;
const SINGLES_FOLDER: &str = "Singles";
/// Prefix for standalone audio files discovered on the phone with no matching
/// subscription entry.
const DEVICE_GUID_PREFIX: &str = "device:";
/// The phone's own folders for listening. Its player lists what Android's
/// media library marks as music, a podcast or an audiobook, and that mark
/// comes from which of these a file is under.
const MUSIC_DIR: &str = "Music";
const PODCASTS_DIR: &str = "Podcasts";
const AUDIOBOOKS_DIR: &str = "Audiobooks";
/// A one-off this long is taken to be talk rather than a song.
const LONG_LISTEN_SECS: u32 = 20 * 60;
/// The most tracks listed from one playlist.
const PLAYLIST_LIMIT: usize = 500;
/// How far back a YouTube channel is listed (its feed only has 15 videos).
const CHANNEL_HISTORY: usize = 60;
/// Thumbnails fetched per feed in one go; the rest follow at the next refresh.
const THUMBNAILS_PER_PASS: u32 = 150;

#[derive(Clone)]
pub struct Engine {
    inner: Arc<Inner>,
}

#[derive(Default)]
struct Queue {
    pending: VecDeque<EpisodeId>,
    active: HashMap<EpisodeId, Arc<AtomicBool>>,
}

/// What a subscription contains right now, wherever it came from.
struct Listing {
    /// The address the subscription is stored under.
    url: String,
    meta: FeedMeta,
    episodes: Vec<NewEpisode>,
    /// HTTP cache validators, for sources that are plain feeds.
    validators: Option<(Option<String>, Option<String>)>,
    /// Items that should no longer be listed (YouTube Shorts).
    drop_guids: Vec<String>,
    /// Something the user should know before subscribing.
    note: Option<String>,
    /// The dates are rough ("3 days ago" turned into a day), so they must
    /// not replace better ones already stored.
    approximate_dates: bool,
}

enum Looked {
    Listing(Box<Listing>),
    Media(MediaPreview),
}

struct Inner {
    paths: Paths,
    store: Store,
    http: Http,
    tools: Tools,
    settings: RwLock<Settings>,
    events: Sender<Event>,
    queue: Mutex<Queue>,
    device: Mutex<DeviceStatus>,
    tools_status: Mutex<ToolsStatus>,
    /// Held while tools are being installed, so two downloads that both need
    /// yt-dlp do not fetch it twice.
    tools_setup: Mutex<()>,
    transfer: Mutex<TransferState>,
    transfer_cancel: AtomicBool,
    /// A transfer is running; only one may at a time.
    transfer_running: AtomicBool,
    /// More was asked to be sent while a transfer was running.
    transfer_again: AtomicBool,
    /// Held while files on the phone are being changed, so a transfer and a
    /// sync do not trip over each other.
    device_work: Mutex<()>,
    sync_running: AtomicBool,
    /// Serial of the connected phone once its storage has been reconciled
    /// cleanly. Cleared when it disconnects, so a phone that connected while
    /// locked after a restart syncs as soon as it is unlocked.
    synced_serial: Mutex<Option<String>>,
    last_sync_attempt: Mutex<Option<Instant>>,
    logged_storage_unready: AtomicBool,
    /// Set while the phone restarts its side of adb, so the watcher does
    /// not report it as unplugged.
    device_restarting: AtomicBool,
    wifi_trying: AtomicBool,
    wifi_last_try: Mutex<Option<Instant>>,
    refreshing: AtomicUsize,
    device_polls: AtomicUsize,
    /// Pieces of requested work (subscribing, refreshing, renaming…) that
    /// are still running on their own threads.
    working: AtomicUsize,
    /// The result of the most recent [`Engine::resolve`], reused on subscribe.
    last_resolved: Mutex<Option<Listing>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A video from a yt-dlp listing, as an episode.
fn listed_video(item: ytdlp::ListedItem) -> NewEpisode {
    NewEpisode {
        guid: format!("yt:video:{}", item.id),
        title: item.title,
        published_at: item.timestamp,
        duration_secs: item.duration_secs,
        page_url: Some(item.url),
        image_url: Some(format!("https://i.ytimg.com/vi/{}/mqdefault.jpg", item.id)),
        ..NewEpisode::default()
    }
}

/// YouTube's channel feed links a Short as `/shorts/<id>`.
fn is_short(episode: &NewEpisode) -> bool {
    episode
        .page_url
        .as_deref()
        .is_some_and(|url| url.contains("/shorts/"))
}

fn message(err: &anyhow::Error) -> String {
    let text = format!("{err:#}");
    if text.chars().count() > 300 {
        let mut short: String = text.chars().take(300).collect();
        short.push('…');
        short
    } else {
        text
    }
}

fn plural(count: usize, one: &str, many: &str) -> String {
    if count == 1 {
        format!("1 {one}")
    } else {
        format!("{count} {many}")
    }
}

/// The `UC…` id in a YouTube channel feed address.
fn youtube_channel_id(feed_url: &str) -> Option<String> {
    resolve::feed_channel_id(feed_url)
}

/// How an episode of a show should be titled and named under the current
/// settings: `(title tag, file name)`. `None` for tracks and one-offs, whose
/// names never carry a date.
fn show_naming(episode: &Episode, settings: &Settings) -> Option<(String, String)> {
    let kind = episode.feed_kind?;
    if kind.is_collection() {
        return None;
    }
    let date = episode.published_at.filter(|_| settings.date_prefix_titles);
    Some((
        tags::display_title(&episode.title, date, true),
        naming::episode_file_name(date, &episode.title, "mp3"),
    ))
}

/// Whether a file name is `wanted`, allowing for the ` (2)` that is added
/// when two episodes would otherwise share a name.
fn same_file_name(current: &str, wanted: &str) -> bool {
    if current == wanted {
        return true;
    }
    let stem = |name: &str| {
        name.rsplit_once('.')
            .map_or(name.to_string(), |(stem, _)| stem.to_string())
    };
    let (current, wanted) = (stem(current), stem(wanted));
    current
        .strip_prefix(wanted.as_str())
        .and_then(|rest| rest.strip_prefix(" ("))
        .and_then(|rest| rest.strip_suffix(')'))
        .is_some_and(|number| !number.is_empty() && number.chars().all(|c| c.is_ascii_digit()))
}

/// True if a file name begins with a `YYYY-MM-DD ` date prefix.
fn starts_with_date_prefix(file_name: &str) -> bool {
    let bytes = file_name.as_bytes();
    bytes.len() >= 11
        && bytes[0..4].iter().all(u8::is_ascii_digit)
        && bytes[4] == b'-'
        && bytes[5..7].iter().all(u8::is_ascii_digit)
        && bytes[7] == b'-'
        && bytes[8..10].iter().all(u8::is_ascii_digit)
        && bytes[10] == b' '
}

/// True for non-hidden audio files on the phone (skips Android's `.thumbnails`,
/// `.nomedia`, cover images, etc.).
fn is_device_audio(tail: &str) -> bool {
    if tail
        .split('/')
        .any(|part| part.is_empty() || part.starts_with('.'))
    {
        return false;
    }
    let Some((_, ext)) = tail.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp3" | "m4a" | "m4b" | "ogg" | "opus" | "flac" | "wav" | "aac" | "wma"
    )
}

/// Whether a file name on the phone could have been written by Ferry for this
/// episode of a subscribed feed.
fn episode_matches_file_name(kind: FeedKind, episode: &Episode, file: &str) -> bool {
    if kind.is_collection() {
        let mut names = vec![naming::single_file_name(
            episode.by(),
            &episode.title,
            "mp3",
        )];
        if let Some(artist) = episode.artist.as_deref() {
            names.push(naming::single_file_name(artist, &episode.title, "mp3"));
        }
        names.push(naming::single_file_name("", &episode.title, "mp3"));
        names.iter().any(|wanted| same_file_name(file, wanted))
    } else {
        [None, episode.published_at].iter().any(|date| {
            same_file_name(
                file,
                &naming::episode_file_name(*date, &episode.title, "mp3"),
            )
        })
    }
}

/// Turn an unmatched audio file path under a device root into `(show/artist, title)`.
fn parse_device_file_label(root: &str, tail: &str) -> (String, String) {
    let root_name = root.rsplit('/').next().unwrap_or("");
    let (folder, file) = match tail.rsplit_once('/') {
        Some((folder, file)) => (Some(folder), file),
        None => (None, tail),
    };
    let stem = file
        .rsplit_once('.')
        .map(|(stem, _)| stem)
        .unwrap_or(file)
        .trim();
    let split_artist_title = |text: &str| -> Option<(String, String)> {
        let (artist, title) = text.split_once(" - ")?;
        let (artist, title) = (artist.trim(), title.trim());
        (!artist.is_empty() && !title.is_empty()).then(|| (artist.to_string(), title.to_string()))
    };
    match folder {
        None => {
            split_artist_title(stem).unwrap_or_else(|| (root_name.to_string(), stem.to_string()))
        }
        Some(folder) if folder.eq_ignore_ascii_case(SINGLES_FOLDER) => {
            split_artist_title(stem).unwrap_or_else(|| (root_name.to_string(), stem.to_string()))
        }
        Some(folder) => (folder.replace('/', " / "), stem.to_string()),
    }
}

impl Engine {
    /// Open the database and start the engine. With `background` set, the
    /// engine also watches for the phone and refreshes feeds on its own.
    pub fn start(paths: Paths, background: bool) -> Result<(Engine, Receiver<Event>)> {
        let store = Store::open(&paths.db)?;
        store.reset_interrupted()?;

        let mut settings = store.load_settings()?.unwrap_or_default();
        if settings.library_dir.as_os_str().is_empty() {
            settings.library_dir = paths.default_library.clone();
        }

        let (events, receiver) = async_channel::unbounded();
        let inner = Arc::new(Inner {
            tools: Tools::new(paths.tools_dir.clone()),
            paths,
            store,
            http: Http::new(),
            settings: RwLock::new(settings),
            events,
            queue: Mutex::default(),
            device: Mutex::new(DeviceStatus::Disconnected),
            tools_status: Mutex::default(),
            tools_setup: Mutex::new(()),
            transfer: Mutex::default(),
            transfer_cancel: AtomicBool::new(false),
            transfer_running: AtomicBool::new(false),
            transfer_again: AtomicBool::new(false),
            device_work: Mutex::new(()),
            sync_running: AtomicBool::new(false),
            synced_serial: Mutex::new(None),
            last_sync_attempt: Mutex::new(None),
            logged_storage_unready: AtomicBool::new(false),
            device_restarting: AtomicBool::new(false),
            wifi_trying: AtomicBool::new(false),
            wifi_last_try: Mutex::new(None),
            refreshing: AtomicUsize::new(0),
            device_polls: AtomicUsize::new(0),
            working: AtomicUsize::new(0),
            last_resolved: Mutex::new(None),
        });
        let engine = Engine { inner };

        if background {
            let watcher = engine.inner.clone();
            std::thread::spawn(move || {
                loop {
                    if watcher.poll_device_with(false) || watcher.needs_sync() {
                        watcher.start_sync();
                    } else {
                        watcher.reach_over_wifi();
                    }
                    std::thread::sleep(DEVICE_POLL);
                }
            });
            let refresher = engine.inner.clone();
            std::thread::spawn(move || {
                refresher.publish_tools_status();
                loop {
                    refresher.refresh_feeds(None, true);
                    std::thread::sleep(AUTO_REFRESH);
                }
            });
            // A server set up in an earlier version has no library
            // subscription yet; create it on start. Existing subscriptions
            // are refreshed by the loop above.
            if NavidromeConfig::from_settings(&engine.inner.settings()).is_some()
                && engine
                    .inner
                    .store
                    .feed_id_by_url("navidrome:library")
                    .ok()
                    .flatten()
                    .is_none()
            {
                engine.sync_navidrome();
            }
        }
        Ok((engine, receiver))
    }

    /// Run a piece of requested work on its own thread. It counts towards
    /// [`Engine::is_busy`] until it returns.
    fn spawn(&self, work: impl FnOnce(Arc<Inner>) + Send + 'static) {
        let inner = self.inner.clone();
        inner.working.fetch_add(1, Ordering::SeqCst);
        std::thread::spawn(move || {
            // Counted down even if the work panics.
            struct Done(Arc<Inner>);
            impl Drop for Done {
                fn drop(&mut self) {
                    self.0.working.fetch_sub(1, Ordering::SeqCst);
                }
            }
            let _done = Done(inner.clone());
            work(inner);
        });
    }

    // ---- reading state (fast, safe to call from the UI thread) ----------

    pub fn feeds(&self) -> Vec<Feed> {
        self.inner.logged(self.inner.store.feeds())
    }

    pub fn playlists(&self) -> Vec<Playlist> {
        self.inner.logged(self.inner.store.playlists())
    }

    pub fn playlist(&self, id: PlaylistId) -> Option<Playlist> {
        self.inner.logged(self.inner.store.playlist(id))
    }

    pub fn playlist_episodes(&self, id: PlaylistId) -> Vec<Episode> {
        self.inner.logged(self.inner.store.playlist_episodes(id))
    }

    pub fn playlists_for_episode(&self, id: EpisodeId) -> Vec<PlaylistId> {
        self.inner
            .logged(self.inner.store.playlists_for_episode(id))
    }

    pub fn episodes_for_feed(&self, feed_id: FeedId) -> Vec<Episode> {
        self.inner
            .logged(self.inner.store.episodes_for_feed(feed_id))
    }

    pub fn latest(&self, limit: u32) -> Vec<Episode> {
        self.inner.logged(self.inner.store.latest(limit))
    }

    /// Everything on the phone or on its way there.
    pub fn taken(&self) -> Vec<Episode> {
        self.inner.logged(self.inner.store.taken())
    }

    pub fn episode(&self, id: EpisodeId) -> Option<Episode> {
        self.inner.logged(self.inner.store.episode(id))
    }

    /// Downloaded episodes that are waiting to go to the phone.
    pub fn pending_for_device(&self) -> Vec<Episode> {
        self.inner.logged(self.inner.store.pending_for_device())
    }

    pub fn settings(&self) -> Settings {
        self.inner.settings()
    }

    pub fn device_status(&self) -> DeviceStatus {
        lock(&self.inner.device).clone()
    }

    pub fn tools_status(&self) -> ToolsStatus {
        lock(&self.inner.tools_status).clone()
    }

    pub fn transfer_state(&self) -> TransferState {
        lock(&self.inner.transfer).clone()
    }

    pub fn data_dir(&self) -> &Path {
        &self.inner.paths.data_dir
    }

    /// Where downloads are kept until they have been sent.
    pub fn work_dir(&self) -> PathBuf {
        self.inner.work_dir(&self.inner.settings())
    }

    // ---- actions --------------------------------------------------------

    /// Work out what a pasted link is. Answers with [`Event::Resolved`].
    pub fn resolve(&self, request_id: u64, input: String) {
        self.spawn(move |inner| {
            let result = inner.look(&input).map(|looked| match looked {
                Looked::Media(media) => Resolved::Media(media),
                Looked::Listing(listing) => {
                    let preview = inner.preview(&listing);
                    *lock(&inner.last_resolved) = Some(*listing);
                    Resolved::Feed(preview)
                }
            });
            inner.emit(Event::Resolved {
                request_id,
                result: result.map_err(|e| message(&e)),
            });
        });
    }

    /// Look for podcasts, channels, videos and songs called `query`. The
    /// answer comes as `Event::Searched`, one batch per source.
    pub fn search(&self, request_id: u64, query: String) {
        self.spawn(move |inner| {
            let query = query.trim();
            let ytdlp = inner.tools.ytdlp();
            let navidrome_config = NavidromeConfig::from_settings(&inner.settings());
            let report = |what: &str, found: Result<Vec<SearchHit>>| {
                let hits = found.unwrap_or_else(|err| {
                    log::warn!("searching {what} for {query:?}: {err:#}");
                    Vec::new()
                });
                inner.emit(Event::Searched {
                    request_id,
                    hits,
                    done: false,
                });
            };
            std::thread::scope(|scope| {
                scope.spawn(|| report("podcasts", search::podcasts(&inner.http, query, 5)));
                scope.spawn(|| report("songs", search::songs(&inner.http, query, 5)));
                if let Some(config) = &navidrome_config {
                    scope.spawn(|| {
                        report(
                            "Navidrome",
                            navidrome::search(&inner.http, config.clone(), query, 6),
                        )
                    });
                }
                if let Some(ytdlp) = &ytdlp {
                    scope.spawn(|| report("channels", search::channels(ytdlp, query, 4)));
                    scope.spawn(|| report("playlists", search::playlists(ytdlp, query, 5)));
                    scope.spawn(|| report("videos", search::videos(ytdlp, query, 6)));
                }
            });
            inner.emit(Event::Searched {
                request_id,
                hits: Vec::new(),
                done: true,
            });
        });
    }

    pub fn subscribe(&self, url: String) {
        self.spawn(move |inner| {
            if let Err(err) = inner.subscribe(&url) {
                inner.notice(
                    NoticeKind::Error,
                    format!("Couldn't subscribe: {}", message(&err)),
                );
            }
        });
    }

    /// Fetch the audio behind a single link (not a feed).
    pub fn add_single(&self, url: String, direct: bool) {
        // Navidrome songs are fetched over HTTP like direct media; their
        // pseudo-link carries the server's song id and suffix.
        let direct = direct
            || matches!(
                NavidromeLink::parse(&url),
                Some(NavidromeLink::Song { .. })
            );
        match self.inner.store.insert_single(&url, direct) {
            Ok(id) => {
                // A song found by name is known in full already.
                if let Some(song) = SongLink::parse(&url) {
                    let _ = self.inner.store.set_details(
                        id,
                        Some(&song.title),
                        Some(&song.artist),
                        song.duration_secs,
                        None,
                    );
                }
                self.inner.emit(Event::EpisodesChanged);
                self.download(id);
            }
            Err(err) => self.inner.notice(NoticeKind::Error, message(&err)),
        }
    }

    pub fn refresh_all(&self) {
        self.spawn(|inner| inner.refresh_feeds(None, false));
        if self.inner.is_connected() {
            self.sync_device();
        }
    }

    /// Fetch the whole Navidrome library into its subscription and refresh it.
    pub fn sync_navidrome(&self) {
        self.spawn(|inner| match inner.sync_navidrome() {
            Ok((feed_id, count)) => {
                inner.emit(Event::FeedsChanged);
                inner.emit(Event::EpisodesChanged);
                inner.emit(Event::Subscribed(feed_id));
                inner.notice(
                    NoticeKind::Success,
                    format!("Navidrome: {count} songs synced."),
                );
            }
            Err(err) => inner.notice(
                NoticeKind::Error,
                format!("Navidrome sync failed: {}", message(&err)),
            ),
        });
    }

    /// Re-check what is on the phone right now, if it is connected.
    pub fn sync_device(&self) {
        self.spawn(|inner| {
            if inner.is_connected() {
                inner.sync_device();
            }
        });
    }

    pub fn refresh_feed(&self, id: FeedId) {
        self.spawn(move |inner| inner.refresh_feeds(Some(vec![id]), false));
    }

    pub fn remove_feed(&self, id: FeedId) {
        let inner = &self.inner;
        let cover = inner
            .store
            .feed(id)
            .ok()
            .flatten()
            .and_then(|f| f.image_path);
        match inner.store.remove_feed(id) {
            Ok(thumbnails) => {
                if let Some(cover) = cover {
                    let _ = std::fs::remove_file(feeds::small_artwork_path(&cover));
                    let _ = std::fs::remove_file(cover);
                }
                for thumbnail in thumbnails {
                    let _ = std::fs::remove_file(thumbnail);
                }
                inner.emit(Event::FeedsChanged);
                inner.emit(Event::EpisodesChanged);
            }
            Err(err) => inner.notice(NoticeKind::Error, message(&err)),
        }
    }

    /// The user has looked at this feed: clear its "new" markers.
    pub fn mark_seen(&self, feed_id: FeedId) {
        if self.inner.store.mark_feed_seen(feed_id).unwrap_or(0) > 0 {
            self.inner.emit(Event::FeedsChanged);
            self.inner.emit(Event::EpisodesChanged);
        }
    }

    /// Fetch an episode and, once it has arrived, send it on to the phone.
    pub fn download(&self, id: EpisodeId) {
        let inner = &self.inner;
        let Some(episode) = inner.logged(inner.store.episode(id)) else {
            return;
        };
        if episode.state.is_busy() {
            return;
        }
        if episode.on_device() && !episode.remove_pending {
            return;
        }
        // Avoid downloading or pushing a second copy of an audio file that is
        // already on the phone under another playlist/feed/single.
        if let Some(dup) = inner.logged(inner.store.find_duplicate_episode(&episode))
            && let Some(existing_path) = dup.device_path.as_deref()
        {
            let _ = inner
                .store
                .set_device_path_at(id, Some(existing_path), dup.downloaded_at);
            if let Some(size) = dup.size_bytes {
                let _ = inner.store.set_size_bytes(id, size);
            }
            inner.emit(Event::EpisodeChanged(id));
            inner.emit(Event::FeedsChanged);
            inner.emit(Event::PlaylistsChanged);
            self.sync_playlists();
            return;
        }
        if episode.state == EpisodeState::Downloaded
            && episode.local_path.as_deref().is_some_and(Path::is_file)
        {
            // Already here; all that is left is the trip to the phone.
            inner.auto_send();
            return;
        }
        if inner
            .store
            .set_state(id, EpisodeState::Queued, None)
            .is_err()
        {
            return;
        }
        lock(&inner.queue).pending.push_back(id);
        inner.emit(Event::EpisodeChanged(id));
        Inner::pump(inner);
    }

    // ---- playlists ------------------------------------------------------

    pub fn create_playlist(&self, name: String) -> Option<PlaylistId> {
        match self.inner.store.create_playlist(&name) {
            Ok(id) => {
                self.inner.emit(Event::PlaylistsChanged);
                self.sync_playlists();
                Some(id)
            }
            Err(err) => {
                self.inner.notice(NoticeKind::Error, message(&err));
                None
            }
        }
    }

    pub fn rename_playlist(&self, id: PlaylistId, name: String) {
        match self.inner.store.rename_playlist(id, &name) {
            Ok(()) => {
                self.inner.emit(Event::PlaylistsChanged);
                self.sync_playlists();
            }
            Err(err) => self.inner.notice(NoticeKind::Error, message(&err)),
        }
    }

    pub fn delete_playlist(&self, id: PlaylistId) {
        match self.inner.store.delete_playlist(id) {
            Ok(_) => {
                self.inner.emit(Event::PlaylistsChanged);
                self.sync_playlists();
            }
            Err(err) => self.inner.notice(NoticeKind::Error, message(&err)),
        }
    }

    pub fn add_to_playlist(&self, playlist_id: PlaylistId, episode_id: EpisodeId) {
        match self.inner.store.add_to_playlist(playlist_id, episode_id) {
            Ok(added) => {
                if added {
                    self.inner.emit(Event::PlaylistsChanged);
                    self.sync_playlists();
                }
            }
            Err(err) => self.inner.notice(NoticeKind::Error, message(&err)),
        }
    }

    pub fn remove_from_playlist(&self, playlist_id: PlaylistId, episode_id: EpisodeId) {
        match self
            .inner
            .store
            .remove_from_playlist(playlist_id, episode_id)
        {
            Ok(()) => {
                self.inner.emit(Event::PlaylistsChanged);
                self.sync_playlists();
            }
            Err(err) => self.inner.notice(NoticeKind::Error, message(&err)),
        }
    }

    pub fn move_playlist_item(&self, playlist_id: PlaylistId, episode_id: EpisodeId, delta: i32) {
        match self
            .inner
            .store
            .move_playlist_item(playlist_id, episode_id, delta)
        {
            Ok(()) => {
                self.inner.emit(Event::PlaylistsChanged);
                self.sync_playlists();
            }
            Err(err) => self.inner.notice(NoticeKind::Error, message(&err)),
        }
    }

    /// Create a Kompakt playlist from a subscribed Spotify/YouTube playlist
    /// feed and add all of its tracks.
    pub fn create_playlist_from_feed(&self, feed_id: FeedId) -> Option<PlaylistId> {
        let feed = self.inner.logged(self.inner.store.feed(feed_id))?;
        let episodes = self
            .inner
            .logged(self.inner.store.episodes_for_feed(feed_id));
        let existing = self
            .playlists()
            .into_iter()
            .find(|p| p.name.eq_ignore_ascii_case(&feed.title));
        let pid = match existing {
            Some(p) => p.id,
            None => self.create_playlist(feed.title.clone())?,
        };
        for ep in &episodes {
            let _ = self.inner.store.add_to_playlist(pid, ep.id);
        }
        self.inner.emit(Event::PlaylistsChanged);
        self.sync_playlists();
        Some(pid)
    }

    /// Download all tracks in `playlist_id` that are not yet on the phone
    /// (deduplicated so existing tracks are never downloaded twice).
    pub fn download_playlist(&self, playlist_id: PlaylistId) {
        let episodes = self.playlist_episodes(playlist_id);
        for ep in episodes {
            if !ep.on_device() && !ep.state.is_busy() {
                self.download(ep.id);
            }
        }
    }

    /// Push updated `.m3u8` playlist files to the connected phone, if any.
    pub fn sync_playlists(&self) {
        self.spawn(|inner| {
            if let Ok((adb, info)) = inner.connected() {
                let _device = lock(&inner.device_work);
                if adb.storage_ready(&info.serial) {
                    inner.sync_playlists_on_device(&adb, &info);
                }
            }
        });
    }

    /// Stop a queued or running download.
    pub fn cancel(&self, id: EpisodeId) {
        let inner = &self.inner;
        let mut queue = lock(&inner.queue);
        if let Some(position) = queue.pending.iter().position(|queued| *queued == id) {
            queue.pending.remove(position);
            drop(queue);
            let _ = inner.store.set_state(id, EpisodeState::Available, None);
            inner.emit(Event::EpisodeChanged(id));
        } else if let Some(flag) = queue.active.get(&id) {
            flag.store(true, Ordering::Relaxed);
        }
    }

    /// Remove the copy on this computer (for something still waiting to be
    /// sent, or a failed download, that means giving up on it).
    pub fn delete_local(&self, id: EpisodeId) {
        let inner = &self.inner;
        let Some(episode) = inner.logged(inner.store.episode(id)) else {
            return;
        };
        if episode.state.is_busy() {
            return;
        }
        inner.remove_local_or_failed(&episode);
        inner.emit(Event::EpisodesChanged);
        inner.emit(Event::FeedsChanged);
    }

    /// Remove every failed download from the list (one-offs are deleted;
    /// feed episodes return to their normal available state).
    pub fn clear_failed(&self) {
        let inner = &self.inner;
        let failed = inner.logged(inner.store.failed());
        if failed.is_empty() {
            return;
        }
        for episode in failed {
            inner.remove_local_or_failed(&episode);
        }
        inner.emit(Event::EpisodesChanged);
        inner.emit(Event::FeedsChanged);
    }

    /// Copy episodes to the phone now. `None` sends everything waiting.
    pub fn send_to_device(&self, ids: Option<Vec<EpisodeId>>) {
        self.spawn(move |inner| inner.send_to_device(ids, false));
    }

    pub fn cancel_transfer(&self) {
        self.inner.transfer_cancel.store(true, Ordering::Relaxed);
    }

    /// Take an episode off the phone. If the phone is not connected the
    /// request is remembered and carried out when it next is.
    pub fn remove_from_device(&self, id: EpisodeId) {
        self.spawn(move |inner| {
            if let Err(err) = inner.remove_from_device(id) {
                inner.notice(NoticeKind::Error, message(&err));
            }
        });
    }

    /// Take a batch of episodes off the phone (or queue removal if unplugged).
    pub fn remove_from_device_many(&self, ids: Vec<EpisodeId>) {
        if ids.is_empty() {
            return;
        }
        self.spawn(move |inner| {
            for id in ids {
                if let Err(err) = inner.remove_from_device(id) {
                    log::warn!("removing episode {id} from device: {err:#}");
                }
            }
        });
    }

    /// Take back a removal that has not happened yet.
    pub fn keep_on_device(&self, id: EpisodeId) {
        if self.inner.store.set_remove_pending(id, false).is_ok() {
            self.inner.emit(Event::EpisodeChanged(id));
        }
    }

    /// Copy downloaded episodes into a folder (an SD card, for instance).
    pub fn export_to_folder(&self, ids: Option<Vec<EpisodeId>>, folder: PathBuf) {
        self.spawn(move |inner| match inner.export_to_folder(ids, &folder) {
            Ok(count) => inner.notice(
                NoticeKind::Success,
                format!(
                    "Copied {} to {}.",
                    plural(count, "file", "files"),
                    folder.display()
                ),
            ),
            Err(err) => inner.notice(NoticeKind::Error, message(&err)),
        });
    }

    pub fn update_settings(&self, settings: Settings) {
        let inner = &self.inner;
        if settings.keep_local_copy
            && let Err(err) = std::fs::create_dir_all(&settings.library_dir)
        {
            inner.notice(
                NoticeKind::Error,
                format!("Can't use {}: {err}", settings.library_dir.display()),
            );
            return;
        }
        if let Err(err) = inner.store.save_settings(&settings) {
            inner.notice(NoticeKind::Error, message(&err));
            return;
        }
        let before = inner.settings();
        *inner.settings.write().unwrap_or_else(|p| p.into_inner()) = settings.clone();

        if before.date_prefix_titles != settings.date_prefix_titles {
            // Files already downloaded follow the new naming too; copies on
            // the phone follow at the next sync.
            self.spawn(|inner| {
                inner.rename_local_files();
                if inner.is_connected() {
                    inner.sync_device();
                }
            });
        }
        if before.device_categories != settings.device_categories {
            self.spawn(|inner| {
                if inner.is_connected() {
                    inner.sync_device();
                }
            });
        }
        if before.skip_shorts != settings.skip_shorts {
            self.spawn(|inner| inner.refresh_feeds(None, true));
        }
        let server_changed = before.navidrome_url != settings.navidrome_url
            || before.navidrome_user != settings.navidrome_user
            || before.navidrome_password != settings.navidrome_password;
        if server_changed && NavidromeConfig::from_settings(&settings).is_some() {
            self.sync_navidrome();
        }
        if !before.auto_send && settings.auto_send {
            inner.auto_send();
        }
        if before.wifi != settings.wifi {
            self.spawn(move |inner| {
                if settings.wifi {
                    // Set the phone up now if it is on the cable.
                    if inner.is_connected() {
                        inner.sync_device();
                    }
                } else if let (Some(adb), Some(address)) = (inner.adb(), inner.wifi_address()) {
                    adb.disconnect(&address);
                    inner.poll_device_with(true);
                }
            });
        }
    }

    /// Where the phone was last seen on the Wi-Fi network (`ip:port`).
    pub fn wifi_address(&self) -> Option<String> {
        self.inner.wifi_address()
    }

    /// Install whatever is missing for video sites (yt-dlp, ffmpeg, Deno).
    pub fn setup_tools(&self) {
        self.spawn(|inner| {
            let never = AtomicBool::new(false);
            match inner.ensure_media_tools(&never) {
                Ok(_) => inner.notice(NoticeKind::Success, "Media tools are ready.".to_string()),
                Err(err) => inner.notice(
                    NoticeKind::Error,
                    format!("Couldn't set up the media tools: {}", message(&err)),
                ),
            }
        });
    }

    pub fn update_ytdlp(&self) {
        self.spawn(|inner| {
            let _guard = lock(&inner.tools_setup);
            let never = AtomicBool::new(false);
            let mut report = inner.tools_reporter();
            let result = inner.tools.update_ytdlp(&inner.http, &never, &mut report);
            drop(report);
            inner.publish_tools_status();
            match result {
                Ok(version) => inner.notice(
                    NoticeKind::Success,
                    format!("yt-dlp is up to date ({version})."),
                ),
                Err(err) => inner.notice(
                    NoticeKind::Error,
                    format!("Couldn't update yt-dlp: {}", message(&err)),
                ),
            }
        });
    }

    /// Download adb for people who do not have it yet.
    pub fn install_adb(&self) {
        self.spawn(|inner| {
            let _guard = lock(&inner.tools_setup);
            let never = AtomicBool::new(false);
            let mut report = inner.tools_reporter();
            let result = inner.tools.install_adb(&inner.http, &never, &mut report);
            drop(report);
            inner.publish_tools_status();
            match result {
                Ok(_) => {
                    if inner.poll_device_with(true) {
                        inner.start_sync();
                    }
                }
                Err(err) => inner.notice(
                    NoticeKind::Error,
                    format!("Couldn't install adb: {}", message(&err)),
                ),
            }
        });
    }

    /// Stop downloads and transfers before the app exits, so helper
    /// programs (yt-dlp, ffmpeg, adb) are not left running. Waits briefly.
    pub fn shutdown(&self) {
        let inner = &self.inner;
        inner.transfer_cancel.store(true, Ordering::Relaxed);
        {
            let mut queue = lock(&inner.queue);
            queue.pending.clear();
            for flag in queue.active.values() {
                flag.store(true, Ordering::Relaxed);
            }
        }
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            let busy = !lock(&inner.queue).active.is_empty() || lock(&inner.transfer).active;
            if !busy {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    // ---- blocking variants, for `ferryctl` and tests --------------------

    /// Check the phone right now and, if it is there, bring Ferry's records
    /// and the phone in line. The background watcher does this by itself.
    pub fn check_device(&self) -> DeviceStatus {
        self.inner.poll_device_with(true);
        if !self.inner.is_connected() && self.inner.connect_over_wifi() {
            self.inner.poll_device_with(true);
        }
        if self.inner.is_connected() {
            self.inner.sync_device();
        }
        self.device_status()
    }

    /// Check the tools right now.
    pub fn check_tools(&self) -> ToolsStatus {
        self.inner.publish_tools_status();
        self.tools_status()
    }

    /// Send what is waiting and return when done.
    pub fn send_now(&self) {
        self.inner.send_to_device(None, false);
    }

    /// Apply the current naming settings to files already downloaded.
    pub fn rename_now(&self) {
        self.inner.rename_local_files();
    }

    /// True while anything that was asked for is still under way:
    /// downloads, a transfer, a sync, a refresh, fetching pictures.
    pub fn is_busy(&self) -> bool {
        let queue = lock(&self.inner.queue);
        !queue.active.is_empty()
            || !queue.pending.is_empty()
            || self.inner.transfer_running.load(Ordering::SeqCst)
            || self.inner.sync_running.load(Ordering::SeqCst)
            || self.inner.working.load(Ordering::SeqCst) > 0
    }
}

impl Inner {
    fn emit(&self, event: Event) {
        let _ = self.events.try_send(event);
    }

    fn notice(&self, kind: NoticeKind, message: String) {
        if kind == NoticeKind::Error {
            log::warn!("{message}");
        }
        self.emit(Event::Notice { kind, message });
    }

    fn settings(&self) -> Settings {
        self.settings
            .read()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// Unwrap a storage result, logging (rather than surfacing) failures of
    /// plain reads.
    fn logged<T: Default>(&self, result: Result<T>) -> T {
        result.unwrap_or_else(|err| {
            log::error!("database: {err:#}");
            T::default()
        })
    }

    /// Where downloads live until they have been sent: the user's library
    /// if they keep copies, otherwise a folder of Ferry's own.
    fn work_dir(&self, settings: &Settings) -> PathBuf {
        if settings.keep_local_copy {
            settings.library_dir.clone()
        } else {
            self.paths.data_dir.join("outbox")
        }
    }

    /// Delete a downloaded file and, if that empties its folder, the folder.
    fn remove_local_file(&self, path: &Path) {
        let _ = std::fs::remove_file(path);
        if let Some(parent) = path.parent() {
            // Fails, harmlessly, unless the folder is empty.
            let _ = std::fs::remove_dir(parent);
        }
    }

    fn remove_local_or_failed(&self, episode: &Episode) {
        if let Some(path) = &episode.local_path {
            self.remove_local_file(path);
        }
        let part = self
            .work_dir(&self.settings())
            .join(".incoming")
            .join(format!("{}.part", episode.id));
        let _ = std::fs::remove_file(part);
        // A one-off download that is nowhere any more has no reason to stay.
        let result = if episode.feed_id.is_none() && episode.device_path.is_none() {
            self.store.delete_episode(episode.id)
        } else {
            self.store.clear_local(episode.id)
        };
        if let Err(err) = result {
            self.notice(NoticeKind::Error, message(&err));
        }
    }

    // ---- working out what a link is -------------------------------------

    fn look(&self, input: &str) -> Result<Looked> {
        let media = |url: String, source: String, direct: bool| {
            Ok(Looked::Media(MediaPreview {
                url,
                source,
                direct,
            }))
        };
        match resolve::resolve(&self.http, input)? {
            Found::Media(preview) => Ok(Looked::Media(preview)),
            Found::Feed(fetched) => {
                Ok(Looked::Listing(Box::new(self.listing_from_feed(*fetched)?)))
            }
            Found::YouTubeChannel { id } => Ok(Looked::Listing(Box::new(
                self.youtube_channel_listing(&id, None)?,
            ))),
            Found::Playlist { url } => {
                let listing = self
                    .playlist_listing(&url)?
                    .context("That link is a single item, not a playlist.")?;
                Ok(Looked::Listing(Box::new(listing)))
            }
            // Only yt-dlp can tell a set of tracks from a single one here.
            // Without it, treat the page as one item; it is fetched (and
            // yt-dlp installed) when the download starts.
            Found::Page { url } => {
                let listed = match self.tools.ytdlp() {
                    Some(_) => self.playlist_listing(&url).ok().flatten(),
                    None => None,
                };
                match listed {
                    Some(listing) if listing.episodes.len() > 1 => {
                        Ok(Looked::Listing(Box::new(listing)))
                    }
                    _ => {
                        let source = crate::http::host_of(&url);
                        media(url, source, false)
                    }
                }
            }
            Found::Navidrome(link) => match link {
                NavidromeLink::Song { .. } => {
                    media(link.link(), "Navidrome".to_string(), true)
                }
                NavidromeLink::Album(_) | NavidromeLink::Playlist(_) | NavidromeLink::Library => {
                    Ok(Looked::Listing(Box::new(self.navidrome_listing(&link)?)))
                }
            },
            Found::Spotify(link) => match link.kind {
                SpotifyKind::Track => media(link.url(), "Spotify".to_string(), false),
                SpotifyKind::Album | SpotifyKind::Playlist => {
                    Ok(Looked::Listing(Box::new(self.spotify_listing(&link)?)))
                }
                // Podcasts on Spotify usually have an ordinary feed
                // somewhere; find it and subscribe to that.
                SpotifyKind::Show | SpotifyKind::Episode => {
                    let name = spotify::show_name(&self.http, &link)?;
                    let Some((feed_url, _)) = spotify::find_podcast_feed(&self.http, &name)? else {
                        bail!(
                            "Couldn't find a public feed for “{name}”. It may only be \
                             available inside Spotify."
                        );
                    };
                    let fetched = feeds::fetch(&self.http, &feed_url, None, None)?
                        .context("the podcast's feed came back empty")?;
                    Ok(Looked::Listing(Box::new(self.listing_from_feed(fetched)?)))
                }
            },
        }
    }

    fn preview(&self, listing: &Listing) -> FeedPreview {
        FeedPreview {
            url: listing.url.clone(),
            title: listing
                .meta
                .title
                .clone()
                .unwrap_or_else(|| listing.url.clone()),
            description: listing.meta.description.clone().unwrap_or_default(),
            image_url: listing.meta.image_url.clone(),
            kind: listing.meta.kind.unwrap_or(FeedKind::Other),
            episode_count: listing.episodes.len(),
            latest_title: listing.episodes.first().map(|e| e.title.clone()),
            already_subscribed: self
                .store
                .feed_id_by_url(&listing.url)
                .ok()
                .flatten()
                .is_some(),
            note: listing.note.clone(),
        }
    }

    fn listing_from_feed(&self, fetched: FetchedFeed) -> Result<Listing> {
        if let Some(channel) = youtube_channel_id(&fetched.url) {
            return self.youtube_channel_listing(&channel, Some(fetched));
        }
        Ok(Listing {
            url: fetched.url,
            meta: FeedMeta {
                title: Some(fetched.feed.title),
                description: Some(fetched.feed.description),
                site_url: fetched.feed.site_url,
                image_url: fetched.feed.image_url,
                kind: Some(fetched.feed.kind),
            },
            episodes: fetched.feed.episodes,
            validators: Some((fetched.etag, fetched.last_modified)),
            drop_guids: Vec::new(),
            note: None,
            approximate_dates: false,
        })
    }

    /// A YouTube channel's videos. YouTube keeps separate lists of a
    /// channel's ordinary videos, its live streams and its Shorts; unless
    /// the user wants Shorts, the first two are used and the third names
    /// what to leave out.
    fn youtube_channel_listing(
        &self,
        channel_id: &str,
        mut channel_feed: Option<FetchedFeed>,
    ) -> Result<Listing> {
        let url = format!("https://www.youtube.com/feeds/videos.xml?channel_id={channel_id}");
        let mut meta = FeedMeta {
            kind: Some(FeedKind::YouTube),
            ..FeedMeta::default()
        };
        if let Some(feed) = &channel_feed {
            meta.title = Some(feed.feed.title.clone());
            meta.site_url = feed.feed.site_url.clone();
        }
        // YouTube's feeds fail now and then (a 404 for a channel that is
        // plainly there), and usually work a moment later.
        let fetch = |feed_url: &str, tries: u32| -> Result<FetchedFeed> {
            let mut attempt = 1;
            loop {
                match feeds::fetch(&self.http, feed_url, None, None) {
                    Ok(Some(feed)) => return Ok(feed),
                    Ok(None) => bail!("YouTube returned an empty feed"),
                    Err(err) if attempt >= tries => return Err(err),
                    Err(_) => std::thread::sleep(Duration::from_millis(1200)),
                }
                attempt += 1;
            }
        };
        // The same lists read from the site itself, for when the feeds
        // fail. YouTube has answered 404 for every feed for hours at a time.
        let site_name = std::cell::RefCell::new(None::<String>);
        let list_from_site = |list_id: &str| -> Option<Vec<NewEpisode>> {
            let ytdlp = self.tools.ytdlp().or_else(|| {
                let never = AtomicBool::new(false);
                self.ensure_media_tools(&never).ok().map(|tools| tools.0)
            })?;
            let page = format!("https://www.youtube.com/playlist?list={list_id}");
            let listed = match ytdlp::list_playlist(&ytdlp, &page, CHANNEL_HISTORY, true) {
                Ok(listed) => listed?,
                Err(err) => {
                    log::warn!("listing {list_id} from the site: {err:#}");
                    return None;
                }
            };
            if let Some(by) = &listed.by {
                *site_name.borrow_mut() = Some(by.clone());
            }
            Some(listed.items.into_iter().map(listed_video).collect())
        };
        // Everything the channel has uploaded, Shorts included, and whether
        // it had to come from the site.
        let all_uploads = channel_id
            .strip_prefix("UC")
            .map(|rest| format!("UU{rest}"));
        let whole_channel =
            |channel_feed: &mut Option<FetchedFeed>| -> Result<(Vec<NewEpisode>, bool)> {
                if let Some(feed) = channel_feed.take() {
                    return Ok((feed.feed.episodes, false));
                }
                match fetch(&url, 4) {
                    Ok(feed) => Ok((feed.feed.episodes, false)),
                    Err(err) => match all_uploads.as_deref().and_then(&list_from_site) {
                        Some(videos) => Ok((videos, true)),
                        None => Err(err),
                    },
                }
            };
        let finish = |mut meta: FeedMeta,
                      mut episodes: Vec<NewEpisode>,
                      shorts: HashSet<String>,
                      from_site: bool| {
            if meta.title.is_none() {
                meta.title = site_name.borrow_mut().take();
                meta.site_url
                    .get_or_insert_with(|| format!("https://www.youtube.com/channel/{channel_id}"));
            }
            episodes.sort_by_key(|episode| std::cmp::Reverse(episode.published_at));
            Listing {
                url: url.clone(),
                meta,
                episodes,
                validators: None,
                drop_guids: shorts.into_iter().collect(),
                note: None,
                approximate_dates: from_site,
            }
        };

        let skip_shorts = self.settings().skip_shorts;
        let Some(suffix) = channel_id.strip_prefix("UC").filter(|_| skip_shorts) else {
            let (episodes, from_site) = whole_channel(&mut channel_feed)?;
            return Ok(finish(meta, episodes, HashSet::new(), from_site));
        };

        let list = |prefix: &str| {
            let list_url =
                format!("https://www.youtube.com/feeds/videos.xml?playlist_id={prefix}{suffix}");
            fetch(&list_url, 2)
                .ok()
                .map(|fetched| fetched.feed.episodes)
        };
        let guids = |episodes: Vec<NewEpisode>| episodes.into_iter().map(|episode| episode.guid);
        let mut shorts: HashSet<String> = guids(list("UUSH").unwrap_or_default()).collect();
        let mut from_site = false;
        let mut episodes = match list("UULF") {
            Some(videos) => videos,
            None => match list_from_site(&format!("UULF{suffix}")) {
                Some(videos) => {
                    from_site = true;
                    videos
                }
                // A channel with no ordinary videos has no such list. Fall
                // back to everything it has uploaded, minus the Shorts,
                // which the channel feed marks by their link.
                None => {
                    let (all, all_from_site) = whole_channel(&mut channel_feed)?;
                    if all_from_site {
                        from_site = true;
                        // The site's list does not mark Shorts; ask for them.
                        if shorts.is_empty() {
                            let listed = list_from_site(&format!("UUSH{suffix}"));
                            shorts.extend(guids(listed.unwrap_or_default()));
                        }
                    }
                    let (short, long): (Vec<_>, Vec<_>) = all
                        .into_iter()
                        .partition(|episode| is_short(episode) || shorts.contains(&episode.guid));
                    shorts.extend(guids(short));
                    long
                }
            },
        };
        // A channel that has never streamed has no live list, so only look
        // on the site when the feeds were already failing.
        let lives = list("UULV").or_else(|| {
            from_site
                .then(|| list_from_site(&format!("UULV{suffix}")))
                .flatten()
        });
        for live in lives.unwrap_or_default() {
            if !episodes.iter().any(|episode| episode.guid == live.guid) {
                episodes.push(live);
            }
        }

        Ok(finish(meta, episodes, shorts, from_site))
    }

    /// List a playlist with yt-dlp. `Ok(None)`: the page is a single item.
    fn playlist_listing(&self, url: &str) -> Result<Option<Listing>> {
        let never = AtomicBool::new(false);
        let (ytdlp, _, _) = self.ensure_media_tools(&never)?;
        let Some(listed) = ytdlp::list_playlist(&ytdlp, url, PLAYLIST_LIMIT, false)? else {
            return Ok(None);
        };
        if listed.items.is_empty() {
            bail!("That playlist is empty, or private.");
        }
        let shown = listed.items.len();
        let note = listed
            .total
            .filter(|total| *total > shown)
            .map(|total| format!("Showing the first {shown} of {total}."));
        let episodes = listed
            .items
            .into_iter()
            .enumerate()
            .map(|(index, item)| NewEpisode {
                guid: item.url.clone(),
                title: item.title,
                duration_secs: item.duration_secs,
                page_url: Some(item.url),
                artist: item.by,
                image_url: item.thumbnail,
                position: Some(index as u32),
                ..NewEpisode::default()
            })
            .collect();
        Ok(Some(Listing {
            url: url.to_string(),
            meta: FeedMeta {
                title: Some(listed.title),
                description: Some(match &listed.by {
                    Some(by) => format!("Playlist by {by}"),
                    None => listed.description,
                }),
                site_url: Some(url.to_string()),
                image_url: listed.thumbnail,
                kind: Some(FeedKind::Playlist),
            },
            episodes,
            validators: None,
            drop_guids: Vec::new(),
            note,
            approximate_dates: false,
        }))
    }

    fn sync_navidrome(&self) -> Result<(FeedId, usize)> {
        let link = NavidromeLink::Library;
        let listing = self.navidrome_listing(&link)?;
        let count = listing.episodes.len();
        let feed_id = match self.store.feed_id_by_url(&listing.url)? {
            Some(id) => {
                self.store.update_feed_meta(id, &listing.meta)?;
                self.store.upsert_episodes(id, &listing.episodes, true)?;
                self.store.set_feed_refreshed(id, None, None)?;
                id
            }
            None => {
                let id = self.store.insert_feed(&listing.url, &listing.meta)?;
                self.store.upsert_episodes(id, &listing.episodes, false)?;
                self.store.set_feed_refreshed(id, None, None)?;
                id
            }
        };
        Ok((feed_id, count))
    }

    fn navidrome_listing(&self, link: &NavidromeLink) -> Result<Listing> {
        let config = NavidromeConfig::from_settings(&self.settings())
            .context("Set up your Navidrome server in Settings first.")?;
        let collection = NavidromeClient::new(&self.http, config).collection(link)?;
        if collection.episodes.is_empty() {
            bail!("That Navidrome album or playlist is empty.");
        }
        Ok(Listing {
            url: link.link(),
            meta: FeedMeta {
                title: Some(collection.title),
                description: Some(collection.description),
                site_url: None,
                image_url: None,
                kind: Some(FeedKind::Navidrome),
            },
            episodes: collection.episodes,
            validators: None,
            drop_guids: Vec::new(),
            note: None,
            approximate_dates: false,
        })
    }

    fn spotify_listing(&self, link: &SpotifyLink) -> Result<Listing> {
        let collection = spotify::fetch_collection(&self.http, link)?;
        let what = if collection.is_album {
            "Album"
        } else {
            "Playlist"
        };
        let note = (!collection.is_album && collection.tracks.len() >= spotify::PLAYLIST_LIMIT)
            .then(|| {
                format!(
                    "Spotify only shares the first {} tracks of a playlist.",
                    spotify::PLAYLIST_LIMIT
                )
            });
        let episodes = collection
            .tracks
            .iter()
            .enumerate()
            .map(|(index, track)| NewEpisode {
                guid: format!("spotify:track:{}", track.id),
                title: track.title.clone(),
                duration_secs: track.duration_secs,
                page_url: Some(track.url()),
                artist: Some(track.artist.clone()),
                position: Some(index as u32),
                ..NewEpisode::default()
            })
            .collect();
        Ok(Listing {
            url: link.url(),
            meta: FeedMeta {
                title: Some(collection.title),
                description: Some(match &collection.by {
                    Some(by) => format!("{what} by {by}, from Spotify"),
                    None => format!("{what} from Spotify"),
                }),
                site_url: Some(link.url()),
                image_url: collection.cover,
                kind: Some(FeedKind::Spotify),
            },
            episodes,
            validators: None,
            drop_guids: Vec::new(),
            note,
            approximate_dates: false,
        })
    }

    /// What a subscription contains now. `Ok(None)`: nothing has changed.
    fn list_feed(&self, feed: &Feed) -> Result<Option<Listing>> {
        match feed.kind {
            FeedKind::Spotify => {
                let link = SpotifyLink::parse(&feed.url)
                    .context("this subscription's Spotify address is not valid")?;
                self.spotify_listing(&link).map(Some)
            }
            FeedKind::Navidrome => {
                let link = NavidromeLink::parse(&feed.url)
                    .context("this subscription's Navidrome address is not valid")?;
                self.navidrome_listing(&link).map(Some)
            }
            FeedKind::Playlist => Ok(Some(
                self.playlist_listing(&feed.url)?
                    .context("the playlist is no longer a playlist")?,
            )),
            _ => {
                if let Some(channel) = youtube_channel_id(&feed.url) {
                    return self.youtube_channel_listing(&channel, None).map(Some);
                }
                let (etag, last_modified) = self.store.feed_validators(feed.id)?;
                let fetched = feeds::fetch(
                    &self.http,
                    &feed.url,
                    etag.as_deref(),
                    last_modified.as_deref(),
                )?;
                fetched
                    .map(|fetched| self.listing_from_feed(fetched))
                    .transpose()
            }
        }
    }

    // ---- feeds ----------------------------------------------------------

    fn subscribe(&self, url: &str) -> Result<()> {
        let cached = lock(&self.last_resolved)
            .take()
            .filter(|listing| listing.url == url);
        let listing = match cached {
            Some(listing) => listing,
            None => match self.look(url)? {
                Looked::Listing(listing) => *listing,
                Looked::Media(_) => {
                    bail!("that link is a single item, not something to subscribe to")
                }
            },
        };
        let title = listing
            .meta
            .title
            .clone()
            .unwrap_or_else(|| listing.url.clone());
        if self.store.feed_id_by_url(&listing.url)?.is_some() {
            self.notice(
                NoticeKind::Info,
                format!("You're already subscribed to {title}."),
            );
            return Ok(());
        }
        let id = self.store.insert_feed(&listing.url, &listing.meta)?;
        self.store.upsert_episodes(id, &listing.episodes, false)?;
        self.store
            .set_feed_refreshed(id, validators_of(&listing), None)?;
        self.emit(Event::FeedsChanged);
        self.emit(Event::EpisodesChanged);
        self.emit(Event::Subscribed(id));
        self.notice(NoticeKind::Success, format!("Subscribed to {title}."));

        self.after_listing(id, &listing);
        Ok(())
    }

    /// The slower follow-up to listing a feed: pictures, lengths, tidying.
    fn after_listing(&self, id: FeedId, listing: &Listing) {
        let mut drop = listing.drop_guids.clone();
        if listing.meta.kind == Some(FeedKind::YouTube) && self.settings().skip_shorts {
            // Shorts that got in while YouTube's lists of them could not be
            // read are recognisable by their address.
            let listed = self.logged(self.store.episodes_for_feed(id));
            drop.extend(
                listed
                    .into_iter()
                    .filter(|episode| {
                        episode
                            .page_url
                            .as_deref()
                            .is_some_and(|url| url.contains("/shorts/"))
                    })
                    .map(|episode| episode.guid),
            );
        }
        if !drop.is_empty() {
            let removed = self.logged(self.store.delete_untaken(id, &drop));
            for thumbnail in removed {
                let _ = std::fs::remove_file(thumbnail);
            }
            self.emit(Event::EpisodesChanged);
            self.emit(Event::FeedsChanged);
        }
        let Some(feed) = self.store.feed(id).ok().flatten() else {
            return;
        };
        self.update_artwork(&feed);
        if let Some(channel) = youtube_channel_id(&feed.url) {
            self.fill_in_channel(id, &channel);
        }
        self.fetch_thumbnails(id);
    }

    /// Fetch cover art into the cache if we do not have this image yet.
    fn update_artwork(&self, feed: &Feed) {
        let id = feed.id;
        let current = feed.image_path.clone();
        // YouTube channel feeds carry no picture; the channel page does.
        let looked_up;
        let image_url = match feed.image_url.as_deref() {
            Some(url) => url,
            None if feed.kind == FeedKind::YouTube && current.is_none() => {
                let Some(found) = feed
                    .site_url
                    .as_deref()
                    .and_then(|site| self.http.fetch_page(site, 8 * 1024 * 1024).ok())
                    .and_then(|page| resolve::find_og_image(&String::from_utf8_lossy(&page.body)))
                else {
                    return;
                };
                looked_up = found;
                &looked_up
            }
            None => return,
        };
        // The image address is part of the file name, so a changed cover
        // gets a new file (and is not served stale from an image cache).
        let dest = self
            .paths
            .art_dir
            .join(format!("{id}-{:016x}.png", fnv1a(image_url)));
        if current.as_deref() == Some(dest.as_path())
            && dest.is_file()
            && feeds::small_artwork_path(&dest).is_file()
        {
            return;
        }
        match feeds::save_artwork(&self.http, image_url, &dest) {
            Ok(()) => {
                if self.store.set_feed_image(id, &dest).is_ok() {
                    if let Some(old) = current.filter(|old| *old != dest) {
                        let _ = std::fs::remove_file(feeds::small_artwork_path(&old));
                        let _ = std::fs::remove_file(old);
                    }
                    self.emit(Event::FeedsChanged);
                }
            }
            Err(err) => log::warn!("artwork for feed {id}: {err:#}"),
        }
    }

    /// A channel's feed says nothing about how long its videos are, and
    /// stops after 15. yt-dlp can list more, with lengths (and dates that
    /// are only approximate, which is why the feed stays the main source).
    /// Skipped quietly when yt-dlp is not installed yet.
    fn fill_in_channel(&self, id: FeedId, channel_id: &str) {
        let Some(ytdlp) = self.tools.ytdlp() else {
            return;
        };
        let Some(suffix) = channel_id.strip_prefix("UC") else {
            return;
        };
        let mut durations = Vec::new();
        let mut videos = Vec::new();
        for prefix in ["UULF", "UULV"] {
            let url = format!("https://www.youtube.com/playlist?list={prefix}{suffix}");
            let Ok(Some(listed)) = ytdlp::list_playlist(&ytdlp, &url, CHANNEL_HISTORY, true) else {
                continue;
            };
            for item in listed.items {
                let video = listed_video(item);
                if let Some(secs) = video.duration_secs {
                    durations.push((video.guid.clone(), secs));
                }
                videos.push(video);
            }
        }
        let filled = self.logged(self.store.fill_durations(id, &durations));
        let added = self.logged(self.store.insert_missing_episodes(id, &videos));
        if filled + added > 0 {
            self.emit(Event::EpisodesChanged);
            self.emit(Event::FeedsChanged);
        }
    }

    /// Download the small pictures shown next to episodes.
    fn fetch_thumbnails(&self, id: FeedId) {
        let missing = self.logged(self.store.missing_thumbnails(id, THUMBNAILS_PER_PASS));
        if missing.is_empty() {
            return;
        }
        let dir = self.paths.art_dir.join("episodes");
        let work = Mutex::new(VecDeque::from(missing));
        std::thread::scope(|scope| {
            for _ in 0..THUMBNAIL_WORKERS {
                scope.spawn(|| {
                    loop {
                        let Some((episode, url)) = lock(&work).pop_front() else {
                            break;
                        };
                        let dest = dir.join(format!("{episode}.jpg"));
                        match feeds::save_episode_thumbnail(&self.http, &url, &dest) {
                            Ok(()) => {
                                if self.store.set_episode_image(episode, &dest).is_ok() {
                                    self.emit(Event::EpisodeChanged(episode));
                                }
                            }
                            Err(err) => log::debug!("thumbnail for {episode}: {err:#}"),
                        }
                    }
                });
            }
        });
    }

    /// Refresh the given feeds (or all of them), a few at a time.
    fn refresh_feeds(&self, ids: Option<Vec<FeedId>>, quiet: bool) {
        let ids = ids.unwrap_or_else(|| {
            self.logged(self.store.feeds())
                .into_iter()
                .map(|f| f.id)
                .collect()
        });
        if ids.is_empty() {
            return;
        }
        let total = ids.len();
        let now_refreshing = self.refreshing.fetch_add(total, Ordering::SeqCst) + total;
        self.emit(Event::Refreshing(now_refreshing));

        let work = Mutex::new(VecDeque::from(ids));
        let new_episodes = AtomicUsize::new(0);
        let failures = Mutex::new(Vec::<String>::new());
        std::thread::scope(|scope| {
            for _ in 0..REFRESH_WORKERS.min(total) {
                scope.spawn(|| {
                    loop {
                        let Some(id) = lock(&work).pop_front() else {
                            break;
                        };
                        match self.refresh_one(id) {
                            Ok(added) => {
                                new_episodes.fetch_add(added, Ordering::SeqCst);
                            }
                            Err(err) => {
                                let text = message(&err);
                                let _ = self.store.set_feed_refreshed(id, None, Some(&text));
                                lock(&failures).push(text);
                            }
                        }
                        let left = self.refreshing.fetch_sub(1, Ordering::SeqCst) - 1;
                        self.emit(Event::FeedsChanged);
                        self.emit(Event::Refreshing(left));
                    }
                });
            }
        });

        if quiet {
            return;
        }
        let failures = failures.into_inner().unwrap_or_default();
        let added = new_episodes.load(Ordering::SeqCst);
        if let Some(first) = failures.first() {
            let text = if total == 1 {
                format!("Couldn't refresh: {first}")
            } else {
                format!(
                    "{} couldn't be refreshed. {first}",
                    plural(failures.len(), "subscription", "subscriptions")
                )
            };
            self.notice(NoticeKind::Error, text);
        } else if added > 0 {
            self.notice(NoticeKind::Success, format!("{added} new."));
        } else {
            self.notice(NoticeKind::Info, "Everything is up to date.".to_string());
        }
    }

    /// Returns the number of episodes that were not known before.
    fn refresh_one(&self, id: FeedId) -> Result<usize> {
        let Some(feed) = self.store.feed(id)? else {
            return Ok(0);
        };
        let Some(listing) = self.list_feed(&feed)? else {
            self.store.set_feed_refreshed(id, None, None)?;
            // Nothing new, but an earlier picture download may have failed.
            self.update_artwork(&feed);
            self.fetch_thumbnails(id);
            return Ok(0);
        };
        self.store.update_feed_meta(id, &listing.meta)?;
        let added = if listing.approximate_dates {
            self.store.add_new_episodes(id, &listing.episodes)?
        } else {
            self.store.upsert_episodes(id, &listing.episodes, true)?
        };
        self.store
            .set_feed_refreshed(id, validators_of(&listing), None)?;
        if added > 0 {
            self.emit(Event::EpisodesChanged);
        }
        self.after_listing(id, &listing);
        Ok(added)
    }

    // ---- downloads ------------------------------------------------------

    /// Start queued downloads while there are free slots.
    fn pump(inner: &Arc<Inner>) {
        loop {
            let (id, cancel) = {
                let mut queue = lock(&inner.queue);
                if queue.active.len() >= MAX_DOWNLOADS {
                    return;
                }
                let Some(id) = queue.pending.pop_front() else {
                    return;
                };
                let cancel = Arc::new(AtomicBool::new(false));
                queue.active.insert(id, cancel.clone());
                (id, cancel)
            };
            let worker = inner.clone();
            std::thread::spawn(move || {
                let arrived = worker.run_download(id, &cancel);
                lock(&worker.queue).active.remove(&id);
                Inner::pump(&worker);
                if arrived {
                    worker.auto_send();
                }
            });
        }
    }

    /// Returns whether the episode was downloaded.
    fn run_download(&self, id: EpisodeId, cancel: &AtomicBool) -> bool {
        let _ = self.store.set_state(id, EpisodeState::Downloading, None);
        self.emit(Event::EpisodeChanged(id));

        let arrived = match self.download_episode(id, cancel) {
            Ok(()) => {
                self.emit(Event::FeedsChanged);
                true
            }
            Err(err) if is_cancelled(&err) => {
                let _ = self.store.set_state(id, EpisodeState::Available, None);
                false
            }
            Err(err) => {
                let text = message(&err);
                let _ = self.store.set_state(id, EpisodeState::Failed, Some(&text));
                let title = self
                    .store
                    .episode(id)
                    .ok()
                    .flatten()
                    .map(|e| e.title)
                    .unwrap_or_else(|| "the download".to_string());
                self.notice(
                    NoticeKind::Error,
                    format!("Couldn't download “{title}”. {text}"),
                );
                false
            }
        };
        self.emit(Event::EpisodeChanged(id));
        arrived
    }

    fn progress_reporter(&self, id: EpisodeId) -> impl FnMut(Phase, u64, Option<u64>) + '_ {
        let mut last = Instant::now() - Duration::from_secs(1);
        let mut last_phase = None;
        move |phase, done, total| {
            let finished = total.is_some_and(|t| done >= t);
            if last_phase != Some(phase) || finished || last.elapsed() >= Duration::from_millis(120)
            {
                last = Instant::now();
                last_phase = Some(phase);
                self.emit(Event::Progress {
                    id,
                    phase,
                    done,
                    total,
                });
            }
        }
    }

    fn download_episode(&self, id: EpisodeId, cancel: &AtomicBool) -> Result<()> {
        let episode = self
            .store
            .episode(id)?
            .context("the episode no longer exists")?;
        let settings = self.settings();
        let incoming = self.work_dir(&settings).join(".incoming");
        std::fs::create_dir_all(&incoming)
            .with_context(|| format!("could not create {}", incoming.display()))?;
        let mut report = self.progress_reporter(id);
        let mp3 = incoming.join(format!("{id}.mp3"));

        let mut from_ytdlp = None;
        let mut page_fallback = None;
        // A track known by name (song search, Spotify, Navidrome single) may
        // fill in its title and artist after the audio arrives.
        let mut known = None;
        let media_url = match &episode.media_url {
            Some(url) => match NavidromeLink::parse(url) {
                Some(NavidromeLink::Song { id: song_id, suffix }) => {
                    let config = NavidromeConfig::from_settings(&settings)
                        .context("Set up your Navidrome server in Settings first.")?;
                    let client = NavidromeClient::new(&self.http, config);
                    if episode.feed_id.is_none()
                        && let Ok(Some(song)) = client.song(&song_id)
                    {
                        let _ = self.store.set_details(
                            id,
                            Some(&song.title),
                            Some(&song.artist),
                            song.duration_secs,
                            None,
                        );
                        let _ = self.store.set_artist(id, &song.artist);
                        known = Some((song.title.clone(), song.artist.clone()));
                        self.emit(Event::EpisodeChanged(id));
                    }
                    Some(client.stream_url(&song_id, suffix.as_deref())?)
                }
                Some(_) => bail!("That Navidrome item has no audio to download."),
                None => Some(url.clone()),
            },
            None => None,
        };
        if let Some(media_url) = &media_url {
            let part = incoming.join(format!("{id}.part"));
            download::download(&self.http, media_url, &part, cancel, |done, total| {
                report(Phase::Downloading, done, total)
            })?;
            let head = read_head(&part);
            if looks_like_mp3(&head) {
                replace_file(&part, &mp3)?;
            } else if looks_like_html(&head) {
                // The "media" link led to a web page; let yt-dlp read it.
                let _ = std::fs::remove_file(&part);
                page_fallback = Some(
                    episode
                        .page_url
                        .clone()
                        .unwrap_or_else(|| media_url.clone()),
                );
            } else {
                let _ = self.store.set_state(id, EpisodeState::Processing, None);
                self.emit(Event::EpisodeChanged(id));
                let ffmpeg = self.ensure_ffmpeg(cancel)?;
                let total = episode.duration_secs.map(u64::from);
                let converted = convert::to_mp3(
                    &ffmpeg,
                    &part,
                    &mp3,
                    settings.quality.vbr(),
                    cancel,
                    |secs| report(Phase::Converting, secs, total),
                );
                if converted.is_ok() || !is_cancelled(converted.as_ref().unwrap_err()) {
                    let _ = std::fs::remove_file(&part);
                }
                converted?;
            }
        }

        let page_url = page_fallback.or_else(|| {
            episode
                .media_url
                .is_none()
                .then(|| episode.page_url.clone())
                .flatten()
        });
        // A track from Spotify is known by name; its audio has to be found.
        if let Some(page_url) = page_url {
            let mut converting = false;
            let mut on_progress = |update| match update {
                ytdlp::Progress::Downloading { done, total } => {
                    report(Phase::Downloading, done, total)
                }
                ytdlp::Progress::Converting => {
                    if !converting {
                        converting = true;
                        let _ = self.store.set_state(id, EpisodeState::Processing, None);
                        self.emit(Event::EpisodeChanged(id));
                    }
                }
            };
            // Things known by name rather than by address: a song picked
            // from a search, or a Spotify track.
            let by_name = match SongLink::parse(&page_url) {
                Some(song) => Some(spotify::Track {
                    id: String::new(),
                    title: song.title,
                    artist: song.artist,
                    duration_secs: song.duration_secs,
                }),
                None => match SpotifyLink::parse(&page_url)
                    .filter(|link| link.kind == SpotifyKind::Track)
                {
                    Some(link) => Some(self.spotify_track(&episode, &link)?),
                    None => None,
                },
            };
            let stem = id.to_string();
            let info = match by_name {
                Some(track) => {
                    self.emit(Event::EpisodeChanged(id));
                    let info = self.find_recording(
                        &track,
                        &incoming,
                        &stem,
                        &settings,
                        cancel,
                        &mut on_progress,
                    )?;
                    known = Some((track.title, track.artist));
                    info
                }
                None => {
                    let (ytdlp, ffmpeg, runtime) = self.ensure_media_tools(cancel)?;
                    let request = ytdlp::Request {
                        ytdlp: &ytdlp,
                        ffmpeg: ffmpeg.as_deref(),
                        js_runtime: runtime.as_ref(),
                        url: &page_url,
                        out_dir: &incoming,
                        stem: &stem,
                        vbr_quality: settings.quality.vbr(),
                        pick: None,
                    };
                    ytdlp::extract_audio(&request, cancel, &mut on_progress)?.1
                }
            };
            from_ytdlp = Some(info);
        } else if episode.media_url.is_none() {
            bail!("This item has no audio to download.");
        }

        if !mp3.is_file() {
            bail!("The download produced no audio file.");
        }
        self.finish_download(&episode, &settings, &mp3, from_ytdlp, known)
    }

    /// What Spotify says a track is: from the playlist it was listed in, or
    /// (for a single track link) asked for now.
    fn spotify_track(&self, episode: &Episode, link: &SpotifyLink) -> Result<spotify::Track> {
        if let (Some(artist), true) = (&episode.artist, episode.feed_id.is_some()) {
            return Ok(spotify::Track {
                id: link.id.clone(),
                title: episode.title.clone(),
                artist: artist.clone(),
                duration_secs: episode.duration_secs,
            });
        }
        let track = spotify::fetch_track(&self.http, &link.id)?;
        self.store.set_details(
            episode.id,
            Some(&track.title),
            Some(&track.artist),
            track.duration_secs,
            None,
        )?;
        Ok(track)
    }

    /// Find a track's recording on YouTube Music and fetch it: first a song
    /// of the right length, then whatever the search puts first.
    fn find_recording(
        &self,
        track: &spotify::Track,
        incoming: &Path,
        stem: &str,
        settings: &Settings,
        cancel: &AtomicBool,
        on_progress: &mut dyn FnMut(ytdlp::Progress),
    ) -> Result<ytdlp::Info> {
        let (ytdlp, ffmpeg, runtime) = self.ensure_media_tools(cancel)?;
        let query = format!("{} {}", track.artist, track.title);
        let songs = ytdlp::music_search_url(&query);
        let mut attempts = Vec::new();
        if let Some(seconds) = track.duration_secs {
            attempts.push((
                songs.clone(),
                ytdlp::Pick {
                    among: 6,
                    duration: Some(ytdlp::duration_window(seconds)),
                },
            ));
        }
        let first = ytdlp::Pick {
            among: 1,
            duration: None,
        };
        attempts.push((songs, first));
        attempts.push((format!("ytsearch1:{query} audio"), first));

        for (url, pick) in attempts {
            let request = ytdlp::Request {
                ytdlp: &ytdlp,
                ffmpeg: ffmpeg.as_deref(),
                js_runtime: runtime.as_ref(),
                url: &url,
                out_dir: incoming,
                stem,
                vbr_quality: settings.quality.vbr(),
                pick: Some(pick),
            };
            match ytdlp::extract_audio(&request, cancel, &mut *on_progress) {
                Ok((_, info)) => return Ok(info),
                // Nothing suitable in this search: try the next, looser one.
                Err(err) if err.downcast_ref::<ytdlp::NoMatch>().is_some() => continue,
                Err(err) => return Err(err),
            }
        }
        bail!(
            "Couldn't find “{}” by {} on YouTube Music.",
            track.title,
            track.artist
        )
    }

    /// Name, tag and file the finished MP3, then record it.
    fn finish_download(
        &self,
        episode: &Episode,
        settings: &Settings,
        mp3: &Path,
        info: Option<ytdlp::Info>,
        known: Option<(String, String)>,
    ) -> Result<()> {
        let id = episode.id;
        let existing = tags::read(mp3).unwrap_or_default();
        let info = info.unwrap_or_default();
        // The file knows its own length better than any listing does.
        let duration = Some(existing.duration_secs)
            .filter(|d| *d > 0)
            .or(info.duration_secs)
            .or(episode.duration_secs);
        let feed = match episode.feed_id {
            Some(feed_id) => self.store.feed(feed_id)?,
            None => None,
        };

        let (folder, file_name) = match &feed {
            // A track of a playlist or album: tagged as music, filed under
            // the playlist's name.
            Some(feed) if feed.kind.is_collection() => {
                let from_spotify = feed.kind == FeedKind::Spotify;
                let title = match (&known, &info.title) {
                    (Some((title, _)), _) => title.clone(),
                    (None, Some(title)) if !from_spotify => title.clone(),
                    _ => episode.title.clone(),
                };
                let artist = known
                    .as_ref()
                    .map(|(_, artist)| artist.clone())
                    .or_else(|| info.artist.clone().filter(|_| !from_spotify))
                    .or_else(|| episode.artist.clone())
                    .or(info.artist.clone())
                    .unwrap_or_default();
                let album = info
                    .album
                    .clone()
                    .or_else(|| {
                        (from_spotify && feed.url.contains("/album/")).then(|| feed.title.clone())
                    })
                    .or_else(|| {
                        (feed.kind == FeedKind::Navidrome)
                            .then(|| {
                                existing
                                    .album
                                    .clone()
                                    .filter(|album| !album.trim().is_empty())
                                    .or_else(|| {
                                        (!episode.description.trim().is_empty())
                                            .then(|| episode.description.clone())
                                    })
                            })
                            .flatten()
                    });
                self.store
                    .set_details(id, Some(&title), None, duration, None)?;
                if !artist.is_empty() {
                    self.store.set_artist(id, &artist)?;
                }
                self.write_tags(
                    id,
                    mp3,
                    &TagInfo {
                        title: &title,
                        artist: if artist.is_empty() {
                            "Unknown"
                        } else {
                            &artist
                        },
                        album: album.as_deref(),
                        genre: None,
                        published_at: episode.published_at.or(info.published_at),
                        cover_png: None,
                    },
                );
                let folder = if feed.kind == FeedKind::Navidrome {
                    // Offline-friendly layout shared with the Android apps:
                    // Music/<Artist>/<Album>/<Artist> - <Title>.mp3
                    let artist_dir = naming::sanitize(
                        if artist.trim().is_empty() {
                            "Unknown Artist"
                        } else {
                            artist.as_str()
                        },
                        80,
                    );
                    let album_name = album
                        .clone()
                        .filter(|name| !name.trim().is_empty())
                        .unwrap_or_else(|| "Unknown Album".to_string());
                    let album_dir = naming::sanitize(&album_name, 80);
                    format!("{artist_dir}/{album_dir}")
                } else {
                    naming::sanitize(&feed.title, 80)
                };
                (folder, naming::single_file_name(&artist, &title, "mp3"))
            }
            // An episode of a show: the show is artist and album.
            Some(feed) => {
                self.store.set_details(id, None, None, duration, None)?;
                let (title, file_name) = show_naming(episode, settings).unwrap_or_else(|| {
                    (
                        episode.title.clone(),
                        naming::episode_file_name(None, &episode.title, "mp3"),
                    )
                });
                self.write_tags(
                    id,
                    mp3,
                    &TagInfo {
                        title: &title,
                        artist: &episode.show,
                        album: Some(&episode.show),
                        genre: Some("Podcast"),
                        published_at: episode.published_at,
                        cover_png: feed.image_path.as_deref(),
                    },
                );
                (naming::sanitize(&episode.show, 80), file_name)
            }
            // A one-off: trust Spotify, then yt-dlp, then the file itself.
            None => {
                let (known_title, known_artist) = known.unzip();
                let title = known_title
                    .or(info.title.clone())
                    .or(existing.title.clone())
                    .unwrap_or_else(|| title_from_url(&episode.guid));
                let artist = known_artist
                    .or(info.artist.clone())
                    .or(existing.artist.clone())
                    .filter(|a| !a.is_empty())
                    .or(Some(episode.show.clone()).filter(|s| !s.is_empty()))
                    .unwrap_or_default();
                self.store.set_details(
                    id,
                    Some(&title),
                    Some(&artist),
                    duration,
                    info.published_at,
                )?;
                self.write_tags(
                    id,
                    mp3,
                    &TagInfo {
                        title: &title,
                        artist: if artist.is_empty() {
                            "Unknown"
                        } else {
                            &artist
                        },
                        album: info.album.as_deref().or(existing.album.as_deref()),
                        genre: None,
                        published_at: info.published_at.or(episode.published_at),
                        cover_png: None,
                    },
                );
                (
                    SINGLES_FOLDER.to_string(),
                    naming::single_file_name(&artist, &title, "mp3"),
                )
            }
        };

        let dir = self.work_dir(settings).join(folder);
        std::fs::create_dir_all(&dir)
            .with_context(|| format!("could not create {}", dir.display()))?;
        let dest = naming::unique_path(&dir, &file_name);
        replace_file(mp3, &dest)?;
        let size = std::fs::metadata(&dest)?.len();
        self.store.set_downloaded(id, &dest, size)?;
        Ok(())
    }

    /// Tags are a nicety: a file that cannot be tagged is still worth having.
    fn write_tags(&self, id: EpisodeId, mp3: &Path, info: &TagInfo<'_>) {
        if let Err(err) = tags::write(mp3, info) {
            log::warn!("tags for {id}: {err:#}");
        }
    }

    /// Give files that are still on this computer the names and titles the
    /// current settings ask for. A copy already on the phone is then out of
    /// date, and is replaced at the next send.
    fn rename_local_files(&self) {
        let settings = self.settings();
        let mut changed = false;
        for episode in self.logged(self.store.with_local_or_device()) {
            let Some(local) = episode.local_path.clone().filter(|path| path.is_file()) else {
                continue;
            };
            let Some((title, file_name)) = show_naming(&episode, &settings) else {
                continue;
            };
            let current = local.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if same_file_name(current, &file_name) {
                continue;
            }
            self.write_tags(
                episode.id,
                &local,
                &TagInfo {
                    title: &title,
                    artist: &episode.show,
                    album: Some(&episode.show),
                    genre: Some("Podcast"),
                    published_at: episode.published_at,
                    cover_png: None,
                },
            );
            let Some(dir) = local.parent() else { continue };
            let dest = naming::unique_path(dir, &file_name);
            if std::fs::rename(&local, &dest).is_err() {
                continue;
            }
            let size = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
            let _ = self.store.set_local_path(episode.id, &dest, size);
            let _ = self.store.mark_device_stale(episode.id);
            changed = true;
        }
        if changed {
            self.emit(Event::EpisodesChanged);
        }
    }

    // ---- tools ----------------------------------------------------------

    fn publish_tools_status(&self) {
        let status = self.tools.status();
        *lock(&self.tools_status) = status.clone();
        self.emit(Event::Tools {
            status,
            activity: ToolsActivity::Idle,
        });
    }

    fn tools_reporter(&self) -> impl FnMut(&str, u64, Option<u64>) + '_ {
        let mut last = Instant::now() - Duration::from_secs(1);
        let mut last_label = String::new();
        move |label, done, total| {
            if label != last_label || last.elapsed() >= Duration::from_millis(150) {
                last = Instant::now();
                last_label = label.to_string();
                self.emit(Event::Tools {
                    status: lock(&self.tools_status).clone(),
                    activity: ToolsActivity::Working {
                        label: label.to_string(),
                        done,
                        total,
                    },
                });
            }
        }
    }

    fn ensure_ffmpeg(&self, cancel: &AtomicBool) -> Result<PathBuf> {
        if let Some(ffmpeg) = self.tools.ffmpeg() {
            return Ok(ffmpeg);
        }
        let _guard = lock(&self.tools_setup);
        if let Some(ffmpeg) = self.tools.ffmpeg() {
            return Ok(ffmpeg);
        }
        let mut report = self.tools_reporter();
        let result = self.tools.install_ffmpeg(&self.http, cancel, &mut report);
        drop(report);
        self.publish_tools_status();
        result
    }

    /// yt-dlp, ffmpeg and a JavaScript runtime, installing what is missing.
    fn ensure_media_tools(
        &self,
        cancel: &AtomicBool,
    ) -> Result<(PathBuf, Option<PathBuf>, Option<JsRuntime>)> {
        let found = (
            self.tools.ytdlp(),
            self.tools.ffmpeg(),
            self.tools.js_runtime(),
        );
        if let (Some(ytdlp), Some(ffmpeg), Some(runtime)) = found {
            return Ok((ytdlp, Some(ffmpeg), Some(runtime)));
        }
        let _guard = lock(&self.tools_setup);
        let mut report = self.tools_reporter();
        let result = (|| {
            let ytdlp = match self.tools.ytdlp() {
                Some(path) => path,
                None => self.tools.install_ytdlp(&self.http, cancel, &mut report)?,
            };
            let ffmpeg = match self.tools.ffmpeg() {
                Some(path) => path,
                None => self.tools.install_ffmpeg(&self.http, cancel, &mut report)?,
            };
            // Only YouTube needs the runtime, so failing to get one is not
            // a reason to refuse other sites.
            let runtime = match self.tools.js_runtime() {
                Some(runtime) => Some(runtime),
                None => match self.tools.install_deno(&self.http, cancel, &mut report) {
                    Ok(runtime) => Some(runtime),
                    Err(err) if is_cancelled(&err) => return Err(err),
                    Err(err) => {
                        log::warn!("no JavaScript runtime: {err:#}");
                        None
                    }
                },
            };
            Ok((ytdlp, Some(ffmpeg), runtime))
        })();
        drop(report);
        self.publish_tools_status();
        result
    }

    // ---- the phone ------------------------------------------------------

    fn adb(&self) -> Option<Adb> {
        self.tools.adb().map(Adb::new)
    }

    fn is_connected(&self) -> bool {
        matches!(*lock(&self.device), DeviceStatus::Connected(_))
    }

    fn connected(&self) -> Result<(Adb, DeviceInfo)> {
        let adb = self.adb().context("adb is not installed.")?;
        match lock(&self.device).clone() {
            DeviceStatus::Connected(info) => Ok((adb, info)),
            DeviceStatus::Unauthorized => {
                bail!("Unlock the phone and tap Allow on the USB debugging prompt.")
            }
            _ => bail!("Connect your Kompakt first."),
        }
    }

    /// Look for the phone. Free space is only asked for when the phone has
    /// just appeared, when `measure` is set, or every tenth call.
    /// Returns true when the phone has just been connected.
    fn poll_device_with(&self, measure: bool) -> bool {
        if self.device_restarting.load(Ordering::SeqCst) {
            return false;
        }
        let serial = |status: &DeviceStatus| match status {
            DeviceStatus::Connected(info) => Some(info.serial.clone()),
            _ => None,
        };
        let adb = self.adb();
        let mut status = match &adb {
            Some(adb) => adb.connection(),
            None => DeviceStatus::NoAdb,
        };
        if let (Some(adb), DeviceStatus::Connected(info)) = (&adb, &mut status) {
            let previous = match &*lock(&self.device) {
                DeviceStatus::Connected(old) if old.serial == info.serial => Some(old.clone()),
                _ => None,
            };
            let tick = self.device_polls.fetch_add(1, Ordering::Relaxed);
            match previous {
                Some(old) if !measure && !tick.is_multiple_of(10) => {
                    info.free_bytes = old.free_bytes;
                    info.total_bytes = old.total_bytes;
                }
                _ => {
                    if let Ok((free, total)) = adb.space(&info.serial) {
                        info.free_bytes = free;
                        info.total_bytes = total;
                    }
                }
            }
        }
        let (changed, newly_connected) = {
            let mut current = lock(&self.device);
            let changed = *current != status;
            let prev_serial = serial(&current);
            let next_serial = serial(&status);
            let newly = next_serial.is_some() && next_serial != prev_serial;
            if next_serial != prev_serial {
                *lock(&self.synced_serial) = None;
                *lock(&self.last_sync_attempt) = None;
                self.logged_storage_unready.store(false, Ordering::SeqCst);
            }
            *current = status.clone();
            (changed, newly)
        };
        if changed {
            self.emit(Event::Device(status));
        }
        newly_connected
    }

    // ---- the phone over Wi-Fi -------------------------------------------
    //
    // adb can reach a phone over the network once the phone has been told,
    // over the cable, to listen for it. So: each time the phone is on the
    // cable, note its Wi-Fi address and switch listening on; whenever no
    // phone is attached, try that address. The phone forgets to listen
    // when it restarts, and then needs the cable once more.

    fn wifi_address(&self) -> Option<String> {
        self.store.note(WIFI_ADDRESS).ok().flatten()
    }

    /// With the phone on the cable, get it ready to be reached over Wi-Fi.
    fn prepare_wifi(&self, adb: &Adb, info: &DeviceInfo) {
        if !self.settings().wifi || info.over_wifi() {
            return;
        }
        let Some(ip) = adb.wifi_address(&info.serial) else {
            log::info!("the phone is not on a Wi-Fi network; nothing to set up");
            return;
        };
        let address = format!("{ip}:{}", device::WIFI_PORT);
        if self.wifi_address().as_deref() != Some(&address) {
            if let Some(old) = self.wifi_address() {
                adb.disconnect(&old);
            }
            if let Err(err) = self.store.set_note(WIFI_ADDRESS, &address) {
                log::warn!("remembering the phone's address: {err:#}");
            }
        }
        if adb.listens_on_wifi(&info.serial) {
            return;
        }
        // The phone drops off the cable for a moment while it switches.
        self.device_restarting.store(true, Ordering::SeqCst);
        match adb.listen_on_wifi(&info.serial) {
            Ok(()) => {
                let deadline = Instant::now() + Duration::from_secs(15);
                loop {
                    std::thread::sleep(Duration::from_millis(500));
                    let back = matches!(
                        adb.connection(),
                        DeviceStatus::Connected(now) if now.serial == info.serial
                    );
                    if back || Instant::now() > deadline {
                        break;
                    }
                }
                log::info!("the phone now listens on Wi-Fi at {address}");
            }
            Err(err) => log::warn!("{err:#}"),
        }
        self.device_restarting.store(false, Ordering::SeqCst);
    }

    /// Try the phone's Wi-Fi address now. Returns true if it answered.
    fn connect_over_wifi(&self) -> bool {
        if !self.settings().wifi {
            return false;
        }
        match (self.adb(), self.wifi_address()) {
            (Some(adb), Some(address)) => adb.connect(&address),
            _ => false,
        }
    }

    /// Called by the watcher while no phone is attached: now and then, try
    /// the phone's Wi-Fi address on a thread of its own (an address that
    /// does not answer takes a while to give up on).
    fn reach_over_wifi(self: &Arc<Self>) {
        if !self.settings().wifi
            || !matches!(*lock(&self.device), DeviceStatus::Disconnected)
            || self.wifi_address().is_none()
        {
            return;
        }
        {
            let mut last = lock(&self.wifi_last_try);
            if last.is_some_and(|at| at.elapsed() < WIFI_RETRY) {
                return;
            }
            *last = Some(Instant::now());
        }
        if self.wifi_trying.swap(true, Ordering::SeqCst) {
            return;
        }
        let inner = self.clone();
        std::thread::spawn(move || {
            let reached = inner.connect_over_wifi();
            *lock(&inner.wifi_last_try) = Some(Instant::now());
            inner.wifi_trying.store(false, Ordering::SeqCst);
            if reached && inner.poll_device_with(true) {
                inner.sync_device();
            }
        });
    }

    /// True while a phone is connected whose storage has not been reconciled
    /// cleanly yet (for example, it was locked right after a reboot).
    fn needs_sync(&self) -> bool {
        if self.sync_running.load(Ordering::SeqCst) {
            return false;
        }
        let current = match &*lock(&self.device) {
            DeviceStatus::Connected(info) => info.serial.clone(),
            _ => return false,
        };
        if lock(&self.synced_serial).as_deref() == Some(current.as_str()) {
            return false;
        }
        let last = *lock(&self.last_sync_attempt);
        last.is_none_or(|at| at.elapsed() >= SYNC_RETRY)
    }

    /// Sync with the phone on a thread of its own.
    fn start_sync(self: &Arc<Self>) {
        let inner = self.clone();
        std::thread::spawn(move || inner.sync_device());
    }

    /// Bring Ferry's records and the phone in line, then send what is
    /// waiting. Runs each time the phone is plugged in:
    /// 1. carry out removals asked for while it was away;
    /// 2. forget files that were deleted on the phone, notice ones that are
    ///    already there;
    /// 3. rename files whose names no longer match the settings;
    /// 4. send everything that was downloaded in the meantime.
    fn sync_device(self: &Arc<Self>) {
        if self.sync_running.swap(true, Ordering::SeqCst) {
            return;
        }
        *lock(&self.last_sync_attempt) = Some(Instant::now());
        let mut synced = false;
        if let Ok((adb, info)) = self.connected() {
            let _device = lock(&self.device_work);
            if !adb.storage_ready(&info.serial) {
                if !self.logged_storage_unready.swap(true, Ordering::SeqCst) {
                    log::info!(
                        "the phone's storage is not ready yet (locked or still starting); \
                         waiting before syncing"
                    );
                }
            } else {
                self.logged_storage_unready.store(false, Ordering::SeqCst);
                self.prepare_wifi(&adb, &info);
                for episode in self.logged(self.store.pending_removals()) {
                    if let Err(err) = self.remove_now(&adb, &info, &episode) {
                        log::warn!("removing {} from the phone: {err:#}", episode.title);
                    }
                }
                match self.reconcile_device(&adb, &info) {
                    Ok(()) => {
                        synced = true;
                        *lock(&self.synced_serial) = Some(info.serial.clone());
                    }
                    Err(err) => log::warn!("checking the phone's files: {err:#}"),
                }
                if synced {
                    self.sort_on_device(&adb, &info);
                    self.rename_on_device(&adb, &info);
                    self.sync_playback_states_from_device(&adb, &info);
                    self.sync_playlists_on_device(&adb, &info);
                    self.sync_metadata_to_device(&adb, &info);
                }
                self.emit(Event::EpisodesChanged);
                self.emit(Event::FeedsChanged);
                self.emit(Event::PlaylistsChanged);
            }
        }
        self.sync_running.store(false, Ordering::SeqCst);
        if synced {
            self.poll_device_with(true);
            self.auto_send();
        }
    }

    /// Where an episode's file belongs on the phone: its folder and name
    /// here, mirrored under the device folder.
    fn remote_for(settings: &Settings, episode: &Episode, local: &Path) -> Option<String> {
        let file_name = local.file_name()?.to_str()?;
        let navidrome_folder = (episode.feed_kind == Some(FeedKind::Navidrome))
            .then(|| {
                let album = local
                    .parent()
                    .and_then(Path::file_name)
                    .and_then(|f| f.to_str())
                    .unwrap_or("");
                let artist = local
                    .parent()
                    .and_then(Path::parent)
                    .and_then(Path::file_name)
                    .and_then(|f| f.to_str())
                    .unwrap_or("");
                if artist.is_empty() {
                    album.to_string()
                } else {
                    format!("{artist}/{album}")
                }
            })
            .filter(|folder| !folder.is_empty());
        let simple_folder = if settings.device_subfolders {
            local
                .parent()
                .and_then(Path::file_name)
                .and_then(|f| f.to_str())
        } else {
            None
        };
        let folder = navidrome_folder.as_deref().or(simple_folder);
        Some(device::remote_path(
            Self::device_dir_for(settings, episode),
            folder,
            file_name,
        ))
    }

    /// The top-level folder on the phone an episode belongs in. Shows and
    /// channels are podcasts, lists of songs are music; a one-off is
    /// judged by what it is known to be, then by its length.
    fn device_dir_for<'a>(settings: &'a Settings, episode: &Episode) -> &'a str {
        if !settings.device_categories {
            return &settings.device_dir;
        }
        let page = episode.page_url.as_deref().unwrap_or_default();
        let talk = match episode.feed_kind {
            Some(FeedKind::Podcast | FeedKind::YouTube | FeedKind::Other) => true,
            Some(FeedKind::Spotify | FeedKind::Playlist | FeedKind::Navidrome) => false,
            None => {
                SongLink::parse(page).is_none()
                    && SpotifyLink::parse(page).is_none()
                    && episode
                        .duration_secs
                        .is_some_and(|secs| secs >= LONG_LISTEN_SECS)
            }
        };
        if talk { PODCASTS_DIR } else { MUSIC_DIR }
    }

    /// Every folder on the phone that may hold listening audio.
    fn device_roots(settings: &Settings) -> Vec<String> {
        let mut roots: Vec<String> = Vec::new();
        for dir in [
            settings.device_dir.as_str(),
            MUSIC_DIR,
            PODCASTS_DIR,
            AUDIOBOOKS_DIR,
        ] {
            let root = format!("{}/{}", device::STORAGE_ROOT, dir.trim_matches('/'));
            if !roots.contains(&root) {
                roots.push(root);
            }
        }
        roots
    }

    /// The root a file on the phone is under, and its path below that.
    fn split_root<'a>(roots: &'a [String], path: &'a str) -> Option<(&'a str, &'a str)> {
        roots.iter().find_map(|root| {
            let tail = path.strip_prefix(root.as_str())?.strip_prefix('/')?;
            Some((root.as_str(), tail))
        })
    }

    /// Move files on the phone that are under the wrong top-level folder,
    /// such as podcasts sent to Music before they had a folder of their own.
    fn sort_on_device(&self, adb: &Adb, info: &DeviceInfo) {
        let settings = self.settings();
        let roots = Self::device_roots(&settings);
        for episode in self.logged(self.store.with_local_or_device()) {
            // Files discovered on the phone stay where they already are.
            if episode.guid.starts_with(DEVICE_GUID_PREFIX) {
                continue;
            }
            let Some(old) = episode.device_path.clone() else {
                continue;
            };
            let Some((root, tail)) = Self::split_root(&roots, &old) else {
                continue;
            };
            let wanted = format!(
                "{}/{}",
                device::STORAGE_ROOT,
                Self::device_dir_for(&settings, &episode).trim_matches('/')
            );
            if root == wanted {
                continue;
            }
            let new = format!("{wanted}/{tail}");
            if adb.file_size(&info.serial, &new).is_some() {
                continue;
            }
            let moved = (|| -> Result<()> {
                adb.move_file(&info.serial, &old, &new)?;
                let _ = adb.scan(&info.serial, &old);
                let _ = adb.scan(&info.serial, &new);
                if let Some((folder, _)) = old.rsplit_once('/')
                    && folder != root
                {
                    adb.remove_dir_if_empty(&info.serial, folder);
                }
                self.store.set_device_path(episode.id, Some(&new))
            })();
            match moved {
                Ok(()) => self.emit(Event::EpisodeChanged(episode.id)),
                Err(err) => log::warn!("moving {} on the phone: {err:#}", episode.title),
            }
        }
    }

    /// Forget files that were deleted on the phone; notice files that are
    /// already there.
    fn reconcile_device(&self, adb: &Adb, info: &DeviceInfo) -> Result<()> {
        let settings = self.settings();
        let roots = Self::device_roots(&settings);
        let mut on_phone: HashMap<String, device::RemoteFile> = HashMap::new();
        for root in &roots {
            // Without every folder's listing nothing can be judged: a file
            // that was not listed would be taken for deleted. (A folder
            // that does not exist lists as empty, which is not an error.)
            for file in adb.list_files(&info.serial, root)? {
                on_phone.insert(file.path.clone(), file);
            }
        }

        for episode in self.store.with_local_or_device()? {
            match &episode.device_path {
                Some(path) => {
                    let present = if Self::split_root(&roots, path).is_some() {
                        on_phone.contains_key(path)
                    } else {
                        adb.file_size(&info.serial, path).is_some()
                    };
                    if !present {
                        // It was deleted on the phone, which is the user
                        // saying they are done with it. Don't send it again:
                        // let go of a copy here too (a kept copy stays in
                        // the library folder, but is no longer "waiting").
                        if let Some(local) = &episode.local_path {
                            if !settings.keep_local_copy {
                                self.remove_local_file(local);
                            }
                            self.store.clear_local(episode.id)?;
                        }
                        let mut gone = episode.clone();
                        gone.state = EpisodeState::Available;
                        self.forget_on_device(&gone)?;
                    } else if !settings.keep_local_copy
                        && let Some(local) = &episode.local_path
                    {
                        // The phone has it, and copies are not wanted here
                        // (one left from before that setting was turned off).
                        self.remove_local_file(local);
                        self.store.clear_local(episode.id)?;
                    }
                }
                None => {
                    let Some(local) = &episode.local_path else {
                        continue;
                    };
                    let Some(remote) = Self::remote_for(&settings, &episode, local) else {
                        continue;
                    };
                    let size = std::fs::metadata(local).map(|m| m.len()).ok();
                    if size.is_some() && on_phone.get(&remote).map(|f| f.size) == size {
                        self.arrived_on_device(&episode, &remote, &settings)?;
                    }
                }
            }
        }
        self.adopt_from_device(&roots, &on_phone)
    }

    /// Notice audio files on the phone that Ferry has no record of yet:
    /// 1. match subscribed shows and playlists by file name;
    /// 2. match previously downloaded episodes whose title later changed
    ///    (for example on YouTube) by exact byte size within the same feed;
    /// 3. list any other audio files on the phone (singles, unsubscribed
    ///    shows, music copied directly) as standalone phone items.
    fn adopt_from_device(
        &self,
        roots: &[String],
        on_phone: &HashMap<String, device::RemoteFile>,
    ) -> Result<()> {
        let mut recorded_feed_paths: HashSet<String> = HashSet::new();
        let mut device_rows: HashMap<String, EpisodeId> = HashMap::new();
        for episode in self.store.with_local_or_device()? {
            let Some(path) = episode.device_path else {
                continue;
            };
            if episode.guid.starts_with(DEVICE_GUID_PREFIX) {
                device_rows.insert(path, episode.id);
            } else {
                recorded_feed_paths.insert(path);
            }
        }

        let mut by_folder: HashMap<String, Vec<Feed>> = HashMap::new();
        for feed in self.store.feeds()? {
            by_folder
                .entry(naming::sanitize(&feed.title, 80))
                .or_default()
                .push(feed);
        }

        let mut candidates: Vec<(&str, &str, &str, &device::RemoteFile)> = on_phone
            .values()
            .filter_map(|remote| {
                let (root, tail) = Self::split_root(roots, &remote.path)?;
                if recorded_feed_paths.contains(&remote.path) || !is_device_audio(tail) {
                    return None;
                }
                Some((remote.path.as_str(), root, tail, remote))
            })
            .collect();
        candidates.sort_by_key(|(path, _, _, _)| *path);

        let mut episodes_by_feed: HashMap<FeedId, Vec<Episode>> = HashMap::new();
        let mut adopted_ids: HashSet<EpisodeId> = HashSet::new();
        let mut matched_paths: HashSet<String> = HashSet::new();

        let adopt_episode = |episode: &Episode,
                             path: &str,
                             remote: &device::RemoteFile,
                             device_rows: &mut HashMap<String, EpisodeId>,
                             adopted_ids: &mut HashSet<EpisodeId>,
                             matched_paths: &mut HashSet<String>|
         -> Result<()> {
            log::info!("found {} on the phone", episode.title);
            if episode.state == EpisodeState::Failed {
                self.store.clear_local(episode.id)?;
            }
            self.store.set_device_path_at(
                episode.id,
                Some(path),
                remote.modified_at.or(episode.downloaded_at),
            )?;
            self.store.clear_device_stale(episode.id)?;
            if remote.size > 0 {
                self.store.set_size_bytes(episode.id, remote.size)?;
            }
            if let Some(placeholder) = device_rows.remove(path) {
                let _ = self.store.delete_episode(placeholder);
            }
            adopted_ids.insert(episode.id);
            matched_paths.insert(path.to_string());
            Ok(())
        };

        let eligible = |episode: &Episode, adopted: &HashSet<EpisodeId>| {
            episode.device_path.is_none()
                && episode.local_path.is_none()
                && matches!(
                    episode.state,
                    EpisodeState::Available | EpisodeState::Failed
                )
                && !adopted.contains(&episode.id)
        };

        // Pass 1: match subscribed feeds by file name (shows and collections).
        for &(path, _, tail, remote) in &candidates {
            let Some((folder, file)) = tail.split_once('/').filter(|(_, file)| !file.contains('/'))
            else {
                continue;
            };
            let Some(feeds) = by_folder.get(folder) else {
                continue;
            };
            let mut best: Option<Episode> = None;
            for feed in feeds {
                if let std::collections::hash_map::Entry::Vacant(slot) =
                    episodes_by_feed.entry(feed.id)
                {
                    slot.insert(self.store.episodes_for_feed(feed.id)?);
                }
                for episode in &episodes_by_feed[&feed.id] {
                    if !eligible(episode, &adopted_ids)
                        || !episode_matches_file_name(feed.kind, episode, file)
                    {
                        continue;
                    }
                    let exact_size = remote.size > 0 && episode.size_bytes == Some(remote.size);
                    if best.is_none() || exact_size {
                        best = Some(episode.clone());
                        if exact_size {
                            break;
                        }
                    }
                }
            }
            if let Some(episode) = best {
                adopt_episode(
                    &episode,
                    path,
                    remote,
                    &mut device_rows,
                    &mut adopted_ids,
                    &mut matched_paths,
                )?;
            }
        }

        // Pass 2: match previously downloaded episodes whose title changed
        // since download (common on YouTube) by exact byte size in the same feed.
        for &(path, _, tail, remote) in &candidates {
            if matched_paths.contains(path) || device_rows.contains_key(path) || remote.size == 0 {
                continue;
            }
            let Some((folder, _)) = tail.split_once('/').filter(|(_, file)| !file.contains('/'))
            else {
                continue;
            };
            let Some(feeds) = by_folder.get(folder) else {
                continue;
            };
            let mut hits: Vec<Episode> = Vec::new();
            for feed in feeds {
                if let std::collections::hash_map::Entry::Vacant(slot) =
                    episodes_by_feed.entry(feed.id)
                {
                    slot.insert(self.store.episodes_for_feed(feed.id)?);
                }
                for episode in &episodes_by_feed[&feed.id] {
                    if eligible(episode, &adopted_ids)
                        && episode.downloaded_at.is_some()
                        && episode.size_bytes == Some(remote.size)
                    {
                        hits.push(episode.clone());
                    }
                }
            }
            if hits.len() == 1 {
                adopt_episode(
                    &hits[0],
                    path,
                    remote,
                    &mut device_rows,
                    &mut adopted_ids,
                    &mut matched_paths,
                )?;
            }
        }

        // Pass 3: list any remaining audio files on the phone (singles,
        // unsubscribed shows, or audio put on the phone directly).
        for &(path, root, tail, remote) in &candidates {
            if matched_paths.contains(path) || device_rows.contains_key(path) {
                continue;
            }
            let (show, title) = parse_device_file_label(root, tail);
            log::info!("found {path} on the phone");
            self.store
                .insert_device_file(path, &show, &title, remote.size, remote.modified_at)?;
        }
        Ok(())
    }

    /// Record that an episode is no longer on the phone. A one-off that is
    /// not on this computer either has nowhere left to be, and is dropped.
    fn forget_on_device(&self, episode: &Episode) -> Result<()> {
        if episode.feed_id.is_none() && episode.state != EpisodeState::Downloaded {
            self.store.delete_episode(episode.id)
        } else {
            self.store.set_device_path(episode.id, None)
        }
    }

    /// Record that an episode has reached the phone and, unless copies are
    /// kept, let go of the one here.
    fn arrived_on_device(
        &self,
        episode: &Episode,
        remote: &str,
        settings: &Settings,
    ) -> Result<()> {
        self.store.set_device_path(episode.id, Some(remote))?;
        self.store.clear_device_stale(episode.id)?;
        if !settings.keep_local_copy
            && let Some(local) = &episode.local_path
        {
            self.remove_local_file(local);
            self.store.clear_local(episode.id)?;
        }
        Ok(())
    }

    /// Rename (and retitle) files on the phone whose names no longer match
    /// the naming settings, such as when dates in titles are switched off.
    /// Tags cannot be edited on the phone, so each file makes a round trip.
    fn rename_on_device(&self, adb: &Adb, info: &DeviceInfo) {
        let settings = self.settings();
        let never = AtomicBool::new(false);
        let scratch = self.work_dir(&settings).join(".incoming");
        for episode in self.logged(self.store.with_local_or_device()) {
            // Files that are also here are handled by `rename_local_files`
            // and re-sent.
            if episode.local_path.is_some() {
                continue;
            }
            let Some(old) = episode.device_path.clone() else {
                continue;
            };
            let Some((title, file_name)) = show_naming(&episode, &settings) else {
                continue;
            };
            let Some((folder, current)) = old.rsplit_once('/') else {
                continue;
            };
            if same_file_name(current, &file_name) {
                continue;
            }
            // Only rename when the date-prefix setting actually disagrees with
            // the file on the phone; a video renamed on YouTube after download
            // does not need a round-trip copy.
            let wants_date = settings.date_prefix_titles && episode.published_at.is_some();
            if starts_with_date_prefix(current) == wants_date {
                continue;
            }
            let new = format!("{folder}/{file_name}");
            if adb.file_size(&info.serial, &new).is_some() {
                continue;
            }
            let temp = scratch.join(format!("rename-{}.mp3", episode.id));
            let renamed = (|| -> Result<()> {
                adb.pull(&info.serial, &old, &temp)?;
                tags::write(
                    &temp,
                    &TagInfo {
                        title: &title,
                        artist: &episode.show,
                        album: Some(&episode.show),
                        genre: Some("Podcast"),
                        published_at: episode.published_at,
                        cover_png: None,
                    },
                )?;
                // The new copy is in place and checked before the old one goes.
                adb.push(&info.serial, &temp, &new, &never, |_| {})?;
                adb.remove(&info.serial, &old)?;
                let _ = adb.scan(&info.serial, &old);
                let _ = adb.scan(&info.serial, &new);
                self.store.set_device_path(episode.id, Some(&new))?;
                Ok(())
            })();
            let _ = std::fs::remove_file(&temp);
            match renamed {
                Ok(()) => self.emit(Event::EpisodeChanged(episode.id)),
                Err(err) => log::warn!("renaming {} on the phone: {err:#}", episode.title),
            }
        }
    }

    fn set_transfer(&self, update: impl FnOnce(&mut TransferState)) {
        let state = {
            let mut state = lock(&self.transfer);
            update(&mut state);
            state.clone()
        };
        self.emit(Event::Transfer(state));
    }

    /// Send what is waiting, if the user wants that done without asking and
    /// the phone is here.
    fn auto_send(self: &Arc<Self>) {
        if !self.settings().auto_send || !self.is_connected() {
            return;
        }
        if self.logged(self.store.pending_for_device()).is_empty() {
            return;
        }
        let inner = self.clone();
        std::thread::spawn(move || inner.send_to_device(None, true));
    }

    /// Copy episodes to the phone. One transfer runs at a time; a request
    /// that arrives during one is picked up when it finishes. `quiet`
    /// transfers (the automatic ones) only speak up when something fails.
    fn send_to_device(&self, ids: Option<Vec<EpisodeId>>, quiet: bool) {
        if self.transfer_running.swap(true, Ordering::SeqCst) {
            self.transfer_again.store(true, Ordering::SeqCst);
            return;
        }
        let mut ids = ids;
        let mut quiet = quiet;
        loop {
            self.transfer_once(ids.take(), quiet);
            if !self.transfer_again.swap(false, Ordering::SeqCst) {
                break;
            }
            quiet = true;
        }
        self.transfer_running.store(false, Ordering::SeqCst);
        // A request can slip in between the last check and the line above.
        if self.transfer_again.swap(false, Ordering::SeqCst) {
            self.send_to_device(None, true);
        }
    }

    fn transfer_once(&self, ids: Option<Vec<EpisodeId>>, quiet: bool) {
        let (adb, info) = match self.connected() {
            Ok(connected) => connected,
            Err(err) => {
                if !quiet {
                    self.notice(NoticeKind::Error, message(&err));
                }
                return;
            }
        };
        let _device = lock(&self.device_work);
        let settings = self.settings();

        let candidates = match ids {
            Some(ids) => ids
                .into_iter()
                .filter_map(|id| self.store.episode(id).ok().flatten())
                .collect(),
            None => self.logged(self.store.pending_for_device()),
        };
        // (episode, local file, size, destination)
        let jobs: Vec<(Episode, PathBuf, u64, String)> = candidates
            .into_iter()
            .filter(|e| e.state == EpisodeState::Downloaded && e.device_path.is_none())
            .filter_map(|episode| {
                let local = episode.local_path.clone()?;
                let size = std::fs::metadata(&local).ok()?.len();
                let remote = Self::remote_for(&settings, &episode, &local)?;
                Some((episode, local, size, remote))
            })
            .collect();
        if jobs.is_empty() {
            if !quiet {
                self.notice(
                    NoticeKind::Info,
                    "Everything is already on your Kompakt.".to_string(),
                );
            }
            return;
        }
        let total_bytes: u64 = jobs.iter().map(|job| job.2).sum();
        if let Some(free) = info.free_bytes
            && total_bytes + DEVICE_HEADROOM > free
        {
            self.notice(
                NoticeKind::Error,
                format!(
                    "Not enough room on the phone: {} needed, {} free.",
                    naming::format_bytes(total_bytes),
                    naming::format_bytes(free)
                ),
            );
            return;
        }

        self.transfer_cancel.store(false, Ordering::Relaxed);
        let count = jobs.len();
        self.set_transfer(|state| {
            *state = TransferState {
                active: true,
                count,
                total_bytes,
                ..TransferState::default()
            }
        });

        let mut sent = 0;
        let mut done_before = 0u64;
        let mut failure: Option<String> = None;
        let mut cancelled = false;
        for (index, (episode, local, size, remote)) in jobs.iter().enumerate() {
            self.set_transfer(|state| {
                state.current = Some(episode.id);
                state.index = index + 1;
                state.done_bytes = done_before;
            });
            self.emit(Event::EpisodeChanged(episode.id));
            // If an identical track was already pushed earlier in this batch or
            // already lives on the phone, reuse its path without pushing twice.
            if let Some(dup) = self.logged(self.store.find_duplicate_episode(episode))
                && let Some(existing_remote) = dup.device_path.as_deref()
            {
                if let Err(err) = self.arrived_on_device(episode, existing_remote, &settings) {
                    log::error!("linking deduplicated episode: {err:#}");
                }
                sent += 1;
                self.emit(Event::EpisodeChanged(episode.id));
                done_before += size;
                continue;
            }
            let already_there = adb.file_size(&info.serial, remote) == Some(*size);
            let pushed = if already_there {
                Ok(())
            } else {
                adb.push(
                    &info.serial,
                    local,
                    remote,
                    &self.transfer_cancel,
                    |written| self.set_transfer(|state| state.done_bytes = done_before + written),
                )
            };
            match pushed {
                Ok(()) => {
                    if let Err(err) = adb.scan(&info.serial, remote) {
                        log::warn!("media scan: {err:#}");
                    }
                    // An older copy under another name has been replaced.
                    if let Some(stale) = episode.stale_device_path.as_deref()
                        && stale != remote
                    {
                        let _ = adb.remove(&info.serial, stale);
                        let _ = adb.scan(&info.serial, stale);
                    }
                    if let Err(err) = self.arrived_on_device(episode, remote, &settings) {
                        log::error!("recording a sent episode: {err:#}");
                    }
                    sent += 1;
                }
                Err(err) if is_cancelled(&err) => {
                    cancelled = true;
                }
                Err(err) => {
                    failure = Some(message(&err));
                }
            }
            self.emit(Event::EpisodeChanged(episode.id));
            done_before += size;
            // No point continuing if the cable was pulled.
            let unplugged =
                failure.is_some() && !matches!(adb.connection(), DeviceStatus::Connected(_));
            if cancelled || unplugged {
                break;
            }
        }

        if sent > 0 {
            self.sync_playlists_on_device(&adb, &info);
            self.sync_metadata_to_device(&adb, &info);
        }
        self.set_transfer(|state| *state = TransferState::default());
        self.emit(Event::FeedsChanged);
        self.emit(Event::EpisodesChanged);
        self.emit(Event::PlaylistsChanged);
        drop(_device);
        self.poll_device_with(true);

        if let Some(reason) = failure {
            self.notice(
                NoticeKind::Error,
                format!("Sent {sent} of {count} to your Kompakt. {reason}"),
            );
        } else if cancelled {
            self.notice(
                NoticeKind::Info,
                format!("Stopped. {sent} of {count} were sent; the rest are waiting."),
            );
        } else if !quiet {
            self.notice(
                NoticeKind::Success,
                format!("{} sent to your Kompakt.", plural(sent, "item", "items")),
            );
        }
    }

    /// Delete an episode's file from the phone, tidy up after it, and
    /// record that it is gone.
    fn remove_now(&self, adb: &Adb, info: &DeviceInfo, episode: &Episode) -> Result<()> {
        let Some(remote) = episode.device_path.as_deref() else {
            return Ok(());
        };
        adb.remove(&info.serial, remote)?;
        let _ = adb.scan(&info.serial, remote);
        // Don't leave an empty show folder behind (never a top-level
        // folder itself, such as the phone's Music folder).
        let roots = Self::device_roots(&self.settings());
        if let Some((folder, _)) = remote.rsplit_once('/')
            && Self::split_root(&roots, folder).is_some()
        {
            adb.remove_dir_if_empty(&info.serial, folder);
        }
        self.forget_on_device(episode)?;
        self.store.clear_device_path_for_all(remote)?;
        self.sync_playlists_on_device(adb, info);
        Ok(())
    }

    /// Push Ferry's `.m3u8` playlists to `/storage/emulated/0/Music/Playlists/`
    /// and remove any `.m3u8` files that Ferry previously created for deleted
    /// or renamed playlists. Playlists created independently on the phone are
    /// left untouched.
    fn sync_playlists_on_device(&self, adb: &Adb, info: &DeviceInfo) {
        let playlists = self.logged(self.store.playlists());
        let previous: Vec<String> = self
            .store
            .note(MANAGED_PLAYLISTS)
            .ok()
            .flatten()
            .and_then(|json| serde_json::from_str(&json).ok())
            .unwrap_or_default();

        let mut current: Vec<String> = Vec::with_capacity(playlists.len());
        let settings = self.settings();
        let staging = self.work_dir(&settings).join(".playlists");
        if !playlists.is_empty() && std::fs::create_dir_all(&staging).is_err() {
            return;
        }
        let no_cancel = AtomicBool::new(false);
        for pl in &playlists {
            let episodes = self.logged(self.store.playlist_episodes(pl.id));
            let content = playlist::render_m3u8(&episodes);
            let file_name = playlist::playlist_file_name(&pl.name);
            let remote = playlist::remote_playlist_path(&pl.name);
            let local = staging.join(&file_name);
            if let Err(err) = std::fs::write(&local, content.as_bytes()) {
                log::warn!("staging playlist {}: {err:#}", pl.name);
                continue;
            }
            match adb.push(&info.serial, &local, &remote, &no_cancel, |_| {}) {
                Ok(()) => {
                    let _ = adb.scan(&info.serial, &remote);
                    current.push(file_name);
                }
                Err(err) => log::warn!("syncing playlist {}: {err:#}", pl.name),
            }
            let _ = std::fs::remove_file(&local);
        }

        // Remove stale `.m3u8` files that Ferry previously managed.
        let current_set: HashSet<&str> = current.iter().map(String::as_str).collect();
        for old_name in &previous {
            if !current_set.contains(old_name.as_str()) {
                let remote = device::remote_path(playlist::PLAYLISTS_DIR, None, old_name);
                let _ = adb.remove(&info.serial, &remote);
                let _ = adb.scan(&info.serial, &remote);
            }
        }
        if let Ok(json) = serde_json::to_string(&current) {
            let _ = self.store.set_note(MANAGED_PLAYLISTS, &json);
        }
    }

    /// Read listened flags and playback positions mirrored by Kompakt Music.
    fn sync_playback_states_from_device(&self, adb: &Adb, info: &DeviceInfo) {
        #[derive(serde::Deserialize)]
        struct Entry {
            #[serde(default)]
            listened: bool,
            #[serde(default)]
            position_ms: u64,
        }
        let Some(raw) = adb.read_text(&info.serial, PLAYBACK_STATE_REMOTE) else {
            return;
        };
        let Ok(parsed) = serde_json::from_str::<HashMap<String, Entry>>(&raw) else {
            log::warn!("could not parse {PLAYBACK_STATE_REMOTE}");
            return;
        };
        let states: HashMap<String, (bool, u32)> = parsed
            .into_iter()
            .map(|(path, e)| (path, (e.listened, (e.position_ms / 1000) as u32)))
            .collect();
        if let Err(err) = self.store.apply_playback_states(&states) {
            log::warn!("applying playback states: {err:#}");
        }
    }

    /// Push publication/upload timestamps for on-device episodes to
    /// `/storage/emulated/0/Music/.ferry-metadata.json` so Kompakt Music can display
    /// accurate release dates even for files downloaded before ID3 date tagging.
    fn sync_metadata_to_device(&self, adb: &Adb, info: &DeviceInfo) {
        let mut map = serde_json::Map::new();
        for ep in self.logged(self.store.taken()) {
            let Some(path) = ep.device_path else { continue };
            let Some(ts) = ep.published_at else { continue };
            map.insert(path, serde_json::json!({ "published_at": ts }));
        }
        let Ok(json) = serde_json::to_string(&map) else {
            return;
        };
        let settings = self.settings();
        let staging = self.work_dir(&settings).join(".meta");
        if std::fs::create_dir_all(&staging).is_err() {
            return;
        }
        let local = staging.join("ferry-metadata.json");
        if std::fs::write(&local, json.as_bytes()).is_err() {
            return;
        }
        let no_cancel = AtomicBool::new(false);
        if let Err(err) = adb.push(
            &info.serial,
            &local,
            FERRY_METADATA_REMOTE,
            &no_cancel,
            |_| {},
        ) {
            log::warn!("syncing metadata to phone: {err:#}");
        }
        let _ = std::fs::remove_file(&local);
    }

    fn remove_from_device(&self, id: EpisodeId) -> Result<()> {
        let episode = self
            .store
            .episode(id)?
            .context("the episode no longer exists")?;
        if episode.device_path.is_none() {
            return Ok(());
        }
        match self.connected() {
            Ok((adb, info)) => {
                {
                    let _device = lock(&self.device_work);
                    self.remove_now(&adb, &info, &episode)?;
                }
                self.emit(Event::EpisodesChanged);
                self.emit(Event::FeedsChanged);
                self.poll_device_with(true);
            }
            // The phone is away: remember, and do it when it is back.
            Err(_) => {
                self.store.set_remove_pending(id, true)?;
                self.emit(Event::EpisodeChanged(id));
                self.notice(
                    NoticeKind::Info,
                    "It will be removed the next time the Kompakt is connected.".to_string(),
                );
            }
        }
        Ok(())
    }

    fn export_to_folder(&self, ids: Option<Vec<EpisodeId>>, folder: &Path) -> Result<usize> {
        let episodes = match ids {
            Some(ids) => ids
                .into_iter()
                .filter_map(|id| self.store.episode(id).ok().flatten())
                .collect(),
            None => self.store.pending_for_device()?,
        };
        let mut copied = 0;
        for episode in episodes {
            let Some(local) = episode.local_path.filter(|p| p.is_file()) else {
                continue;
            };
            let Some(name) = local.file_name() else {
                continue;
            };
            let show_dir = local
                .parent()
                .and_then(Path::file_name)
                .map(|show| folder.join(show));
            let dir = show_dir.unwrap_or_else(|| folder.to_path_buf());
            std::fs::create_dir_all(&dir)
                .with_context(|| format!("could not create {}", dir.display()))?;
            std::fs::copy(&local, dir.join(name))
                .with_context(|| format!("could not copy to {}", dir.display()))?;
            copied += 1;
        }
        if copied == 0 {
            bail!("Nothing is waiting on this computer to be copied.");
        }
        Ok(copied)
    }
}

fn validators_of(listing: &Listing) -> Option<(Option<&str>, Option<&str>)> {
    listing
        .validators
        .as_ref()
        .map(|(etag, modified)| (etag.as_deref(), modified.as_deref()))
}

/// 64-bit FNV-1a, for stable file names.
fn fnv1a(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

fn read_head(path: &Path) -> Vec<u8> {
    use std::io::Read;
    let mut head = vec![0u8; 64];
    let read = std::fs::File::open(path)
        .and_then(|mut f| f.read(&mut head))
        .unwrap_or(0);
    head.truncate(read);
    head
}

fn looks_like_html(head: &[u8]) -> bool {
    let text = String::from_utf8_lossy(head)
        .trim_start()
        .to_ascii_lowercase();
    text.starts_with("<!doctype html") || text.starts_with("<html") || text.starts_with("<head")
}

/// Move a file, replacing the destination. Falls back to copying when the
/// two are on different drives.
fn replace_file(from: &Path, to: &Path) -> Result<()> {
    if to.exists() {
        let _ = std::fs::remove_file(to);
    }
    if std::fs::rename(from, to).is_err() {
        std::fs::copy(from, to).with_context(|| format!("could not write {}", to.display()))?;
        let _ = std::fs::remove_file(from);
    }
    Ok(())
}

/// A readable title from the last part of a link.
fn title_from_url(link: &str) -> String {
    let parsed = url::Url::parse(link).ok();
    let name = parsed
        .as_ref()
        .and_then(|u| u.path_segments())
        .and_then(|mut segments| segments.rfind(|s| !s.is_empty()))
        .map(|s| s.to_string());
    let Some(name) = name else {
        return crate::http::host_of(link);
    };
    let decoded: String = url::form_urlencoded::parse(name.replace('+', "%2B").as_bytes())
        .map(|(key, value)| format!("{key}{value}"))
        .collect();
    let stem = decoded
        .rsplit_once('.')
        .map(|(stem, _)| stem.to_string())
        .unwrap_or(decoded);
    stem.replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_from_links() {
        assert_eq!(
            title_from_url("https://example.com/audio/My_Great-Song.mp3"),
            "My Great Song"
        );
        assert_eq!(title_from_url("https://example.com/a/b%20c.mp3?x=1"), "b c");
        assert_eq!(title_from_url("https://www.example.com/"), "example.com");
    }

    #[test]
    fn remote_paths_mirror_the_library() {
        let mut settings = Settings::default();
        let local = Path::new("/lib/All-In/E297.mp3");
        let mut episode = episode(Some(FeedKind::Podcast), "E297", None);
        let at = |settings: &Settings, episode: &Episode| {
            Inner::remote_for(settings, episode, local).unwrap()
        };
        assert_eq!(
            at(&settings, &episode),
            "/storage/emulated/0/Podcasts/All-In/E297.mp3"
        );
        episode.feed_kind = Some(FeedKind::Spotify);
        assert_eq!(
            at(&settings, &episode),
            "/storage/emulated/0/Music/All-In/E297.mp3"
        );
        // A one-off: a long one is talk, a short or searched one is a song.
        episode.feed_kind = None;
        episode.duration_secs = Some(3 * 3600);
        assert!(at(&settings, &episode).contains("/Podcasts/"));
        episode.page_url = Some("ferry-song:?artist=A&title=B&secs=10800".into());
        assert!(at(&settings, &episode).contains("/Music/"));
        episode.page_url = None;
        episode.duration_secs = Some(200);
        assert!(at(&settings, &episode).contains("/Music/"));

        episode.feed_kind = Some(FeedKind::Podcast);
        settings.device_categories = false;
        assert_eq!(
            at(&settings, &episode),
            "/storage/emulated/0/Music/All-In/E297.mp3"
        );
        settings.device_subfolders = false;
        assert_eq!(
            at(&settings, &episode),
            "/storage/emulated/0/Music/E297.mp3"
        );
        // Navidrome downloads keep Artist/Album even when per-show folders are off.
        episode.feed_kind = Some(FeedKind::Navidrome);
        let nav_local = Path::new("/lib/The Lanterns/Lamplight/The Lanterns - Lamplight.mp3");
        assert_eq!(
            Inner::remote_for(&settings, &episode, nav_local).unwrap(),
            "/storage/emulated/0/Music/The Lanterns/Lamplight/The Lanterns - Lamplight.mp3"
        );
    }

    #[test]
    fn html_is_recognised() {
        assert!(looks_like_html(b"  <!DOCTYPE html><html>"));
        assert!(!looks_like_html(b"ID3\x04"));
    }

    #[test]
    fn channel_ids_come_from_channel_feeds_only() {
        assert_eq!(
            youtube_channel_id("https://www.youtube.com/feeds/videos.xml?channel_id=UCabc")
                .as_deref(),
            Some("UCabc")
        );
        assert_eq!(
            youtube_channel_id("https://www.youtube.com/feeds/videos.xml?playlist_id=PLabc"),
            None
        );
        assert_eq!(
            youtube_channel_id("https://example.com/rss?channel_id=UCabc"),
            None
        );
    }

    fn episode(kind: Option<FeedKind>, title: &str, published_at: Option<i64>) -> Episode {
        Episode {
            id: 1,
            feed_id: kind.map(|_| 1),
            show: "Show".into(),
            guid: "g".into(),
            title: title.into(),
            description: String::new(),
            published_at,
            duration_secs: None,
            media_url: None,
            media_type: None,
            page_url: None,
            size_bytes: None,
            state: EpisodeState::Available,
            local_path: None,
            error: None,
            device_path: None,
            is_new: false,
            artist: None,
            feed_kind: kind,
            image_path: None,
            remove_pending: false,
            stale_device_path: None,
            downloaded_at: None,
            listened: false,
            playback_pos_secs: 0,
        }
    }

    #[test]
    fn dates_in_names_follow_the_setting() {
        let at = Some(1_794_624_721); // 2026-11-14
        let show = episode(Some(FeedKind::Podcast), "E297: Markets", at);
        let mut settings = Settings::default();
        assert!(
            !settings.date_prefix_titles,
            "dates are off unless asked for"
        );
        assert_eq!(
            show_naming(&show, &settings),
            Some(("E297: Markets".into(), "E297- Markets.mp3".into()))
        );
        settings.date_prefix_titles = true;
        assert_eq!(
            show_naming(&show, &settings),
            Some((
                "2026-11-14 E297: Markets".into(),
                "2026-11-14 E297- Markets.mp3".into()
            ))
        );
        // Tracks and one-offs never carry dates, whatever the setting.
        assert_eq!(
            show_naming(&episode(Some(FeedKind::Spotify), "Song", at), &settings),
            None
        );
        assert_eq!(show_naming(&episode(None, "Song", at), &settings), None);
    }

    #[test]
    fn a_numbered_duplicate_still_counts_as_the_same_name() {
        assert!(same_file_name("E297.mp3", "E297.mp3"));
        assert!(same_file_name("E297 (2).mp3", "E297.mp3"));
        assert!(same_file_name("E297 (13).mp3", "E297.mp3"));
        assert!(!same_file_name("2026-11-14 E297.mp3", "E297.mp3"));
        assert!(!same_file_name("E297 (live).mp3", "E297.mp3"));
        assert!(!same_file_name("E2970.mp3", "E297.mp3"));
    }

    #[test]
    fn date_prefixes_and_device_audio_files_are_recognised() {
        assert!(starts_with_date_prefix("2026-11-14 Episode.mp3"));
        assert!(!starts_with_date_prefix("2026-11-14Episode.mp3"));
        assert!(!starts_with_date_prefix("Episode 2026-11-14.mp3"));

        assert!(is_device_audio("Singles/Bazzi - Mine.mp3"));
        assert!(is_device_audio("Show/Ep.M4A"));
        assert!(is_device_audio("Album/01 Track.flac"));
        assert!(!is_device_audio(".thumbnails/.database_uuid"));
        assert!(!is_device_audio(".thumbnails/.nomedia"));
        assert!(!is_device_audio("Show/.hidden.mp3"));
        assert!(!is_device_audio("Show/cover.jpg"));
    }

    #[test]
    fn unmatched_phone_files_get_readable_labels() {
        assert_eq!(
            parse_device_file_label("/storage/emulated/0/Music", "Singles/Bazzi - Mine.mp3"),
            ("Bazzi".into(), "Mine".into())
        );
        assert_eq!(
            parse_device_file_label(
                "/storage/emulated/0/Podcasts",
                "Singles/Chris Hawkes - Programming.mp3"
            ),
            ("Chris Hawkes".into(), "Programming".into())
        );
        assert_eq!(
            parse_device_file_label("/storage/emulated/0/Music", "Singles/Instrumental.mp3"),
            ("Music".into(), "Instrumental".into())
        );
        assert_eq!(
            parse_device_file_label("/storage/emulated/0/Podcasts", "Some Show/Episode 1.mp3"),
            ("Some Show".into(), "Episode 1".into())
        );
        assert_eq!(
            parse_device_file_label(
                "/storage/emulated/0/Music",
                "Pink Floyd/Dark Side/04 Time.flac"
            ),
            ("Pink Floyd / Dark Side".into(), "04 Time".into())
        );
        assert_eq!(
            parse_device_file_label("/storage/emulated/0/Music", "Artist - Loose Song.mp3"),
            ("Artist".into(), "Loose Song".into())
        );
    }

    #[test]
    fn collection_tracks_match_their_file_names() {
        let mut track = episode(Some(FeedKind::Spotify), "Mine", None);
        track.artist = Some("Bazzi".into());
        assert!(episode_matches_file_name(
            FeedKind::Spotify,
            &track,
            "Bazzi - Mine.mp3"
        ));
        assert!(episode_matches_file_name(
            FeedKind::Spotify,
            &track,
            "Bazzi - Mine (2).mp3"
        ));
        assert!(!episode_matches_file_name(
            FeedKind::Spotify,
            &track,
            "Other - Song.mp3"
        ));
    }
}
