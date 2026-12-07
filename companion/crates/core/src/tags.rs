//! Writing ID3 tags so the phone's player can sort and label the files.
//!
//! The Kompakt's player shows one flat list ordered by artist, album and then
//! title, so episodes get the show as artist and album, and (optionally) a
//! date in front of the title to keep them in order.

use std::path::Path;

use anyhow::{Context, Result};
use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::*;
use lofty::tag::{ItemKey, Tag};

pub struct TagInfo<'a> {
    pub title: &'a str,
    pub artist: &'a str,
    pub album: Option<&'a str>,
    pub genre: Option<&'a str>,
    /// Original publication / upload time as Unix seconds (written to ID3 TDRC/TDRL).
    pub published_at: Option<i64>,
    /// PNG cover used when the file has no picture of its own.
    pub cover_png: Option<&'a Path>,
}

#[derive(Debug, Default, PartialEq)]
pub struct Summary {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub published_date: Option<String>,
    pub duration_secs: u32,
    pub has_picture: bool,
}

/// The title as it should appear on the phone.
pub fn display_title(title: &str, published_at: Option<i64>, date_prefix: bool) -> String {
    match published_at.and_then(crate::naming::date_stamp) {
        Some(date) if date_prefix => format!("{date} {title}"),
        _ => title.to_string(),
    }
}

pub fn write(path: &Path, info: &TagInfo<'_>) -> Result<()> {
    let mut file = lofty::read_from_path(path)
        .with_context(|| format!("{} is not a readable audio file", path.display()))?;
    let tag_type = file.primary_tag_type();
    if file.primary_tag().is_none() {
        file.insert_tag(Tag::new(tag_type));
    }
    let tag = file
        .primary_tag_mut()
        .expect("a primary tag was just ensured");

    tag.set_title(info.title.to_string());
    tag.set_artist(info.artist.to_string());
    if let Some(album) = info.album {
        tag.set_album(album.to_string());
    }
    if let Some(genre) = info.genre {
        tag.set_genre(genre.to_string());
    }
    if let Some(date) = info.published_at.and_then(crate::naming::date_stamp) {
        tag.insert_text(ItemKey::RecordingDate, date.clone());
        tag.insert_text(ItemKey::ReleaseDate, date);
    }
    if tag.pictures().is_empty()
        && let Some(cover) = info.cover_png.and_then(|p| std::fs::read(p).ok())
    {
        tag.push_picture(
            Picture::unchecked(cover)
                .pic_type(PictureType::CoverFront)
                .mime_type(MimeType::Png)
                .build(),
        );
    }
    tag.save_to_path(path, WriteOptions::default())
        .with_context(|| format!("could not write tags to {}", path.display()))?;
    Ok(())
}

pub fn read(path: &Path) -> Result<Summary> {
    let file = lofty::read_from_path(path)
        .with_context(|| format!("{} is not a readable audio file", path.display()))?;
    let duration_secs = file.properties().duration().as_secs() as u32;
    let Some(tag) = file.primary_tag().or_else(|| file.first_tag()) else {
        return Ok(Summary {
            duration_secs,
            ..Summary::default()
        });
    };
    Ok(Summary {
        title: tag.title().map(|s| s.to_string()),
        artist: tag.artist().map(|s| s.to_string()),
        album: tag.album().map(|s| s.to_string()),
        published_date: tag
            .get_string(ItemKey::ReleaseDate)
            .or_else(|| tag.get_string(ItemKey::RecordingDate))
            .map(|s| s.to_string()),
        duration_secs,
        has_picture: !tag.pictures().is_empty(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_get_a_sortable_date() {
        assert_eq!(
            display_title("E297", Some(1_794_624_721), true),
            "2026-11-14 E297"
        );
        assert_eq!(display_title("E297", Some(1_794_624_721), false), "E297");
        assert_eq!(display_title("E297", None, true), "E297");
    }

    #[test]
    fn write_embeds_full_iso_release_date() {
        let mp3 = include_bytes!("../tests/fixtures/silence.mp3");
        let path = std::env::temp_dir().join(format!("ferry-tags-test-{}.mp3", std::process::id()));
        std::fs::write(&path, mp3).unwrap();
        write(
            &path,
            &TagInfo {
                title: "Ep 1",
                artist: "Show",
                album: Some("Show"),
                genre: Some("Podcast"),
                published_at: Some(1_794_624_721),
                cover_png: None,
            },
        )
        .unwrap();
        let summary = read(&path).unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(summary.published_date.as_deref(), Some("2026-11-14"));
        assert!(
            bytes
                .windows(b"2026-11-14".len())
                .any(|w| w == b"2026-11-14"),
            "ID3 header should contain the full YYYY-MM-DD date"
        );
    }
}
