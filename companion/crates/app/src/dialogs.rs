//! Small shared dialogs.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use ferry_core::{Engine, EpisodeId, PlaylistId};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputState};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::*;

use crate::i18n;

/// Ask before doing something that removes data.
pub fn confirm(
    window: &mut Window,
    cx: &mut App,
    title: &'static str,
    subject: impl Into<SharedString>,
    note: impl Into<SharedString>,
    action: &'static str,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
) {
    let subject: SharedString = subject.into();
    let note: SharedString = note.into();
    let on_confirm = Rc::new(on_confirm);
    // The builder can run more than once, so it only clones what it needs.
    window.open_dialog(cx, move |dialog, _, cx| {
        let on_confirm = on_confirm.clone();
        dialog.title(title).w(px(440.)).child(
            v_flex()
                .gap_5()
                .child(
                    v_flex()
                        .gap_1p5()
                        .child(div().text_sm().child(subject.clone()))
                        .child(
                            div()
                                .text_sm()
                                .text_color(cx.theme().muted_foreground)
                                .child(note.clone()),
                        ),
                )
                .child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("confirm-cancel")
                                .label(i18n::t("Cancel", "Abbrechen"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("confirm-ok").danger().label(action).on_click(
                            move |_, window, cx| {
                                on_confirm(window, cx);
                                window.close_dialog(cx);
                            },
                        )),
                ),
        )
    });
}

/// Ask the user for a short name (creating or renaming a playlist).
pub fn prompt_text(
    window: &mut Window,
    cx: &mut App,
    title: &'static str,
    placeholder: &'static str,
    initial: &str,
    action: &'static str,
    on_submit: impl Fn(String, &mut Window, &mut App) + 'static,
) {
    let input = cx.new(|cx| {
        let mut state = InputState::new(window, cx).placeholder(placeholder);
        if !initial.is_empty() {
            state.set_value(initial.to_string(), window, cx);
            state.select_all(window, cx);
        }
        state
    });
    let on_submit = Rc::new(on_submit);
    let first_frame = Rc::new(Cell::new(true));
    window.open_dialog(cx, move |dialog, window, cx| {
        if first_frame.replace(false) {
            input.focus_handle(cx).focus(window, cx);
        }
        let input_for_ok = input.clone();
        let submit_for_ok = on_submit.clone();
        let input_for_btn = input.clone();
        let submit_for_btn = on_submit.clone();
        dialog
            .title(title)
            .w(px(420.))
            .on_ok(move |_, window, cx| {
                let value = input_for_ok.read(cx).value().trim().to_string();
                if value.is_empty() {
                    return false;
                }
                submit_for_ok(value, window, cx);
                true
            })
            .child(
                v_flex().gap_4().child(Input::new(&input)).child(
                    h_flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            Button::new("prompt-cancel")
                                .label(i18n::t("Cancel", "Abbrechen"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("prompt-ok").primary().label(action).on_click(
                            move |_, window, cx| {
                                let value = input_for_btn.read(cx).value().trim().to_string();
                                if !value.is_empty() {
                                    submit_for_btn(value, window, cx);
                                    window.close_dialog(cx);
                                }
                            },
                        )),
                ),
            )
    });
}

/// Toggle which playlists contain `episode_id`, or create a new playlist.
pub fn pick_playlists(
    window: &mut Window,
    cx: &mut App,
    engine: Engine,
    episode_id: EpisodeId,
    episode_title: String,
) {
    let title: SharedString = episode_title.into();
    let new_input = cx.new(|cx| {
        InputState::new(window, cx)
            .placeholder(i18n::t("New playlist name", "Name der neuen Playlist"))
    });
    window.open_dialog(cx, move |dialog, _, cx| {
        let playlists = engine.playlists();
        let member_of: HashSet<PlaylistId> = engine
            .playlists_for_episode(episode_id)
            .into_iter()
            .collect();
        let theme = cx.theme();
        let (radius, border, muted, primary, hover) = (
            theme.radius,
            theme.border,
            theme.muted_foreground,
            theme.primary,
            theme.list_hover,
        );
        let mut rows = v_flex().gap_1();
        for pl in playlists {
            let pid = pl.id;
            let checked = member_of.contains(&pid);
            let eng = engine.clone();
            rows = rows.child(
                h_flex()
                    .id(("pick-pl", pid as u64))
                    .h_9()
                    .px_2p5()
                    .gap_2p5()
                    .items_center()
                    .rounded(radius)
                    .border_1()
                    .border_color(if checked { primary } else { border })
                    .cursor_pointer()
                    .hover(move |s| s.bg(hover))
                    .child(
                        Icon::new(if checked {
                            IconName::Check
                        } else {
                            IconName::Plus
                        })
                        .size_4()
                        .text_color(if checked { primary } else { muted }),
                    )
                    .child(div().flex_1().truncate().text_sm().child(pl.name))
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(format!("{}", pl.track_count)),
                    )
                    .on_click(move |_, _, _| {
                        if checked {
                            eng.remove_from_playlist(pid, episode_id);
                        } else {
                            eng.add_to_playlist(pid, episode_id);
                        }
                    }),
            );
        }
        let eng_create = engine.clone();
        let input_create = new_input.clone();
        dialog
            .title(i18n::t("Add to playlist", "Zur Playlist hinzufügen"))
            .w(px(420.))
            .on_ok(|_, _, _| false)
            .child(
                v_flex()
                    .gap_4()
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .truncate()
                            .child(title.clone()),
                    )
                    .child(
                        div()
                            .id("pick-pl-list")
                            .max_h(px(240.))
                            .overflow_y_scrollbar()
                            .child(rows),
                    )
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(div().flex_1().child(Input::new(&new_input)))
                            .child(
                                Button::new("pick-pl-create")
                                    .small()
                                    .label(i18n::t("Create & add", "Erstellen & hinzufügen"))
                                    .on_click(move |_, window, cx| {
                                        let name = input_create.read(cx).value().trim().to_string();
                                        if !name.is_empty()
                                            && let Some(pid) = eng_create.create_playlist(name)
                                        {
                                            eng_create.add_to_playlist(pid, episode_id);
                                            input_create.update(cx, |s, cx| {
                                                s.set_value(String::new(), window, cx);
                                            });
                                        }
                                    }),
                            ),
                    )
                    .child(
                        h_flex().justify_end().child(
                            Button::new("pick-pl-done")
                                .primary()
                                .label(i18n::t("Done", "Fertig"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        ),
                    ),
            )
    });
}

/// Set up the Navidrome/Subsonic server used for search and downloads.
pub fn navidrome_server(window: &mut Window, cx: &mut App, engine: Engine) {
    let settings = engine.settings();
    let make_input = |cx: &mut App,
                      window: &mut Window,
                      placeholder: &'static str,
                      value: &str,
                      masked: bool| {
        let value = value.to_string();
        cx.new(|cx| {
            let state = InputState::new(window, cx)
                .placeholder(placeholder)
                .masked(masked);
            if !value.is_empty() {
                state.default_value(value)
            } else {
                state
            }
        })
    };
    let server = make_input(
        cx,
        window,
        "https://music.example.org",
        &settings.navidrome_url,
        false,
    );
    let user = make_input(
        cx,
        window,
        i18n::t("Username", "Benutzername"),
        &settings.navidrome_user,
        false,
    );
    let password = make_input(
        cx,
        window,
        i18n::t("Password", "Passwort"),
        &settings.navidrome_password,
        true,
    );
    let first_frame = Rc::new(Cell::new(true));
    window.open_dialog(cx, move |dialog, window, cx| {
        if first_frame.replace(false) {
            server.focus_handle(cx).focus(window, cx);
        }
        let engine = engine.clone();
        let server_for_ok = server.clone();
        let user_for_ok = user.clone();
        let password_for_ok = password.clone();
        let save = move |engine: &Engine, window: &mut Window, cx: &mut App| {
            let mut settings = engine.settings();
            settings.navidrome_url = server_for_ok.read(cx).value().trim().to_string();
            settings.navidrome_user = user_for_ok.read(cx).value().trim().to_string();
            settings.navidrome_password = password_for_ok.read(cx).value().to_string();
            engine.update_settings(settings);
            window.close_dialog(cx);
        };
        let save_for_ok = save.clone();
        let engine_for_ok = engine.clone();
        let save_for_btn = save;
        let engine_for_btn = engine.clone();
        let theme = cx.theme();
        dialog
            .title(i18n::t("Navidrome server", "Navidrome-Server"))
            .w(px(460.))
            .on_ok(move |_, window, cx| {
                save_for_ok(&engine_for_ok, window, cx);
                false
            })
            .child(
                v_flex()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(i18n::t(
                                "Connect to Navidrome or another Subsonic server. Songs, \
                                     albums and playlists from it join the results in Add, and \
                                     download straight from the server.",
                                "Mit Navidrome oder einem anderen Subsonic-Server verbinden. \
                                     Titel, Alben und Playlists davon erscheinen in den \
                                     Ergebnissen von Hinzufügen und werden direkt vom Server \
                                     geladen.",
                            )),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(i18n::t("Server address", "Serveradresse")),
                            )
                            .child(Input::new(&server).cleanable(true)),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(i18n::t("Username", "Benutzername")),
                            )
                            .child(Input::new(&user).cleanable(true)),
                    )
                    .child(
                        v_flex()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.muted_foreground)
                                    .child(i18n::t("Password", "Passwort")),
                            )
                            .child(Input::new(&password).mask_toggle()),
                    )
                    .child(
                        h_flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                Button::new("navidrome-cancel")
                                    .label(i18n::t("Cancel", "Abbrechen"))
                                    .on_click(|_, window, cx| window.close_dialog(cx)),
                            )
                            .child(
                                Button::new("navidrome-save")
                                    .primary()
                                    .label(i18n::t("Save", "Speichern"))
                                    .on_click(move |_, window, cx| {
                                        save_for_btn(&engine_for_btn, window, cx);
                                    }),
                            ),
                    ),
            )
    });
}
