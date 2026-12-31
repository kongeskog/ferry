//! The main window: its state, how it reacts to the engine, and the
//! commands the interface can issue.

use std::collections::HashMap;
use std::rc::Rc;

use async_channel::Receiver;
use ferry_core::{
    DeviceStatus, Engine, Episode, EpisodeId, EpisodeState, Event, Feed, FeedId, NoticeKind, Phase,
    Playlist, PlaylistId, Settings, ToolsActivity, ToolsStatus, TransferState,
};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::notification::{Notification, NotificationType};
use gpui_kit::component::{ActiveTheme as _, VirtualListScrollHandle, WindowExt as _};
use gpui_kit::*;

use crate::add::{AddDialog, DownloadQueued};
use crate::dialogs::confirm;
use crate::i18n;
use crate::theme;

actions!(
    ferry,
    [
        AddLink,
        RefreshAll,
        ShowLatest,
        ShowPhone,
        ShowSettings,
        SendToPhone
    ]
);

// Static KeyBinding::new parses without an OS, so `secondary-` panics; spell
// out the platform's primary modifier instead.
#[cfg(target_os = "macos")]
const KEY_ADD: &str = "cmd-n";
#[cfg(not(target_os = "macos"))]
const KEY_ADD: &str = "ctrl-n";
#[cfg(target_os = "macos")]
const KEY_REFRESH: &str = "cmd-r";
#[cfg(not(target_os = "macos"))]
const KEY_REFRESH: &str = "ctrl-r";
#[cfg(target_os = "macos")]
const KEY_LATEST: &str = "cmd-1";
#[cfg(not(target_os = "macos"))]
const KEY_LATEST: &str = "ctrl-1";
#[cfg(target_os = "macos")]
const KEY_PHONE: &str = "cmd-2";
#[cfg(not(target_os = "macos"))]
const KEY_PHONE: &str = "ctrl-2";
#[cfg(target_os = "macos")]
const KEY_SETTINGS: &str = "cmd-,";
#[cfg(not(target_os = "macos"))]
const KEY_SETTINGS: &str = "ctrl-,";
#[cfg(target_os = "macos")]
const KEY_SEND: &str = "cmd-enter";
#[cfg(not(target_os = "macos"))]
const KEY_SEND: &str = "ctrl-enter";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(KEY_ADD, AddLink, Some("Ferry")),
        KeyBinding::new(KEY_REFRESH, RefreshAll, Some("Ferry")),
        KeyBinding::new("f5", RefreshAll, Some("Ferry")),
        KeyBinding::new(KEY_LATEST, ShowLatest, Some("Ferry")),
        KeyBinding::new(KEY_PHONE, ShowPhone, Some("Ferry")),
        KeyBinding::new(KEY_SETTINGS, ShowSettings, Some("Ferry")),
        KeyBinding::new(KEY_SEND, SendToPhone, Some("Ferry")),
    ]);
}

pub const ROW_HEIGHT: f32 = 68.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Selection {
    Latest,
    /// Everything on the phone or on its way there.
    Phone,
    Playlist(PlaylistId),
    Feed(FeedId),
    Settings,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKindFilter {
    All,
    Podcasts,
    Music,
}

impl MediaKindFilter {
    pub fn matches(self, episode: &Episode) -> bool {
        match self {
            MediaKindFilter::All => true,
            MediaKindFilter::Podcasts => episode.is_podcast_like(),
            MediaKindFilter::Music => !episode.is_podcast_like(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MediaKindFilter::All => i18n::t("All", "Alle"),
            MediaKindFilter::Podcasts => "Podcasts",
            MediaKindFilter::Music => i18n::t("Music", "Musik"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackFilter {
    Any,
    Listened,
    InProgress,
    Unlistened,
    Failed,
}

impl PlaybackFilter {
    pub fn matches(self, episode: &Episode) -> bool {
        match self {
            PlaybackFilter::Any => true,
            PlaybackFilter::Listened => episode.on_device() && episode.listened,
            PlaybackFilter::InProgress => episode.on_device() && episode.in_progress(),
            PlaybackFilter::Unlistened => {
                episode.on_device() && !episode.listened && !episode.in_progress()
            }
            PlaybackFilter::Failed => episode.state == EpisodeState::Failed,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ProgressInfo {
    pub phase: Phase,
    pub done: u64,
    pub total: Option<u64>,
}

pub struct Ferry {
    pub(crate) engine: Engine,
    pub(crate) feeds: Vec<Feed>,
    pub(crate) playlists: Vec<Playlist>,
    pub(crate) selection: Selection,
    pub(crate) phone_kind: MediaKindFilter,
    pub(crate) phone_status: PlaybackFilter,
    pub(crate) episodes: Vec<Episode>,
    pub(crate) row_sizes: Rc<Vec<Size<Pixels>>>,
    pub(crate) list_scroll: VirtualListScrollHandle,
    pub(crate) progress: HashMap<EpisodeId, ProgressInfo>,
    pub(crate) device: DeviceStatus,
    pub(crate) transfer: TransferState,
    pub(crate) tools: ToolsStatus,
    pub(crate) tools_activity: ToolsActivity,
    pub(crate) refreshing: usize,
    pub(crate) settings: Settings,
    /// Downloaded episodes that are not on the phone yet.
    pub(crate) waiting_for_phone: usize,
    /// Navidrome browser state: search text, chosen letter, artist and album.
    pub(crate) navidrome_search: Entity<InputState>,
    pub(crate) navidrome_query: String,
    pub(crate) navidrome_letter: Option<char>,
    pub(crate) navidrome_artist: Option<String>,
    pub(crate) navidrome_album: Option<String>,
    add: Entity<AddDialog>,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
    _events: Task<()>,
}

impl Ferry {
    pub fn new(
        engine: Engine,
        events: Receiver<Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let add = cx.new(|cx| AddDialog::new(engine.clone(), window, cx));
        let navidrome_search = cx.new(|cx| {
            InputState::new(window, cx).placeholder(i18n::t(
                "Search artists, albums or tracks",
                "Künstler, Alben oder Titel suchen",
            ))
        });
        let nav_search_sub = cx.subscribe_in(
            &navidrome_search,
            window,
            |this: &mut Self, _, event: &InputEvent, _, cx| {
                if matches!(event, InputEvent::Change) {
                    this.navidrome_query =
                        this.navidrome_search.read(cx).value().trim().to_string();
                    cx.notify();
                }
            },
        );
        let subscriptions = vec![
            // A one-off download was queued: show where it went.
            cx.subscribe(&add, |this: &mut Self, _, _: &DownloadQueued, cx| {
                this.select(Selection::Phone, cx);
            }),
            nav_search_sub,
            cx.observe_window_appearance(window, |this, window, cx| {
                theme::apply(cx, this.settings.theme, Some(window));
            }),
        ];

        // Everything the engine reports arrives here, on the UI thread.
        let events_task = cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = events.recv().await {
                let handled =
                    this.update_in(cx, |this, window, cx| this.handle_event(event, window, cx));
                if handled.is_err() {
                    break;
                }
            }
        });

        let focus = cx.focus_handle();
        focus.focus(window, cx);

        let mut this = Ferry {
            settings: engine.settings(),
            device: engine.device_status(),
            transfer: engine.transfer_state(),
            tools: engine.tools_status(),
            tools_activity: ToolsActivity::Idle,
            waiting_for_phone: engine.pending_for_device().len(),
            feeds: engine.feeds(),
            playlists: engine.playlists(),
            engine,
            selection: Selection::Latest,
            phone_kind: MediaKindFilter::All,
            phone_status: PlaybackFilter::Any,
            episodes: Vec::new(),
            row_sizes: Rc::new(Vec::new()),
            list_scroll: VirtualListScrollHandle::new(),
            progress: HashMap::new(),
            refreshing: 0,
            navidrome_search,
            navidrome_query: String::new(),
            navidrome_letter: None,
            navidrome_artist: None,
            navidrome_album: None,
            add,
            focus,
            _subscriptions: subscriptions,
            _events: events_task,
        };
        this.reload_episodes();
        this
    }

    // ---- engine events --------------------------------------------------

    fn handle_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            Event::FeedsChanged => {
                self.feeds = self.engine.feeds();
                // The selected feed may have been removed.
                if let Selection::Feed(id) = self.selection
                    && !self.feeds.iter().any(|f| f.id == id)
                {
                    self.selection = Selection::Latest;
                    self.reload_episodes();
                }
                self.count_waiting();
            }
            Event::PlaylistsChanged => {
                self.playlists = self.engine.playlists();
                if let Selection::Playlist(id) = self.selection {
                    if !self.playlists.iter().any(|p| p.id == id) {
                        self.selection = Selection::Latest;
                    }
                    self.reload_episodes();
                }
            }
            Event::Subscribed(id) => {
                self.feeds = self.engine.feeds();
                self.select(Selection::Feed(id), cx);
            }
            Event::EpisodesChanged => {
                self.reload_episodes();
                self.count_waiting();
            }
            Event::EpisodeChanged(id) => {
                let fresh = self.engine.episode(id);
                if fresh.as_ref().is_none_or(|e| !e.state.is_busy()) {
                    self.progress.remove(&id);
                }
                match (self.episodes.iter().position(|e| e.id == id), fresh) {
                    (Some(index), Some(episode)) => self.episodes[index] = episode,
                    // Appeared or vanished: the list itself is out of date.
                    (Some(_), None) => self.reload_episodes(),
                    (None, _) if self.selection == Selection::Phone => self.reload_episodes(),
                    _ => {}
                }
                self.count_waiting();
            }
            Event::Progress {
                id,
                phase,
                done,
                total,
            } => {
                self.progress
                    .insert(id, ProgressInfo { phase, done, total });
            }
            Event::Refreshing(count) => self.refreshing = count,
            Event::Device(status) => self.device = status,
            Event::Transfer(state) => self.transfer = state,
            Event::Tools { status, activity } => {
                self.tools = status;
                self.tools_activity = activity.clone();
                // The Add dialog shows this while it waits on a first-time
                // tools download.
                self.add
                    .update(cx, |add, cx| add.tools_activity(activity, cx));
            }
            Event::Searched {
                request_id,
                hits,
                done,
            } => {
                self.add
                    .update(cx, |add, cx| add.searched(request_id, hits, done, cx));
            }
            Event::Resolved { request_id, result } => {
                self.add
                    .update(cx, |add, cx| add.resolved(request_id, result, cx));
            }
            Event::Notice { kind, message } => {
                let kind = match kind {
                    NoticeKind::Info => NotificationType::Info,
                    NoticeKind::Success => NotificationType::Success,
                    NoticeKind::Error => NotificationType::Error,
                };
                let message = i18n::notice(message);
                window.push_notification(Notification::new().message(message).with_type(kind), cx);
            }
        }
        cx.notify();
    }

    fn count_waiting(&mut self) {
        self.waiting_for_phone = self.engine.pending_for_device().len();
    }

    pub(crate) fn reload_episodes(&mut self) {
        self.episodes = match self.selection {
            Selection::Latest => self.engine.latest(200),
            Selection::Phone => self
                .engine
                .taken()
                .into_iter()
                .filter(|e| self.phone_kind.matches(e) && self.phone_status.matches(e))
                .collect(),
            Selection::Playlist(id) => self.engine.playlist_episodes(id),
            Selection::Feed(id) => self.engine.episodes_for_feed(id),
            Selection::Settings => Vec::new(),
        };
        if self.row_sizes.len() != self.episodes.len() {
            self.row_sizes = Rc::new(vec![size(px(100.), px(ROW_HEIGHT)); self.episodes.len()]);
        }
    }

    pub(crate) fn set_phone_kind(&mut self, kind: MediaKindFilter, cx: &mut Context<Self>) {
        if self.phone_kind != kind {
            self.phone_kind = kind;
            self.reload_episodes();
            cx.notify();
        }
    }

    pub(crate) fn toggle_phone_status(&mut self, status: PlaybackFilter, cx: &mut Context<Self>) {
        self.phone_status = if self.phone_status == status {
            PlaybackFilter::Any
        } else {
            status
        };
        self.reload_episodes();
        cx.notify();
    }

    pub(crate) fn selected_playlist(&self) -> Option<&Playlist> {
        match self.selection {
            Selection::Playlist(id) => self.playlists.iter().find(|p| p.id == id),
            _ => None,
        }
    }

    // ---- commands -------------------------------------------------------

    pub(crate) fn open_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        AddDialog::open(&self.add, None, window, cx);
    }

    /// Jump straight to a screen at start-up (see `FERRY_START` in main.rs).
    pub fn start_at(&mut self, start: &str, window: &mut Window, cx: &mut Context<Self>) {
        match start {
            "phone" | "downloads" => self.select(Selection::Phone, cx),
            "settings" => self.select(Selection::Settings, cx),
            "feed" => {
                if let Some(feed) = self.feeds.first() {
                    self.select(Selection::Feed(feed.id), cx);
                }
            }
            "add" => self.open_add(window, cx),
            other => {
                if let Some(link) = other.strip_prefix("add=") {
                    AddDialog::open(&self.add, Some(link.to_string()), window, cx);
                }
            }
        }
    }

    pub(crate) fn select(&mut self, selection: Selection, cx: &mut Context<Self>) {
        if self.selection == selection {
            return;
        }
        // Leaving a feed clears its "new" markers: they have been seen.
        if let Selection::Feed(id) = self.selection {
            self.engine.mark_seen(id);
        }
        self.selection = selection;
        self.navidrome_letter = None;
        self.navidrome_artist = None;
        self.navidrome_album = None;
        self.list_scroll = VirtualListScrollHandle::new();
        self.reload_episodes();
        cx.notify();
    }

    pub(crate) fn selected_feed(&self) -> Option<&Feed> {
        match self.selection {
            Selection::Feed(id) => self.feeds.iter().find(|f| f.id == id),
            _ => None,
        }
    }

    pub(crate) fn phone_connected(&self) -> bool {
        matches!(self.device, DeviceStatus::Connected(_))
    }

    pub(crate) fn refresh(&mut self, cx: &mut Context<Self>) {
        match self.selection {
            Selection::Feed(id) => self.engine.refresh_feed(id),
            _ => self.engine.refresh_all(),
        }
        cx.notify();
    }

    /// Put the first few items in view that are not on the phone (or on
    /// their way) onto it. `None` takes them all.
    pub(crate) fn take(&mut self, how_many: Option<usize>, cx: &mut Context<Self>) {
        let wanted: Vec<EpisodeId> = self
            .episodes
            .iter()
            .filter(|e| e.state == EpisodeState::Available && !e.on_device())
            .take(how_many.unwrap_or(usize::MAX))
            .map(|e| e.id)
            .collect();
        for id in wanted {
            self.engine.download(id);
        }
        cx.notify();
    }

    /// How many items in view could still be put on the phone.
    pub(crate) fn takeable(&self) -> usize {
        self.episodes
            .iter()
            .filter(|e| e.state == EpisodeState::Available && !e.on_device())
            .count()
    }

    /// The cover of the show an episode belongs to, for mixed lists.
    pub(crate) fn cover_for(&self, episode: &Episode) -> Option<std::path::PathBuf> {
        let feed = self.feeds.iter().find(|f| Some(f.id) == episode.feed_id)?;
        feed.small_image_path().or_else(|| feed.image_path.clone())
    }

    pub(crate) fn update_settings(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Settings),
    ) {
        let before = self.settings.theme;
        let mut wanted = self.settings.clone();
        change(&mut wanted);
        self.engine.update_settings(wanted);
        // The engine refuses folders it cannot create; show what it kept.
        self.settings = self.engine.settings();
        if self.settings.theme != before {
            theme::apply(cx, self.settings.theme, Some(window));
        }
        cx.notify();
    }

    fn pick_folder(
        &mut self,
        prompt: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, std::path::PathBuf, &mut Window, &mut Context<Self>) + 'static,
    ) {
        let chosen = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else {
                return;
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| then(this, folder, window, cx));
        })
        .detach();
    }

    pub(crate) fn choose_library_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_folder(
            i18n::t("Use this folder", "Diesen Ordner verwenden"),
            window,
            cx,
            |this, folder, window, cx| {
                this.update_settings(window, cx, |settings| settings.library_dir = folder);
            },
        );
    }

    pub(crate) fn copy_to_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick_folder(
            i18n::t("Copy here", "Hierher kopieren"),
            window,
            cx,
            |this, folder, _, _| {
                this.engine.export_to_folder(None, folder);
            },
        );
    }

    /// Open the folder where audio is kept on this computer: the library
    /// when copies are kept, otherwise the outbox of things still to send.
    pub(crate) fn open_library_folder(&self, cx: &mut Context<Self>) {
        let folder = self.engine.work_dir();
        let _ = std::fs::create_dir_all(&folder);
        cx.open_with_system(&folder);
    }

    pub(crate) fn confirm_unsubscribe(
        &mut self,
        id: FeedId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(feed) = self.feeds.iter().find(|f| f.id == id) else {
            return;
        };
        let note = if feed.downloaded_count > 0 {
            i18n::t(
                "Episodes that are already on the Kompakt stay there, and stay listed.",
                "Folgen, die bereits auf dem Kompakt sind, bleiben dort und bleiben aufgeführt.",
            )
        } else {
            i18n::t(
                "You can subscribe again at any time.",
                "Du kannst jederzeit wieder abonnieren.",
            )
        };
        let engine = self.engine.clone();
        confirm(
            window,
            cx,
            i18n::t("Unsubscribe?", "Abo beenden?"),
            feed.title.clone(),
            note,
            i18n::t("Unsubscribe", "Abo beenden"),
            move |_, _| engine.remove_feed(id),
        );
    }
}

impl Render for Ferry {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Keyboard shortcuts need the focus to be somewhere inside the view.
        if window.focused(cx).is_none() {
            self.focus.focus(window, cx);
        }
        let theme = cx.theme();
        let (background, foreground) = (theme.background, theme.foreground);
        div()
            .id("ferry")
            .key_context("Ferry")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &AddLink, window, cx| this.open_add(window, cx)))
            .on_action(cx.listener(|this, _: &RefreshAll, _, cx| {
                this.engine.refresh_all();
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &ShowLatest, _, cx| this.select(Selection::Latest, cx)),
            )
            .on_action(cx.listener(|this, _: &ShowPhone, _, cx| this.select(Selection::Phone, cx)))
            .on_action(
                cx.listener(|this, _: &ShowSettings, _, cx| this.select(Selection::Settings, cx)),
            )
            .on_action(cx.listener(|this, _: &SendToPhone, _, _| this.engine.send_to_device(None)))
            .size_full()
            .flex()
            .flex_col()
            .bg(background)
            .text_color(foreground)
            .child(self.render_title_bar(cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_sidebar(cx))
                    .child(self.render_content(window, cx)),
            )
    }
}
