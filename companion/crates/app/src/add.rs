//! The "Add" dialog: paste a link or type a name, see what it is, confirm.

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use ferry_core::{Engine, HitKind, Resolved, SearchHit, ToolsActivity};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::format;
use crate::i18n;
use crate::sidebar::cover;

#[derive(Debug, Clone)]
enum State {
    Idle,
    Looking,
    Found(Resolved),
    /// What a search by name has turned up so far.
    Results {
        hits: Vec<SearchHit>,
        searching: bool,
        /// The link of the result the user picked.
        chosen: Option<String>,
    },
    Failed(String),
}

/// Sent when the dialog queued a one-off download.
pub struct DownloadQueued;

pub struct AddDialog {
    engine: Engine,
    input: Entity<InputState>,
    state: State,
    /// Identifies the newest look-up; answers to older ones are ignored.
    request: u64,
    debounce: Option<Task<()>>,
    /// What the engine is installing, if a look-up is waiting on that.
    installing: Option<String>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<DownloadQueued> for AddDialog {}

fn looks_like_link(text: &str) -> bool {
    let text = text.trim();
    !text.is_empty()
        && !text.contains(char::is_whitespace)
        && text.contains('.')
        && text.len() >= 4
        && text.len() < 2000
}

/// Request ids from the dialog are kept apart from any other caller's.
const REQUEST_BASE: u64 = 1 << 32;

impl AddDialog {
    pub fn new(engine: Engine, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| {
            InputState::new(window, cx).placeholder(i18n::t(
                "Paste a link, or type a name to search",
                "Link einfügen oder Namen eingeben, um zu suchen",
            ))
        });
        let subscription = cx.subscribe_in(
            &input,
            window,
            |this: &mut Self, _, event: &InputEvent, window, cx| match event {
                InputEvent::PressEnter { .. } => this.primary_action(window, cx),
                InputEvent::Change => this.text_changed(cx),
                _ => {}
            },
        );
        AddDialog {
            engine,
            input,
            state: State::Idle,
            request: REQUEST_BASE,
            debounce: None,
            installing: None,
            _subscriptions: vec![subscription],
        }
    }

    /// Show the dialog, starting from `link` or, failing that, from a link
    /// on the clipboard.
    pub fn open(this: &Entity<Self>, link: Option<String>, window: &mut Window, cx: &mut App) {
        // A link from the clipboard is only offered: nothing is fetched until
        // the user presses Enter, since they may have copied it for some
        // other purpose.
        let look_up_now = link.is_some();
        let text = link
            .or_else(|| {
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .map(|text| text.trim().to_string())
                    .filter(|text| looks_like_link(text) && text.contains('/'))
            })
            .unwrap_or_default();
        this.update(cx, |dialog, cx| {
            dialog.input.update(cx, |input, cx| {
                input.set_value(text, window, cx);
                // Selected, so that pasting or typing replaces an offered
                // link instead of being added to the end of it.
                input.select_all(window, cx);
            });
            // Setting the text counts as a change; undo its side effects.
            dialog.request += 1;
            dialog.state = State::Idle;
            dialog.debounce = None;
            if look_up_now {
                dialog.look_up(cx);
            }
        });

        let view = this.clone();
        let input = this.read(cx).input.clone();
        let first_frame = Rc::new(Cell::new(true));
        window.open_dialog(cx, move |dialog, window, cx| {
            if first_frame.replace(false) {
                input.focus_handle(cx).focus(window, cx);
            }
            dialog
                .title(i18n::t("Add", "Hinzufügen"))
                .w(px(540.))
                // Enter belongs to the text field (look up, search, confirm).
                // Left alone, the dialog takes it as "OK" and closes.
                .on_ok(|_, _, _| false)
                .child(view.clone())
        });
    }

    /// The engine is (or has stopped) installing its helper tools. Listing
    /// a playlist can need them, and that first download takes a while.
    pub fn tools_activity(&mut self, activity: ToolsActivity, cx: &mut Context<Self>) {
        let installing = match activity {
            ToolsActivity::Idle => None,
            ToolsActivity::Working { label, done, total } => {
                let label = i18n::tools_label(&label);
                Some(match crate::format::percent(done, total) {
                    Some(percent) => format!("{label}… {percent:.0}%"),
                    None => format!("{label}…"),
                })
            }
        };
        if installing != self.installing {
            self.installing = installing;
            if matches!(self.state, State::Looking) {
                cx.notify();
            }
        }
    }

    /// The engine answered a look-up.
    pub fn resolved(
        &mut self,
        request_id: u64,
        result: Result<Resolved, String>,
        cx: &mut Context<Self>,
    ) {
        if request_id != self.request {
            return;
        }
        self.state = match result {
            Ok(found) => State::Found(found),
            Err(reason) => State::Failed(reason),
        };
        cx.notify();
    }

    /// The engine found some (more) results for a search.
    pub fn searched(
        &mut self,
        request_id: u64,
        mut found: Vec<SearchHit>,
        done: bool,
        cx: &mut Context<Self>,
    ) {
        if request_id != self.request {
            return;
        }
        if let State::Results {
            hits, searching, ..
        } = &mut self.state
        {
            hits.append(&mut found);
            // Sources answer in any order; keep each kind together.
            hits.sort_by_key(|hit| hit.kind);
            *searching = !done;
            cx.notify();
        }
    }

    fn choose(&mut self, link: String, cx: &mut Context<Self>) {
        if let State::Results { chosen, .. } = &mut self.state {
            *chosen = Some(link);
            cx.notify();
        }
    }

    fn chosen_hit(&self) -> Option<&SearchHit> {
        match &self.state {
            State::Results { hits, chosen, .. } => {
                let link = chosen.as_ref()?;
                hits.iter().find(|hit| &hit.link == link)
            }
            _ => None,
        }
    }

    fn text(&self, cx: &App) -> String {
        self.input.read(cx).value().trim().to_string()
    }

    fn text_changed(&mut self, cx: &mut Context<Self>) {
        // Whatever was found belonged to the old text.
        self.request += 1;
        self.state = State::Idle;
        self.debounce = None;
        // A pasted link is looked up without having to press Enter.
        if looks_like_link(&self.text(cx)) {
            let request = self.request;
            self.debounce = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(650))
                    .await;
                let _ = this.update(cx, |this, cx| {
                    if this.request == request && matches!(this.state, State::Idle) {
                        this.look_up(cx);
                    }
                });
            }));
        }
        cx.notify();
    }

    fn look_up(&mut self, cx: &mut Context<Self>) {
        let text = self.text(cx);
        if text.is_empty() {
            return;
        }
        self.request += 1;
        if ferry_core::search::is_query(&text) {
            self.state = State::Results {
                hits: Vec::new(),
                searching: true,
                chosen: None,
            };
            self.engine.search(self.request, text);
        } else {
            self.state = State::Looking;
            self.engine.resolve(self.request, text);
        }
        cx.notify();
    }

    fn primary_action(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.state.clone() {
            State::Idle | State::Failed(_) => self.look_up(cx),
            State::Looking => {}
            State::Results { .. } => {
                let Some(hit) = self.chosen_hit().cloned() else {
                    return;
                };
                if hit.kind.is_subscription() {
                    self.engine.subscribe(hit.link);
                } else {
                    self.engine.add_single(hit.link, false);
                    cx.emit(DownloadQueued);
                }
                window.close_dialog(cx);
            }
            State::Found(Resolved::Feed(feed)) => {
                if !feed.already_subscribed {
                    self.engine.subscribe(feed.url);
                }
                window.close_dialog(cx);
            }
            State::Found(Resolved::Media(media)) => {
                self.engine.add_single(media.url, media.direct);
                cx.emit(DownloadQueued);
                window.close_dialog(cx);
            }
        }
    }

    fn preview(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let card = || {
            h_flex()
                .gap_3()
                .p_3()
                .items_center()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .bg(theme.muted.opacity(0.5))
        };
        match &self.state {
            State::Idle => div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(if self.text(cx).is_empty() {
                    i18n::t(
                        "Podcasts, YouTube channels and playlists, Spotify playlists and \
                         albums, and a Navidrome server set in Settings become subscriptions. \
                         A single video or song is fetched once.",
                        "Podcasts, YouTube-Kanäle und -Playlists, Spotify-Playlists und -Alben \
                         sowie ein in den Einstellungen eingerichteter Navidrome-Server \
                         werden zu Abos. Ein einzelnes Video oder ein einzelner Titel wird \
                         einmalig geladen.",
                    )
                } else if ferry_core::search::is_query(&self.text(cx)) {
                    i18n::t(
                        "Press Enter to search for this.",
                        "Enter drücken, um danach zu suchen.",
                    )
                } else {
                    i18n::t(
                        "Press Enter to look this link up.",
                        "Enter drücken, um diesen Link nachzuschlagen.",
                    )
                })
                .into_any_element(),
            State::Looking => h_flex()
                .gap_2()
                .items_center()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(Spinner::new().small())
                .child(match &self.installing {
                    Some(step) => {
                        i18n::t(
                            "Getting Ferry's media tools (one time).",
                            "Ferry-Medienwerkzeuge werden eingerichtet (einmalig).",
                        )
                        .to_string()
                            + " "
                            + step
                    }
                    None => i18n::t("Having a look…", "Wird geprüft…").to_string(),
                })
                .into_any_element(),
            State::Results {
                hits,
                searching,
                chosen,
            } => {
                let muted = theme.muted_foreground;
                let (chosen_bg, hover_bg) = (theme.accent, theme.muted.opacity(0.6));
                let (radius, primary) = (theme.radius, theme.primary);
                let mut list = v_flex().gap_0p5();
                let mut last_kind = None;
                for (index, hit) in hits.iter().enumerate() {
                    if last_kind != Some(hit.kind) {
                        last_kind = Some(hit.kind);
                        list = list.child(
                            div()
                                .pt_2()
                                .pb_0p5()
                                .px_2()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(muted)
                                .child(match hit.kind {
                                    HitKind::Podcast => "Podcasts",
                                    HitKind::Channel => {
                                        i18n::t("YouTube channels", "YouTube-Kanäle")
                                    }
                                    HitKind::Album => i18n::t("Albums", "Alben"),
                                    HitKind::Playlist => "Playlists",
                                    HitKind::Video => "Videos",
                                    HitKind::Song => i18n::t("Songs", "Titel"),
                                }),
                        );
                    }
                    let about = [hit.by.clone(), hit.detail.clone()]
                        .into_iter()
                        .flatten()
                        .collect::<Vec<_>>()
                        .join("  ·  ");
                    let is_chosen = chosen.as_deref() == Some(hit.link.as_str());
                    let link = hit.link.clone();
                    list = list.child(
                        h_flex()
                            .id(("hit", index))
                            .gap_3()
                            .px_2()
                            .py_1p5()
                            .items_center()
                            .rounded(radius)
                            .cursor_pointer()
                            .when(is_chosen, |row| row.bg(chosen_bg))
                            .when(!is_chosen, |row| row.hover(|row| row.bg(hover_bg)))
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.choose(link.clone(), cx)),
                            )
                            .child(
                                Icon::new(match hit.kind {
                                    HitKind::Podcast => IconName::AudioLines,
                                    HitKind::Channel => IconName::Sparkles,
                                    HitKind::Album => IconName::Music,
                                    HitKind::Playlist => IconName::Music,
                                    HitKind::Video => IconName::ArrowDownToLine,
                                    HitKind::Song => IconName::Music,
                                })
                                .size_4()
                                .text_color(if is_chosen {
                                    primary
                                } else {
                                    muted
                                }),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().text_sm().truncate().child(hit.title.clone()))
                                    .child(
                                        div().text_xs().text_color(muted).truncate().child(about),
                                    ),
                            ),
                    );
                }
                let status = if *searching {
                    Some(
                        h_flex()
                            .gap_2()
                            .px_2()
                            .pt_2()
                            .items_center()
                            .text_sm()
                            .text_color(muted)
                            .child(Spinner::new().small())
                            .child(i18n::t("Searching…", "Suche…"))
                            .into_any_element(),
                    )
                } else if hits.is_empty() {
                    Some(
                        div()
                            .text_sm()
                            .text_color(muted)
                            .child(i18n::t(
                                "Nothing found under that name.",
                                "Unter diesem Namen wurde nichts gefunden.",
                            ))
                            .into_any_element(),
                    )
                } else if self.engine.tools_status().ytdlp.is_none() {
                    Some(
                        div()
                            .px_2()
                            .pt_2()
                            .text_xs()
                            .text_color(muted)
                            .child(i18n::t(
                                "YouTube channels and videos join the results once Ferry's \
                                     media tools are installed, which happens with the first \
                                     video or song you fetch.",
                                "YouTube-Kanäle und -Videos erscheinen in den Ergebnissen, \
                                     sobald Ferrys Medienwerkzeuge installiert sind. Das \
                                     passiert beim ersten Video oder Titel, den du lädst.",
                            ))
                            .into_any_element(),
                    )
                } else {
                    None
                };
                v_flex()
                    .id("search-results")
                    .max_h(px(380.))
                    .overflow_y_scrollbar()
                    .child(list)
                    .children(status)
                    .into_any_element()
            }
            State::Failed(reason) => h_flex()
                .gap_2()
                .items_start()
                .text_sm()
                .text_color(theme.danger)
                .child(Icon::new(IconName::CircleAlert).size_4().mt_0p5())
                .child(div().flex_1().child(reason.clone()))
                .into_any_element(),
            State::Found(Resolved::Feed(feed)) => {
                let mut meta = format!(
                    "{}  ·  {}",
                    format::kind_label(feed.kind),
                    format::items(feed.kind, feed.episode_count)
                );
                if feed.already_subscribed {
                    meta.push_str(i18n::t("  ·  already subscribed", "  ·  bereits abonniert"));
                }
                card()
                    .child(cover(None, &feed.title, 44.0, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .truncate()
                                    .child(feed.title.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .truncate()
                                    .child(meta),
                            )
                            .children(feed.latest_title.clone().map(|first| {
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .truncate()
                                    .child(if feed.kind.is_collection() {
                                        if i18n::is_de() {
                                            format!("Beginnt mit: {first}")
                                        } else {
                                            format!("Starts with: {first}")
                                        }
                                    } else if i18n::is_de() {
                                        format!("Neueste: {first}")
                                    } else {
                                        format!("Latest: {first}")
                                    })
                            }))
                            .children(feed.note.clone().map(|note| {
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(note)
                            })),
                    )
                    .into_any_element()
            }
            State::Found(Resolved::Media(media)) => {
                let needs_tools = !media.direct && !self.engine.tools_status().media_ready();
                v_flex()
                    .gap_2()
                    .child(
                        card()
                            .child(
                                Icon::new(IconName::Music)
                                    .size_5()
                                    .text_color(theme.primary),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .gap_0p5()
                                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).child(
                                        if i18n::is_de() {
                                            format!("Audio von {}", media.source)
                                        } else {
                                            format!("Audio from {}", media.source)
                                        },
                                    ))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.muted_foreground)
                                            .truncate()
                                            .child(media.url.clone()),
                                    ),
                            ),
                    )
                    .children(needs_tools.then(|| {
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(i18n::t(
                                "The first download also fetches Ferry's media tools \
                                 (about 290 MB, one time).",
                                "Der erste Download lädt auch Ferrys Medienwerkzeuge \
                                 (etwa 290 MB, einmalig).",
                            ))
                    }))
                    .into_any_element()
            }
        }
    }
}

impl Render for AddDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let empty = self.text(cx).is_empty();
        let is_query = ferry_core::search::is_query(&self.text(cx));
        let nothing_chosen =
            matches!(self.state, State::Results { .. }) && self.chosen_hit().is_none();
        let (label, busy) = match &self.state {
            State::Idle | State::Failed(_) if is_query => (i18n::t("Search", "Suchen"), false),
            State::Idle | State::Failed(_) => (i18n::t("Look up", "Nachschlagen"), false),
            State::Results { .. } => match self.chosen_hit().map(|hit| hit.kind) {
                Some(kind) if kind.is_subscription() => (i18n::t("Subscribe", "Abonnieren"), false),
                Some(_) => (i18n::t("Download audio", "Audio herunterladen"), false),
                None => (i18n::t("Choose one", "Auswählen"), false),
            },
            State::Looking => (i18n::t("Looking…", "Wird geprüft…"), true),
            State::Found(Resolved::Feed(feed)) if feed.already_subscribed => {
                (i18n::t("Done", "Fertig"), false)
            }
            State::Found(Resolved::Feed(_)) => (i18n::t("Subscribe", "Abonnieren"), false),
            State::Found(Resolved::Media(_)) => {
                (i18n::t("Download audio", "Audio herunterladen"), false)
            }
        };
        v_flex()
            .gap_4()
            .child(Input::new(&self.input).cleanable(true))
            .child(div().min_h(px(72.)).child(self.preview(cx)))
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("add-cancel")
                            .label(i18n::t("Cancel", "Abbrechen"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    )
                    .child(
                        Button::new("add-go")
                            .primary()
                            .label(label)
                            .loading(busy)
                            .disabled(empty || busy || nothing_chosen)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.primary_action(window, cx)),
                            ),
                    ),
            )
    }
}
