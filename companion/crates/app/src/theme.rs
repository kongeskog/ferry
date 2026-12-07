//! Ferry's Vercel Geist-inspired light and dark themes, fonts, and brand mark.

use ferry_core::ThemeChoice;
use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode, ThemeRegistry};
use gpui_kit::*;

const THEMES: &str = include_str!("../assets/ferry-theme.json");

/// Geist Sans and Geist Mono (SIL Open Font License, see assets/fonts/Geist-OFL.txt).
pub const FONT_FAMILY: &str = "Geist";
pub const MONO_FONT_FAMILY: &str = "Geist Mono";

const FONTS: [&[u8]; 5] = [
    include_bytes!("../assets/fonts/Geist-Regular.ttf"),
    include_bytes!("../assets/fonts/Geist-Medium.ttf"),
    include_bytes!("../assets/fonts/Geist-SemiBold.ttf"),
    include_bytes!("../assets/fonts/GeistMono-Regular.ttf"),
    include_bytes!("../assets/fonts/GeistMono-Medium.ttf"),
];

/// Register Ferry's fonts and themes, and switch to the theme the user chose.
pub fn install(cx: &mut App, choice: ThemeChoice) {
    let fonts = FONTS
        .iter()
        .map(|font| std::borrow::Cow::Borrowed(*font))
        .collect();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        log::warn!("bundled fonts: {err:#}");
    }
    let registry = ThemeRegistry::global_mut(cx);
    if let Err(err) = registry.load_themes_from_str(THEMES) {
        log::error!("bundled theme: {err:#}");
        return;
    }
    let light = registry.themes().get("Ferry Light").cloned();
    let dark = registry.themes().get("Ferry Dark").cloned();
    Theme::update(cx, |theme| {
        theme.font_family = FONT_FAMILY.into();
        theme.mono_font_family = MONO_FONT_FAMILY.into();
        // Out of the way of the buttons at the top of each screen.
        theme.notification.placement = gpui_kit::Anchor::BottomRight;
        if let Some(light) = light {
            theme.light_theme = light;
        }
        if let Some(dark) = dark {
            theme.dark_theme = dark;
        }
    });
    apply(cx, choice, None);
}

pub fn apply(cx: &mut App, choice: ThemeChoice, window: Option<&mut Window>) {
    match choice {
        ThemeChoice::System => Theme::sync_system_appearance(window, cx),
        ThemeChoice::Light => Theme::change(ThemeMode::Light, None, cx),
        ThemeChoice::Dark => Theme::change(ThemeMode::Dark, None, cx),
    }
}

/// Geist Mono uppercase section eyebrow (`11px`, medium weight, muted ink).
pub fn mono_eyebrow(label: impl AsRef<str>, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .font_family(MONO_FONT_FAMILY)
        .text_size(px(11.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.muted_foreground)
        .child(label.as_ref().to_uppercase())
}
