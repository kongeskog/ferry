//! Fetching and reading feeds.

use std::path::Path;

use anyhow::{Context, Result, bail};
use feed_rs::model::{Entry, Feed as RawFeed};

use crate::http::{Fetched, Http, host_of};
use crate::media::{MediaClass, classify};
use crate::model::{FeedKind, NewEpisode};

/// Feeds are text; anything bigger than this is not a feed.
const MAX_FEED_BYTES: u64 = 40 * 1024 * 1024;
const MAX_IMAGE_BYTES: u64 = 25 * 1024 * 1024;
const MAX_DESCRIPTION_CHARS: usize = 4000;
/// Large enough for the feed header on a high-density screen.
const THUMBNAIL_SIZE: u32 = 192;
/// For the sidebar, where covers are 26 px: exactly twice that, so the GPU
/// halves it cleanly. Scaling the large one down that far looks rough.
const SMALL_THUMBNAIL_SIZE: u32 = 52;

#[derive(Debug, Clone)]
pub struct ParsedFeed {
    pub title: String,
    pub description: String,
    pub site_url: Option<String>,
    pub image_url: Option<String>,
    pub kind: FeedKind,
    pub episodes: Vec<NewEpisode>,
}

pub struct FetchedFeed {
    /// Address after redirects; this is what gets stored.
    pub url: String,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub feed: ParsedFeed,
}

/// Download and parse a feed. `Ok(None)` means the server said nothing has
/// changed since the validators we sent.
pub fn fetch(
    http: &Http,
    url: &str,
    etag: Option<&str>,
    last_modified: Option<&str>,
) -> Result<Option<FetchedFeed>> {
    let mut headers = vec![(
        "Accept",
        "application/rss+xml, application/atom+xml, application/xml;q=0.9, */*;q=0.5",
    )];
    if let Some(etag) = etag {
        headers.push(("If-None-Match", etag));
    }
    if let Some(last_modified) = last_modified {
        headers.push(("If-Modified-Since", last_modified));
    }
    let fetched = http.fetch(url, &headers, MAX_FEED_BYTES)?;
    if fetched.status == 304 {
        return Ok(None);
    }
    if !(200..300).contains(&fetched.status) {
        bail!("{} answered with HTTP {}", host_of(url), fetched.status);
    }
    let feed = parse(&fetched.body, &fetched.final_url)
        .with_context(|| format!("{} did not return a feed", host_of(url)))?;
    Ok(Some(from_fetched(fetched, feed)))
}

pub fn from_fetched(fetched: Fetched, feed: ParsedFeed) -> FetchedFeed {
    FetchedFeed {
        url: fetched.final_url,
        etag: fetched.etag,
        last_modified: fetched.last_modified,
        feed,
    }
}

pub fn is_youtube_feed(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|u| {
        u.host_str().is_some_and(|h| h.ends_with("youtube.com")) && u.path() == "/feeds/videos.xml"
    })
}

/// Parse RSS, Atom or JSON Feed bytes.
pub fn parse(bytes: &[u8], feed_url: &str) -> Result<ParsedFeed> {
    // The feed parser has internal assertions, and feeds are arbitrary data
    // from the internet. A panic in there must not take a worker thread
    // (and with it a refresh or a subscription) down.
    std::panic::catch_unwind(|| parse_unguarded(bytes, feed_url))
        .unwrap_or_else(|_| bail!("the feed is malformed in a way Ferry cannot read"))
}

fn parse_unguarded(bytes: &[u8], feed_url: &str) -> Result<ParsedFeed> {
    // A parser is not reusable after it has failed, so each attempt gets its own.
    let parser = || {
        feed_rs::parser::Builder::new()
            .base_uri(Some(feed_url))
            .build()
    };
    let raw: RawFeed = match parser().parse(bytes) {
        Ok(raw) => raw,
        // feed-rs gives up on the whole feed when certain elements are empty
        // (YouTube sends `<media:description></media:description>` for a
        // video without a description). Drop the empty elements and retry.
        Err(first_error) => {
            let cleaned = remove_empty_elements(&String::from_utf8_lossy(bytes));
            parser()
                .parse(cleaned.as_bytes())
                .map_err(|_| first_error)?
        }
    };

    let mut episodes: Vec<NewEpisode> = raw.entries.iter().map(episode_from_entry).collect();

    // feed-rs reads an `MM:SS` duration as plain seconds and drops durations
    // on items with no other iTunes tags, so read that one tag ourselves.
    // Entries are in document order, which lets items be matched by position.
    let durations = itunes_durations(&String::from_utf8_lossy(bytes));
    if durations.len() == episodes.len() {
        for (episode, duration) in episodes.iter_mut().zip(durations) {
            if duration.is_some() {
                episode.duration_secs = duration;
            }
        }
    }

    let kind = if is_youtube_feed(feed_url) {
        FeedKind::YouTube
    } else if episodes.iter().any(|e| e.media_url.is_some()) {
        FeedKind::Podcast
    } else {
        FeedKind::Other
    };
    for episode in &mut episodes {
        episode.image_url = match (kind, episode.image_url.take()) {
            // YouTube offers several sizes of the same picture; the medium
            // one is plenty for a list.
            (FeedKind::YouTube, Some(url)) => Some(url.replace("/hqdefault.", "/mqdefault.")),
            // A podcast's episodes mostly repeat the (often huge) show cover.
            _ => None,
        };
    }

    let site_url = raw
        .links
        .iter()
        .find(|l| {
            l.rel.as_deref().is_none_or(|rel| rel == "alternate")
                && l.media_type.as_deref().is_none_or(|t| t.contains("html"))
        })
        .map(|l| l.href.clone());

    let title = raw
        .title
        .map(|t| collapse_whitespace(&t.content))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| host_of(feed_url));

    Ok(ParsedFeed {
        title,
        description: raw
            .description
            .map(|d| strip_html(&d.content))
            .unwrap_or_default(),
        site_url,
        image_url: raw
            .logo
            .or(raw.icon)
            .map(|image| image.uri)
            .filter(|u| !u.is_empty()),
        kind,
        episodes,
    })
}

fn episode_from_entry(entry: &Entry) -> NewEpisode {
    let media = pick_media(entry);

    let description = entry
        .summary
        .as_ref()
        .map(|s| s.content.as_str())
        .or_else(|| entry.content.as_ref().and_then(|c| c.body.as_deref()))
        .or_else(|| {
            // YouTube puts the text in media:description.
            entry
                .media
                .iter()
                .find_map(|m| m.description.as_ref().map(|d| d.content.as_str()))
        })
        .map(strip_html)
        .unwrap_or_default();

    let page_url = entry
        .links
        .iter()
        .find(|l| l.rel.as_deref().is_none_or(|rel| rel == "alternate"))
        .map(|l| l.href.clone());

    let duration_secs = entry
        .media
        .iter()
        .find_map(|m| {
            m.duration
                .or_else(|| m.content.iter().find_map(|c| c.duration))
        })
        .map(|d| d.as_secs() as u32)
        .filter(|secs| *secs > 0);

    NewEpisode {
        guid: entry.id.clone(),
        title: entry
            .title
            .as_ref()
            .map(|t| collapse_whitespace(&t.content))
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| "Untitled".to_string()),
        description,
        published_at: entry.published.or(entry.updated).map(|d| d.timestamp()),
        duration_secs,
        media_url: media.as_ref().map(|m| m.url.clone()),
        media_type: media.as_ref().and_then(|m| m.content_type.clone()),
        page_url,
        size_bytes: media.and_then(|m| m.size).filter(|size| *size > 0),
        artist: None,
        image_url: entry
            .media
            .iter()
            .flat_map(|m| m.thumbnails.iter())
            .map(|thumbnail| thumbnail.image.uri.clone())
            .find(|uri| uri.starts_with("http")),
        position: None,
    }
}

struct MediaChoice {
    url: String,
    content_type: Option<String>,
    size: Option<u64>,
}

/// The item's audio file if it has one, else its video file. Links that are
/// not media files (YouTube's Flash player URL, for instance) are ignored.
fn pick_media(entry: &Entry) -> Option<MediaChoice> {
    let from_media = entry
        .media
        .iter()
        .flat_map(|m| m.content.iter())
        .filter_map(|c| {
            let url = c.url.as_ref()?.to_string();
            Some(MediaChoice {
                url,
                content_type: c.content_type.as_ref().map(|t| t.to_string()),
                size: c.size,
            })
        });
    let from_links = entry
        .links
        .iter()
        .filter(|l| l.rel.as_deref() == Some("enclosure"))
        .map(|l| MediaChoice {
            url: l.href.clone(),
            content_type: l.media_type.clone(),
            size: l.length,
        });

    let mut best: Option<(u8, MediaChoice)> = None;
    for choice in from_media.chain(from_links) {
        let rank = match classify(choice.content_type.as_deref(), &choice.url) {
            MediaClass::Audio => 2,
            MediaClass::Video => 1,
            MediaClass::Unknown => continue,
        };
        if best.as_ref().is_none_or(|(current, _)| rank > *current) {
            best = Some((rank, choice));
        }
    }
    best.map(|(_, choice)| choice)
}

/// Remove elements that have neither attributes nor content, such as
/// `<media:description></media:description>` or `<subtitle/>`. They carry
/// no information, and feed-rs treats some of them as fatal errors.
fn remove_empty_elements(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(open) = rest.find('<') {
        out.push_str(&rest[..open]);
        let tail = &rest[open..];

        // Text inside CDATA sections and comments is not markup.
        let verbatim = [("<![CDATA[", "]]>"), ("<!--", "-->")]
            .into_iter()
            .find(|(start, _)| tail.starts_with(start));
        if let Some((_, end)) = verbatim {
            let len = tail.find(end).map_or(tail.len(), |at| at + end.len());
            out.push_str(&tail[..len]);
            rest = &tail[len..];
            continue;
        }

        let name_len = tail[1..]
            .find(|c: char| !(c.is_alphanumeric() || matches!(c, ':' | '_' | '-' | '.')))
            .unwrap_or(tail.len() - 1);
        let name = &tail[1..1 + name_len];
        let after_name = &tail[1 + name_len..];
        if !name.is_empty() {
            // `<name/>`
            if let Some(after) = after_name.trim_start().strip_prefix("/>") {
                rest = after;
                continue;
            }
            // `<name>   </name>`
            let after_pair = after_name
                .strip_prefix('>')
                .and_then(|body| body.trim_start().strip_prefix("</"))
                .and_then(|close| close.strip_prefix(name))
                .and_then(|close| close.trim_start().strip_prefix('>'));
            if let Some(after) = after_pair {
                rest = after;
                continue;
            }
        }
        out.push('<');
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

/// The `<itunes:duration>` of every `<item>`, in document order.
fn itunes_durations(xml: &str) -> Vec<Option<u32>> {
    let mut durations = Vec::new();
    let mut rest = xml;
    loop {
        // "<item>" or "<item attr…>", but not "<itemref>" and the like.
        let start = rest.match_indices("<item").find(|(at, tag)| {
            matches!(
                rest.as_bytes().get(at + tag.len()),
                Some(b'>' | b' ' | b'\t' | b'\r' | b'\n')
            )
        });
        let Some((start, tag)) = start else { break };
        let body = &rest[start + tag.len()..];
        let end = body.find("</item>").unwrap_or(body.len());
        let item = &body[..end];
        let duration = item.find("<itunes:duration").and_then(|at| {
            let after = &item[at..];
            let open_end = after.find('>')?;
            let close = after.find("</itunes:duration>")?;
            let text = after.get(open_end + 1..close)?.trim();
            let text = text
                .strip_prefix("<![CDATA[")
                .and_then(|t| t.strip_suffix("]]>"))
                .unwrap_or(text);
            parse_itunes_duration(text)
        });
        durations.push(duration);
        rest = &body[end..];
    }
    durations
}

/// Seconds from `5095`, `84:55` or `1:24:55`.
pub fn parse_itunes_duration(text: &str) -> Option<u32> {
    let parts: Vec<&str> = text.trim().split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    let mut total = 0f64;
    for part in parts {
        let value: f64 = part.trim().parse().ok()?;
        if !value.is_finite() || value < 0.0 {
            return None;
        }
        total = total * 60.0 + value;
    }
    (total >= 1.0).then_some(total.round() as u32)
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Reduce HTML to readable plain text: tags removed, common entities decoded,
/// paragraphs kept as line breaks.
pub fn strip_html(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        text.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find('>') {
            Some(end) => {
                let tag = after[..end].trim_start_matches('/').to_ascii_lowercase();
                let name: String = tag
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric())
                    .collect();
                if matches!(
                    name.as_str(),
                    "br" | "p" | "div" | "li" | "h1" | "h2" | "h3" | "tr"
                ) {
                    text.push('\n');
                }
                rest = &after[end + 1..];
            }
            None => {
                // A stray "<" that is not a tag.
                text.push('<');
                rest = after;
            }
        }
    }
    text.push_str(rest);

    let decoded = decode_entities(&text);
    let mut out = String::with_capacity(decoded.len());
    let mut blank_lines = 0;
    for line in decoded.lines() {
        let line = collapse_whitespace(line);
        if line.is_empty() {
            blank_lines += 1;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank_lines > 0 { "\n\n" } else { "\n" });
        }
        blank_lines = 0;
        out.push_str(&line);
    }
    if out.chars().count() > MAX_DESCRIPTION_CHARS {
        out = out.chars().take(MAX_DESCRIPTION_CHARS).collect();
        out.push('…');
    }
    out
}

fn decode_entities(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let decoded = after.find(';').filter(|end| *end <= 10).and_then(|end| {
            let name = &after[..end];
            let ch = match name {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                "nbsp" => Some(' '),
                "ndash" => Some('–'),
                "mdash" => Some('—'),
                "hellip" => Some('…'),
                "rsquo" => Some('’'),
                "lsquo" => Some('‘'),
                "rdquo" => Some('”'),
                "ldquo" => Some('“'),
                _ => {
                    let number = name.strip_prefix('#')?;
                    let code = match number.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => number.parse().ok()?,
                    };
                    char::from_u32(code)
                }
            }?;
            Some((ch, end))
        });
        match decoded {
            Some((ch, end)) => {
                out.push(ch);
                rest = &after[end + 1..];
            }
            None => {
                out.push('&');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Where the small version of a cover thumbnail lives.
pub fn small_artwork_path(large: &Path) -> std::path::PathBuf {
    let stem = large
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("cover");
    large.with_file_name(format!("{stem}-small.png"))
}

/// Download cover art and store square PNG thumbnails: one at `dest` and a
/// small one beside it (see [`small_artwork_path`]). Podcast artwork is
/// often 3000 px wide; showing it at full size would cost tens of megabytes
/// of memory per show.
pub fn save_artwork(http: &Http, image_url: &str, dest: &Path) -> Result<()> {
    let fetched = http.fetch_ok(image_url, MAX_IMAGE_BYTES)?;
    let image =
        image::load_from_memory(&fetched.body).context("the cover image could not be read")?;
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    for (path, side) in [
        (dest.to_path_buf(), THUMBNAIL_SIZE),
        (small_artwork_path(dest), SMALL_THUMBNAIL_SIZE),
    ] {
        std::fs::write(&path, encode_thumbnail(&image, side)?)
            .with_context(|| format!("could not write {}", path.display()))?;
    }
    Ok(())
}

pub fn make_thumbnail(bytes: &[u8], side: u32) -> Result<Vec<u8>> {
    let image = image::load_from_memory(bytes).context("the cover image could not be read")?;
    encode_thumbnail(&image, side)
}

/// Size of an episode thumbnail: 16:9, enough for a list row at 200 % scale.
const EPISODE_THUMBNAIL: (u32, u32) = (192, 108);

/// Download an episode's picture and store a small JPEG of it at `dest`.
pub fn save_episode_thumbnail(http: &Http, image_url: &str, dest: &Path) -> Result<()> {
    let fetched = http.fetch_ok(image_url, MAX_IMAGE_BYTES)?;
    let image = image::load_from_memory(&fetched.body).context("the picture could not be read")?;
    let (width, height) = EPISODE_THUMBNAIL;
    let thumb = image
        .resize_to_fill(width, height, image::imageops::FilterType::Triangle)
        .to_rgb8();
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut out = std::io::Cursor::new(Vec::new());
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 84).encode_image(&thumb)?;
    std::fs::write(dest, out.into_inner())
        .with_context(|| format!("could not write {}", dest.display()))
}

fn encode_thumbnail(image: &image::DynamicImage, side: u32) -> Result<Vec<u8>> {
    // Lanczos keeps small text in logos legible when shrinking a lot.
    let thumb = image.resize_to_fill(side, side, image::imageops::FilterType::Lanczos3);
    let mut out = std::io::Cursor::new(Vec::new());
    thumb
        .to_rgba8()
        .write_to(&mut out, image::ImageFormat::Png)?;
    Ok(out.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    const PODCAST: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<rss version="2.0" xmlns:itunes="http://www.itunes.com/dtds/podcast-1.0.dtd">
<channel>
  <title>All-In with Chamath, Jason, Sacks &amp; Friedberg</title>
  <link>https://allin.com/</link>
  <description><![CDATA[<p>Industry veterans cover <b>everything</b>.</p>]]></description>
  <itunes:image href="https://static.example.com/all-in_logo.png" />
  <item>
    <title>E297: Markets,   tariffs &amp; AI</title>
    <pubDate>Sat, 14 Nov 2026 02:52:01 +0000</pubDate>
    <guid isPermaLink="false"><![CDATA[8acea033-ba08]]></guid>
    <link>https://allin.com/e297</link>
    <description><![CDATA[<p>(0:00) Intro</p><p>(1:20) Markets &amp; more</p>]]></description>
    <enclosure url="https://dts.podtrac.com/redirect.mp3/traffic.libsyn.com/secure/allin/ALLIN-E297.mp3?dest-id=1928300" length="122274471" type="audio/mpeg" />
    <itunes:duration>01:24:55</itunes:duration>
  </item>
  <item>
    <title>E296</title>
    <guid>e296</guid>
    <enclosure url="https://example.com/e296.mp3" length="0" type="audio/mpeg" />
    <itunes:duration>55:36</itunes:duration>
  </item>
</channel>
</rss>"#;

    const YOUTUBE: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<feed xmlns:yt="http://www.youtube.com/xml/schemas/2015" xmlns:media="http://search.yahoo.com/mrss/" xmlns="http://www.w3.org/2005/Atom">
 <link rel="self" href="http://www.youtube.com/feeds/videos.xml?channel_id=UCabc"/>
 <id>yt:channel:abc</id>
 <yt:channelId>abc</yt:channelId>
 <title>Some Channel</title>
 <link rel="alternate" href="https://www.youtube.com/channel/UCabc"/>
 <author><name>Some Channel</name><uri>https://www.youtube.com/channel/UCabc</uri></author>
 <published>2015-03-06T21:28:40+00:00</published>
 <entry>
  <id>yt:video:dQw4w9WgXcQ</id>
  <yt:videoId>dQw4w9WgXcQ</yt:videoId>
  <title>A video</title>
  <link rel="alternate" href="https://www.youtube.com/watch?v=dQw4w9WgXcQ"/>
  <published>2026-11-10T15:00:00+00:00</published>
  <updated>2026-11-11T10:00:00+00:00</updated>
  <media:group>
   <media:title>A video</media:title>
   <media:content url="https://www.youtube.com/v/dQw4w9WgXcQ?version=3" type="application/x-shockwave-flash" width="640" height="390"/>
   <media:thumbnail url="https://i1.ytimg.com/vi/dQw4w9WgXcQ/hqdefault.jpg" width="480" height="360"/>
   <media:description>Line one
Line two</media:description>
  </media:group>
 </entry>
</feed>"#;

    #[test]
    fn reads_a_podcast_feed() {
        let feed = parse(PODCAST.as_bytes(), "https://allin.example/rss").unwrap();
        assert_eq!(feed.title, "All-In with Chamath, Jason, Sacks & Friedberg");
        assert_eq!(feed.description, "Industry veterans cover everything.");
        assert_eq!(feed.kind, FeedKind::Podcast);
        assert_eq!(
            feed.image_url.as_deref(),
            Some("https://static.example.com/all-in_logo.png")
        );
        assert_eq!(feed.site_url.as_deref(), Some("https://allin.com/"));
        assert_eq!(feed.episodes.len(), 2);

        let first = &feed.episodes[0];
        assert_eq!(first.guid, "8acea033-ba08");
        assert_eq!(first.title, "E297: Markets, tariffs & AI");
        assert_eq!(first.description, "(0:00) Intro\n\n(1:20) Markets & more");
        assert_eq!(first.published_at, Some(1_794_624_721));
        assert_eq!(first.duration_secs, Some(5095));
        assert_eq!(first.size_bytes, Some(122_274_471));
        assert_eq!(first.media_type.as_deref(), Some("audio/mpeg"));
        assert!(
            first
                .media_url
                .as_deref()
                .unwrap()
                .contains("ALLIN-E297.mp3")
        );
        assert_eq!(first.page_url.as_deref(), Some("https://allin.com/e297"));

        assert_eq!(first.image_url, None, "podcast rows use the show's cover");

        let second = &feed.episodes[1];
        assert_eq!(
            second.duration_secs,
            Some(3336),
            "55:36 is minutes and seconds"
        );
        assert_eq!(second.size_bytes, None, "a zero length means unknown");
    }

    #[test]
    fn youtube_items_have_a_page_but_no_media_file() {
        let url = "https://www.youtube.com/feeds/videos.xml?channel_id=UCabc";
        let feed = parse(YOUTUBE.as_bytes(), url).unwrap();
        assert_eq!(feed.kind, FeedKind::YouTube);
        assert_eq!(feed.title, "Some Channel");
        assert_eq!(
            feed.site_url.as_deref(),
            Some("https://www.youtube.com/channel/UCabc")
        );
        let video = &feed.episodes[0];
        assert_eq!(video.media_url, None);
        assert_eq!(
            video.page_url.as_deref(),
            Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
        );
        assert_eq!(video.description, "Line one\nLine two");
        assert!(video.published_at.is_some());
        assert_eq!(
            video.image_url.as_deref(),
            Some("https://i1.ytimg.com/vi/dQw4w9WgXcQ/mqdefault.jpg")
        );
    }

    #[test]
    fn empty_elements_do_not_sink_the_feed() {
        // What YouTube sends for a video that has no description.
        let xml = YOUTUBE.replace(
            "<media:description>Line one\nLine two</media:description>",
            "<media:description></media:description>",
        );
        assert!(xml.contains("<media:description></media:description>"));
        let url = "https://www.youtube.com/feeds/videos.xml?channel_id=UCabc";
        let feed = parse(xml.as_bytes(), url).unwrap();
        assert_eq!(feed.episodes.len(), 1);
        assert_eq!(feed.episodes[0].title, "A video");
        assert_eq!(feed.episodes[0].description, "");
        assert_eq!(
            feed.episodes[0].page_url.as_deref(),
            Some("https://www.youtube.com/watch?v=dQw4w9WgXcQ")
        );
    }

    #[test]
    fn only_truly_empty_elements_are_removed() {
        assert_eq!(remove_empty_elements("<a><b></b><c/>x</a>"), "<a>x</a>");
        assert_eq!(
            remove_empty_elements("<a>\n  <b>  \n </b>\n</a>"),
            "<a>\n  \n</a>"
        );
        // Attributes carry information, so these stay.
        let keep = r#"<a><link href="x"></link><e url="u"/><t>text</t></a>"#;
        assert_eq!(remove_empty_elements(keep), keep);
        // Markup-looking text inside CDATA and comments is left alone.
        let cdata = "<a><![CDATA[<b></b> & <c/>]]><!-- <d></d> --></a>";
        assert_eq!(remove_empty_elements(cdata), cdata);
        assert_eq!(remove_empty_elements("5 < 6 <"), "5 < 6 <");
        assert_eq!(remove_empty_elements("<é></é>ü"), "ü");
    }

    #[test]
    fn rejects_things_that_are_not_feeds() {
        assert!(parse(b"<html><body>hello</body></html>", "https://example.com").is_err());
        assert!(parse(b"", "https://example.com").is_err());
    }

    #[test]
    fn itunes_durations_in_every_spelling() {
        assert_eq!(parse_itunes_duration("5095"), Some(5095));
        assert_eq!(parse_itunes_duration("84:55"), Some(5095));
        assert_eq!(parse_itunes_duration(" 01:24:55 "), Some(5095));
        assert_eq!(parse_itunes_duration("1:24:55.4"), Some(5095));
        assert_eq!(parse_itunes_duration("0"), None);
        assert_eq!(parse_itunes_duration(""), None);
        assert_eq!(parse_itunes_duration("soon"), None);
        assert_eq!(parse_itunes_duration("1:2:3:4"), None);

        let xml = "<rss><channel><itemref/>\
            <item><itunes:duration><![CDATA[10:00]]></itunes:duration></item>\
            <item><title>no duration</title></item>\
            <item guid=\"x\">\n<itunes:duration>42</itunes:duration></item></channel></rss>";
        assert_eq!(itunes_durations(xml), [Some(600), None, Some(42)]);
    }

    #[test]
    fn html_to_text() {
        assert_eq!(
            strip_html("a &lt; b &amp;&amp; c &#8217;s &#x41;"),
            "a < b && c ’s A"
        );
        assert_eq!(
            strip_html("<p>One</p>\n\n<p>Two<br/>Three</p>"),
            "One\n\nTwo\nThree"
        );
        assert_eq!(strip_html("5 < 6 and AT&T"), "5 < 6 and AT&T");
        assert_eq!(
            strip_html("<a href=\"https://x\">link</a> text"),
            "link text"
        );
    }

    #[test]
    fn thumbnails_are_small_squares() {
        let mut source = std::io::Cursor::new(Vec::new());
        image::RgbImage::from_pixel(900, 600, image::Rgb([200, 30, 30]))
            .write_to(&mut source, image::ImageFormat::Png)
            .unwrap();
        let thumb = make_thumbnail(&source.into_inner(), 64).unwrap();
        let decoded = image::load_from_memory(&thumb).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (64, 64));
        assert_eq!(
            small_artwork_path(Path::new("/art/3-abc.png")),
            Path::new("/art/3-abc-small.png")
        );
    }
}
