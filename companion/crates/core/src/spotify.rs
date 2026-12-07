//! Reading what a Spotify link points at.
//!
//! Spotify's audio is protected and Ferry never touches it. What Spotify
//! does share publicly, on the pages it offers for embedding in websites,
//! is the *list*: which tracks a playlist or album contains, with artist and
//! length. Ferry uses that list to look the same recordings up on YouTube
//! Music. A Spotify podcast is matched to its public feed by name instead.

use anyhow::{Context, Result, bail};
use serde_json::Value;

use crate::http::Http;

const MAX_PAGE_BYTES: u64 = 8 * 1024 * 1024;
/// Spotify's embed pages list at most this many tracks of a playlist.
pub const PLAYLIST_LIMIT: usize = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpotifyKind {
    Track,
    Album,
    Playlist,
    Show,
    Episode,
}

impl SpotifyKind {
    fn as_str(self) -> &'static str {
        match self {
            SpotifyKind::Track => "track",
            SpotifyKind::Album => "album",
            SpotifyKind::Playlist => "playlist",
            SpotifyKind::Show => "show",
            SpotifyKind::Episode => "episode",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "track" => SpotifyKind::Track,
            "album" => SpotifyKind::Album,
            "playlist" => SpotifyKind::Playlist,
            "show" => SpotifyKind::Show,
            "episode" => SpotifyKind::Episode,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpotifyLink {
    pub kind: SpotifyKind,
    pub id: String,
}

impl SpotifyLink {
    /// Understands `https://open.spotify.com/playlist/<id>?si=…` (with or
    /// without a language segment such as `/intl-de/`) and `spotify:track:<id>`.
    pub fn parse(input: &str) -> Option<Self> {
        let input = input.trim();
        let valid_id = |id: &str| {
            (10..=40).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric())
        };

        if let Some(rest) = input.strip_prefix("spotify:") {
            let (kind, id) = rest.split_once(':')?;
            return valid_id(id).then_some(SpotifyLink {
                kind: SpotifyKind::parse(kind)?,
                id: id.to_string(),
            });
        }

        let url = url::Url::parse(input).ok()?;
        if url.host_str()? != "open.spotify.com" {
            return None;
        }
        let mut segments = url.path_segments()?.filter(|s| !s.is_empty());
        let mut first = segments.next()?;
        if first.starts_with("intl-") || first == "embed" {
            first = segments.next()?;
        }
        let id = segments.next()?;
        valid_id(id).then_some(SpotifyLink {
            kind: SpotifyKind::parse(first)?,
            id: id.to_string(),
        })
    }

    /// The canonical address, used as the subscription's identity.
    pub fn url(&self) -> String {
        format!(
            "https://open.spotify.com/{}/{}",
            self.kind.as_str(),
            self.id
        )
    }

    fn embed_url(&self) -> String {
        format!(
            "https://open.spotify.com/embed/{}/{}",
            self.kind.as_str(),
            self.id
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub id: String,
    pub title: String,
    pub artist: String,
    pub duration_secs: Option<u32>,
}

impl Track {
    pub fn url(&self) -> String {
        format!("https://open.spotify.com/track/{}", self.id)
    }
}

/// A playlist or an album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub title: String,
    /// The album's artist, or the playlist's owner.
    pub by: Option<String>,
    pub cover: Option<String>,
    pub tracks: Vec<Track>,
    pub is_album: bool,
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)?
        .as_str()
        .map(|s| s.replace('\u{a0}', " ").trim().to_string())
        .filter(|s| !s.is_empty())
}

fn duration_secs(value: &Value) -> Option<u32> {
    let millis = value.get("duration")?.as_u64()?;
    Some(((millis + 500) / 1000) as u32).filter(|secs| *secs > 0)
}

/// The data Spotify embeds in the page for its own player.
fn entity_from_html(html: &str) -> Result<Value> {
    let marker = "id=\"__NEXT_DATA__\"";
    let data = html
        .find(marker)
        .and_then(|at| {
            let after = &html[at..];
            let start = after.find('>')? + 1;
            let end = after.find("</script>")?;
            after.get(start..end)
        })
        .context("Spotify's page has changed and Ferry can't read it any more.")?;
    let root: Value = serde_json::from_str(data)
        .context("Spotify's page has changed and Ferry can't read it any more.")?;
    let props = &root["props"]["pageProps"];
    let entity = &props["state"]["data"]["entity"];
    if entity.is_object() {
        return Ok(entity.clone());
    }
    // Spotify explains itself in the page title when it refuses.
    match props.get("title").and_then(Value::as_str) {
        Some(reason) if !reason.is_empty() => bail!("Spotify says: {reason}"),
        _ => bail!("Spotify didn't share anything for that link."),
    }
}

fn fetch_entity(http: &Http, link: &SpotifyLink) -> Result<Value> {
    let page = http.fetch_page(&link.embed_url(), MAX_PAGE_BYTES)?;
    entity_from_html(&String::from_utf8_lossy(&page.body))
}

fn cover_of(entity: &Value) -> Option<String> {
    let from_identity = entity["visualIdentity"]["image"]
        .as_array()
        .and_then(|images| {
            images
                .iter()
                .max_by_key(|image| image["maxWidth"].as_u64().unwrap_or(0))
                .and_then(|image| image["url"].as_str())
        });
    from_identity
        .or_else(|| entity["coverArt"]["sources"][0]["url"].as_str())
        .map(str::to_string)
}

fn track_from_entity(entity: &Value) -> Option<Track> {
    let id = entity
        .get("uri")?
        .as_str()?
        .strip_prefix("spotify:track:")?;
    let artists: Vec<String> = entity["artists"]
        .as_array()
        .map(|artists| artists.iter().filter_map(|a| text(a, "name")).collect())
        .unwrap_or_default();
    Some(Track {
        id: id.to_string(),
        title: text(entity, "title").or_else(|| text(entity, "name"))?,
        artist: if artists.is_empty() {
            text(entity, "subtitle").unwrap_or_default()
        } else {
            artists.join(", ")
        },
        duration_secs: duration_secs(entity),
    })
}

fn collection_from_entity(entity: &Value, is_album: bool) -> Result<Collection> {
    let tracks: Vec<Track> = entity["trackList"]
        .as_array()
        .map(|list| list.iter().filter_map(track_from_entity).collect())
        .unwrap_or_default();
    if tracks.is_empty() {
        bail!("Spotify didn't list any tracks for that link.");
    }
    Ok(Collection {
        title: text(entity, "title")
            .or_else(|| text(entity, "name"))
            .unwrap_or_else(|| "Spotify".to_string()),
        by: text(entity, "subtitle"),
        cover: cover_of(entity),
        tracks,
        is_album,
    })
}

/// The tracks of a playlist or album.
pub fn fetch_collection(http: &Http, link: &SpotifyLink) -> Result<Collection> {
    let entity = fetch_entity(http, link)?;
    collection_from_entity(&entity, link.kind == SpotifyKind::Album)
}

pub fn fetch_track(http: &Http, id: &str) -> Result<Track> {
    let link = SpotifyLink {
        kind: SpotifyKind::Track,
        id: id.to_string(),
    };
    let entity = fetch_entity(http, &link)?;
    track_from_entity(&entity).context("Spotify didn't describe that track.")
}

/// The name of the podcast a show or episode link belongs to.
pub fn show_name(http: &Http, link: &SpotifyLink) -> Result<String> {
    let entity = fetch_entity(http, link)?;
    // For both kinds Spotify shows an episode, with the show as its subtitle.
    text(&entity, "subtitle")
        .or_else(|| text(&entity, "title"))
        .context("Spotify didn't name that podcast.")
}

fn simplified(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Pick the directory entry that is this podcast, if any is.
fn match_podcast(results: &Value, name: &str) -> Option<(String, String)> {
    let wanted = simplified(name);
    let candidates = results["results"].as_array()?.iter().filter_map(|result| {
        let found = result["collectionName"].as_str()?;
        let feed = result["feedUrl"]
            .as_str()
            .filter(|feed| feed.starts_with("http"))?;
        Some((found.to_string(), feed.to_string()))
    });
    // An exact name is the only match safe enough to subscribe to unasked.
    candidates
        .into_iter()
        .find(|(found, _)| simplified(found) == wanted)
        .map(|(found, feed)| (feed, found))
}

/// Look a podcast up by name in Apple's public podcast directory, which
/// lists the feed addresses that Spotify does not show.
/// Returns the feed address and the name it is listed under.
pub fn find_podcast_feed(http: &Http, name: &str) -> Result<Option<(String, String)>> {
    let term: String = url::form_urlencoded::byte_serialize(name.as_bytes()).collect();
    let url = format!(
        "https://itunes.apple.com/search?media=podcast&entity=podcast&limit=10&term={term}"
    );
    let found = http.fetch_ok(&url, 2 * 1024 * 1024)?;
    let results: Value = serde_json::from_slice(&found.body)
        .context("the podcast directory sent something unexpected")?;
    Ok(match_podcast(&results, name))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link(kind: SpotifyKind, id: &str) -> Option<SpotifyLink> {
        Some(SpotifyLink {
            kind,
            id: id.to_string(),
        })
    }

    #[test]
    fn links_in_every_shape() {
        use SpotifyKind::*;
        let id = "37i9dQZF1DXcBWIGoYBM5M";
        assert_eq!(
            SpotifyLink::parse(&format!("https://open.spotify.com/playlist/{id}?si=abc123")),
            link(Playlist, id)
        );
        assert_eq!(
            SpotifyLink::parse(&format!("https://open.spotify.com/intl-de/track/{id}")),
            link(Track, id)
        );
        assert_eq!(
            SpotifyLink::parse(&format!("https://open.spotify.com/embed/album/{id}")),
            link(Album, id)
        );
        assert_eq!(
            SpotifyLink::parse(&format!("spotify:show:{id}")),
            link(Show, id)
        );
        assert_eq!(
            SpotifyLink::parse(&format!(" https://open.spotify.com/episode/{id} ")),
            link(Episode, id)
        );
        assert_eq!(
            SpotifyLink::parse("https://open.spotify.com/artist/abcdefghijkl"),
            None
        );
        assert_eq!(
            SpotifyLink::parse("https://open.spotify.com/playlist/"),
            None
        );
        assert_eq!(
            SpotifyLink::parse("https://example.com/playlist/abcdefghijkl"),
            None
        );
        assert_eq!(SpotifyLink::parse("spotify:track:bad id!"), None);
        assert_eq!(
            link(Album, id).unwrap().url(),
            format!("https://open.spotify.com/album/{id}")
        );
    }

    fn page(entity: &str) -> String {
        format!(
            r#"<html><head></head><body><script id="__NEXT_DATA__" type="application/json">{{"props":{{"pageProps":{{"state":{{"data":{{"entity":{entity}}}}}}}}}}}</script></body></html>"#
        )
    }

    #[test]
    fn a_playlist_page_becomes_a_track_list() {
        let html = page(
            r#"{"type":"playlist","name":"Road Trip","title":"Road Trip","subtitle":"someone",
                "coverArt":{"sources":[{"url":"https://img/small"}]},
                "visualIdentity":{"image":[{"url":"https://img/64","maxWidth":64},{"url":"https://img/640","maxWidth":640}]},
                "trackList":[
                  {"uri":"spotify:track:AAAAAAAAAAAAAAAAAAAAAA","title":"First Song","subtitle":"Artist A, Artist B","duration":227986,"entityType":"track"},
                  {"uri":"spotify:episode:BBBBBBBBBBBBBBBBBBBBBB","title":"A podcast episode","subtitle":"Show","duration":1000,"entityType":"episode"},
                  {"uri":"spotify:track:CCCCCCCCCCCCCCCCCCCCCC","title":"Second Song","subtitle":"Artist C","duration":0,"entityType":"track"}
                ]}"#,
        );
        let entity = entity_from_html(&html).unwrap();
        let collection = collection_from_entity(&entity, false).unwrap();
        assert_eq!(collection.title, "Road Trip");
        assert_eq!(collection.by.as_deref(), Some("someone"));
        assert_eq!(collection.cover.as_deref(), Some("https://img/640"));
        assert_eq!(
            collection.tracks.len(),
            2,
            "podcast episodes in a playlist are skipped"
        );
        assert_eq!(
            collection.tracks[0],
            Track {
                id: "AAAAAAAAAAAAAAAAAAAAAA".into(),
                title: "First Song".into(),
                artist: "Artist A, Artist B".into(),
                duration_secs: Some(228),
            }
        );
        assert_eq!(collection.tracks[1].duration_secs, None);
        assert_eq!(
            collection.tracks[0].url(),
            "https://open.spotify.com/track/AAAAAAAAAAAAAAAAAAAAAA"
        );
    }

    #[test]
    fn a_track_page_names_its_artists() {
        let html = page(
            r#"{"type":"track","name":"A Song","uri":"spotify:track:AAAAAAAAAAAAAAAAAAAAAA","title":"A Song",
                "artists":[{"name":"One"},{"name":"Two"}],"duration":207959}"#,
        );
        let track = track_from_entity(&entity_from_html(&html).unwrap()).unwrap();
        assert_eq!(track.title, "A Song");
        assert_eq!(track.artist, "One, Two");
        assert_eq!(track.duration_secs, Some(208));
    }

    #[test]
    fn refusals_are_passed_on_in_spotifys_words() {
        let refused = r#"<script id="__NEXT_DATA__" type="application/json">{"props":{"pageProps":{"status":403,"title":"Sorry, that's not currently available in your region."}}}</script>"#;
        let error = entity_from_html(refused).unwrap_err().to_string();
        assert!(
            error.contains("not currently available in your region"),
            "{error}"
        );
        assert!(entity_from_html("<html>nothing here</html>").is_err());
        let empty = page(r#"{"type":"playlist","title":"Empty","trackList":[]}"#);
        assert!(collection_from_entity(&entity_from_html(&empty).unwrap(), false).is_err());
    }

    #[test]
    fn podcasts_are_matched_by_exact_name_only() {
        let results: Value = serde_json::from_str(
            r#"{"results":[
                {"collectionName":"The Example Show Fan Recap","feedUrl":"https://fans.example/feed"},
                {"collectionName":"The Example Show","feedUrl":"https://example.com/feed.xml"},
                {"collectionName":"No Feed Here"}
            ]}"#,
        )
        .unwrap();
        assert_eq!(
            match_podcast(&results, "the example show!"),
            Some((
                "https://example.com/feed.xml".into(),
                "The Example Show".into()
            ))
        );
        assert_eq!(match_podcast(&results, "Example"), None);
        assert_eq!(match_podcast(&results, "No Feed Here"), None);
    }
}
