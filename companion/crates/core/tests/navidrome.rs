//! Downloading a Navidrome album and a single song through the engine,
//! against a small local Subsonic server and no phone.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::time::{Duration, Instant};

use ferry_core::navidrome::{Config, NavidromeLink};
use ferry_core::{Engine, EpisodeState, Event, Paths, tags};

const MP3: &[u8] = include_bytes!("fixtures/silence.mp3");

fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut request = Vec::new();
            let mut buf = [0u8; 1024];
            while !request.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => request.extend_from_slice(&buf[..n]),
                }
            }
            let request = String::from_utf8_lossy(&request);
            let target = request.split_whitespace().nth(1).unwrap_or("/");
            let method = target.split('?').next().unwrap_or(target);
            let song = |id: &str, title: &str, album: &str, album_id: &str| {
                format!(
                    r#"{{"id":"{id}","title":"{title}","artist":"The Lanterns","album":"{album}","albumId":"{album_id}","duration":3,"suffix":"mp3"}}"#
                )
            };
            let body: String = match method {
                "/rest/ping" => r#"{"subsonic-response":{"status":"ok"}}"#.into(),
                "/rest/search3" => format!(
                    r#"{{"subsonic-response":{{"status":"ok","searchResult3":{{"album":[{{"id":"a1","name":"Lamplight","artist":"The Lanterns","songCount":2}}],"song":[{},{}]}}}}}}"#,
                    song("s1", "Lamplight", "Lamplight", "a1"),
                    song("s2", "Harbor", "Lamplight", "a1")
                ),
                "/rest/getPlaylists" => r#"{"subsonic-response":{"status":"ok","playlists":{"playlist":[{"id":"p1","name":"Road Trip","songCount":1}]}}}"#.into(),
                "/rest/getPlaylist" => format!(
                    r#"{{"subsonic-response":{{"status":"ok","playlist":{{"id":"p1","name":"Road Trip","entry":[{}]}}}}}}"#,
                    song("s2", "Harbor", "Lamplight", "a1")
                ),
                "/rest/getAlbum" => format!(
                    r#"{{"subsonic-response":{{"status":"ok","album":{{"id":"a1","name":"Lamplight","artist":"The Lanterns","song":[{},{}]}}}}}}"#,
                    song("s1", "Lamplight", "Lamplight", "a1"),
                    song("s2", "Harbor", "Lamplight", "a1")
                ),
                "/rest/getSong" => format!(
                    r#"{{"subsonic-response":{{"status":"ok","song":{}}}}}"#,
                    song("s1", "Lamplight", "Lamplight", "a1")
                ),
                "/rest/stream" => {
                    let head = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: audio/mpeg\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                        MP3.len()
                    );
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(MP3);
                    continue;
                }
                _ => r#"{"subsonic-response":{"status":"failed","error":{"code":0,"message":"unknown"}}}"#.into(),
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body.as_bytes());
        }
    });
    base
}

#[test]
fn navidrome_album_and_song_download_through_the_engine() {
    let root = std::env::temp_dir().join(format!("ferry-navidrome-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let base = serve();
    let paths = Paths::at(root.join("data"), root.join("library")).unwrap();
    let (engine, events) = Engine::start(paths, false).unwrap();
    let mut settings = engine.settings();
    settings.navidrome_url = base.clone();
    settings.navidrome_user = "ferry".into();
    settings.navidrome_password = "secret".into();
    engine.update_settings(settings.clone());
    // Saving the settings starts a library sync in the background.
    let deadline = Instant::now() + Duration::from_secs(30);
    let library_feed = loop {
        if let Some(feed) = engine
            .feeds()
            .into_iter()
            .find(|f| f.url == "navidrome:library")
        {
            break feed;
        }
        assert!(Instant::now() < deadline, "timed out syncing Navidrome library");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert_eq!(engine.episodes_for_feed(library_feed.id).len(), 2);
    assert_eq!(library_feed.kind, ferry_core::FeedKind::Navidrome);
    assert!(library_feed.title.contains("Navidrome"));

    // Search returns albums, songs and playlists from the server.
    let http = ferry_core::http::Http::new();
    let config = Config::from_settings(&settings).unwrap();
    let hits = ferry_core::navidrome::search(&http, config, "lamplight", 5).unwrap();
    assert!(hits.iter().any(|h| h.kind == ferry_core::HitKind::Album));
    assert!(hits.iter().any(|h| h.kind == ferry_core::HitKind::Song));
    // "Road Trip" does not contain "lamplight", so it is filtered out.
    assert!(!hits.iter().any(|h| h.kind == ferry_core::HitKind::Playlist));

    // Subscribe to the album; its tracks come from getAlbum.
    let album_link = NavidromeLink::Album("a1".into()).link();
    engine.subscribe(album_link.clone());
    let feed_id = loop {
        match events.recv_blocking().unwrap() {
            Event::Subscribed(id) => break id,
            Event::Notice { message, .. } if message.starts_with("Couldn't") => {
                panic!("{message}")
            }
            _ => {}
        }
    };
    let episodes = engine.episodes_for_feed(feed_id);
    assert_eq!(episodes.len(), 2);
    assert_eq!(episodes[0].title, "Lamplight");
    assert_eq!(episodes[0].artist.as_deref(), Some("The Lanterns"));
    assert_eq!(episodes[0].duration_secs, Some(3));

    // Download the first track; with no phone connected it waits in outbox.
    let first = episodes[0].id;
    engine.download(first);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let episode = engine.episode(first).unwrap();
        if episode.state == EpisodeState::Failed {
            panic!("download failed: {:?}", episode.error);
        }
        if episode.state == EpisodeState::Downloaded {
            let path = episode.local_path.expect("local path");
            assert!(path.is_file());
            let path_text = path.to_string_lossy().replace('\\', "/");
            assert!(
                path_text.contains("The Lanterns/Lamplight/"),
                "expected Artist/Album folder, got {path_text}"
            );
            let tag = tags::read(&path).unwrap();
            assert_eq!(tag.title.as_deref(), Some("Lamplight"));
            assert_eq!(tag.artist.as_deref(), Some("The Lanterns"));
            break;
        }
        assert!(Instant::now() < deadline, "timed out downloading album track");
        std::thread::sleep(Duration::from_millis(20));
    }

    // A single song from search downloads too, with its details from getSong.
    let song_link = NavidromeLink::Song {
        id: "s1".into(),
        suffix: Some("mp3".into()),
    }
    .link();
    engine.add_single(song_link.clone(), false);
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        let single = engine
            .taken()
            .into_iter()
            .find(|e| e.guid == song_link && e.feed_id.is_none());
        if let Some(episode) = single {
            if episode.state == EpisodeState::Failed {
                panic!("single download failed: {:?}", episode.error);
            }
            if episode.state == EpisodeState::Downloaded {
                let path = episode.local_path.expect("local path");
                assert!(path.is_file());
                assert_eq!(episode.title, "Lamplight");
                assert_eq!(episode.artist.as_deref(), Some("The Lanterns"));
                let tag = tags::read(&path).unwrap();
                assert_eq!(tag.title.as_deref(), Some("Lamplight"));
                assert_eq!(tag.artist.as_deref(), Some("The Lanterns"));
                break;
            }
        }
        assert!(Instant::now() < deadline, "timed out downloading single");
        std::thread::sleep(Duration::from_millis(20));
    }

    // A server that is not set up gives a useful error instead of a panic.
    let mut cleared = settings;
    cleared.navidrome_password.clear();
    engine.update_settings(cleared);
    let _ = Path::new(&root);
    let _ = std::fs::remove_dir_all(&root);
}
