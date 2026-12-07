//! The whole journey, without the internet or a real phone: a feed served
//! from this machine, and a folder standing in for the phone (`fake-adb`).
//!
//! One test, because the pretend phone is chosen through environment
//! variables, which belong to the whole process.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use async_channel::Receiver;
use ferry_core::{DeviceStatus, Engine, Episode, EpisodeState, Event, Paths, tags};

const MP3: &[u8] = include_bytes!("fixtures/silence.mp3");
const SHOW: &str = "Harbour Radio";

/// A tiny web server: `/feed.xml` is a podcast with two episodes, anything
/// ending in `.mp3` is two seconds of silence.
fn serve() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let feed = format!(
        r#"<?xml version="1.0"?>
<rss version="2.0"><channel>
  <title>{SHOW}</title><link>{base}/</link><description>Test</description>
  <item><title>First: the tide</title><guid>one</guid>
    <pubDate>Sat, 14 Nov 2026 02:52:01 +0000</pubDate>
    <enclosure url="{base}/one.mp3" length="{len}" type="audio/mpeg"/></item>
  <item><title>Second</title><guid>two</guid>
    <pubDate>Sun, 01 Nov 2026 08:00:00 +0000</pubDate>
    <enclosure url="{base}/two.mp3" length="{len}" type="audio/mpeg"/></item>
</channel></rss>"#,
        len = MP3.len()
    );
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
            let path = request.split_whitespace().nth(1).unwrap_or("/");
            if path == "/missing.mp3" {
                let _ = stream.write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
                continue;
            }
            let (kind, body): (&str, &[u8]) = if path.ends_with(".mp3") {
                ("audio/mpeg", MP3)
            } else {
                ("application/rss+xml", feed.as_bytes())
            };
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body);
        }
    });
    base
}

struct World {
    engine: Engine,
    events: Receiver<Event>,
    phone: PathBuf,
    data: PathBuf,
}

impl World {
    fn plug_in(&self) {
        std::fs::write(self.phone.join(".connected"), b"").unwrap();
        assert!(matches!(
            self.engine.check_device(),
            DeviceStatus::Connected(_)
        ));
        self.settle();
    }

    fn unplug(&self) {
        std::fs::remove_file(self.phone.join(".connected")).unwrap();
        assert_eq!(self.engine.check_device(), DeviceStatus::Disconnected);
    }

    /// Wait until `ready` holds, failing the test if it never does.
    fn until(&self, what: &str, ready: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(30);
        while !ready() {
            assert!(Instant::now() < deadline, "timed out waiting for: {what}");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Let downloads, sends and syncs that are under way finish.
    fn settle(&self) {
        let mut quiet_since = Instant::now();
        while quiet_since.elapsed() < Duration::from_millis(400) {
            if self.engine.is_busy() {
                quiet_since = Instant::now();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    fn episode(&self, id: i64) -> Episode {
        self.engine.episode(id).expect("the episode exists")
    }

    /// Fetch an episode and wait for the download (not the send) to finish.
    fn download(&self, id: i64) {
        self.engine.download(id);
        self.until("the download", || {
            let episode = self.episode(id);
            assert_ne!(episode.state, EpisodeState::Failed, "{:?}", episode.error);
            !episode.state.is_busy()
                && (episode.on_device() || episode.state == EpisodeState::Downloaded)
        });
    }

    /// The files in the phone's Podcasts folder (where a show's episodes
    /// go), as paths relative to it.
    fn on_phone(&self) -> Vec<String> {
        self.files_in("Podcasts")
    }

    /// The files in one of the phone's top-level folders.
    fn files_in(&self, top: &str) -> Vec<String> {
        let top = self.phone.join("storage/emulated/0").join(top);
        let mut found = Vec::new();
        let mut folders = vec![top.clone()];
        while let Some(folder) = folders.pop() {
            let Ok(entries) = std::fs::read_dir(&folder) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if entry.file_name().to_string_lossy().starts_with('.') {
                    continue;
                }
                if path.is_dir() {
                    folders.push(path);
                } else {
                    found.push(
                        path.strip_prefix(&top)
                            .unwrap()
                            .to_string_lossy()
                            .replace('\\', "/"),
                    );
                }
            }
        }
        found.sort();
        found
    }

    fn phone_file(&self, relative: &str) -> PathBuf {
        self.phone
            .join("storage/emulated/0/Podcasts")
            .join(relative)
    }

    /// Audio files Ferry is holding on this computer.
    fn held_here(&self) -> Vec<PathBuf> {
        fn walk(dir: &Path, found: &mut Vec<PathBuf>) {
            for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, found);
                } else if path.extension().is_some_and(|e| e == "mp3") {
                    found.push(path);
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.data.join("outbox"), &mut found);
        found
    }

    fn subscribe(&self, url: &str) -> i64 {
        self.engine.subscribe(url.to_string());
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            assert!(Instant::now() < deadline, "timed out subscribing");
            match self.events.try_recv() {
                Ok(Event::Subscribed(id)) => return id,
                Ok(Event::Notice { message, .. }) if message.starts_with("Couldn't") => {
                    panic!("{message}")
                }
                Ok(_) => {}
                Err(_) => std::thread::sleep(Duration::from_millis(20)),
            }
        }
    }
}

#[test]
fn audio_goes_straight_to_the_phone_and_stays_in_step_with_it() {
    let root = std::env::temp_dir().join(format!("ferry-phone-test-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let phone = root.join("phone");
    let data = root.join("data");
    std::fs::create_dir_all(&phone).unwrap();
    let fake_adb = Path::new(env!("CARGO_BIN_EXE_fake-adb"));
    // SAFETY: set before any other thread exists in this test process.
    unsafe {
        std::env::set_var("FERRY_ADB", fake_adb);
        std::env::set_var("FAKE_PHONE_DIR", &phone);
    }

    let base = serve();
    let paths = Paths::at(data.clone(), root.join("library")).unwrap();
    let (engine, events) = Engine::start(paths, false).unwrap();
    let world = World {
        engine,
        events,
        phone,
        data,
    };
    let engine = &world.engine;
    assert_eq!(engine.check_device(), DeviceStatus::Disconnected);

    // ---- subscribe ------------------------------------------------------
    let feed = world.subscribe(&format!("{base}/feed.xml"));
    let episodes = engine.episodes_for_feed(feed);
    assert_eq!(episodes.len(), 2);
    let (first, second) = (episodes[0].id, episodes[1].id);
    assert_eq!(episodes[0].title, "First: the tide");
    assert_eq!(episodes[0].duration_secs, None, "the feed gives no lengths");

    // ---- download while the phone is away: it waits ---------------------
    world.download(first);
    let waiting = world.episode(first);
    assert!(waiting.waiting_for_device());
    assert_eq!(
        waiting.duration_secs,
        Some(2),
        "the file's own length is recorded"
    );
    let held = world.held_here();
    assert_eq!(held.len(), 1);
    assert_eq!(
        held[0].file_name().unwrap().to_str().unwrap(),
        "First- the tide.mp3",
        "no date in the name unless asked for"
    );
    let tagged = tags::read(&held[0]).unwrap();
    assert_eq!(tagged.title.as_deref(), Some("First: the tide"));
    assert_eq!(tagged.artist.as_deref(), Some(SHOW));
    assert_eq!(tagged.album.as_deref(), Some(SHOW));
    assert!(world.on_phone().is_empty());
    assert_eq!(engine.pending_for_device().len(), 1);

    // ---- plug in: it is sent, and the copy here is let go ---------------
    world.plug_in();
    world.until("the waiting episode to be sent", || {
        world.episode(first).on_device()
    });
    world.settle();
    assert_eq!(world.on_phone(), [format!("{SHOW}/First- the tide.mp3")]);
    assert!(
        world.held_here().is_empty(),
        "nothing is kept on the computer"
    );
    let sent = world.episode(first);
    assert_eq!(sent.state, EpisodeState::Available);
    assert_eq!(sent.local_path, None);
    assert!(engine.pending_for_device().is_empty());
    assert_eq!(engine.taken().len(), 1);

    // ---- download with the phone connected: one step --------------------
    world.download(second);
    world.until("the second episode to arrive", || {
        world.episode(second).on_device()
    });
    world.settle();
    assert_eq!(
        world.on_phone(),
        [
            format!("{SHOW}/First- the tide.mp3"),
            format!("{SHOW}/Second.mp3")
        ]
    );
    assert!(world.held_here().is_empty());

    // ---- unplugged: what is on the phone is still known ------------------
    world.unplug();
    let remembered = engine.taken();
    assert_eq!(remembered.len(), 2);
    assert!(remembered.iter().all(Episode::on_device));

    // ---- remove while unplugged: remembered, done on reconnect ----------
    engine.remove_from_device(first);
    world.until("the removal to be noted", || {
        world.episode(first).remove_pending
    });
    assert!(
        world.episode(first).on_device(),
        "it is still there for now"
    );
    assert_eq!(world.on_phone().len(), 2);

    // Changing one's mind before then is possible.
    engine.keep_on_device(first);
    assert!(!world.episode(first).remove_pending);
    engine.remove_from_device(first);
    world.until("the removal to be noted again", || {
        world.episode(first).remove_pending
    });

    world.plug_in();
    assert_eq!(world.on_phone(), [format!("{SHOW}/Second.mp3")]);
    let removed = world.episode(first);
    assert!(!removed.on_device());
    assert!(!removed.remove_pending);
    assert_eq!(engine.taken().len(), 1);

    // ---- deleted on the phone itself: noticed at the next connection ----
    world.unplug();
    std::fs::remove_file(world.phone_file(&format!("{SHOW}/Second.mp3"))).unwrap();
    assert!(world.episode(second).on_device(), "not known yet");
    world.plug_in();
    assert!(!world.episode(second).on_device());
    assert!(engine.taken().is_empty());

    // ---- remove while connected: immediately, and the folder is tidied --
    world.download(first);
    world.until("the episode to arrive again", || {
        world.episode(first).on_device()
    });
    world.settle();
    engine.remove_from_device(first);
    world.until("the immediate removal", || {
        !world.episode(first).on_device()
    });
    assert!(world.on_phone().is_empty());
    assert!(
        !world.phone_file(SHOW).exists(),
        "an emptied show folder is removed"
    );
    assert!(
        world.phone_file("").is_dir(),
        "the Podcasts folder itself is never removed"
    );

    // ---- turning dates on renames what is already on the phone ----------
    world.download(first);
    world.until("the episode to arrive once more", || {
        world.episode(first).on_device()
    });
    world.settle();
    let mut settings = engine.settings();
    settings.date_prefix_titles = true;
    engine.update_settings(settings);
    let dated = format!("{SHOW}/2026-11-14 First- the tide.mp3");
    world.until("the file on the phone to be renamed", || {
        world.on_phone() == [dated.clone()]
    });
    world.settle();
    assert_eq!(
        tags::read(&world.phone_file(&dated))
            .unwrap()
            .title
            .as_deref(),
        Some("2026-11-14 First: the tide")
    );
    assert_eq!(
        world.episode(first).device_path.as_deref(),
        Some(format!("/storage/emulated/0/Podcasts/{dated}").as_str())
    );

    // ...and turning them off again takes them back out.
    let mut settings = engine.settings();
    settings.date_prefix_titles = false;
    engine.update_settings(settings);
    let plain = format!("{SHOW}/First- the tide.mp3");
    world.until("the date to be removed again", || {
        world.on_phone() == [plain.clone()]
    });
    world.settle();
    assert_eq!(
        tags::read(&world.phone_file(&plain))
            .unwrap()
            .title
            .as_deref(),
        Some("First: the tide")
    );

    // ---- a file waiting here is renamed here, then sent under its new name
    world.unplug();
    world.download(second);
    assert!(world.episode(second).waiting_for_device());
    let mut settings = engine.settings();
    settings.date_prefix_titles = true;
    engine.update_settings(settings);
    world.until("the waiting file to be renamed", || {
        world
            .held_here()
            .iter()
            .any(|path| path.file_name().unwrap() == "2026-11-01 Second.mp3")
    });
    world.plug_in();
    world.until("everything to be on the phone, dated", || {
        world.on_phone()
            == [
                format!("{SHOW}/2026-11-01 Second.mp3"),
                format!("{SHOW}/2026-11-14 First- the tide.mp3"),
            ]
    });
    world.settle();
    assert!(world.held_here().is_empty());

    // ---- keeping copies: the file stays here as well --------------------
    engine.remove_from_device(second);
    world.until("the removal", || !world.episode(second).on_device());
    let library = root.join("library");
    let mut settings = engine.settings();
    settings.keep_local_copy = true;
    settings.library_dir = library.clone();
    engine.update_settings(settings);
    world.download(second);
    world.until("the kept episode to arrive", || {
        world.episode(second).on_device()
    });
    world.settle();
    let kept = world.episode(second);
    assert_eq!(kept.state, EpisodeState::Downloaded);
    assert_eq!(
        kept.local_path.as_deref(),
        Some(library.join(SHOW).join("2026-11-01 Second.mp3").as_path())
    );
    assert!(kept.local_path.unwrap().is_file());
    assert!(
        engine.pending_for_device().is_empty(),
        "it is not sent twice"
    );

    // Deleting it on the phone is not a request to have it sent again,
    // even though a copy is still here.
    world.unplug();
    std::fs::remove_file(world.phone_file(&format!("{SHOW}/2026-11-01 Second.mp3"))).unwrap();
    world.plug_in();
    world.settle();
    let deleted_there = world.episode(second);
    assert!(!deleted_there.on_device());
    assert!(
        !deleted_there.waiting_for_device(),
        "it must not be re-sent"
    );
    assert!(
        library.join(SHOW).join("2026-11-01 Second.mp3").is_file(),
        "the kept copy stays in the library folder"
    );
    assert!(
        !world
            .on_phone()
            .contains(&format!("{SHOW}/2026-11-01 Second.mp3"))
    );

    // ---- with automatic sending off, nothing moves until asked ----------
    engine.remove_from_device(first);
    world.until("the removal", || !world.episode(first).on_device());
    let mut settings = engine.settings();
    settings.auto_send = false;
    engine.update_settings(settings);
    world.download(first);
    world.settle();
    assert!(world.episode(first).waiting_for_device());
    engine.send_now();
    assert!(world.episode(first).on_device());

    // ---- over Wi-Fi ------------------------------------------------------
    let marker = |name: &str| world.phone.join(name);
    let over_wifi = || match engine.check_device() {
        DeviceStatus::Connected(info) => info.over_wifi(),
        _ => false,
    };
    std::fs::write(marker(".wifi"), b"").unwrap();
    world.unplug();
    world.plug_in();
    assert!(!marker(".tcpip").exists(), "nothing is set up unless asked");

    // Turning it on with the phone on the cable sets the phone up.
    let mut settings = engine.settings();
    settings.wifi = true;
    settings.auto_send = true;
    engine.update_settings(settings);
    world.settle();
    assert!(marker(".tcpip").exists());
    assert_eq!(engine.wifi_address().as_deref(), Some("192.168.0.50:5555"));
    assert!(!over_wifi(), "the cable is preferred while it is there");

    // Without the cable the phone is still reached, and things still go.
    std::fs::remove_file(marker(".connected")).unwrap();
    assert!(over_wifi());
    world.settle();
    engine.remove_from_device(first);
    world.until("the removal over Wi-Fi", || {
        !world.episode(first).on_device()
    });
    world.download(first);
    world.until("the send over Wi-Fi", || world.episode(first).on_device());

    // The phone leaves the network and comes back.
    std::fs::remove_file(marker(".wifi")).unwrap();
    assert_eq!(engine.check_device(), DeviceStatus::Disconnected);
    std::fs::write(marker(".wifi"), b"").unwrap();
    assert!(over_wifi());

    // A restarted phone stops listening until it has been on the cable.
    std::fs::remove_file(marker(".tcpip")).unwrap();
    assert_eq!(engine.check_device(), DeviceStatus::Disconnected);
    world.plug_in();
    assert!(marker(".tcpip").exists());
    std::fs::remove_file(marker(".connected")).unwrap();
    assert!(over_wifi());

    // ---- Music and Podcasts ---------------------------------------------
    // With sorting off everything lives in Music, and what is already on
    // the phone is moved there; turning it back on moves it back.
    world.plug_in();
    world.settle();
    let there = world.on_phone();
    assert_eq!(there.len(), 1);
    let mut settings = engine.settings();
    settings.device_categories = false;
    engine.update_settings(settings);
    world.until("the episode to move to Music", || {
        world.files_in("Music") == there
    });
    world.settle();
    assert!(world.on_phone().is_empty());
    assert!(!world.phone_file(SHOW).exists(), "no empty folder is left");
    assert!(
        world
            .episode(first)
            .device_path
            .is_some_and(|path| path.starts_with("/storage/emulated/0/Music/"))
    );

    let mut settings = engine.settings();
    settings.device_categories = true;
    engine.update_settings(settings);
    world.until("the episode to move back to Podcasts", || {
        world.on_phone() == there
    });
    world.settle();
    assert!(world.files_in("Music").is_empty());
    assert!(world.episode(first).on_device());

    // ---- a reply from the phone that is cut short forgets nothing --------
    std::fs::remove_file(marker(".wifi")).unwrap();
    world.unplug();
    std::fs::write(marker(".cutoff"), b"").unwrap();
    std::fs::write(marker(".connected"), b"").unwrap();
    engine.check_device();
    world.settle();
    assert!(
        world.episode(first).on_device(),
        "an empty answer is not an empty phone"
    );
    std::fs::remove_file(marker(".cutoff")).unwrap();
    world.unplug();

    // ---- a locked phone right after reboot forgets nothing --------------
    std::fs::write(marker(".locked"), b"").unwrap();
    std::fs::write(marker(".connected"), b"").unwrap();
    engine.check_device();
    world.settle();
    assert!(
        world.episode(first).on_device(),
        "locked storage before first unlock must not wipe records"
    );
    std::fs::remove_file(marker(".locked")).unwrap();
    world.unplug();

    // ---- episodes and standalone files on the phone are all noticed -----
    assert!(!world.episode(second).on_device());
    let copy = library.join(SHOW).join("2026-11-01 Second.mp3");
    let by_hand = world.phone_file(&format!("{SHOW}/Second.mp3"));
    std::fs::copy(&copy, &by_hand).unwrap();
    // Something Ferry did not create is left untouched on disk AND listed.
    std::fs::copy(
        &copy,
        world.phone_file(&format!("{SHOW}/Something else.mp3")),
    )
    .unwrap();
    // A single in Music/Singles (e.g. a song whose record was lost) comes back
    // with its artist and title, while Android's hidden thumbnail metadata is ignored.
    let singles_dir = world.phone.join("storage/emulated/0/Music/Singles");
    std::fs::create_dir_all(&singles_dir).unwrap();
    std::fs::copy(&copy, singles_dir.join("Bazzi - Mine.mp3")).unwrap();
    let thumbs_dir = world.phone.join("storage/emulated/0/Music/.thumbnails");
    std::fs::create_dir_all(&thumbs_dir).unwrap();
    std::fs::write(thumbs_dir.join(".nomedia"), b"").unwrap();

    world.plug_in();
    world.until("the episode to be found and given its date", || {
        world.episode(second).device_path.as_deref()
            == Some(format!("/storage/emulated/0/Podcasts/{SHOW}/2026-11-01 Second.mp3").as_str())
    });
    world.settle();
    let taken = engine.taken();
    assert_eq!(taken.len(), 4, "all four audio files on the phone appear");
    assert!(
        world
            .on_phone()
            .contains(&format!("{SHOW}/Something else.mp3")),
        "unrecognised files stay untouched on disk"
    );
    let single = taken
        .iter()
        .find(|e| e.title == "Mine")
        .expect("the Music/Singles file was adopted");
    assert_eq!(single.show, "Bazzi");
    assert!(single.on_device());
    assert!(
        !taken.iter().any(|e| e.title.contains("nomedia")),
        "hidden Android files are ignored"
    );
    // An adopted standalone file can be removed from the phone normally.
    let single_id = single.id;
    engine.remove_from_device(single_id);
    world.until("the adopted single to be deleted", || {
        engine.episode(single_id).is_none()
    });
    assert!(!singles_dir.join("Bazzi - Mine.mp3").exists());

    // ---- a renamed file on the phone matches by exact byte size ---------
    // Simulate an episode Ferry downloaded previously whose title later
    // changed on YouTube, leaving a differently named file of the exact
    // same byte size on the phone.
    let mut settings = engine.settings();
    settings.date_prefix_titles = false;
    engine.update_settings(settings);
    world.settle();
    world.unplug();
    // Remove `second` from phone, re-sync so Ferry forgets it, then drop a
    // differently named copy with the exact downloaded size back on the phone.
    let renamed_copy = world.phone_file(&format!("{SHOW}/Old YouTube Title.mp3"));
    std::fs::remove_file(world.phone_file(&format!("{SHOW}/Second.mp3"))).unwrap();
    world.plug_in();
    assert!(!world.episode(second).on_device());
    world.unplug();
    std::fs::copy(&copy, &renamed_copy).unwrap();
    world.plug_in();
    world.settle();
    assert_eq!(
        world.episode(second).device_path.as_deref(),
        Some(format!("/storage/emulated/0/Podcasts/{SHOW}/Old YouTube Title.mp3").as_str()),
        "matched by exact downloaded size and not needlessly re-uploaded"
    );
    assert!(renamed_copy.exists());

    // ---- failed downloads can be deleted individually or all at once ----
    engine.add_single(format!("{base}/missing.mp3"), true);
    world.until("the missing one-off to fail", || {
        engine
            .taken()
            .iter()
            .any(|e| e.state == EpisodeState::Failed)
    });
    let failed_single = engine
        .taken()
        .into_iter()
        .find(|e| e.state == EpisodeState::Failed)
        .unwrap();
    engine.delete_local(failed_single.id);
    assert!(
        engine.episode(failed_single.id).is_none(),
        "deleting a failed one-off removes it"
    );
    engine.add_single(format!("{base}/missing.mp3"), true);
    world.until("the failed one-off to fail again", || {
        engine
            .taken()
            .iter()
            .any(|e| e.state == EpisodeState::Failed)
    });
    engine.clear_failed();
    assert!(
        !engine
            .taken()
            .iter()
            .any(|e| e.state == EpisodeState::Failed),
        "clear_failed removes all failed entries"
    );

    // ---- playlists sync as .m3u8 and deduplicate shared tracks ----------
    let pl_id = engine.create_playlist("Favorites".into()).unwrap();
    engine.add_to_playlist(pl_id, second);
    world.settle();
    let pl_file = world
        .phone
        .join("storage/emulated/0/Music/Playlists/Favorites.m3u8");
    assert!(pl_file.exists(), "playlist .m3u8 should be pushed to phone");
    let m3u = std::fs::read_to_string(&pl_file).unwrap();
    assert!(m3u.starts_with("#EXTM3U\n"));
    let second_path = world.episode(second).device_path.unwrap();
    assert_eq!(
        ferry_core::playlist::parse_m3u8(&m3u),
        vec![second_path.clone()]
    );

    // Renaming a playlist replaces the old .m3u8 file on the phone.
    engine.rename_playlist(pl_id, "Road Trip".into());
    world.settle();
    assert!(!pl_file.exists(), "old playlist file should be removed");
    let renamed_pl_file = world
        .phone
        .join("storage/emulated/0/Music/Playlists/Road Trip.m3u8");
    assert!(
        renamed_pl_file.exists(),
        "renamed playlist file should exist"
    );

    // Removing a track from a playlist updates the .m3u8 without deleting the MP3.
    engine.remove_from_playlist(pl_id, second);
    world.settle();
    assert!(
        world.episode(second).on_device(),
        "removing from a playlist must keep the audio file on the phone"
    );
    let m3u_empty = std::fs::read_to_string(&renamed_pl_file).unwrap();
    assert!(ferry_core::playlist::parse_m3u8(&m3u_empty).is_empty());

    // Deleting the playlist removes its .m3u8 file from the phone.
    engine.delete_playlist(pl_id);
    world.settle();
    assert!(
        !renamed_pl_file.exists(),
        "deleted playlist .m3u8 should be removed"
    );

    // ---- playback state mirrored from Kompakt Music is read on sync -----
    let state_json = serde_json::json!({
        second_path.clone(): { "listened": true, "position_ms": 0 }
    });
    let state_file = world
        .phone
        .join("storage/emulated/0/Music/.kompakt-music-state.json");
    std::fs::create_dir_all(state_file.parent().unwrap()).unwrap();
    std::fs::write(&state_file, state_json.to_string()).unwrap();
    engine.sync_device();
    world.settle();
    assert!(
        world.episode(second).listened,
        "listened flag from Kompakt Music should sync into Ferry"
    );

    // Ferry also pushes .ferry-metadata.json with publication dates for on-device items.
    let meta_file = world
        .phone
        .join("storage/emulated/0/Music/.ferry-metadata.json");
    assert!(
        meta_file.exists(),
        "ferry metadata sidecar should be pushed to phone"
    );
    let meta_json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(&meta_file).unwrap()).unwrap();
    assert!(
        meta_json
            .get(&second_path)
            .and_then(|v| v.get("published_at"))
            .is_some(),
        "second episode should have published_at in ferry metadata sidecar"
    );

    let _ = std::fs::remove_dir_all(&root);
}
