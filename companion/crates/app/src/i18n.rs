//! Interface language: English by default, German when the system asks for it.

use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    De,
}

pub fn lang() -> Lang {
    static LANG: OnceLock<Lang> = OnceLock::new();
    *LANG.get_or_init(detect)
}

fn detect() -> Lang {
    if let Some(value) = std::env::var_os("FERRY_LANG") {
        let value = value.to_string_lossy().to_ascii_lowercase();
        if value.starts_with("de") {
            return Lang::De;
        }
        if value.starts_with("en") {
            return Lang::En;
        }
    }
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Some(value) = std::env::var_os(key) {
            let value = value.to_string_lossy();
            if !value.is_empty() {
                return if is_german(&value) {
                    Lang::De
                } else {
                    Lang::En
                };
            }
        }
    }
    #[cfg(target_os = "macos")]
    if let Some(tag) = apple_language() {
        return if is_german(&tag) { Lang::De } else { Lang::En };
    }
    Lang::En
}

fn is_german(tag: &str) -> bool {
    tag.trim().to_ascii_lowercase().starts_with("de")
}

/// macOS apps started from Finder often have no LANG; ask the system instead.
#[cfg(target_os = "macos")]
fn apple_language() -> Option<String> {
    let output = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output()
        .ok()?;
    let text = String::from_utf8_lossy(&output.stdout);
    if let Some(start) = text.find('"') {
        let rest = &text[start + 1..];
        return rest.find('"').map(|end| rest[..end].to_string());
    }
    text.split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ','))
        .find(|part| !part.is_empty())
        .map(str::to_string)
}

pub fn is_de() -> bool {
    lang() == Lang::De
}

/// Pick the English or German text.
pub fn t(en: &'static str, de: &'static str) -> &'static str {
    if is_de() { de } else { en }
}

/// Translate a helper-tool progress label from the engine.
pub fn tools_label(label: &str) -> String {
    if !is_de() {
        return label.to_string();
    }
    match label {
        "Unpacking ffmpeg" => "ffmpeg wird entpackt".to_string(),
        "Unpacking Deno" => "Deno wird entpackt".to_string(),
        "Updating yt-dlp" => "yt-dlp wird aktualisiert".to_string(),
        other => match other.strip_prefix("Downloading ") {
            Some(name) => format!("{name} wird heruntergeladen"),
            None => other.to_string(),
        },
    }
}

/// Translate the fixed notices the engine sends, leaving free-form errors.
pub fn notice(message: String) -> String {
    if !is_de() {
        return message;
    }
    let text = message.as_str();
    if let Some(rest) = text
        .strip_prefix("Subscribed to ")
        .and_then(|s| s.strip_suffix('.'))
    {
        return format!("Abonniert: {rest}");
    }
    if let Some(rest) = text
        .strip_prefix("You're already subscribed to ")
        .and_then(|s| s.strip_suffix('.'))
    {
        return format!("Du bist bereits für {rest} abonniert.");
    }
    if let Some(rest) = text.strip_prefix("Couldn't subscribe: ") {
        return format!("Abonnieren fehlgeschlagen: {rest}");
    }
    if let Some(rest) = text.strip_prefix("Navidrome: ")
        && let Some(count) = rest.strip_suffix(" songs synced.")
    {
        return format!("Navidrome: {count} Titel synchronisiert.");
    }
    if let Some(rest) = text.strip_prefix("Navidrome sync failed: ") {
        return format!("Navidrome-Synchronisierung fehlgeschlagen: {rest}");
    }
    if let Some(rest) = text.strip_suffix(" new.")
        && rest.chars().all(|c| c.is_ascii_digit())
        && !rest.is_empty()
    {
        return format!("{rest} neu.");
    }
    if text == "Everything is up to date." {
        return "Alles ist auf dem neuesten Stand.".to_string();
    }
    if text == "Media tools are ready." {
        return "Die Media-Werkzeuge sind bereit.".to_string();
    }
    if let Some(rest) = text.strip_prefix("Couldn't set up the media tools: ") {
        return format!("Die Media-Werkzeuge konnten nicht eingerichtet werden: {rest}");
    }
    if let Some(version) = text
        .strip_prefix("yt-dlp is up to date (")
        .and_then(|s| s.strip_suffix(")."))
    {
        return format!("yt-dlp ist aktuell ({version}).");
    }
    if let Some(rest) = text.strip_prefix("Couldn't update yt-dlp: ") {
        return format!("yt-dlp konnte nicht aktualisiert werden: {rest}");
    }
    if let Some(rest) = text.strip_prefix("Couldn't install adb: ") {
        return format!("adb konnte nicht installiert werden: {rest}");
    }
    if let Some(rest) = text.strip_prefix("Couldn't refresh: ") {
        return format!("Aktualisieren fehlgeschlagen: {rest}");
    }
    if let Some(rest) = text.strip_prefix("Couldn't download “")
        && let Some((title, reason)) = rest.split_once("”. ")
    {
        return format!("„{title}“ konnte nicht heruntergeladen werden. {reason}");
    }
    if let Some(rest) = text.strip_prefix("Copied ")
        && let Some((what, folder)) = rest.split_once(" to ")
        && let Some(folder) = folder.strip_suffix('.')
        && let Some((count, files)) = what.split_once(' ')
    {
        return if files == "file" {
            format!("1 Datei nach {folder} kopiert.")
        } else if files == "files" {
            format!("{count} Dateien nach {folder} kopiert.")
        } else {
            message
        };
    }
    if text == "Everything is already on your Kompakt." {
        return "Alles ist bereits auf deinem Kompakt.".to_string();
    }
    if text == "It will be removed the next time the Kompakt is connected." {
        return "Es wird entfernt, sobald der Kompakt das nächste Mal verbunden ist.".to_string();
    }
    if let Some(rest) = text.strip_prefix("Can't use ")
        && let Some((path, reason)) = rest.split_once(": ")
    {
        return format!("Kann {path} nicht verwenden: {reason}");
    }
    if let Some(rest) = text
        .strip_prefix("Not enough room on the phone: ")
        .and_then(|s| s.strip_suffix('.'))
        && let Some((needed, free)) = rest.split_once(" needed, ")
        && let Some(free) = free.strip_suffix(" free")
    {
        return format!("Nicht genug Platz auf dem Telefon: {needed} benötigt, {free} frei.");
    }
    if let Some(rest) = text
        .strip_prefix("Stopped. ")
        .and_then(|s| s.strip_suffix("; the rest are waiting."))
        && let Some((sent, count)) = rest.split_once(" of ")
    {
        return format!("Gestoppt. {sent} von {count} wurden gesendet; der Rest wartet.");
    }
    if let Some(rest) = text.strip_prefix("Sent ")
        && let Some((status, reason)) = rest.split_once(". ")
        && let Some((sent, count)) = status.split_once(" of ")
        && let Some(count) = count.strip_suffix(" to your Kompakt")
    {
        return format!("{sent} von {count} an deinen Kompakt gesendet. {reason}");
    }
    if let Some(rest) = text.strip_suffix(" sent to your Kompakt.")
        && let Some(count) = rest.strip_suffix(" items")
    {
        return format!("{count} Einträge an deinen Kompakt gesendet.");
    }
    if text == "1 item sent to your Kompakt." {
        return "1 Eintrag an deinen Kompakt gesendet.".to_string();
    }
    message
}
