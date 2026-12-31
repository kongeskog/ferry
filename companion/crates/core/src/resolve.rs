//! Working out what a pasted link is: a feed to subscribe to, or a single
//! piece of audio/video to download.

use anyhow::{Context, Result, bail};
use ureq::ResponseExt;
use url::Url;

use crate::feeds::{self, FetchedFeed};
use crate::http::{Fetched, Http, friendly, host_of};
use crate::media::{MediaClass, classify};
use crate::model::MediaPreview;
use crate::navidrome::NavidromeLink;
use crate::spotify::SpotifyLink;

const MAX_PAGE_BYTES: u64 = 40 * 1024 * 1024;
/// Feed links live in `<head>`; no need to scan megabytes of markup.
const MAX_HTML_SCAN: usize = 1_500_000;

/// Sites where a page is a piece of media even if it also advertises a feed.
const MEDIA_HOSTS: [&str; 14] = [
    "vimeo.com",
    "soundcloud.com",
    "bandcamp.com",
    "mixcloud.com",
    "twitch.tv",
    "dailymotion.com",
    "tiktok.com",
    "twitter.com",
    "x.com",
    "facebook.com",
    "instagram.com",
    "rumble.com",
    "odysee.com",
    "ted.com",
];

/// What a link turned out to be. Listing a playlist's contents is left to
/// the engine, which has the tools for it.
pub enum Found {
    /// An RSS or Atom feed, already fetched.
    Feed(Box<FetchedFeed>),
    /// One piece of audio or video.
    Media(MediaPreview),
    /// A playlist page that yt-dlp can list.
    Playlist { url: String },
    /// A page that might be a playlist or a single item; only yt-dlp can
    /// tell (a SoundCloud set and a SoundCloud track look alike from here).
    Page { url: String },
    /// Something on Spotify.
    Spotify(SpotifyLink),
    /// A song, album or playlist on a configured Navidrome/Subsonic server.
    Navidrome(NavidromeLink),
    /// A YouTube channel whose feed could not be read. YouTube's feeds go
    /// missing at times (a 404 for every channel); the engine can list the
    /// channel from the site instead.
    YouTubeChannel { id: String },
}

/// Clean up what the user typed or pasted into a proper http(s) URL.
pub fn normalize_input(input: &str) -> Result<Url> {
    let mut text = input
        .trim()
        .trim_matches(['"', '\'', '<', '>'])
        .trim()
        .to_string();
    if text.is_empty() {
        bail!("Paste a link first.");
    }
    // Podcast apps hand out feed:// style links for the same https address.
    for scheme in ["feed://", "itpc://", "pcast://", "podcast://"] {
        if let Some(rest) = strip_prefix_ignore_case(&text, scheme) {
            text = format!("https://{rest}");
        }
    }
    if let Some(rest) = strip_prefix_ignore_case(&text, "feed:") {
        text = rest.to_string();
    }
    // The same link pasted twice in a row is an easy slip; read it as one.
    if text.len().is_multiple_of(2) && text.is_char_boundary(text.len() / 2) {
        let (first, second) = text.split_at(text.len() / 2);
        if first == second {
            text = first.to_string();
        }
    }
    if !text.contains("://") {
        text = format!("https://{text}");
    }
    let url = Url::parse(&text).ok().filter(|u| {
        matches!(u.scheme(), "http" | "https") && u.host_str().is_some_and(|h| h.contains('.'))
    });
    url.context("That doesn't look like a web link.")
}

fn strip_prefix_ignore_case<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    let head = text.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &text[prefix.len()..])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum YouTubeLink {
    /// A single video: download its audio.
    Video,
    Playlist(String),
    ChannelId(String),
    /// A channel page (`/@handle`) whose id has to be looked up.
    ChannelPage,
}

pub fn classify_youtube(url: &Url) -> Option<YouTubeLink> {
    let host = url
        .host_str()?
        .trim_start_matches("www.")
        .trim_start_matches("m.");
    if host == "youtu.be" {
        return Some(YouTubeLink::Video);
    }
    if !matches!(
        host,
        "youtube.com" | "music.youtube.com" | "youtube-nocookie.com"
    ) {
        return None;
    }
    let mut segments = url.path_segments()?.filter(|s| !s.is_empty());
    let first = segments.next()?;
    let query = |key: &str| {
        url.query_pairs()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.into_owned())
    };
    match first {
        "watch" | "shorts" | "live" | "embed" | "v" => Some(YouTubeLink::Video),
        "playlist" => query("list").map(YouTubeLink::Playlist),
        "channel" => segments
            .next()
            .map(|id| YouTubeLink::ChannelId(id.to_string())),
        "c" | "user" => Some(YouTubeLink::ChannelPage),
        handle if handle.starts_with('@') => Some(YouTubeLink::ChannelPage),
        _ => None,
    }
}

pub fn youtube_feed_url(link: &YouTubeLink) -> Option<String> {
    match link {
        YouTubeLink::Playlist(id) => Some(format!(
            "https://www.youtube.com/feeds/videos.xml?playlist_id={id}"
        )),
        YouTubeLink::ChannelId(id) => Some(format!(
            "https://www.youtube.com/feeds/videos.xml?channel_id={id}"
        )),
        _ => None,
    }
}

fn media_preview(url: &Url, direct: bool) -> Found {
    Found::Media(MediaPreview {
        url: url.to_string(),
        source: host_of(url.as_str()),
        direct,
    })
}

/// The channel a YouTube feed address is for.
pub fn feed_channel_id(feed_url: &str) -> Option<String> {
    if !feeds::is_youtube_feed(feed_url) {
        return None;
    }
    Url::parse(feed_url)
        .ok()?
        .query_pairs()
        .find(|(key, _)| key == "channel_id")
        .map(|(_, id)| id.into_owned())
}

/// A channel's feed, or just its id when the feed cannot be had.
fn youtube_channel(http: &Http, id: String) -> Result<Found> {
    let feed_url = format!("https://www.youtube.com/feeds/videos.xml?channel_id={id}");
    match fetch_feed(http, &feed_url) {
        Ok(found) => Ok(found),
        Err(err) => {
            log::warn!("no feed for YouTube channel {id}: {err:#}");
            Ok(Found::YouTubeChannel { id })
        }
    }
}

fn fetch_feed(http: &Http, url: &str) -> Result<Found> {
    let fetched = feeds::fetch(http, url, None, None)?.context("the feed came back empty")?;
    Ok(Found::Feed(Box::new(fetched)))
}

/// Look at a link and decide what it is. This goes online.
pub fn resolve(http: &Http, input: &str) -> Result<Found> {
    // Links to a Navidrome server carry their own scheme too.
    if let Some(link) = NavidromeLink::parse(input.trim()) {
        return Ok(Found::Navidrome(link));
    }
    // Spotify also hands out `spotify:track:…` addresses, which are not URLs.
    if let Some(link) = SpotifyLink::parse(input) {
        return Ok(Found::Spotify(link));
    }
    let url = normalize_input(input)?;
    if let Some(link) = SpotifyLink::parse(url.as_str()) {
        return Ok(Found::Spotify(link));
    }
    if url
        .host_str()
        .is_some_and(|host| host.ends_with("spotify.com"))
    {
        bail!("Ferry understands Spotify links to a track, album, playlist or podcast.");
    }

    match classify_youtube(&url) {
        Some(YouTubeLink::Video) => return Ok(media_preview(&url, false)),
        // The playlist's feed only carries its newest 15 items, so playlists
        // are listed in full with yt-dlp instead.
        Some(YouTubeLink::Playlist(id)) => {
            let host = if url.host_str().is_some_and(|h| h.starts_with("music.")) {
                "music.youtube.com"
            } else {
                "www.youtube.com"
            };
            return Ok(Found::Playlist {
                url: format!("https://{host}/playlist?list={id}"),
            });
        }
        Some(YouTubeLink::ChannelId(id)) => return youtube_channel(http, id),
        Some(YouTubeLink::ChannelPage) => {
            let page = http.fetch_page(url.as_str(), MAX_PAGE_BYTES)?;
            let html = String::from_utf8_lossy(&page.body);
            let id = find_feed_links(&html, &url)
                .iter()
                .find_map(|link| feed_channel_id(link))
                .or_else(|| find_youtube_channel_id(&html))
                .context("Couldn't find that YouTube channel.")?;
            return youtube_channel(http, id);
        }
        // A YouTube Music album page.
        None if url.host_str().is_some_and(|h| h.ends_with("youtube.com"))
            && url.path().starts_with("/browse/") =>
        {
            return Ok(Found::Page {
                url: url.to_string(),
            });
        }
        None => {}
    }

    // A link that ends in .mp3 / .mp4 needs no further questions.
    if classify(None, url.as_str()) != MediaClass::Unknown {
        return Ok(media_preview(&url, true));
    }

    // Look at the headers before reading the body: the link may be a large
    // media file with no telling extension.
    let mut response = http
        .agent()
        .get(url.as_str())
        .header(
            "Accept",
            "application/rss+xml, application/atom+xml, application/xml;q=0.9, text/html;q=0.8, */*;q=0.5",
        )
        .call()
        .map_err(|e| friendly(url.as_str(), e))?;
    let status = response.status().as_u16();
    if !(200..300).contains(&status) {
        bail!("{} answered with HTTP {status}.", host_of(url.as_str()));
    }
    let header = |name: &str| {
        response
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    };
    let content_type = header("content-type");
    let final_url = Url::parse(&response.get_uri().to_string()).unwrap_or_else(|_| url.clone());
    if classify(content_type.as_deref(), final_url.as_str()) != MediaClass::Unknown {
        return Ok(media_preview(&url, true));
    }
    let etag = header("etag");
    let last_modified = header("last-modified");
    let body = response
        .body_mut()
        .with_config()
        .limit(MAX_PAGE_BYTES)
        .read_to_vec()
        .with_context(|| format!("could not read {}", host_of(url.as_str())))?;

    if let Ok(feed) = feeds::parse(&body, final_url.as_str()) {
        let fetched = Fetched {
            status,
            final_url: final_url.to_string(),
            content_type,
            etag,
            last_modified,
            body: Vec::new(),
        };
        return Ok(Found::Feed(Box::new(feeds::from_fetched(fetched, feed))));
    }

    let host = host_of(final_url.as_str());
    let is_media_site = MEDIA_HOSTS
        .iter()
        .any(|m| host == *m || host.ends_with(&format!(".{m}")));
    if is_media_site {
        return Ok(Found::Page {
            url: url.to_string(),
        });
    }
    {
        let scan = &body[..body.len().min(MAX_HTML_SCAN)];
        let html = String::from_utf8_lossy(scan);
        // A page that advertises a feed (a podcast's website, say).
        for link in find_feed_links(&html, &final_url).into_iter().take(2) {
            if let Ok(found) = fetch_feed(http, &link) {
                return Ok(found);
            }
        }
    }

    // Anything else: let yt-dlp have a go at the page.
    Ok(Found::Page {
        url: url.to_string(),
    })
}

/// `<link rel="alternate" type="application/rss+xml" href="…">` targets.
pub fn find_feed_links(html: &str, base: &Url) -> Vec<String> {
    let lower = html.to_ascii_lowercase();
    let mut links = Vec::new();
    let mut from = 0;
    while let Some(found) = lower[from..].find("<link") {
        let start = from + found + "<link".len();
        let Some(len) = lower[start..].find('>') else {
            break;
        };
        let attrs = parse_attributes(&html[start..start + len]);
        from = start + len;

        let get = |name: &str| {
            attrs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };
        let is_alternate = get("rel").is_some_and(|rel| {
            rel.split_ascii_whitespace()
                .any(|r| r.eq_ignore_ascii_case("alternate"))
        });
        let is_feed = get("type").is_some_and(|t| {
            let t = t.to_ascii_lowercase();
            t.contains("rss+xml") || t.contains("atom+xml") || t.contains("feed+json")
        });
        if !(is_alternate && is_feed) {
            continue;
        }
        if let Some(resolved) = get("href").and_then(|href| base.join(href.trim()).ok()) {
            let resolved = resolved.to_string();
            if !links.contains(&resolved) {
                links.push(resolved);
            }
        }
    }
    links
}

/// Attributes of one HTML tag (`a="b" c='d' e=f`), names lower-cased.
fn parse_attributes(tag: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    let mut chars = tag.chars().peekable();
    loop {
        while chars.peek().is_some_and(|c| c.is_whitespace() || *c == '/') {
            chars.next();
        }
        let mut name = String::new();
        while let Some(&c) = chars.peek() {
            if c == '=' || c.is_whitespace() {
                break;
            }
            name.push(c.to_ascii_lowercase());
            chars.next();
        }
        if name.is_empty() {
            break;
        }
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let mut value = String::new();
        if chars.peek() == Some(&'=') {
            chars.next();
            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
            match chars.peek().copied() {
                Some(quote @ ('"' | '\'')) => {
                    chars.next();
                    for c in chars.by_ref() {
                        if c == quote {
                            break;
                        }
                        value.push(c);
                    }
                }
                _ => {
                    while let Some(&c) = chars.peek() {
                        if c.is_whitespace() {
                            break;
                        }
                        value.push(c);
                        chars.next();
                    }
                }
            }
        }
        attrs.push((name, value.replace("&amp;", "&")));
    }
    attrs
}

/// The `UC…` id of the channel a YouTube page belongs to.
pub fn find_youtube_channel_id(html: &str) -> Option<String> {
    for marker in [
        "youtube.com/channel/",
        "\"externalId\":\"",
        "\"channelId\":\"",
    ] {
        for (at, _) in html.match_indices(marker) {
            let id: String = html[at + marker.len()..]
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect();
            if id.starts_with("UC") && id.len() == 24 {
                return Some(id);
            }
        }
    }
    None
}

/// The channel's picture, from its page's `og:image`.
pub fn find_og_image(html: &str) -> Option<String> {
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lower[from..].find("<meta") {
        let start = from + found + "<meta".len();
        let len = lower[start..].find('>')?;
        let attrs = parse_attributes(&html[start..start + len]);
        from = start + len;
        let get = |name: &str| {
            attrs
                .iter()
                .find(|(k, _)| k == name)
                .map(|(_, v)| v.as_str())
        };
        if get("property").or(get("name")) == Some("og:image") {
            return get("content")
                .map(str::to_string)
                .filter(|c| c.starts_with("http"));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn input_is_tidied_into_a_url() {
        assert_eq!(
            normalize_input("  allinchamathjason.libsyn.com/rss ")
                .unwrap()
                .as_str(),
            "https://allinchamathjason.libsyn.com/rss"
        );
        assert_eq!(
            normalize_input("feed://example.com/podcast.xml")
                .unwrap()
                .as_str(),
            "https://example.com/podcast.xml"
        );
        assert_eq!(
            normalize_input("feed:https://example.com/a")
                .unwrap()
                .as_str(),
            "https://example.com/a"
        );
        assert_eq!(
            normalize_input("<https://example.com/a>").unwrap().as_str(),
            "https://example.com/a"
        );
        assert_eq!(
            normalize_input("https://www.youtube.com/@xhttps://www.youtube.com/@x")
                .unwrap()
                .as_str(),
            "https://www.youtube.com/@x"
        );
        assert_eq!(normalize_input("aa.aa").unwrap().as_str(), "https://aa.aa/");
        assert!(normalize_input("").is_err());
        assert!(normalize_input("not a link").is_err());
        assert!(normalize_input("ftp://example.com/x").is_err());
        assert!(normalize_input("localhost").is_err());
    }

    #[test]
    fn youtube_links_are_told_apart() {
        use YouTubeLink::*;
        assert_eq!(
            classify_youtube(&url("https://youtu.be/dQw4w9WgXcQ?t=3")),
            Some(Video)
        );
        assert_eq!(
            classify_youtube(&url("https://www.youtube.com/watch?v=abc&list=PL123")),
            Some(Video)
        );
        assert_eq!(
            classify_youtube(&url("https://music.youtube.com/watch?v=abc")),
            Some(Video)
        );
        assert_eq!(
            classify_youtube(&url("https://m.youtube.com/shorts/abc")),
            Some(Video)
        );
        assert_eq!(
            classify_youtube(&url("https://www.youtube.com/playlist?list=PL123")),
            Some(Playlist("PL123".into()))
        );
        assert_eq!(
            classify_youtube(&url("https://www.youtube.com/channel/UCabc/videos")),
            Some(ChannelId("UCabc".into()))
        );
        assert_eq!(
            classify_youtube(&url("https://www.youtube.com/@allin")),
            Some(ChannelPage)
        );
        assert_eq!(
            classify_youtube(&url("https://www.youtube.com/c/SomeName")),
            Some(ChannelPage)
        );
        assert_eq!(
            classify_youtube(&url(
                "https://www.youtube.com/feeds/videos.xml?channel_id=UCabc"
            )),
            None
        );
        assert_eq!(
            classify_youtube(&url("https://example.com/watch?v=abc")),
            None
        );
    }

    #[test]
    fn feed_links_are_found_in_html() {
        let html = r#"<html><head>
            <LINK REL="stylesheet" href="/style.css">
            <link rel="alternate" type="application/rss+xml" title="RSS" href="/feed.xml?a=1&amp;b=2">
            <link href='https://other.example/atom' type='application/atom+xml' rel='alternate home'>
            <link rel=alternate type=application/rss+xml href=/unquoted.xml />
            <link rel="alternate" type="text/html" href="/amp">
            </head></html>"#;
        assert_eq!(
            find_feed_links(html, &url("https://site.example/show/page")),
            [
                "https://site.example/feed.xml?a=1&b=2",
                "https://other.example/atom",
                "https://site.example/unquoted.xml",
            ]
        );
        assert!(find_feed_links("<p>no head here</p>", &url("https://x.example/")).is_empty());
    }

    #[test]
    fn youtube_channel_id_and_avatar() {
        let html = r#"<link rel="canonical" href="https://www.youtube.com/channel/UCESLZhusAkFfsNsApnjF_Cg">
            <meta property="og:image" content="https://yt3.example/avatar=s900">"#;
        assert_eq!(
            find_youtube_channel_id(html).as_deref(),
            Some("UCESLZhusAkFfsNsApnjF_Cg")
        );
        assert_eq!(
            find_og_image(html).as_deref(),
            Some("https://yt3.example/avatar=s900")
        );
        assert_eq!(find_youtube_channel_id("youtube.com/channel/short"), None);
    }
}
