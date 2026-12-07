//! The main area: a subscription, the latest episodes, or what is on the phone.

use ferry_core::{EpisodeState, Feed, Playlist};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{Ferry, MediaKindFilter, PlaybackFilter, Selection};
use crate::format;
use crate::sidebar::cover;

impl Ferry {
    pub(crate) fn render_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let body = match self.selection {
            Selection::Settings => self.render_settings(window, cx).into_any_element(),
            Selection::Feed(_) => match self.selected_feed().cloned() {
                Some(feed) => v_flex()
                    .size_full()
                    .child(self.feed_header(&feed, cx))
                    .child(self.episode_list(cx))
                    .into_any_element(),
                None => div().into_any_element(),
            },
            Selection::Latest if self.feeds.is_empty() => self.welcome(cx).into_any_element(),
            Selection::Latest => v_flex()
                .size_full()
                .child(self.plain_header(
                    "Latest",
                    "The newest episodes from the shows you follow.".to_string(),
                    Vec::new(),
                    cx,
                ))
                .child(self.episode_list(cx))
                .into_any_element(),
            Selection::Phone => {
                let all_taken = self.engine.taken();
                let actions = self.phone_actions(&all_taken, cx);
                let title: SharedString =
                    format!("On {}", format::device_name(&self.device)).into();
                let summary = self.phone_summary(&all_taken);
                let filters = self.phone_filter_bar(&all_taken, cx);
                v_flex()
                    .size_full()
                    .child(self.plain_header(title, summary, actions, cx))
                    .when(!all_taken.is_empty(), |col| col.child(filters))
                    .child(self.episode_list(cx))
                    .into_any_element()
            }
            Selection::Playlist(_) => match self.selected_playlist().cloned() {
                Some(pl) => {
                    let actions = self.playlist_actions(&pl, cx);
                    let phone = format::device_name(&self.device);
                    let summary = if pl.track_count == 0 {
                        "Empty playlist. Use the + button on any track to add it here.".to_string()
                    } else {
                        format!(
                            "{}  ·  {} on {phone}",
                            format::count(pl.track_count as usize, "track", "tracks"),
                            pl.on_device_count
                        )
                    };
                    v_flex()
                        .size_full()
                        .child(self.plain_header(pl.name.clone(), summary, actions, cx))
                        .child(self.episode_list(cx))
                        .into_any_element()
                }
                None => div().into_any_element(),
            },
        };
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(body)
            .into_any_element()
    }

    fn phone_filter_bar(
        &self,
        all_taken: &[ferry_core::Episode],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let kind_count =
            |k: MediaKindFilter| -> usize { all_taken.iter().filter(|e| k.matches(e)).count() };
        let status_count = |s: PlaybackFilter| -> usize {
            all_taken
                .iter()
                .filter(|e| self.phone_kind.matches(e) && s.matches(e))
                .count()
        };

        let kind_options = [
            MediaKindFilter::All,
            MediaKindFilter::Podcasts,
            MediaKindFilter::Music,
        ];
        let status_options = [
            (PlaybackFilter::Listened, "Listened"),
            (PlaybackFilter::InProgress, "In progress"),
            (PlaybackFilter::Unlistened, "Unlistened"),
        ];

        let mut bar = h_flex()
            .px_8()
            .py_2p5()
            .gap_1p5()
            .items_center()
            .bg(theme.popover)
            .border_b_1()
            .border_color(theme.border);

        for kind in kind_options {
            let n = kind_count(kind);
            let active = self.phone_kind == kind;
            let text = if kind == MediaKindFilter::All || n == 0 {
                kind.label().to_string()
            } else {
                format!("{} ({n})", kind.label())
            };
            let btn = Button::new(("phone-kind", kind as usize))
                .xsmall()
                .rounded_full()
                .label(text)
                .map(|b| if active { b.primary() } else { b.ghost() })
                .on_click(cx.listener(move |this, _, _, cx| this.set_phone_kind(kind, cx)));
            bar = bar.child(btn);
        }

        bar = bar.child(div().w(px(1.)).h_4().mx_1().bg(theme.border));

        for (status, label) in status_options {
            let n = status_count(status);
            let active = self.phone_status == status;
            let text = if n == 0 {
                label.to_string()
            } else {
                format!("{label} ({n})")
            };
            let btn = Button::new(("phone-status", status as usize))
                .xsmall()
                .rounded_full()
                .label(text)
                .map(|b| if active { b.primary() } else { b.ghost() })
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_phone_status(status, cx)));
            bar = bar.child(btn);
        }

        bar.into_any_element()
    }

    fn phone_summary(&self, all_taken: &[ferry_core::Episode]) -> String {
        let on_phone = all_taken.iter().filter(|e| e.on_device()).count();
        let listened = all_taken
            .iter()
            .filter(|e| e.on_device() && !e.remove_pending && e.listened)
            .count();
        let in_progress = all_taken
            .iter()
            .filter(|e| e.on_device() && !e.remove_pending && e.in_progress())
            .count();
        let waiting = all_taken.iter().filter(|e| e.waiting_for_device()).count();
        let coming = all_taken.iter().filter(|e| e.state.is_busy()).count();
        let failed = all_taken
            .iter()
            .filter(|e| e.state == EpisodeState::Failed)
            .count();
        if on_phone + waiting + coming + failed == 0 {
            return "Nothing yet. Whatever you pick goes straight to the phone.".to_string();
        }
        let mut parts = Vec::new();
        if on_phone > 0 || waiting + coming > 0 {
            parts.push(format::count(on_phone, "item", "items"));
        }
        if listened > 0 {
            parts.push(format!("{listened} listened"));
        }
        if in_progress > 0 {
            parts.push(format!("{in_progress} in progress"));
        }
        if coming > 0 {
            parts.push(format!("{coming} downloading"));
        }
        if waiting > 0 {
            parts.push(format!("{waiting} waiting to be sent"));
        }
        if failed > 0 {
            parts.push(format!("{failed} failed"));
        }
        if !self.phone_connected() && on_phone > 0 {
            parts.push("as of the last time it was connected".to_string());
        }
        parts.join("  ·  ")
    }

    fn remove_listened_button(
        &self,
        id: &'static str,
        episodes: &[ferry_core::Episode],
        scope_note: Option<String>,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let ids: Vec<ferry_core::EpisodeId> = episodes
            .iter()
            .filter(|e| e.on_device() && !e.remove_pending && e.listened)
            .map(|e| e.id)
            .collect();
        let count = ids.len();
        if count == 0 {
            return None;
        }
        let phone = format::device_name(&self.device);
        let engine = self.engine.clone();
        let timing = if self.phone_connected() {
            "They are deleted from the phone now."
        } else {
            "The phone isn't connected, so they are deleted the next time it is."
        };
        let note = match scope_note {
            Some(scope) => format!("{scope} {timing}"),
            None => timing.to_string(),
        };
        Some(
            Button::new(id)
                .ghost()
                .small()
                .icon(Icon::new(IconName::Trash))
                .label(format!("Remove listened ({count})"))
                .tooltip(format!(
                    "Delete listened items in this view from the {phone}"
                ))
                .on_click(cx.listener(move |_, _, window, cx| {
                    let engine = engine.clone();
                    let ids = ids.clone();
                    crate::dialogs::confirm(
                        window,
                        cx,
                        "Remove listened?",
                        format!(
                            "{} listened will be removed from your {phone}.",
                            format::count(count, "item", "items")
                        ),
                        note.clone(),
                        "Remove",
                        move |_, _| engine.remove_from_device_many(ids.clone()),
                    );
                }))
                .into_any_element(),
        )
    }

    fn phone_actions(
        &mut self,
        all_taken: &[ferry_core::Episode],
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut actions = Vec::new();
        let phone = format::device_name(&self.device);
        let has_failed = all_taken.iter().any(|e| e.state == EpisodeState::Failed);
        if self.phone_connected() {
            actions.push(
                Button::new("sync-phone")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::RefreshCw))
                    .label("Refresh")
                    .tooltip(format!("Re-check what is on the {phone}"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.engine.sync_device();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let scope_note = match self.phone_kind {
            MediaKindFilter::All => None,
            kind => Some(format!(
                "Only listened items in {} are affected.",
                kind.label()
            )),
        };
        if let Some(btn) =
            self.remove_listened_button("remove-listened-phone", &self.episodes, scope_note, cx)
        {
            actions.push(btn);
        }
        if has_failed {
            actions.push(
                Button::new("clear-failed")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::Trash))
                    .label("Clear failed")
                    .tooltip("Delete all failed downloads from this list")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.engine.clear_failed();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        // Only useful while something is sitting on this computer.
        if self.waiting_for_phone > 0 {
            actions.push(
                Button::new("copy-to-folder")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::Copy))
                    .label("Copy to folder…")
                    .tooltip("Copy what is waiting to an SD card or any folder instead")
                    .on_click(cx.listener(|this, _, window, cx| this.copy_to_folder(window, cx)))
                    .into_any_element(),
            );
        }
        if self.settings.keep_local_copy {
            actions.push(
                Button::new("open-folder")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::FolderOpen))
                    .label("Open folder")
                    .on_click(cx.listener(|this, _, _, cx| this.open_library_folder(cx)))
                    .into_any_element(),
            );
        }
        actions
    }

    fn playlist_actions(&mut self, pl: &Playlist, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut actions = Vec::new();
        let pid = pl.id;
        let name = pl.name.clone();
        let phone = format::device_name(&self.device);
        let missing = pl.track_count.saturating_sub(pl.on_device_count);
        if missing > 0 {
            actions.push(
                Button::new("playlist-download-all")
                    .primary()
                    .small()
                    .icon(Icon::new(IconName::ArrowDownToLine))
                    .label(format!("Put {missing} on {phone}"))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.engine.download_playlist(pid);
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        if let Some(btn) = self.remove_listened_button(
            "remove-listened-playlist",
            &self.episodes,
            Some(format!(
                "Only listened items in \"{}\" are affected.",
                pl.name
            )),
            cx,
        ) {
            actions.push(btn);
        }
        let rename_name = name.clone();
        actions.push(
            Button::new("playlist-rename")
                .ghost()
                .small()
                .label("Rename")
                .on_click(cx.listener(move |this, _, window, cx| {
                    let engine = this.engine.clone();
                    crate::dialogs::prompt_text(
                        window,
                        cx,
                        "Rename playlist",
                        "Playlist name",
                        &rename_name,
                        "Save",
                        move |new_name, _, _| {
                            engine.rename_playlist(pid, new_name);
                        },
                    );
                }))
                .into_any_element(),
        );
        actions.push(
            Button::new("playlist-delete")
                .ghost()
                .small()
                .icon(Icon::new(IconName::Trash))
                .label("Delete")
                .on_click(cx.listener(move |this, _, window, cx| {
                    let engine = this.engine.clone();
                    crate::dialogs::confirm(
                        window,
                        cx,
                        "Delete playlist?",
                        name.clone(),
                        "The playlist is removed, but the audio files stay on your phone.",
                        "Delete",
                        move |_, _| {
                            engine.delete_playlist(pid);
                        },
                    );
                }))
                .into_any_element(),
        );
        actions
    }

    fn plain_header(
        &self,
        title: impl Into<SharedString>,
        subtitle: String,
        actions: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .px_8()
            .pt_7()
            .pb_5()
            .gap_4()
            .items_end()
            .bg(theme.popover)
            .border_b_1()
            .border_color(theme.border)
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_1()
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title.into()),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .child(subtitle),
                    ),
            )
            .child(h_flex().gap_1().children(actions))
    }

    fn feed_header(&mut self, feed: &Feed, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let id = feed.id;
        let refreshing = self.refreshing > 0;
        let phone = format::device_name(&self.device);
        let takeable = self.takeable();
        // A playlist is usually wanted whole; a show, a few at a time.
        let take = if feed.kind.is_collection() {
            Button::new("take-all")
                .small()
                .icon(Icon::new(IconName::ArrowDownToLine))
                .label(if takeable == feed.episode_count as usize {
                    format!("Put all {takeable} on the {phone}")
                } else {
                    format!("Put the other {takeable} on the {phone}")
                })
                .disabled(takeable == 0)
                .on_click(cx.listener(|this, _, _, cx| this.take(None, cx)))
        } else {
            Button::new("take-latest")
                .small()
                .icon(Icon::new(IconName::ArrowDownToLine))
                .label(format!("Put the latest 3 on the {phone}"))
                .disabled(takeable == 0)
                .on_click(cx.listener(|this, _, _, cx| this.take(Some(3), cx)))
        };

        v_flex()
            .px_8()
            .pt_7()
            .pb_5()
            .gap_4()
            .bg(theme.popover)
            .border_b_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .gap_5()
                    .items_start()
                    .child(cover(feed.image_path.as_deref(), &feed.title, 88.0, cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_2xl()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .line_height(relative(1.2))
                                    .line_clamp(2)
                                    .child(feed.title.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(format::feed_meta(feed, &phone)),
                            )
                            .when(!feed.description.is_empty(), |column| {
                                column.child(
                                    div()
                                        .text_sm()
                                        .text_color(theme.muted_foreground)
                                        .line_clamp(2)
                                        .child(feed.description.replace('\n', " ")),
                                )
                            })
                            .when_some(feed.last_error.clone(), |column, error| {
                                column.child(
                                    h_flex()
                                        .gap_1p5()
                                        .items_center()
                                        .text_xs()
                                        .text_color(theme.warning)
                                        .child(Icon::new(IconName::CircleAlert).size_3p5())
                                        .child(
                                            div()
                                                .truncate()
                                                .child(format!("Couldn't refresh: {error}")),
                                        ),
                                )
                            }),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .child(take)
                    .children(self.remove_listened_button(
                        "remove-listened-feed",
                        &self.episodes,
                        Some(format!(
                            "Only listened items in \"{}\" are affected.",
                            feed.title
                        )),
                        cx,
                    ))
                    .when(feed.kind.is_collection(), |row| {
                        row.child(
                            Button::new("save-as-playlist")
                                .ghost()
                                .small()
                                .icon(Icon::new(IconName::Music))
                                .label("Save as playlist")
                                .tooltip("Create a Kompakt playlist from these tracks")
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(pid) = this.engine.create_playlist_from_feed(id) {
                                        this.select(Selection::Playlist(pid), cx);
                                    }
                                })),
                        )
                    })
                    .child(
                        Button::new("refresh-feed")
                            .ghost()
                            .small()
                            .map(|button| {
                                if refreshing {
                                    button.icon(Spinner::new())
                                } else {
                                    button.icon(Icon::new(IconName::RefreshCw))
                                }
                            })
                            .label("Refresh")
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    )
                    .when_some(feed.site_url.clone(), |row, site| {
                        row.child(
                            Button::new("open-site")
                                .ghost()
                                .small()
                                .icon(Icon::new(IconName::ExternalLink))
                                .label("Website")
                                .on_click(move |_, _, cx| cx.open_url(&site)),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("unsubscribe")
                            .ghost()
                            .small()
                            .label("Unsubscribe")
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.confirm_unsubscribe(id, window, cx)
                            })),
                    ),
            )
    }

    fn episode_list(&mut self, cx: &mut Context<Self>) -> AnyElement {
        if self.episodes.is_empty() {
            let text = match self.selection {
                Selection::Phone
                    if self.phone_kind != MediaKindFilter::All
                        || self.phone_status != PlaybackFilter::Any =>
                {
                    "No items match this filter."
                }
                Selection::Phone => {
                    "Pick an episode or a track and press its arrow. It is downloaded and \
                     sent to the phone in one go."
                }
                Selection::Latest => "No episodes yet. Try refreshing.",
                _ => "Nothing is listed here yet.",
            };
            return self
                .empty_note(IconName::Inbox, text, cx)
                .into_any_element();
        }
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(
                v_virtual_list(
                    cx.entity().clone(),
                    "episodes",
                    self.row_sizes.clone(),
                    |this, range, _, cx| {
                        range
                            .map(|index| this.render_row(index, cx))
                            .collect::<Vec<_>>()
                    },
                )
                .track_scroll(&self.list_scroll),
            )
            .child(Scrollbar::vertical(&self.list_scroll))
            .into_any_element()
    }

    pub(crate) fn empty_note(
        &self,
        icon: IconName,
        text: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .flex_1()
            .items_center()
            .justify_center()
            .gap_3()
            .p_8()
            .child(
                Icon::new(icon)
                    .size_8()
                    .text_color(theme.muted_foreground.opacity(0.6)),
            )
            .child(
                div()
                    .max_w(px(380.))
                    .text_center()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(text),
            )
    }

    /// First run: nothing subscribed yet.
    fn welcome(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        // Vercel's Develop / Preview / Ship accent trio as a restrained hero hairline.
        let mesh_bar = h_flex()
            .w(px(180.))
            .h(px(3.))
            .rounded_full()
            .overflow_hidden()
            .child(div().flex_1().h_full().bg(linear_gradient(
                90.,
                linear_color_stop(rgb(0x007cf0), 0.0),
                linear_color_stop(rgb(0x00dfd8), 1.0),
            )))
            .child(div().flex_1().h_full().bg(linear_gradient(
                90.,
                linear_color_stop(rgb(0x7928ca), 0.0),
                linear_color_stop(rgb(0xff0080), 1.0),
            )))
            .child(div().flex_1().h_full().bg(linear_gradient(
                90.,
                linear_color_stop(rgb(0xff4d4d), 0.0),
                linear_color_stop(rgb(0xf9cb28), 1.0),
            )));
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_5()
            .p_8()
            .child(
                Icon::new(IconName::Sailboat)
                    .size_12()
                    .text_color(theme.foreground),
            )
            .child(mesh_bar)
            .child(
                v_flex()
                    .items_center()
                    .gap_2()
                    .child(crate::theme::mono_eyebrow("Mudita Kompakt", cx))
                    .child(
                        div()
                            .text_3xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Audio for your Kompakt"),
                    )
                    .child(
                        div()
                            .max_w(px(460.))
                            .text_center()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(
                                "Paste a podcast, a YouTube channel or playlist, a Spotify \
                                 playlist or album, or a single video or song. Ferry downloads \
                                 the audio and puts it on your phone.",
                            ),
                    ),
            )
            .child(
                Button::new("welcome-add")
                    .primary()
                    .rounded_full()
                    .icon(Icon::new(IconName::Plus))
                    .label("Add your first link")
                    .on_click(cx.listener(|this, _, window, cx| this.open_add(window, cx))),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child("Tip: copy a link first and Ferry will offer it when you press Add."),
            )
    }
}
