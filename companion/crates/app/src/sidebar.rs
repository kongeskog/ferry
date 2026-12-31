//! The title bar and the left-hand column: views, subscriptions, the phone.

use ferry_core::naming::format_bytes;
use ferry_core::{DeviceStatus, Feed, Playlist};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::{Ferry, Selection};
use crate::format;
use crate::i18n;

pub const SIDEBAR_WIDTH: f32 = 256.0;

/// A square cover image, or the show's initial when there is none.
pub fn cover(image: Option<&std::path::Path>, title: &str, side: f32, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let radius = px((side / 6.0).clamp(4.0, 10.0));
    match image {
        Some(path) => img(path.to_path_buf())
            .size(px(side))
            .flex_none()
            .rounded(radius)
            .object_fit(ObjectFit::Cover)
            .into_any_element(),
        None => div()
            .size(px(side))
            .flex_none()
            .rounded(radius)
            .bg(theme.secondary)
            .text_color(theme.muted_foreground)
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(side * 0.42))
            .child(format::initial(title))
            .into_any_element(),
    }
}

impl Ferry {
    pub(crate) fn render_title_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let refreshing = self.refreshing > 0;
        TitleBar::new()
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        Icon::new(IconName::Sailboat)
                            .size_4()
                            .text_color(theme.foreground),
                    )
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Ferry"),
                    ),
            )
            .child(
                h_flex()
                    .id("title-bar-actions")
                    .gap_1()
                    .items_center()
                    .pr_2()
                    // The title bar is the window's drag handle. Without
                    // these two lines Windows treats a click on a button
                    // here as the start of a window drag and the button
                    // never sees the mouse being released.
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        Button::new("add")
                            .primary()
                            .small()
                            .icon(Icon::new(IconName::Plus))
                            .label(i18n::t("Add", "Hinzufügen"))
                            .tooltip(i18n::t(
                                "Add a podcast, channel or link (Ctrl+N)",
                                "Podcast, Kanal oder Link hinzufügen (Ctrl+N)",
                            ))
                            .on_click(cx.listener(|this, _, window, cx| this.open_add(window, cx))),
                    )
                    .child(
                        Button::new("refresh")
                            .ghost()
                            .small()
                            .map(|button| {
                                if refreshing {
                                    button.icon(Spinner::new())
                                } else {
                                    button.icon(Icon::new(IconName::RefreshCw))
                                }
                            })
                            .tooltip(i18n::t(
                                "Check for new episodes (Ctrl+R)",
                                "Nach neuen Folgen suchen (Ctrl+R)",
                            ))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.engine.refresh_all();
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("settings")
                            .ghost()
                            .small()
                            .icon(Icon::new(IconName::Settings))
                            .tooltip(i18n::t("Settings (Ctrl+,)", "Einstellungen (Ctrl+,)"))
                            .on_click(
                                cx.listener(|this, _, _, cx| this.select(Selection::Settings, cx)),
                            ),
                    ),
            )
    }

    pub(crate) fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let downloads_badge =
            (self.waiting_for_phone > 0).then(|| self.waiting_for_phone.to_string());
        // Build the pieces that need `cx` mutably before borrowing the theme.
        let latest = self
            .nav_item(
                "nav-latest",
                IconName::Sparkles,
                i18n::t("Latest", "Neueste"),
                None,
                Selection::Latest,
                cx,
            )
            .into_any_element();
        let downloads = self
            .nav_item(
                "nav-phone",
                IconName::Smartphone,
                i18n::t("On Kompakt", "Auf Kompakt"),
                downloads_badge,
                Selection::Phone,
                cx,
            )
            .into_any_element();
        let mut playlist_items = Vec::with_capacity(self.playlists.len());
        for pl in &self.playlists {
            playlist_items.push(self.playlist_item(pl, cx).into_any_element());
        }
        let mut feed_items = Vec::with_capacity(self.feeds.len());
        for feed in &self.feeds {
            feed_items.push(self.feed_item(feed, cx).into_any_element());
        }
        let device_card = self.render_device_card(cx).into_any_element();
        let theme = cx.theme();

        v_flex()
            .w(px(SIDEBAR_WIDTH))
            .flex_none()
            .h_full()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(v_flex().p_2().gap_0p5().child(latest).child(downloads))
            .child(
                h_flex()
                    .px_4()
                    .pt_3()
                    .pb_1()
                    .items_center()
                    .justify_between()
                    .child(crate::theme::mono_eyebrow(i18n::t("Playlists", "Playlists"), cx))
                    .child(
                        Button::new("new-playlist")
                            .ghost()
                            .xsmall()
                            .icon(Icon::new(IconName::Plus))
                            .tooltip(i18n::t("Create a new playlist", "Neue Playlist erstellen"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                let engine = this.engine.clone();
                                crate::dialogs::prompt_text(
                                    window,
                                    cx,
                                    i18n::t("New playlist", "Neue Playlist"),
                                    i18n::t("Playlist name", "Name der Playlist"),
                                    "",
                                    i18n::t("Create", "Erstellen"),
                                    move |name, _, _| {
                                        engine.create_playlist(name);
                                    },
                                );
                            })),
                    ),
            )
            .when(!playlist_items.is_empty(), |col| {
                col.child(v_flex().px_2().pb_1().gap_0p5().children(playlist_items))
            })
            .child(
                div()
                    .px_4()
                    .pt_3()
                    .pb_1()
                    .child(crate::theme::mono_eyebrow(i18n::t("Subscriptions", "Abos"), cx)),
            )
            .child(
                v_flex()
                    .id("feeds")
                    .flex_1()
                    .min_h_0()
                    .px_2()
                    .pb_2()
                    .gap_0p5()
                    .overflow_y_scrollbar()
                    .when(self.feeds.is_empty(), |list| {
                        list.child(
                            div()
                                .px_2()
                                .py_2()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(i18n::t(
                                    "Nothing yet. Add a podcast to get started.",
                                    "Noch nichts vorhanden. Füge einen Podcast hinzu, um zu beginnen.",
                                )),
                        )
                    })
                    .children(feed_items),
            )
            .child(device_card)
    }

    fn nav_item(
        &self,
        id: &'static str,
        icon: IconName,
        label: &'static str,
        badge: Option<String>,
        target: Selection,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let active = self.selection == target;
        h_flex()
            .id(id)
            .h_8()
            .px_2()
            .gap_2()
            .items_center()
            .rounded(theme.radius)
            .text_sm()
            .cursor_pointer()
            .when(active, |item| {
                item.bg(theme.sidebar_accent)
                    .font_weight(FontWeight::MEDIUM)
            })
            .when(!active, |item| {
                item.hover(|style| style.bg(theme.sidebar_accent.opacity(0.6)))
            })
            .child(Icon::new(icon).size_4().text_color(theme.muted_foreground))
            .child(div().flex_1().child(label))
            .when_some(badge, |item, badge| {
                item.child(
                    div()
                        .px_1p5()
                        .rounded_full()
                        .bg(theme.primary.opacity(0.14))
                        .text_xs()
                        .text_color(theme.primary)
                        .child(badge),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| this.select(target, cx)))
    }

    fn playlist_item(&self, pl: &Playlist, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let id = pl.id;
        let active = self.selection == Selection::Playlist(id);
        let count = pl.track_count;
        h_flex()
            .id(("playlist", id as u64))
            .h_8()
            .px_2()
            .gap_2()
            .items_center()
            .rounded(theme.radius)
            .text_sm()
            .cursor_pointer()
            .when(active, |item| {
                item.bg(theme.sidebar_accent)
                    .font_weight(FontWeight::MEDIUM)
            })
            .when(!active, |item| {
                item.hover(|style| style.bg(theme.sidebar_accent.opacity(0.6)))
            })
            .child(
                Icon::new(IconName::Music)
                    .size_4()
                    .text_color(theme.muted_foreground),
            )
            .child(div().flex_1().truncate().child(pl.name.clone()))
            .when(count > 0, |item| {
                item.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(count.to_string()),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| this.select(Selection::Playlist(id), cx)))
    }

    fn feed_item(&self, feed: &Feed, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let id = feed.id;
        let active = self.selection == Selection::Feed(id);
        h_flex()
            .id(("feed", id as u64))
            .h_10()
            .px_2()
            .gap_2p5()
            .items_center()
            .rounded(theme.radius)
            .text_sm()
            .cursor_pointer()
            .when(active, |item| {
                item.bg(theme.sidebar_accent)
                    .font_weight(FontWeight::MEDIUM)
            })
            .when(!active, |item| {
                item.hover(|style| style.bg(theme.sidebar_accent.opacity(0.6)))
            })
            .child(cover(
                feed.small_image_path()
                    .or(feed.image_path.clone())
                    .as_deref(),
                &feed.title,
                26.0,
                cx,
            ))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(feed.title.clone()),
            )
            .when(feed.last_error.is_some(), |item| {
                item.child(
                    Icon::new(IconName::CircleAlert)
                        .size_3p5()
                        .text_color(theme.warning),
                )
            })
            .when(feed.new_count > 0, |item| {
                item.child(
                    div()
                        .px_1p5()
                        .rounded_full()
                        .bg(theme.primary.opacity(0.14))
                        .text_xs()
                        .text_color(theme.primary)
                        .child(feed.new_count.to_string()),
                )
            })
            .on_click(cx.listener(move |this, _, _, cx| this.select(Selection::Feed(id), cx)))
    }

    /// The phone: its status and, when there is something to send, the
    /// button that sends it.
    fn render_device_card(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let connected = self.phone_connected();
        let waiting = self.waiting_for_phone;
        let transfer = self.transfer.clone();

        let status_colour = match self.device {
            DeviceStatus::Connected(_) => theme.link,
            DeviceStatus::Unauthorized => theme.warning,
            _ => theme.muted_foreground,
        };

        v_flex()
            .m_2()
            .p_3()
            .gap_2p5()
            .rounded(theme.radius_lg)
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .child(
                h_flex()
                    .gap_2p5()
                    .items_center()
                    .child(
                        Icon::new(IconName::Smartphone)
                            .size_5()
                            .text_color(status_colour),
                    )
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(format::device_name(&self.device)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .truncate()
                                    .child(
                                        if matches!(self.device, DeviceStatus::Disconnected)
                                            && self.settings.wifi
                                            && self.engine.wifi_address().is_none()
                                        {
                                            // Wi-Fi is switched on but was never
                                            // set up, so waiting will not help.
                                            i18n::t("Plug in once to set up Wi-Fi", "Einmal anstecken, um WLAN einzurichten").to_string()
                                        } else {
                                            format::device_line(&self.device)
                                        },
                                    ),
                            ),
                    ),
            )
            .when(transfer.active, |card| {
                let value = format::percent(transfer.done_bytes, Some(transfer.total_bytes));
                card.child(
                    v_flex()
                        .gap_1p5()
                        .child(Progress::new("transfer").small().map(|bar| match value {
                            Some(value) => bar.value(value),
                            None => bar.loading(true),
                        }))
                        .child(
                            h_flex()
                                .justify_between()
                                .items_center()
                                .child(div().text_xs().text_color(theme.muted_foreground).child(
                                    if i18n::is_de() {
                                        format!(
                                            "Sende {} von {}  ·  {}",
                                            transfer.index.max(1),
                                            transfer.count,
                                            format_bytes(transfer.total_bytes)
                                        )
                                    } else {
                                        format!(
                                            "Sending {} of {}  ·  {}",
                                            transfer.index.max(1),
                                            transfer.count,
                                            format_bytes(transfer.total_bytes)
                                        )
                                    },
                                ))
                                .child(
                                    Button::new("stop-transfer")
                                        .ghost()
                                        .xsmall()
                                        .label(i18n::t("Stop", "Stopp"))
                                        .on_click(cx.listener(|this, _, _, _| {
                                            this.engine.cancel_transfer()
                                        })),
                                ),
                        ),
                )
            })
            // With automatic sending this only shows for a moment, or when a
            // transfer was stopped; without it, it is how things get sent.
            .when(!transfer.active && connected && waiting > 0, |card| {
                card.child(
                    Button::new("send-all")
                        .primary()
                        .small()
                        .w_full()
                        .icon(Icon::new(IconName::Send))
                        .label(if i18n::is_de() {
                            format!("{waiting} jetzt senden")
                        } else {
                            format!("Send {waiting} now")
                        })
                        .tooltip(i18n::t(
                            "Send everything that is waiting (Ctrl+Enter)",
                            "Alles Wartende senden (Ctrl+Enter)",
                        ))
                        .on_click(cx.listener(|this, _, _, _| this.engine.send_to_device(None))),
                )
            })
            .when(!transfer.active && !connected && waiting > 0, |card| {
                card.child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(if i18n::is_de() {
                            if waiting == 1 {
                                format!(
                                    "1 wartet. Es wird gesendet, sobald das Telefon verbunden ist."
                                )
                            } else {
                                format!(
                                    "{waiting} warten. Sie werden gesendet, sobald das Telefon verbunden ist."
                                )
                            }
                        } else {
                            format!(
                                "{waiting} waiting. {} sent when the phone is connected.",
                                if waiting == 1 { "It is" } else { "They are" }
                            )
                        }),
                )
            })
            .when(matches!(self.device, DeviceStatus::NoAdb), |card| {
                card.child(
                    Button::new("install-adb")
                        .small()
                        .w_full()
                        .label(i18n::t("Set up phone link", "Telefonverbindung einrichten"))
                        .tooltip(i18n::t(
                            "Downloads Android's adb tool (about 7 MB)",
                            "Lädt Androids adb-Werkzeug herunter (etwa 7 MB)",
                        ))
                        .on_click(cx.listener(|this, _, _, _| this.engine.install_adb())),
                )
            })
    }
}
