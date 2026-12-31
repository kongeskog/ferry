//! The settings page.

use ferry_core::naming::format_bytes;
use ferry_core::{AudioQuality, ThemeChoice, ToolsActivity};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{ActiveTheme as _, Disableable as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::app::Ferry;
use crate::format;
use crate::i18n;

impl Ferry {
    pub(crate) fn render_settings(
        &mut self,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        // A dialog can change settings without going through Ferry.
        self.settings = self.engine.settings();
        let theme = cx.theme();
        let settings = self.settings.clone();
        let phone = format::device_name(&self.device);
        let wifi_help = match (settings.wifi, self.engine.wifi_address()) {
            (false, _) => i18n::t(
                "Reach the phone without the cable while both are on the same Wi-Fi \
                 network. Plug it in once to set this up, and once more whenever the \
                 phone has been restarted.",
                "Erreiche das Telefon ohne Kabel, solange beide im selben WLAN sind. \
                 Einmal anstecken, um das einzurichten, und noch einmal, wenn das \
                 Telefon neu gestartet wurde.",
            ),
            (true, None) => i18n::t(
                "Not set up yet: plug the phone in once, with its Wi-Fi switched on.",
                "Noch nicht eingerichtet: Stecke das Telefon einmal mit eingeschaltetem \
                 WLAN an.",
            ),
            (true, Some(_)) => i18n::t(
                "Set up. Ferry finds the phone by itself while both are on the same \
                 Wi-Fi network. Plug it in once more whenever the phone has been restarted.",
                "Eingerichtet. Ferry findet das Telefon von selbst, solange beide im \
                 selben WLAN sind. Einmal erneut anstecken, wenn das Telefon neu \
                 gestartet wurde.",
            ),
        };

        let library = h_flex()
            .gap_2()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(settings.library_dir.display().to_string()),
            )
            .child(
                Button::new("change-library")
                    .small()
                    .label(i18n::t("Change…", "Ändern…"))
                    .on_click(
                        cx.listener(|this, _, window, cx| this.choose_library_folder(window, cx)),
                    ),
            )
            .child(
                Button::new("open-library")
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::FolderOpen))
                    .tooltip(i18n::t("Open the folder", "Ordner öffnen"))
                    .on_click(cx.listener(|this, _, _, cx| this.open_library_folder(cx))),
            );

        let quality = segmented(cx).children(
            [
                AudioQuality::High,
                AudioQuality::Standard,
                AudioQuality::Compact,
            ]
            .map(|quality| {
                let name = match quality {
                    AudioQuality::High => i18n::t("High", "Hoch"),
                    AudioQuality::Standard => i18n::t("Standard", "Standard"),
                    AudioQuality::Compact => i18n::t("Compact", "Kompakt"),
                };
                let tip = match quality {
                    AudioQuality::High => {
                        i18n::t("High (about 245 kbps)", "Hoch (etwa 245 kbit/s)")
                    }
                    AudioQuality::Standard => {
                        i18n::t("Standard (about 175 kbps)", "Standard (etwa 175 kbit/s)")
                    }
                    AudioQuality::Compact => {
                        i18n::t("Compact (about 115 kbps)", "Kompakt (etwa 115 kbit/s)")
                    }
                };
                segment(name, settings.quality == quality)
                    .tooltip(tip)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.update_settings(window, cx, |s| s.quality = quality)
                    }))
            }),
        );

        let appearance = segmented(cx).children(
            [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark].map(|choice| {
                let name = match choice {
                    ThemeChoice::System => i18n::t("System", "System"),
                    ThemeChoice::Light => i18n::t("Light", "Hell"),
                    ThemeChoice::Dark => i18n::t("Dark", "Dunkel"),
                };
                segment(name, settings.theme == choice).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.update_settings(window, cx, |s| s.theme = choice)
                    },
                ))
            }),
        );

        // One switch: what it is called, what it does, and which setting it flips.
        let toggle = |id: &'static str,
                      on: bool,
                      change: fn(&mut ferry_core::Settings, bool)|
         -> AnyElement {
            Switch::new(id)
                .checked(on)
                .on_click(cx.listener(move |this, on: &bool, window, cx| {
                    let on = *on;
                    this.update_settings(window, cx, |s| change(s, on))
                }))
                .into_any_element()
        };

        v_flex()
            .id("settings")
            .size_full()
            .overflow_y_scrollbar()
            .child(
            v_flex()
                .px_8()
                .pt_7()
                .pb_10()
                .gap_8()
                .max_w(px(760.))
                .child(
                    div()
                        .text_2xl()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(i18n::t("Settings", "Einstellungen")),
                )
                .child(
                    section(
                        if i18n::is_de() {
                            format!("Auf dem {phone}")
                        } else {
                            format!("On the {phone}")
                        },
                        cx,
                    )
                    .child(row(
                        i18n::t("Send straight away", "Sofort senden"),
                        i18n::t(
                            "Whatever you pick is sent as soon as it has downloaded, or \
                                     as soon as the phone is connected. Turn off to send by hand.",
                            "Was du auswählst, wird gesendet, sobald es heruntergeladen \
                                     ist oder das Telefon verbunden ist. Ausschalten, um von \
                                     Hand zu senden.",
                        ),
                        toggle("auto-send", settings.auto_send, |s, on| s.auto_send = on),
                        false,
                        cx,
                    ))
                    .child(row(
                        i18n::t("Connect over Wi-Fi", "Über WLAN verbinden"),
                        wifi_help,
                        toggle("wifi", settings.wifi, |s, on| s.wifi = on),
                        false,
                        cx,
                    ))
                    .child(row(
                        i18n::t(
                            "Sort into Music and Podcasts",
                            "Nach Musik und Podcasts sortieren",
                        ),
                        i18n::t(
                            "Shows and channels go to the phone's Podcasts folder, songs \
                                     and playlists to Music. Turn off to put everything in Music. \
                                     What is already on the phone is moved the next time it is \
                                     connected.",
                            "Sendungen und Kanäle kommen in den Podcasts-Ordner des \
                                     Telefons, Titel und Playlists in Musik. Ausschalten, um \
                                     alles in Musik abzulegen. Was bereits auf dem Telefon ist, \
                                     wird beim nächsten Verbinden verschoben.",
                        ),
                        toggle("device-categories", settings.device_categories, |s, on| {
                            s.device_categories = on
                        }),
                        false,
                        cx,
                    ))
                    .child(row(
                        i18n::t("A folder for each show", "Ein Ordner pro Sendung"),
                        i18n::t(
                            "Each show, channel or playlist gets a folder of its own. Turn \
                                     off to leave the files loose.",
                            "Jede Sendung, jeder Kanal und jede Playlist bekommt einen \
                                     eigenen Ordner. Ausschalten, um die Dateien lose abzulegen.",
                        ),
                        toggle("device-subfolders", settings.device_subfolders, |s, on| {
                            s.device_subfolders = on
                        }),
                        false,
                        cx,
                    ))
                    .child(row(
                        i18n::t("Date in front of episode titles", "Datum vor Folgentiteln"),
                        i18n::t(
                            "Titles become “2026-11-14 Episode name”, which keeps a show in \
                                     order in the phone's player. Changing this also renames what \
                                     is already on the phone, the next time it is connected.",
                            "Titel werden zu „2026-11-14 Folgenname“, damit eine Sendung \
                                     im Player des Telefons in der richtigen Reihenfolge bleibt. \
                                     Diese Änderung benennt auch das um, was bereits auf dem \
                                     Telefon ist, beim nächsten Verbinden.",
                        ),
                        toggle("date-prefix", settings.date_prefix_titles, |s, on| {
                            s.date_prefix_titles = on
                        }),
                        false,
                        cx,
                    )),
                )
                .child(section("YouTube", cx).child(row(
                    i18n::t("Leave out Shorts", "Shorts weglassen"),
                    i18n::t(
                        "Channels list their full-length videos and live streams only.",
                        "Kanäle listen dann nur noch ihre langen Videos und Livestreams auf.",
                    ),
                    toggle("skip-shorts", settings.skip_shorts, |s, on| {
                        s.skip_shorts = on
                    }),
                    false,
                    cx,
                )))
                .child(
                    section(i18n::t("On this computer", "Auf diesem Computer"), cx)
                        .child(row(
                            i18n::t("Keep a copy here too", "Auch hier eine Kopie behalten"),
                            i18n::t(
                                "Normally audio only passes through this computer on its way \
                                     to the phone. Turn on to keep every file in a folder as well.",
                                "Normalerweise wandert Audio nur über diesen Computer zum \
                                     Telefon. Einschalten, um jede Datei zusätzlich in einem \
                                     Ordner zu behalten.",
                            ),
                            toggle("keep-copy", settings.keep_local_copy, |s, on| {
                                s.keep_local_copy = on
                            }),
                            false,
                            cx,
                        ))
                        .when(settings.keep_local_copy, |section| {
                            section.child(row(
                                i18n::t("Folder for copies", "Ordner für Kopien"),
                                i18n::t(
                                    "A new folder is used for new downloads; files already \
                                         downloaded stay where they are.",
                                    "Für neue Downloads wird ein neuer Ordner verwendet; \
                                         bereits heruntergeladene Dateien bleiben, wo sie sind.",
                                ),
                                library.into_any_element(),
                                true,
                                cx,
                            ))
                        })
                        .child(row(
                            i18n::t("Audio quality", "Audioqualität"),
                            i18n::t(
                                "Used when audio has to be converted to MP3 (videos and songs). \
                                     Podcasts that are already MP3 are kept exactly as published.",
                                "Wird verwendet, wenn Audio in MP3 umgewandelt werden muss \
                                     (Videos und Titel). Podcasts, die bereits MP3 sind, bleiben \
                                     genau so, wie sie veröffentlicht wurden.",
                            ),
                            quality.into_any_element(),
                            false,
                            cx,
                        )),
                )
                .child(section("Navidrome", cx).child(row(
                    i18n::t("Music server", "Musikserver"),
                    i18n::t(
                        "Syncs the Navidrome/Subsonic library into its own subscription; albums \
                             and playlists also join the results in Add. Downloads come straight \
                             from the server.",
                        "Synchronisiert die Navidrome/Subsonic-Bibliothek in ein eigenes Abo; \
                             Alben und Playlists erscheinen auch in den Ergebnissen von \
                             Hinzufügen. Downloads kommen direkt vom Server.",
                    ),
                    {
                        let configured = !settings.navidrome_url.trim().is_empty();
                        let label = if configured {
                            format!(
                                "{} · {}",
                                settings.navidrome_url.trim(),
                                settings.navidrome_user.trim()
                            )
                        } else {
                            i18n::t("Not set up", "Nicht eingerichtet").to_string()
                        };
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .max_w(px(260.))
                                    .truncate()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(label),
                            )
                            .children(configured.then(|| {
                                Button::new("navidrome-sync")
                                    .small()
                                    .label(i18n::t("Sync now", "Jetzt synchronisieren"))
                                    .on_click(
                                        cx.listener(|this, _, _, _| this.engine.sync_navidrome()),
                                    )
                            }))
                            .child(
                                Button::new("navidrome-setup")
                                    .small()
                                    .label(if configured {
                                        i18n::t("Change…", "Ändern…")
                                    } else {
                                        i18n::t("Set up…", "Einrichten…")
                                    })
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        crate::dialogs::navidrome_server(
                                            window,
                                            cx,
                                            this.engine.clone(),
                                        )
                                    })),
                            )
                            .into_any_element()
                    },
                    false,
                    cx,
                )))
                .child(section(i18n::t("Appearance", "Darstellung"), cx).child(row(
                    i18n::t("Theme", "Design"),
                    i18n::t(
                        "Light, dark, or whatever Windows is using.",
                        "Hell, dunkel oder wie es das System verwendet.",
                    ),
                    appearance.into_any_element(),
                    false,
                    cx,
                )))
                .child(self.tools_section(cx)),
        )
    }

    fn tools_section(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let tools = self.tools.clone();
        let working = !matches!(self.tools_activity, ToolsActivity::Idle);

        let line = |name: &'static str, purpose: &'static str, state: Option<String>| {
            let ok = state.is_some();
            h_flex()
                .gap_3()
                .items_center()
                .py_1p5()
                .child(
                    Icon::new(if ok { IconName::Check } else { IconName::Minus })
                        .size_4()
                        .text_color(if ok {
                            theme.primary
                        } else {
                            theme.muted_foreground
                        }),
                )
                .child(div().w(px(84.)).text_sm().child(name))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(purpose),
                )
                .child(div().text_xs().text_color(theme.muted_foreground).child(
                    state.unwrap_or_else(|| {
                        i18n::t("Not installed", "Nicht installiert").to_string()
                    }),
                ))
        };

        let activity = match &self.tools_activity {
            ToolsActivity::Idle => None,
            ToolsActivity::Working { label, done, total } => {
                let value = format::percent(*done, *total);
                let label = i18n::tools_label(label);
                let detail = match total {
                    Some(total) => {
                        if i18n::is_de() {
                            format!(
                                "{label}  ·  {} von {}",
                                format_bytes(*done),
                                format_bytes(*total)
                            )
                        } else {
                            format!(
                                "{label}  ·  {} of {}",
                                format_bytes(*done),
                                format_bytes(*total)
                            )
                        }
                    }
                    None => label,
                };
                Some(
                    v_flex()
                        .gap_1p5()
                        .pt_2()
                        .child(
                            Progress::new("tools-progress")
                                .small()
                                .map(|bar| match value {
                                    Some(value) => bar.value(value),
                                    None => bar.loading(true),
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(detail),
                        ),
                )
            }
        };

        section(i18n::t("Helper tools", "Hilfswerkzeuge"), cx).child(
            v_flex()
                .py_3()
                .gap_0p5()
                .child(
                    div()
                        .pb_2()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(i18n::t(
                            "Ferry uses these free tools behind the scenes. Podcasts need \
                                 none of them; video sites need the first three.",
                            "Ferry verwendet diese freien Werkzeuge im Hintergrund. \
                                 Podcasts brauchen keines davon; Videoseiten brauchen die \
                                 ersten drei.",
                        )),
                )
                .child(line(
                    "yt-dlp",
                    i18n::t(
                        "Reads video sites such as YouTube",
                        "Liest Videoseiten wie YouTube",
                    ),
                    tools.ytdlp.clone(),
                ))
                .child(line(
                    "ffmpeg",
                    i18n::t("Converts audio to MP3", "Wandelt Audio in MP3 um"),
                    tools
                        .ffmpeg
                        .then(|| i18n::t("Installed", "Installiert").to_string()),
                ))
                .child(line(
                    "JavaScript",
                    i18n::t(
                        "Needed by yt-dlp for YouTube",
                        "Wird von yt-dlp für YouTube benötigt",
                    ),
                    tools.js_runtime.clone(),
                ))
                .child(line(
                    "adb",
                    i18n::t(
                        "Copies files to the phone",
                        "Kopiert Dateien auf das Telefon",
                    ),
                    tools
                        .adb
                        .then(|| i18n::t("Installed", "Installiert").to_string()),
                ))
                .children(activity)
                .child(
                    h_flex()
                        .gap_2()
                        .pt_3()
                        .when(!tools.media_ready(), |buttons| {
                            buttons.child(
                                Button::new("setup-tools")
                                    .small()
                                    .primary()
                                    .label(i18n::t(
                                        "Install what's missing",
                                        "Fehlendes installieren",
                                    ))
                                    .disabled(working)
                                    .on_click(
                                        cx.listener(|this, _, _, _| this.engine.setup_tools()),
                                    ),
                            )
                        })
                        .when(tools.ytdlp.is_some(), |buttons| {
                            buttons.child(
                                Button::new("update-ytdlp")
                                    .small()
                                    .label(i18n::t("Update yt-dlp", "yt-dlp aktualisieren"))
                                    .tooltip(i18n::t(
                                        "Do this if video downloads start failing",
                                        "Verwenden, wenn Videodownloads nicht mehr funktionieren",
                                    ))
                                    .disabled(working)
                                    .on_click(
                                        cx.listener(|this, _, _, _| this.engine.update_ytdlp()),
                                    ),
                            )
                        }),
                ),
        )
    }
}

/// The track that holds a row of either/or choices.
fn segmented(cx: &App) -> Div {
    let theme = cx.theme();
    h_flex()
        .p_0p5()
        .gap_0p5()
        .rounded(theme.radius)
        .bg(theme.muted)
        .border_1()
        .border_color(theme.border)
}

/// One choice in a [`segmented`] control: filled when chosen.
fn segment(name: &'static str, chosen: bool) -> Button {
    let button = Button::new(name).small().label(name);
    if chosen { button } else { button.ghost() }
}

/// A titled group of settings.
fn section(title: impl Into<SharedString>, cx: &App) -> Div {
    let theme = cx.theme();
    let title = title.into();
    v_flex().child(
        div()
            .pb_1p5()
            .border_b_1()
            .border_color(theme.border)
            .child(crate::theme::mono_eyebrow(title, cx)),
    )
}

/// One setting: what it is on the left, its control on the right (or
/// underneath, for wide controls).
fn row(
    title: &'static str,
    description: &'static str,
    control: AnyElement,
    stacked: bool,
    cx: &App,
) -> impl IntoElement {
    let theme = cx.theme();
    let text = v_flex()
        .flex_1()
        .min_w_0()
        .gap_0p5()
        .child(div().text_sm().child(title))
        .child(
            div()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(description),
        );
    let base = div()
        .py_3()
        .border_b_1()
        .border_color(theme.border.opacity(0.6));
    if stacked {
        base.flex().flex_col().gap_2().child(text).child(control)
    } else {
        base.flex()
            .items_center()
            .gap_6()
            .child(text)
            .child(div().flex_none().child(control))
    }
}
