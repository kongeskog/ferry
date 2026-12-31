//! The main area: a subscription, the latest episodes, or what is on the phone.

use ferry_core::{Episode, EpisodeId, EpisodeState, Feed, FeedKind, Playlist};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::Input;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::scroll::Scrollbar;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex, v_virtual_list,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{Ferry, MediaKindFilter, PlaybackFilter, Selection};
use crate::format;
use crate::i18n;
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
                Some(feed) if feed.kind == FeedKind::Navidrome => v_flex()
                    .size_full()
                    .child(self.feed_header(&feed, cx))
                    .child(self.render_navidrome(cx))
                    .into_any_element(),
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
                .child(
                    self.plain_header(
                        i18n::t("Latest", "Neueste"),
                        i18n::t(
                            "The newest episodes from the shows you follow.",
                            "Die neuesten Folgen der Sendungen, denen du folgst.",
                        )
                        .to_string(),
                        Vec::new(),
                        cx,
                    ),
                )
                .child(self.episode_list(cx))
                .into_any_element(),
            Selection::Phone => {
                let all_taken = self.engine.taken();
                let actions = self.phone_actions(&all_taken, cx);
                let phone_name = format::device_name(&self.device);
                let title: SharedString = if i18n::is_de() {
                    format!("Auf {phone_name}")
                } else {
                    format!("On {phone_name}")
                }
                .into();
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
                        i18n::t(
                            "Empty playlist. Use the + button on any track to add it here.",
                            "Leere Playlist. Mit der +-Schaltfläche bei einem Titel hinzufügen.",
                        )
                        .to_string()
                    } else if i18n::is_de() {
                        format!(
                            "{}  ·  {} auf {phone}",
                            format::count(
                                pl.track_count as usize,
                                "track",
                                "tracks",
                                "Titel",
                                "Titel",
                            ),
                            pl.on_device_count
                        )
                    } else {
                        format!(
                            "{}  ·  {} on {phone}",
                            format::count(
                                pl.track_count as usize,
                                "track",
                                "tracks",
                                "Titel",
                                "Titel",
                            ),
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
            (PlaybackFilter::Listened, i18n::t("Listened", "Gehört")),
            (
                PlaybackFilter::InProgress,
                i18n::t("In progress", "Angefangen"),
            ),
            (
                PlaybackFilter::Unlistened,
                i18n::t("Unlistened", "Ungehört"),
            ),
            (PlaybackFilter::Failed, i18n::t("Failed", "Fehlgeschlagen")),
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
            return i18n::t(
                "Nothing yet. Whatever you pick goes straight to the phone.",
                "Noch nichts vorhanden. Was du auswählst, geht direkt auf das Telefon.",
            )
            .to_string();
        }
        let de = i18n::is_de();
        let mut parts = Vec::new();
        if on_phone > 0 || waiting + coming > 0 {
            parts.push(format::count(
                on_phone,
                "item",
                "items",
                "Eintrag",
                "Einträge",
            ));
        }
        if listened > 0 {
            parts.push(if de {
                format!("{listened} gehört")
            } else {
                format!("{listened} listened")
            });
        }
        if in_progress > 0 {
            parts.push(if de {
                format!("{in_progress} angefangen")
            } else {
                format!("{in_progress} in progress")
            });
        }
        if coming > 0 {
            parts.push(if de {
                format!("{coming} im Download")
            } else {
                format!("{coming} downloading")
            });
        }
        if waiting > 0 {
            parts.push(if de {
                if waiting == 1 {
                    "1 wartet auf Versand".to_string()
                } else {
                    format!("{waiting} warten auf Versand")
                }
            } else {
                format!("{waiting} waiting to be sent")
            });
        }
        if failed > 0 {
            parts.push(if de {
                format!("{failed} fehlgeschlagen")
            } else {
                format!("{failed} failed")
            });
        }
        if !self.phone_connected() && on_phone > 0 {
            parts.push(
                i18n::t(
                    "as of the last time it was connected",
                    "Stand beim letzten Verbinden",
                )
                .to_string(),
            );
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
            i18n::t(
                "They are deleted from the phone now.",
                "Sie werden jetzt vom Telefon gelöscht.",
            )
        } else {
            i18n::t(
                "The phone isn't connected, so they are deleted the next time it is.",
                "Das Telefon ist nicht verbunden, sie werden beim nächsten Mal gelöscht.",
            )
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
                .label(if i18n::is_de() {
                    format!("Gehörte entfernen ({count})")
                } else {
                    format!("Remove listened ({count})")
                })
                .tooltip(if i18n::is_de() {
                    format!("Gehörte Einträge in dieser Ansicht von {phone} löschen")
                } else {
                    format!("Delete listened items in this view from the {phone}")
                })
                .on_click(cx.listener(move |_, _, window, cx| {
                    let engine = engine.clone();
                    let ids = ids.clone();
                    crate::dialogs::confirm(
                        window,
                        cx,
                        i18n::t("Remove listened?", "Gehörte entfernen?"),
                        if i18n::is_de() {
                            if count == 1 {
                                format!("1 gehörter Eintrag wird von {phone} entfernt.")
                            } else {
                                format!("{count} gehörte Einträge werden von {phone} entfernt.")
                            }
                        } else {
                            format!(
                                "{} listened will be removed from your {phone}.",
                                format::count(count, "item", "items", "Eintrag", "Einträge",)
                            )
                        },
                        note.clone(),
                        i18n::t("Remove", "Entfernen"),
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
                    .label(i18n::t("Refresh", "Aktualisieren"))
                    .tooltip(if i18n::is_de() {
                        format!("Erneut prüfen, was auf {phone} ist")
                    } else {
                        format!("Re-check what is on the {phone}")
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.engine.sync_device();
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }
        let scope_note = match self.phone_kind {
            MediaKindFilter::All => None,
            kind => Some(if i18n::is_de() {
                format!("Nur gehörte Einträge in {} sind betroffen.", kind.label())
            } else {
                format!("Only listened items in {} are affected.", kind.label())
            }),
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
                    .label(i18n::t("Clear failed", "Fehlgeschlagene entfernen"))
                    .tooltip(i18n::t(
                        "Delete all failed downloads from this list",
                        "Alle fehlgeschlagenen Downloads aus dieser Liste löschen",
                    ))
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
                    .label(i18n::t("Copy to folder…", "In Ordner kopieren…"))
                    .tooltip(i18n::t(
                        "Copy what is waiting to an SD card or any folder instead",
                        "Wartende stattdessen auf eine SD-Karte oder in einen Ordner kopieren",
                    ))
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
                    .label(i18n::t("Open folder", "Ordner öffnen"))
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
                    .label(if i18n::is_de() {
                        format!("{missing} auf {phone} übertragen")
                    } else {
                        format!("Put {missing} on {phone}")
                    })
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
            Some(if i18n::is_de() {
                format!("Nur gehörte Einträge in „{}“ sind betroffen.", pl.name)
            } else {
                format!("Only listened items in \"{}\" are affected.", pl.name)
            }),
            cx,
        ) {
            actions.push(btn);
        }
        let rename_name = name.clone();
        actions.push(
            Button::new("playlist-rename")
                .ghost()
                .small()
                .label(i18n::t("Rename", "Umbenennen"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let engine = this.engine.clone();
                    crate::dialogs::prompt_text(
                        window,
                        cx,
                        i18n::t("Rename playlist", "Playlist umbenennen"),
                        i18n::t("Playlist name", "Name der Playlist"),
                        &rename_name,
                        i18n::t("Save", "Speichern"),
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
                .label(i18n::t("Delete", "Löschen"))
                .on_click(cx.listener(move |this, _, window, cx| {
                    let engine = this.engine.clone();
                    crate::dialogs::confirm(
                        window,
                        cx,
                        i18n::t("Delete playlist?", "Playlist löschen?"),
                        name.clone(),
                        i18n::t(
                            "The playlist is removed, but the audio files stay on your phone.",
                            "Die Playlist wird entfernt, die Audiodateien bleiben auf dem Telefon.",
                        ),
                        i18n::t("Delete", "Löschen"),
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
                .label(if i18n::is_de() {
                    if takeable == feed.episode_count as usize {
                        format!("Alle {takeable} auf {phone} übertragen")
                    } else {
                        format!("Die übrigen {takeable} auf {phone} übertragen")
                    }
                } else if takeable == feed.episode_count as usize {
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
                .label(if i18n::is_de() {
                    format!("Die neuesten 3 auf {phone} übertragen")
                } else {
                    format!("Put the latest 3 on the {phone}")
                })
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
                                        .child(div().truncate().child(if i18n::is_de() {
                                            format!("Aktualisieren fehlgeschlagen: {error}")
                                        } else {
                                            format!("Couldn't refresh: {error}")
                                        })),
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
                        Some(if i18n::is_de() {
                            format!("Nur gehörte Einträge in „{}“ sind betroffen.", feed.title)
                        } else {
                            format!("Only listened items in \"{}\" are affected.", feed.title)
                        }),
                        cx,
                    ))
                    .when(feed.kind.is_collection(), |row| {
                        row.child(
                            Button::new("save-as-playlist")
                                .ghost()
                                .small()
                                .icon(Icon::new(IconName::Music))
                                .label(i18n::t("Save as playlist", "Als Playlist speichern"))
                                .tooltip(i18n::t(
                                    "Create a Kompakt playlist from these tracks",
                                    "Eine Kompakt-Playlist aus diesen Titeln erstellen",
                                ))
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
                            .label(i18n::t("Refresh", "Aktualisieren"))
                            .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
                    )
                    .when_some(feed.site_url.clone(), |row, site| {
                        row.child(
                            Button::new("open-site")
                                .ghost()
                                .small()
                                .icon(Icon::new(IconName::ExternalLink))
                                .label(i18n::t("Website", "Website"))
                                .on_click(move |_, _, cx| cx.open_url(&site)),
                        )
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("unsubscribe")
                            .ghost()
                            .small()
                            .label(i18n::t("Unsubscribe", "Abo beenden"))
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
                    i18n::t(
                        "No items match this filter.",
                        "Keine Einträge passen zu diesem Filter.",
                    )
                }
                Selection::Phone => i18n::t(
                    "Pick an episode or a track and press its arrow. It is downloaded and \
                         sent to the phone in one go.",
                    "Wähle eine Folge oder einen Titel und drücke den Pfeil. Er wird \
                         heruntergeladen und in einem Zug auf das Telefon gesendet.",
                ),
                Selection::Latest => i18n::t(
                    "No episodes yet. Try refreshing.",
                    "Noch keine Folgen. Versuche zu aktualisieren.",
                ),
                _ => i18n::t(
                    "Nothing is listed here yet.",
                    "Hier ist noch nichts aufgeführt.",
                ),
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

    /// Navidrome overview: letter index, artist -> album -> tracks, and search.
    fn render_navidrome(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let (border, popover, muted, hover) = {
            let theme = cx.theme();
            (
                theme.border,
                theme.popover,
                theme.muted_foreground,
                theme.list_hover,
            )
        };
        let phone = format::device_name(&self.device);
        let query = self.navidrome_query.trim().to_lowercase();

        // Group the feed's songs by artist and album, preserving the server order.
        let mut artists: Vec<(String, Vec<(String, Vec<Episode>)>)> = Vec::new();
        for episode in &self.episodes {
            let artist = clean_label(
                episode.artist.as_deref(),
                i18n::t("Unknown artist", "Unbekannter Künstler"),
            );
            let album = clean_label(
                (!episode.description.trim().is_empty()).then_some(episode.description.as_str()),
                i18n::t("Unknown album", "Unbekanntes Album"),
            );
            let artist_index = match artists.iter().position(|(name, _)| name == &artist) {
                Some(index) => index,
                None => {
                    artists.push((artist.clone(), Vec::new()));
                    artists.len() - 1
                }
            };
            let albums = &mut artists[artist_index].1;
            let album_index = match albums.iter().position(|(name, _)| name == &album) {
                Some(index) => index,
                None => {
                    albums.push((album, Vec::new()));
                    albums.len() - 1
                }
            };
            albums[album_index].1.push(episode.clone());
        }
        artists.sort_by(|(a, _), (b, _)| a.to_lowercase().cmp(&b.to_lowercase()));
        for (_, albums) in &mut artists {
            albums.sort_by(|(a, _), (b, _)| a.to_lowercase().cmp(&b.to_lowercase()));
            for (_, tracks) in albums {
                tracks.sort_by(|a, b| a.title.to_lowercase().cmp(&b.title.to_lowercase()));
            }
        }

        let artist_matches = |name: &str, albums: &[(String, Vec<Episode>)]| -> bool {
            query.is_empty()
                || name.to_lowercase().contains(&query)
                || albums.iter().any(|(album, tracks)| {
                    album.to_lowercase().contains(&query)
                        || tracks
                            .iter()
                            .any(|t| t.title.to_lowercase().contains(&query))
                })
        };
        let album_matches = |name: &str, tracks: &[Episode]| -> bool {
            query.is_empty()
                || name.to_lowercase().contains(&query)
                || tracks.iter().any(|t| {
                    t.title.to_lowercase().contains(&query)
                        || t.artist
                            .as_deref()
                            .is_some_and(|a| a.to_lowercase().contains(&query))
                })
        };

        // Letter chips only for letters that actually have artists.
        let mut letters: Vec<char> = artists
            .iter()
            .filter_map(|(name, _)| {
                name.chars().next().map(|c| {
                    let upper = c.to_ascii_uppercase();
                    if upper.is_ascii_uppercase() {
                        upper
                    } else {
                        '#'
                    }
                })
            })
            .collect();
        letters.sort_unstable();
        letters.dedup();

        let mut toolbar = v_flex()
            .px_8()
            .py_3()
            .gap_2p5()
            .border_b_1()
            .border_color(border)
            .bg(popover)
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .flex_1()
                            .max_w(px(420.))
                            .child(Input::new(&self.navidrome_search).cleanable(true)),
                    )
                    .child(div().text_xs().text_color(muted).child(if i18n::is_de() {
                        format!(
                            "{} Künstler  ·  {} Titel",
                            artists.len(),
                            self.episodes.len()
                        )
                    } else {
                        format!(
                            "{} artists  ·  {} tracks",
                            artists.len(),
                            self.episodes.len()
                        )
                    })),
            );

        let mut chips = h_flex().gap_1().items_center().flex_wrap();
        let all_active = self.navidrome_letter.is_none();
        chips = chips.child(
            Button::new("nav-letter-all")
                .xsmall()
                .rounded_full()
                .label(i18n::t("All", "Alle"))
                .map(|b| if all_active { b.primary() } else { b.ghost() })
                .on_click(cx.listener(|this, _, _, cx| {
                    this.navidrome_letter = None;
                    cx.notify();
                })),
        );
        for (idx, letter) in letters.iter().enumerate() {
            let letter = *letter;
            let active = self.navidrome_letter == Some(letter);
            chips = chips.child(
                Button::new(("nav-letter", idx))
                    .xsmall()
                    .rounded_full()
                    .label(letter.to_string())
                    .map(|b| if active { b.primary() } else { b.ghost() })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.navidrome_letter = Some(letter);
                        this.navidrome_artist = None;
                        this.navidrome_album = None;
                        cx.notify();
                    })),
            );
        }
        toolbar = toolbar.child(chips);

        let mut body = v_flex().gap_0();

        if let (Some(artist_name), Some(album_name)) =
            (self.navidrome_artist.clone(), self.navidrome_album.clone())
        {
            // Album view: its tracks, with the usual download/send row actions.
            let album_tracks = artists
                .iter()
                .find(|(name, _)| name == &artist_name)
                .and_then(|(_, albums)| albums.iter().find(|(name, _)| name == &album_name))
                .map(|(_, tracks)| {
                    tracks
                        .iter()
                        .filter(|t| {
                            query.is_empty()
                                || t.title.to_lowercase().contains(&query)
                                || artist_name.to_lowercase().contains(&query)
                                || album_name.to_lowercase().contains(&query)
                        })
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            let album_to_take: Vec<EpisodeId> = album_tracks
                .iter()
                .filter(|e| e.state == EpisodeState::Available && !e.on_device())
                .map(|e| e.id)
                .collect();
            let album_takeable = album_to_take.len();
            body = body.child(
                h_flex()
                    .px_8()
                    .py_3()
                    .gap_3()
                    .items_center()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        Button::new("nav-back-artist")
                            .ghost()
                            .xsmall()
                            .label(i18n::t("‹ Back", "‹ Zurück"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.navidrome_album = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(album_name.clone()),
                            )
                            .child(div().text_xs().text_color(muted).child(if i18n::is_de() {
                                format!("{artist_name}  ·  {} Titel", album_tracks.len())
                            } else {
                                format!("{artist_name}  ·  {} tracks", album_tracks.len())
                            })),
                    )
                    .when(album_takeable > 0, |row| {
                        let ids = album_to_take.clone();
                        let phone = phone.clone();
                        row.child(
                            Button::new("nav-album-download")
                                .small()
                                .icon(Icon::new(IconName::ArrowDownToLine))
                                .label(if i18n::is_de() {
                                    format!("Album auf {phone} übertragen")
                                } else {
                                    format!("Put album on {phone}")
                                })
                                .tooltip(if i18n::is_de() {
                                    format!(
                                        "Alle {} Titel dieses Albums auf {phone} übertragen",
                                        ids.len()
                                    )
                                } else {
                                    format!(
                                        "Download all {} tracks of this album to the {phone}",
                                        ids.len()
                                    )
                                })
                                .on_click(cx.listener(move |this, _, _, _| {
                                    for id in &ids {
                                        this.engine.download(*id);
                                    }
                                })),
                        )
                    }),
            );
            if album_tracks.is_empty() {
                body = body.child(self.empty_note(
                    IconName::Inbox,
                    i18n::t(
                        "No tracks match this search.",
                        "Keine Titel passen zu dieser Suche.",
                    ),
                    cx,
                ));
            } else {
                body = body.children(
                    album_tracks
                        .iter()
                        .map(|episode| self.render_episode_row(0, episode, cx)),
                );
            }
        } else if let Some(artist_name) = self.navidrome_artist.clone() {
            // Artist view: its albums.
            let albums = artists
                .iter()
                .find(|(name, _)| name == &artist_name)
                .map(|(_, albums)| {
                    albums
                        .iter()
                        .filter(|(name, tracks)| album_matches(name, tracks))
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            body = body.child(
                h_flex()
                    .px_8()
                    .py_3()
                    .gap_3()
                    .items_center()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        Button::new("nav-back-all")
                            .ghost()
                            .xsmall()
                            .label(i18n::t("‹ All artists", "‹ Alle Künstler"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.navidrome_artist = None;
                                this.navidrome_album = None;
                                cx.notify();
                            })),
                    )
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(
                                div()
                                    .text_lg()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(artist_name.clone()),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted)
                                    .child(albums_label(albums.len())),
                            ),
                    ),
            );
            if albums.is_empty() {
                body = body.child(self.empty_note(
                    IconName::Inbox,
                    i18n::t(
                        "No albums match this search.",
                        "Keine Alben passen zu dieser Suche.",
                    ),
                    cx,
                ));
            }
            for (album_idx, (album_name, tracks)) in albums.into_iter().enumerate() {
                let count = tracks.len();
                let name = album_name.clone();
                let artist = artist_name.clone();
                let take_ids: Vec<EpisodeId> = tracks
                    .iter()
                    .filter(|e| e.state == EpisodeState::Available && !e.on_device())
                    .map(|e| e.id)
                    .collect();
                let take_count = take_ids.len();
                let phone_label = phone.clone();
                body = body.child(
                    h_flex()
                        .id(("nav-album", album_idx))
                        .px_8()
                        .py_3()
                        .gap_3()
                        .items_center()
                        .border_b_1()
                        .border_color(border)
                        .hover(|style| style.bg(hover))
                        .child(
                            h_flex()
                                .id(("nav-album-open", album_idx))
                                .flex_1()
                                .min_w_0()
                                .gap_3()
                                .items_center()
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.navidrome_artist = Some(artist.clone());
                                    this.navidrome_album = Some(name.clone());
                                    cx.notify();
                                }))
                                .child(
                                    Icon::new(IconName::Music)
                                        .size_4()
                                        .text_color(muted),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(album_name),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(muted)
                                        .child(tracks_label(count)),
                                ),
                        )
                        .when(take_count > 0, |row| {
                            row.child(
                                Button::new(("nav-album-put", album_idx))
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(IconName::ArrowDownToLine))
                                    .tooltip(if i18n::is_de() {
                                        format!(
                                            "Alle {take_count} wartenden Titel dieses Albums auf {phone_label} übertragen"
                                        )
                                    } else {
                                        format!(
                                            "Download all {take_count} waiting tracks of this album to the {phone_label}"
                                        )
                                    })
                                    .on_click(cx.listener(move |this, _, _, _| {
                                        for id in &take_ids {
                                            this.engine.download(*id);
                                        }
                                    })),
                            )
                        }),
                );
            }
        } else if !query.is_empty() {
            // Search overview: matching artists and matching albums.
            let matching_artists: Vec<_> = artists
                .iter()
                .filter(|(name, albums)| {
                    name.to_lowercase().contains(&query) || artist_matches(name, albums)
                })
                .collect();
            let matching_albums: Vec<(String, String, Vec<Episode>)> = artists
                .iter()
                .flat_map(|(artist, albums)| {
                    albums
                        .iter()
                        .filter(|(album, tracks)| album_matches(album, tracks))
                        .map(move |(album, tracks)| (artist.clone(), album.clone(), tracks.clone()))
                })
                .collect();
            if matching_artists.is_empty() && matching_albums.is_empty() {
                body = body.child(self.empty_note(
                    IconName::Inbox,
                    i18n::t(
                        "Nothing matches this search.",
                        "Nichts passt zu dieser Suche.",
                    ),
                    cx,
                ));
            } else {
                if !matching_artists.is_empty() {
                    body = body.child(section_label(i18n::t("Artists", "Künstler"), cx));
                    for (artist_idx, (artist, albums)) in matching_artists.into_iter().enumerate() {
                        let name = artist.clone();
                        let album_count = albums.len();
                        let track_count: usize = albums.iter().map(|(_, t)| t.len()).sum();
                        body = body.child(
                            h_flex()
                                .id(("nav-artist", artist_idx))
                                .px_8()
                                .py_3()
                                .gap_3()
                                .items_center()
                                .border_b_1()
                                .border_color(border)
                                .cursor_pointer()
                                .hover(|style| style.bg(hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.navidrome_artist = Some(name.clone());
                                    this.navidrome_album = None;
                                    cx.notify();
                                }))
                                .child(Icon::new(IconName::AudioLines).size_4().text_color(muted))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_sm()
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(artist.clone()),
                                )
                                .child(div().text_xs().text_color(muted).child(format!(
                                    "{}  ·  {}",
                                    albums_label(album_count),
                                    tracks_label(track_count)
                                ))),
                        );
                    }
                }
                if !matching_albums.is_empty() {
                    body = body.child(section_label(i18n::t("Albums", "Alben"), cx));
                    for (album_idx, (artist, album, tracks)) in
                        matching_albums.into_iter().enumerate()
                    {
                        let a_name = artist.clone();
                        let al_name = album.clone();
                        let count = tracks.len();
                        let take_ids: Vec<EpisodeId> = tracks
                            .iter()
                            .filter(|e| e.state == EpisodeState::Available && !e.on_device())
                            .map(|e| e.id)
                            .collect();
                        let take_count = take_ids.len();
                        let phone_label = phone.clone();
                        body = body.child(
                            h_flex()
                                .id(("nav-search-album", album_idx))
                                .px_8()
                                .py_3()
                                .gap_3()
                                .items_center()
                                .border_b_1()
                                .border_color(border)
                                .hover(|style| style.bg(hover))
                                .child(
                                    h_flex()
                                        .id(("nav-search-album-open", album_idx))
                                        .flex_1()
                                        .min_w_0()
                                        .gap_3()
                                        .items_center()
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.navidrome_artist = Some(a_name.clone());
                                            this.navidrome_album = Some(al_name.clone());
                                            cx.notify();
                                        }))
                                        .child(
                                            Icon::new(IconName::Music)
                                                .size_4()
                                                .text_color(muted),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .truncate()
                                                .text_sm()
                                                .font_weight(FontWeight::MEDIUM)
                                                .child(format!("{artist} — {album}")),
                                        )
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(muted)
                                                .child(tracks_label(count)),
                                        ),
                                )
                                .when(take_count > 0, |row| {
                                    row.child(
                                        Button::new(("nav-search-album-put", album_idx))
                                            .ghost()
                                            .xsmall()
                                            .icon(Icon::new(IconName::ArrowDownToLine))
                                            .tooltip(if i18n::is_de() {
                                                format!(
                                                    "Alle {take_count} wartenden Titel dieses Albums auf {phone_label} übertragen"
                                                )
                                            } else {
                                                format!(
                                                    "Download all {take_count} waiting tracks of this album to the {phone_label}"
                                                )
                                            })
                                            .on_click(cx.listener(move |this, _, _, _| {
                                                for id in &take_ids {
                                                    this.engine.download(*id);
                                                }
                                            })),
                                    )
                                }),
                        );
                    }
                }
            }
        } else {
            // Overview: artists grouped under A, B, C… with the chosen letter filter.
            let mut any = false;
            let mut current_letter = None;
            let mut list = v_flex().gap_0();
            for (artist_idx, (artist, albums)) in artists.iter().enumerate() {
                let letter = artist
                    .chars()
                    .next()
                    .map(|c| {
                        let upper = c.to_ascii_uppercase();
                        if upper.is_ascii_uppercase() {
                            upper
                        } else {
                            '#'
                        }
                    })
                    .unwrap_or('#');
                if self.navidrome_letter.is_some_and(|chosen| chosen != letter) {
                    continue;
                }
                if !artist_matches(artist, albums) {
                    continue;
                }
                any = true;
                if current_letter != Some(letter) {
                    current_letter = Some(letter);
                    list = list.child(section_label(&letter.to_string(), cx));
                }
                let name = artist.clone();
                let album_count = albums.len();
                let track_count: usize = albums.iter().map(|(_, t)| t.len()).sum();
                list = list.child(
                    h_flex()
                        .id(("nav-artist-all", artist_idx))
                        .px_8()
                        .py_3()
                        .gap_3()
                        .items_center()
                        .border_b_1()
                        .border_color(border)
                        .cursor_pointer()
                        .hover(|style| style.bg(hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.navidrome_artist = Some(name.clone());
                            this.navidrome_album = None;
                            cx.notify();
                        }))
                        .child(Icon::new(IconName::AudioLines).size_4().text_color(muted))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .child(artist.clone()),
                        )
                        .child(div().text_xs().text_color(muted).child(format!(
                            "{}  ·  {}",
                            albums_label(album_count),
                            tracks_label(track_count)
                        ))),
                );
            }
            if !any {
                body = body.child(self.empty_note(
                    IconName::Inbox,
                    i18n::t(
                        "No artists match this view.",
                        "Keine Künstler passen zu dieser Ansicht.",
                    ),
                    cx,
                ));
            } else {
                body = body.child(list);
            }
        }

        v_flex()
            .size_full()
            .child(toolbar)
            .child(
                v_flex()
                    .id("navidrome-browser")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .child(body),
            )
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
                            .child(i18n::t("Audio for your Kompakt", "Audio für deinen Kompakt")),
                    )
                    .child(
                        div()
                            .max_w(px(460.))
                            .text_center()
                            .text_sm()
                            .text_color(theme.muted_foreground)
                            .child(
                                i18n::t(
                                    "Paste a podcast, a YouTube channel or playlist, a Spotify \
                                     playlist or album, or a single video or song. Ferry downloads \
                                     the audio and puts it on your phone.",
                                    "Füge einen Podcast, einen YouTube-Kanal oder eine Playlist, \
                                     eine Spotify-Playlist oder ein Album oder ein einzelnes \
                                     Video oder einen Titel ein. Ferry lädt das Audio herunter \
                                     und legt es auf dein Telefon.",
                                ),
                            ),
                    ),
            )
            .child(
                Button::new("welcome-add")
                    .primary()
                    .rounded_full()
                    .icon(Icon::new(IconName::Plus))
                    .label(i18n::t("Add your first link", "Ersten Link hinzufügen"))
                    .on_click(cx.listener(|this, _, window, cx| this.open_add(window, cx))),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(i18n::t(
                    "Tip: copy a link first and Ferry will offer it when you press Add.",
                    "Tipp: Kopiere zuerst einen Link, dann schlägt Ferry ihn beim Drücken von Hinzufügen vor.",
                )),
            )
    }
}

fn clean_label(value: Option<&str>, fallback: &str) -> String {
    let cleaned = value
        .unwrap_or_default()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    if cleaned.is_empty() {
        fallback.to_string()
    } else {
        cleaned
    }
}

fn section_label(title: &str, cx: &mut Context<Ferry>) -> AnyElement {
    let theme = cx.theme();
    div()
        .px_8()
        .pt_3()
        .pb_1()
        .bg(theme.popover)
        .border_b_1()
        .border_color(theme.border)
        .child(crate::theme::mono_eyebrow(title, cx))
        .into_any_element()
}

fn albums_label(n: usize) -> String {
    if i18n::is_de() {
        if n == 1 {
            "1 Album".to_string()
        } else {
            format!("{n} Alben")
        }
    } else if n == 1 {
        "1 album".to_string()
    } else {
        format!("{n} albums")
    }
}

fn tracks_label(n: usize) -> String {
    format::count(n, "track", "tracks", "Titel", "Titel")
}
