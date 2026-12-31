//! One episode in a list: its picture, where it is, and what can be done.

use ferry_core::{Episode, EpisodeId, EpisodeState, FeedKind, Phase, PlaylistId};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{Ferry, ROW_HEIGHT, Selection};
use crate::dialogs::confirm;
use crate::format;
use crate::i18n;

/// Drag payload and floating preview when reordering items in a playlist.
#[derive(Clone)]
struct DragPlaylistItem {
    playlist_id: PlaylistId,
    episode_id: EpisodeId,
    from_index: usize,
    title: SharedString,
}

impl Render for DragPlaylistItem {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .px_3()
            .py_2()
            .gap_2p5()
            .items_center()
            .max_w(px(360.))
            .rounded(theme.radius)
            .bg(theme.popover)
            .border_1()
            .border_color(theme.border)
            .shadow_md()
            .cursor_grabbing()
            .child(drag_grip(theme.muted_foreground))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(theme.foreground)
                    .child(self.title.clone()),
            )
    }
}

/// Six-dot vertical drag grip, drawn with tiny circles so it needs no extra icon asset.
fn drag_grip(color: Hsla) -> AnyElement {
    let dot = move || div().size(px(2.5)).rounded_full().bg(color);
    let pair = move || h_flex().gap(px(2.5)).child(dot()).child(dot());
    v_flex()
        .flex_none()
        .gap(px(2.5))
        .items_center()
        .justify_center()
        .child(pair())
        .child(pair())
        .child(pair())
        .into_any_element()
}

/// What stands at the left of each row in the current list.
#[derive(Clone, Copy, PartialEq)]
enum Picture {
    /// A podcast or a Spotify list: every row would show the same cover,
    /// which is already in the header.
    None,
    /// Video stills, in their own 16:9 shape.
    Still,
    /// Lists that mix sources: a small square, the item's own picture or
    /// its show's cover.
    Square,
}

impl Ferry {
    fn picture_style(&self) -> Picture {
        match self.selection {
            Selection::Feed(_) => match self.selected_feed().map(|feed| feed.kind) {
                Some(FeedKind::YouTube | FeedKind::Playlist) => Picture::Still,
                _ => Picture::None,
            },
            _ => Picture::Square,
        }
    }

    fn row_picture(
        &self,
        episode: &Episode,
        style: Picture,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let theme = cx.theme();
        let (width, height) = match style {
            Picture::None => return None,
            Picture::Still => (78.0, 44.0),
            Picture::Square => (42.0, 42.0),
        };
        let own = episode.image_path.clone().filter(|path| path.is_file());
        let image = match style {
            Picture::Square => own.or_else(|| self.cover_for(episode)),
            _ => own,
        };
        let frame = div()
            .w(px(width))
            .h(px(height))
            .flex_none()
            .rounded(px(6.))
            .overflow_hidden()
            .bg(theme.secondary);
        Some(match image {
            Some(path) => frame
                .child(
                    img(path)
                        .w(px(width))
                        .h(px(height))
                        .object_fit(ObjectFit::Cover),
                )
                .into_any_element(),
            // Not fetched yet, or the source has none.
            None => frame
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme.muted_foreground.opacity(0.7))
                .child(Icon::new(IconName::AudioLines).size_4())
                .into_any_element(),
        })
    }

    pub(crate) fn render_row(&self, index: usize, cx: &Context<Self>) -> AnyElement {
        let Some(episode) = self.episodes.get(index) else {
            return div().h(px(ROW_HEIGHT)).into_any_element();
        };
        self.render_episode_row(index, episode, cx)
    }

    pub(crate) fn render_episode_row(
        &self,
        index: usize,
        episode: &Episode,
        cx: &Context<Self>,
    ) -> AnyElement {
        let theme = cx.theme();
        let with_show = !matches!(self.selection, Selection::Feed(_));
        // Something that is on the phone and nowhere else is "done".
        let settled = episode.state == EpisodeState::Available && episode.on_device();
        let key = episode.id as u64;
        let open_url = episode.open_url();
        let open_group: SharedString = format!("episode-open-{key}").into();

        let text = v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .when(episode.is_new, |line| {
                        line.child(div().size_1p5().flex_none().rounded_full().bg(theme.link))
                    })
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .when(settled && self.selection != Selection::Phone, |title| {
                                title.text_color(theme.muted_foreground)
                            })
                            .when(open_url.is_some(), |title| {
                                title.group_hover(open_group.clone(), |style| style.underline())
                            })
                            .child(episode.title.clone()),
                    )
                    .when(open_url.is_some(), |line| {
                        line.child(
                            div()
                                .flex_none()
                                .opacity(0.)
                                .group_hover(open_group.clone(), |style| style.opacity(0.65))
                                .child(
                                    Icon::new(IconName::ExternalLink)
                                        .size_3()
                                        .text_color(theme.muted_foreground),
                                ),
                        )
                    }),
            )
            .child(
                div()
                    .truncate()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format::episode_meta(episode, with_show)),
            );

        let mut main = h_flex()
            .id(("open", key))
            .group(open_group)
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_4()
            .items_center()
            .children(self.row_picture(episode, self.picture_style(), cx))
            .child(text);
        if let Some(url) = open_url {
            let tip = format::open_label(episode, &url);
            main = main
                .cursor_pointer()
                .tooltip(move |window, cx| {
                    gpui_kit::component::tooltip::Tooltip::new(tip.clone()).build(window, cx)
                })
                .on_click(move |_, _, cx| cx.open_url(&url));
        }

        let (status, phone_action) = self.row_status_and_action(episode, cx);
        let playlist_action = self.row_playlist_controls(episode, cx);
        let playlist_id = match self.selection {
            Selection::Playlist(pid) => Some(pid),
            _ => None,
        };
        let drag_title: SharedString = episode.title.clone().into();
        let ep_id = episode.id;

        let actions = h_flex()
            .flex_none()
            .gap_1()
            .items_center()
            .child(playlist_action)
            .child(
                div()
                    .w(px(28.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .children(phone_action),
            );

        let grip_color = theme.muted_foreground.opacity(0.55);
        let accent = theme.link;
        let list_hover = theme.list_hover;

        h_flex()
            .id(("episode", key))
            .h(px(ROW_HEIGHT))
            .w_full()
            .px_8()
            .gap_4()
            .items_center()
            .border_b_1()
            .border_color(theme.border)
            .hover(|style| style.bg(list_hover))
            .when_some(playlist_id, |row, pid| {
                let payload = DragPlaylistItem {
                    playlist_id: pid,
                    episode_id: ep_id,
                    from_index: index,
                    title: drag_title,
                };
                row.cursor_grab()
                    .on_drag(payload, |drag, _, _, cx| cx.new(|_| drag.clone()))
                    .drag_over::<DragPlaylistItem>(move |style, drag, _, _| {
                        if drag.playlist_id != pid {
                            return style;
                        }
                        if drag.from_index == index {
                            return style.cursor_grabbing();
                        }
                        if drag.from_index > index {
                            style
                                .cursor_grabbing()
                                .bg(list_hover)
                                .border_t_2()
                                .border_color(accent)
                        } else {
                            style
                                .cursor_grabbing()
                                .bg(list_hover)
                                .border_b_2()
                                .border_color(accent)
                        }
                    })
                    .on_drop(cx.listener(move |this, drag: &DragPlaylistItem, _, _| {
                        if drag.playlist_id == pid && drag.from_index != index {
                            let delta = index as i32 - drag.from_index as i32;
                            this.engine.move_playlist_item(pid, drag.episode_id, delta);
                        }
                    }))
                    .child(
                        div()
                            .id(("pl-grip", key))
                            .w(px(16.))
                            .h_full()
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_grab()
                            .tooltip(|window, cx| {
                                gpui_kit::component::tooltip::Tooltip::new(i18n::t(
                                    "Drag to reorder",
                                    "Zum Umsortieren ziehen",
                                ))
                                .build(window, cx)
                            })
                            .child(drag_grip(grip_color)),
                    )
            })
            .child(main)
            .child(
                h_flex()
                    .flex_none()
                    .gap_3()
                    .items_center()
                    .children(status)
                    .child(actions),
            )
            .into_any_element()
    }

    fn row_playlist_controls(&self, episode: &Episode, cx: &Context<Self>) -> AnyElement {
        let key = episode.id as u64;
        let ep_id = episode.id;
        let button = if let Selection::Playlist(pid) = self.selection {
            Button::new(("pl-rm", key))
                .ghost()
                .small()
                .icon(Icon::new(IconName::X))
                .tooltip(i18n::t(
                    "Remove from playlist (keeps audio on phone)",
                    "Aus Playlist entfernen (Audio bleibt auf dem Telefon)",
                ))
                .on_click(cx.listener(move |this, _, _, _| {
                    this.engine.remove_from_playlist(pid, ep_id);
                }))
        } else {
            let engine_for_pl = self.engine.clone();
            let ep_title = episode.title.clone();
            Button::new(("pl-add", key))
                .ghost()
                .small()
                .icon(Icon::new(IconName::Plus))
                .tooltip(i18n::t("Add to playlist", "Zur Playlist hinzufügen"))
                .on_click(move |_, window, cx| {
                    crate::dialogs::pick_playlists(
                        window,
                        cx,
                        engine_for_pl.clone(),
                        ep_id,
                        ep_title.clone(),
                    );
                })
        };
        div()
            .w(px(28.))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .child(button)
            .into_any_element()
    }

    /// Status indicator (left of the action cluster) and the primary phone action
    /// button (in the fixed far-right column) so every row aligns vertically.
    fn row_status_and_action(
        &self,
        episode: &Episode,
        cx: &Context<Self>,
    ) -> (Option<AnyElement>, Option<AnyElement>) {
        let theme = cx.theme();
        let id = episode.id;
        let key = id as u64;
        let connected = self.phone_connected();
        let muted = theme.muted_foreground;
        let phone = format::device_name(&self.device);

        let label = |text: &'static str| div().text_xs().text_color(muted).child(text);
        let cancel = Button::new(("cancel", key))
            .ghost()
            .small()
            .icon(Icon::new(IconName::X))
            .tooltip(i18n::t("Cancel", "Abbrechen"))
            .on_click(cx.listener(move |this, _, _, _| this.engine.cancel(id)))
            .into_any_element();

        let status_row = || h_flex().flex_none().gap_2().items_center();

        // Being fetched.
        if episode.state.is_busy() {
            if episode.state == EpisodeState::Queued {
                return (
                    Some(
                        status_row()
                            .child(label(i18n::t("Waiting", "Wartet")))
                            .into_any_element(),
                    ),
                    Some(cancel),
                );
            }
            let progress = self.progress.get(&id).copied();
            let converting = episode.state == EpisodeState::Processing
                || progress.is_some_and(|p| p.phase == Phase::Converting);
            if converting {
                return (
                    Some(
                        status_row()
                            .child(Spinner::new().small())
                            .child(label(i18n::t("Converting", "Wird umgewandelt")))
                            .into_any_element(),
                    ),
                    Some(cancel),
                );
            }
            let value = progress.and_then(|p| format::percent(p.done, p.total));
            return (
                Some(
                    status_row()
                        .child(
                            Progress::new(("progress", key))
                                .small()
                                .w(px(120.))
                                .map(|bar| match value {
                                    Some(value) => bar.value(value),
                                    None => bar.loading(true),
                                }),
                        )
                        .child(
                            div()
                                .w(px(34.))
                                .text_xs()
                                .text_color(muted)
                                .child(value.map(|v| format!("{v:.0}%")).unwrap_or_default()),
                        )
                        .into_any_element(),
                ),
                Some(cancel),
            );
        }

        if episode.state == EpisodeState::Failed {
            let reason = episode.error.clone().unwrap_or_else(|| {
                i18n::t("The download failed.", "Der Download ist fehlgeschlagen.").into()
            });
            let status = status_row()
                .child(
                    h_flex()
                        .id(("failed", key))
                        .gap_1p5()
                        .items_center()
                        .text_xs()
                        .text_color(theme.danger)
                        .child(Icon::new(IconName::CircleAlert).size_3p5())
                        .child(i18n::t("Failed", "Fehlgeschlagen"))
                        .tooltip(move |window, cx| {
                            gpui_kit::component::tooltip::Tooltip::new(reason.clone())
                                .build(window, cx)
                        }),
                )
                .child(
                    Button::new(("retry", key))
                        .small()
                        .label(i18n::t("Try again", "Erneut versuchen"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.engine.download(id);
                            cx.notify();
                        })),
                )
                .into_any_element();
            let action = Button::new(("dismiss-failed", key))
                .ghost()
                .small()
                .icon(Icon::new(IconName::Trash))
                .tooltip(i18n::t(
                    "Delete failed download",
                    "Fehlgeschlagenen Download löschen",
                ))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.engine.delete_local(id);
                    cx.notify();
                }))
                .into_any_element();
            return (Some(status), Some(action));
        }

        // On the phone (as far as is known while it is unplugged).
        if episode.on_device() {
            if episode.remove_pending {
                let status = status_row()
                    .child(
                        h_flex()
                            .gap_1p5()
                            .items_center()
                            .text_xs()
                            .text_color(muted)
                            .child(Icon::new(IconName::Clock).size_3p5())
                            .child(i18n::t("Will be removed", "Wird entfernt")),
                    )
                    .child(
                        Button::new(("keep", key))
                            .small()
                            .label(i18n::t("Keep", "Behalten"))
                            .tooltip(i18n::t(
                                "Leave it on the phone after all",
                                "Doch auf dem Telefon lassen",
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.engine.keep_on_device(id);
                                cx.notify();
                            })),
                    )
                    .into_any_element();
                return (Some(status), None);
            }
            let title = episode.title.clone();
            let engine = self.engine.clone();
            let note = if connected {
                i18n::t(
                    "It is deleted from the phone now.",
                    "Es wird jetzt vom Telefon gelöscht.",
                )
            } else {
                i18n::t(
                    "The phone isn't connected, so it is deleted the next time it is.",
                    "Das Telefon ist nicht verbunden, es wird beim nächsten Mal gelöscht.",
                )
            };
            let playback_badge: Option<AnyElement> = if episode.listened {
                Some(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded(theme.radius)
                        .bg(theme.muted)
                        .border_1()
                        .border_color(theme.border)
                        .text_xs()
                        .text_color(muted)
                        .child(i18n::t("Listened", "Gehört"))
                        .into_any_element(),
                )
            } else if episode.in_progress() {
                Some(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded(theme.radius)
                        .bg(theme.link.opacity(0.12))
                        .text_xs()
                        .text_color(theme.link)
                        .child(i18n::t("In progress", "Angefangen"))
                        .into_any_element(),
                )
            } else {
                None
            };
            let status = status_row()
                .children(playback_badge)
                .child(
                    h_flex()
                        .gap_1p5()
                        .items_center()
                        .text_xs()
                        .text_color(theme.link)
                        .child(Icon::new(IconName::Check).size_3p5())
                        .child(if i18n::is_de() {
                            format!("Auf {phone}")
                        } else {
                            format!("On {phone}")
                        }),
                )
                .into_any_element();
            let action = Button::new(("remove", key))
                .ghost()
                .small()
                .icon(Icon::new(IconName::Trash))
                .tooltip(if i18n::is_de() {
                    format!("Von {phone} entfernen")
                } else {
                    format!("Remove from the {phone}")
                })
                .on_click(cx.listener(move |_, _, window, cx| {
                    let engine = engine.clone();
                    confirm(
                        window,
                        cx,
                        i18n::t("Remove from the phone?", "Vom Telefon entfernen?"),
                        title.clone(),
                        note,
                        i18n::t("Remove", "Entfernen"),
                        move |_, _| engine.remove_from_device(id),
                    );
                }))
                .into_any_element();
            return (Some(status), Some(action));
        }

        // Fetched and not on the phone yet: on its way.
        if episode.state == EpisodeState::Downloaded {
            let give_up = Button::new(("give-up", key))
                .ghost()
                .small()
                .icon(Icon::new(IconName::X))
                .tooltip(i18n::t("Don't send this one", "Dieses nicht senden"))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.engine.delete_local(id);
                    cx.notify();
                }))
                .into_any_element();
            if self.transfer.active && self.transfer.current == Some(id) {
                return (
                    Some(
                        status_row()
                            .child(Spinner::new().small())
                            .child(label(i18n::t("Sending", "Wird gesendet")))
                            .into_any_element(),
                    ),
                    None,
                );
            }
            if connected && !self.settings.auto_send && !self.transfer.active {
                let send =
                    Button::new(("send", key))
                        .small()
                        .icon(Icon::new(IconName::Send))
                        .label(i18n::t("Send", "Senden"))
                        .on_click(cx.listener(move |this, _, _, _| {
                            this.engine.send_to_device(Some(vec![id]))
                        }))
                        .into_any_element();
                return (Some(send), Some(give_up));
            }
            let waiting = h_flex()
                .gap_1p5()
                .items_center()
                .text_xs()
                .text_color(muted)
                .child(Icon::new(IconName::Clock).size_3p5())
                .child(if connected {
                    i18n::t("Next to send", "Als Nächstes zu senden").to_string()
                } else if i18n::is_de() {
                    format!("Wartet auf {phone}")
                } else {
                    format!("Waiting for {phone}")
                })
                .into_any_element();
            return (Some(waiting), Some(give_up));
        }

        // Not taken yet.
        let take = Button::new(("take", key))
            .ghost()
            .small()
            .icon(Icon::new(IconName::ArrowDownToLine))
            .tooltip(if i18n::is_de() {
                format!("Auf {phone} übertragen")
            } else {
                format!("Put on the {phone}")
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                this.engine.download(id);
                cx.notify();
            }))
            .into_any_element();
        (None, Some(take))
    }
}
