//! Drive Ferry's engine from the command line. Meant for testing without
//! the window: every command does one thing and prints what happened.
//!
//! Set `FERRY_DATA_DIR` to keep experiments away from the real library.

use std::time::Duration;

use anyhow::{Context, Result, bail};
use async_channel::Receiver;
use ferry_core::naming::{format_bytes, format_duration};
use ferry_core::{
    DeviceStatus, Engine, Episode, EpisodeState, Event, NoticeKind, Paths, Resolved, ThemeChoice,
    ToolsActivity,
};

const USAGE: &str = "\
ferryctl <command>

  add <link>             subscribe to a feed/playlist, or fetch a single link
  look <link>            show what a link is without adding it
  feeds                  list subscriptions
  episodes <feed> [n]    list a feed's first episodes (default 10)
  taken                  list everything on the phone or on its way there
  refresh                refresh all subscriptions
  download <episode>     fetch one episode (and send it, if the phone is there)
  get <link>             fetch the audio behind a single link
  remove <feed>          unsubscribe
  delete <episode>       delete the copy on this computer
  tools [setup|update]   show, install or update the helper tools
  device                 check the phone and sync with it
  send                   send everything that is waiting
  unsend <episode>       remove an episode from the phone (now, or when it is next connected)
  keep <episode>         take back a removal that has not happened yet
  settings               show settings
  set theme <system|light|dark>
  set library <folder>
  set <subfolders|dates|shorts|copies|autosend> <on|off>";

fn main() {
    if let Err(err) = run() {
        eprintln!("error: {err:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let arg = |index: usize| args.get(index).map(String::as_str);
    let id = |index: usize| -> Result<i64> {
        arg(index)
            .context("missing id")?
            .parse()
            .context("ids are numbers")
    };
    let Some(command) = arg(0) else {
        println!("{USAGE}");
        return Ok(());
    };

    let (engine, events) = Engine::start(Paths::discover()?, false)?;
    // The window keeps an eye on the phone by itself; a one-shot command
    // has to look once, so that what it fetches can go straight on to it.
    if matches!(command, "add" | "get" | "download") {
        engine.check_device();
    }
    match command {
        "search" => {
            let query = std::env::args().skip(2).collect::<Vec<_>>().join(" ");
            engine.search(1, query);
            loop {
                match events.recv_blocking()? {
                    Event::Searched { hits, done, .. } => {
                        for hit in hits {
                            println!(
                                "{:<8} {}  [{}]  {}\n         {}",
                                format!("{:?}", hit.kind),
                                hit.title,
                                hit.by.as_deref().unwrap_or("-"),
                                hit.detail.as_deref().unwrap_or("-"),
                                hit.link
                            );
                        }
                        if done {
                            break;
                        }
                    }
                    _ => continue,
                }
            }
        }
        "look" => {
            let found = resolve(&engine, &events, arg(1).context("missing link")?)?;
            print_resolved(&found);
        }
        "add" => {
            let link = arg(1).context("missing link")?;
            match resolve(&engine, &events, link)? {
                Resolved::Feed(feed) if feed.already_subscribed => {
                    println!("already subscribed to {}", feed.title);
                }
                Resolved::Feed(feed) => {
                    engine.subscribe(feed.url);
                    wait(&events, 60, |event| matches!(event, Event::Subscribed(_)))?;
                    // Pictures and lengths arrive after the subscription itself.
                    settle(&engine, &events);
                    print_feeds(&engine);
                }
                Resolved::Media(media) => {
                    engine.add_single(media.url.clone(), media.direct);
                    let episode = engine
                        .taken()
                        .into_iter()
                        .find(|e| e.guid == media.url)
                        .context("the download was not queued")?;
                    wait_for_download(&engine, &events, episode.id)?;
                }
            }
        }
        "get" => {
            let link = arg(1).context("missing link")?;
            // A song from `search` is already known; anything else is looked up.
            let (url, direct) = if ferry_core::search::SongLink::parse(link).is_some()
                || ferry_core::navidrome::NavidromeLink::parse(link).is_some()
            {
                (link.to_string(), true)
            } else {
                match resolve(&engine, &events, link)? {
                    Resolved::Media(media) => (media.url, media.direct),
                    Resolved::Feed(feed) => bail!("{} is a feed; use `add`", feed.url),
                }
            };
            engine.add_single(url.clone(), direct);
            let episode = engine
                .taken()
                .into_iter()
                .find(|e| e.guid == url)
                .context("the download was not queued")?;
            wait_for_download(&engine, &events, episode.id)?;
        }
        "feeds" => print_feeds(&engine),
        "episodes" => {
            let limit = arg(2).and_then(|n| n.parse().ok()).unwrap_or(10);
            for episode in engine.episodes_for_feed(id(1)?).iter().take(limit) {
                print_episode(episode);
            }
        }
        "taken" => {
            for episode in engine.taken() {
                print_episode(&episode);
            }
        }
        "refresh" => {
            engine.refresh_all();
            wait(&events, 300, |event| matches!(event, Event::Notice { .. }))?;
            print_feeds(&engine);
        }
        "download" => {
            let episode = id(1)?;
            engine.download(episode);
            wait_for_download(&engine, &events, episode)?;
        }
        "remove" => {
            engine.remove_feed(id(1)?);
            print_feeds(&engine);
        }
        "delete" => {
            engine.delete_local(id(1)?);
            println!("deleted");
        }
        "tools" => {
            match arg(1) {
                Some("setup") => {
                    engine.setup_tools();
                    wait(&events, 1800, |event| matches!(event, Event::Notice { .. }))?;
                }
                Some("update") => {
                    engine.update_ytdlp();
                    wait(&events, 600, |event| matches!(event, Event::Notice { .. }))?;
                }
                _ => {}
            }
            let status = engine.check_tools();
            println!(
                "yt-dlp   {}",
                status.ytdlp.as_deref().unwrap_or("not installed")
            );
            println!(
                "ffmpeg   {}",
                if status.ffmpeg {
                    "found"
                } else {
                    "not installed"
                }
            );
            println!(
                "js       {}",
                status.js_runtime.as_deref().unwrap_or("not installed")
            );
            println!(
                "adb      {}",
                if status.adb { "found" } else { "not installed" }
            );
        }
        "device" => {
            print_device(&engine.check_device());
            settle(&engine, &events);
        }
        "send" => {
            print_device(&engine.check_device());
            engine.send_now();
            settle(&engine, &events);
        }
        "unsend" => {
            engine.check_device();
            engine.remove_from_device(id(1)?);
            wait(&events, 60, |event| {
                matches!(
                    event,
                    Event::EpisodesChanged | Event::EpisodeChanged(_) | Event::Notice { .. }
                )
            })?;
            settle(&engine, &events);
        }
        "settings" => println!("{:#?}", engine.settings()),
        "set" => {
            let mut settings = engine.settings();
            if arg(1) == Some("navidrome") {
                settings.navidrome_url = arg(2).context("missing server address")?.to_string();
                settings.navidrome_user = arg(3).context("missing username")?.to_string();
                settings.navidrome_password = arg(4).context("missing password")?.to_string();
                engine.update_settings(settings);
                println!("{:#?}", engine.settings());
                return Ok(());
            }
            let value = arg(2).context("missing value")?;
            let on = value == "on";
            match arg(1).context("missing setting name")? {
                "theme" => {
                    settings.theme = match value {
                        "light" => ThemeChoice::Light,
                        "dark" => ThemeChoice::Dark,
                        _ => ThemeChoice::System,
                    }
                }
                "library" => settings.library_dir = value.into(),
                "subfolders" => settings.device_subfolders = on,
                "categories" => settings.device_categories = on,
                "dates" => settings.date_prefix_titles = on,
                "shorts" => settings.skip_shorts = !on,
                "copies" => settings.keep_local_copy = on,
                "autosend" => settings.auto_send = on,
                "wifi" => settings.wifi = on,
                other => bail!("unknown setting {other}"),
            }
            engine.update_settings(settings);
            // Changing a setting can start work (renaming, refreshing).
            settle(&engine, &events);
            println!("{:#?}", engine.settings());
        }
        "keep" => {
            engine.keep_on_device(id(1)?);
            println!("it stays on the phone");
        }
        _ => println!("{USAGE}"),
    }
    Ok(())
}

/// Let background work finish (thumbnails, renames, automatic sends) and
/// print what it reports.
fn settle(engine: &Engine, events: &Receiver<Event>) {
    let mut quiet_since = std::time::Instant::now();
    while quiet_since.elapsed() < Duration::from_millis(1200) {
        if engine.is_busy() {
            quiet_since = std::time::Instant::now();
        }
        while let Ok(event) = events.try_recv() {
            if let Event::Notice { kind, message } = event {
                println!("[{}] {message}", notice_label(kind));
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn notice_label(kind: NoticeKind) -> &'static str {
    match kind {
        NoticeKind::Info => "info",
        NoticeKind::Success => "ok",
        NoticeKind::Error => "ERROR",
    }
}

/// Print events until `done` matches one, or give up after `seconds`.
fn wait(events: &Receiver<Event>, seconds: u64, done: impl Fn(&Event) -> bool) -> Result<Event> {
    let deadline = std::time::Instant::now() + Duration::from_secs(seconds);
    let mut last_progress = std::time::Instant::now() - Duration::from_secs(10);
    loop {
        if std::time::Instant::now() > deadline {
            bail!("timed out after {seconds} s");
        }
        let Ok(event) = events.try_recv() else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        match &event {
            Event::Notice { kind, message } => {
                let label = match kind {
                    NoticeKind::Info => "info",
                    NoticeKind::Success => "ok",
                    NoticeKind::Error => "ERROR",
                };
                println!("[{label}] {message}");
            }
            Event::Progress {
                phase, done, total, ..
            } if last_progress.elapsed() > Duration::from_secs(2) => {
                last_progress = std::time::Instant::now();
                println!("  {phase:?} {done} / {total:?}");
            }
            Event::Tools {
                activity: ToolsActivity::Working { label, done, total },
                ..
            } if last_progress.elapsed() > Duration::from_secs(2) => {
                last_progress = std::time::Instant::now();
                println!(
                    "  {label} {} / {:?}",
                    format_bytes(*done),
                    total.map(format_bytes)
                );
            }
            Event::Transfer(state)
                if state.active && last_progress.elapsed() > Duration::from_secs(1) =>
            {
                last_progress = std::time::Instant::now();
                println!(
                    "  sending {} of {}: {} / {}",
                    state.index,
                    state.count,
                    format_bytes(state.done_bytes),
                    format_bytes(state.total_bytes)
                );
            }
            _ => {}
        }
        if done(&event) {
            return Ok(event);
        }
    }
}

fn resolve(engine: &Engine, events: &Receiver<Event>, link: &str) -> Result<Resolved> {
    engine.resolve(1, link.to_string());
    match wait(events, 90, |event| matches!(event, Event::Resolved { .. }))? {
        Event::Resolved { result, .. } => result.map_err(anyhow::Error::msg),
        _ => unreachable!("wait returns the matching event"),
    }
}

fn wait_for_download(engine: &Engine, events: &Receiver<Event>, id: i64) -> Result<()> {
    loop {
        wait(
            events,
            3600,
            |event| matches!(event, Event::EpisodeChanged(changed) if *changed == id),
        )?;
        let episode = engine.episode(id).context("the episode disappeared")?;
        match episode.state {
            EpisodeState::Failed => bail!("{}", episode.error.unwrap_or_default()),
            EpisodeState::Available if !episode.on_device() => bail!("cancelled"),
            state if state.is_busy() => println!("  {}", state.as_str()),
            _ => break,
        }
    }
    // If the phone is connected the episode goes straight on to it.
    settle(engine, events);
    print_episode(&engine.episode(id).context("the episode disappeared")?);
    Ok(())
}

fn print_resolved(found: &Resolved) {
    match found {
        Resolved::Feed(feed) => {
            println!("feed     {}", feed.title);
            println!("url      {}", feed.url);
            println!("kind     {:?}, {} episodes", feed.kind, feed.episode_count);
            println!("image    {}", feed.image_url.as_deref().unwrap_or("-"));
            println!("latest   {}", feed.latest_title.as_deref().unwrap_or("-"));
        }
        Resolved::Media(media) => {
            println!("media    {}", media.url);
            println!(
                "source   {} ({})",
                media.source,
                if media.direct { "file" } else { "page" }
            );
        }
    }
}

fn print_feeds(engine: &Engine) {
    for feed in engine.feeds() {
        println!(
            "{:>3}  {}  [{:?}, {} episodes, {} new, {} downloaded]{}",
            feed.id,
            feed.title,
            feed.kind,
            feed.episode_count,
            feed.new_count,
            feed.downloaded_count,
            feed.last_error
                .map(|e| format!("  ERROR: {e}"))
                .unwrap_or_default()
        );
        if let Some(image) = feed.image_path {
            println!("     art: {}", image.display());
        }
    }
}

fn print_episode(episode: &Episode) {
    let date = episode
        .published_at
        .and_then(ferry_core::naming::date_stamp)
        .unwrap_or_else(|| "----------".to_string());
    println!(
        "{:>5}  {date}  {:<11} {:>8} {:>7}  {} — {}",
        episode.id,
        episode.state.as_str(),
        episode
            .duration_secs
            .map(format_duration)
            .unwrap_or_default(),
        episode.size_bytes.map(format_bytes).unwrap_or_default(),
        episode.by(),
        episode.title,
    );
    if episode.remove_pending {
        println!("       (to be removed from the phone when it is next connected)");
    }
    if let Some(image) = &episode.image_path {
        println!("       thumb: {}", image.display());
    }
    if let Some(path) = &episode.local_path {
        println!("       file:  {}", path.display());
    }
    if let Some(path) = &episode.device_path {
        println!("       phone: {path}");
    }
    if let Some(error) = &episode.error {
        println!("       error: {error}");
    }
}

fn print_device(status: &DeviceStatus) {
    match status {
        DeviceStatus::NoAdb => println!("adb is not installed"),
        DeviceStatus::Disconnected => println!("no phone connected"),
        DeviceStatus::Unauthorized => println!("phone connected, waiting for you to tap Allow"),
        DeviceStatus::Connected(info) => println!(
            "{} connected, {} free of {}",
            info.model,
            info.free_bytes
                .map(format_bytes)
                .unwrap_or_else(|| "?".into()),
            info.total_bytes
                .map(format_bytes)
                .unwrap_or_else(|| "?".into())
        ),
    }
}
