# Ferry

A Windows desktop app (Rust, GPUI Kit) that downloads podcast, video and
playlist audio and puts it on a Mudita Kompakt. Developed in WSL2,
cross-compiled to a native Windows `.exe`. `README.md` is the user guide.

The owner's model of the app, which the design follows: **the phone is the
library.** One action takes an episode all the way to the phone; the
computer keeps nothing unless asked; what is on the phone is remembered
while it is unplugged and re-checked when it is back; things can be removed
from the phone in the app.

## Layout

| Path | What |
|---|---|
| `crates/core` | `ferry-core`: all logic, no GUI. Feeds, store (SQLite), downloads, yt-dlp/ffmpeg, Spotify lists, tags, tools, adb. Plus `ferryctl` (a command-line driver) and `fake-adb` (a pretend phone). |
| `crates/app` | `ferry.exe`: the window. One root view (`app.rs`) with its parts in `sidebar.rs`, `content.rs`, `row.rs`, `settings.rs`; the Add dialog is its own view (`add.rs`). |
| `tools/make-icon` | Draws `crates/app/assets/ferry.ico`. Run `cargo run -p make-icon` from the root. |
| `vendor/gpui-pre-windows` | GPUI's Windows crate with one patch. See `vendor/README.md`. |
| `scripts/` | Build, install and UI-testing helpers. |

The engine (`crates/core/src/engine.rs`) owns every thread. The UI calls its
methods, which return at once, and applies the `Event`s it sends back
(`Ferry::handle_event`). Keep GPUI out of `ferry-core`.

An episode's journey: `Available` → `Queued` → `Downloading` (→ `Processing`)
→ `Downloaded` (a file in the outbox, waiting) → sent, at which point
`device_path` is set and, unless copies are kept, the file is deleted and
the state goes back to `Available`. So "on the phone" is `device_path`, not
a state. Database changes go in `MIGRATIONS` in `store.rs`; only append.

## Commands

```sh
cargo test -p ferry-core                  # unit tests, native Linux, fast
scripts/dev.sh [debug|release] [no-run]   # cross-build, copy to Windows, launch
scripts/install.sh                        # release build + Start-menu shortcut
cargo fmt --all
PATH=/usr/lib/llvm-18/bin:$PATH cargo xwin clippy --target x86_64-pc-windows-msvc -p ferry -p ferry-core
```

The window only builds for Windows here (`cargo xwin …`); a native Linux build
would need `libxkbcommon-x11-dev`. `ferry-core` builds and runs on both.

`cargo test -p ferry-core` includes `tests/phone.rs`, which runs the whole
journey (subscribe, download, send, remove, re-sync, rename) against a local
web server and the pretend phone. Extend it when the phone logic changes.

`ferryctl` exercises the engine without the window. Set `FERRY_DATA_DIR` so
experiments stay out of the real profile:

```sh
FERRY_DATA_DIR=/tmp/ferry-test target/debug/ferryctl add https://allinchamathjason.libsyn.com/rss
```

A profile chosen with `FERRY_DATA_DIR` has no phone: it only talks to the
pretend one (`FERRY_ADB`), or to the real one if `FERRY_REAL_PHONE=1` is
also set. Without that guard a test download is sent straight to the real
Kompakt, which has happened.

For the Windows build of `ferryctl.exe`, pass the variable through WSL with
`WSLENV=FERRY_DATA_DIR/p`.

## Cross-compiling: things that bite

These all stem from building on Linux for Windows. Each one failed silently
or at run time before it was fixed.

- **Shaders.** Upstream GPUI reads `shaders.hlsl` from the build machine's
  disk (debug) or needs `fxc.exe` (release). The vendored crate compiles the
  embedded source at start-up instead. Re-apply the patch when `gpui-kit` is
  upgraded and pins a new `gpui-pre-windows`.
- **Icons.** The icon crate uses rust-embed, which reads from disk in debug
  builds. `crates/app/Cargo.toml` turns on rust-embed's `debug-embed` so
  icons are always in the binary. Symptom if lost: every icon is missing.
- **Resources.** `crates/app/build.rs` needs `llvm-rc`; the scripts put
  `/usr/lib/llvm-18/bin` on `PATH`.
- **Helper programs.** Start them with `proc::command`, which sets
  `CREATE_NO_WINDOW`; otherwise a console flashes for every adb call.
- A debug build logs one `SDK component … missing` error at start. That is
  the DirectX debug layer not being installed; ignore it.

## Looking at the UI from WSL

```sh
scripts/try.sh [downloads|settings|feed|add|add=<link>]   # run against a throw-away profile, no focus stealing
scripts/shot.sh /path/out.png                             # screenshot of Ferry's window only
scripts/click.sh X Y [move]                               # click at screenshot coordinates

scripts/hittest.sh X Y                                    # what a real click would hit: client or caption
scripts/type.sh "text" [enter]                            # type into the focused field
scripts/wheel.sh X Y [NOTCHES]                            # mouse wheel, negative = down
```

`try.sh` uses `%TEMP%\ferry-test\data`, not the real profile, and borrows the
real profile's helper tools. The helpers post messages to the window, so the
real pointer and keyboard are left alone. Don't pipe the app's output
through `head`: closing the pipe kills it.

To see the phone screens without the phone, use the pretend one. Copy
`ferryctl.exe` and `fake-adb.exe` from `target/x86_64-pc-windows-msvc/debug`
into `%TEMP%\ferry-test` first.

```sh
FERRY_FAKE_PHONE=1 scripts/try.sh feed   # the app, talking to a folder instead of adb
scripts/phone.sh in | out | ls           # plug it in, unplug it, list its files
scripts/phone.sh wifi on|off | restart   # its Wi-Fi; restarting stops it listening on Wi-Fi
scripts/phone.sh ctl add <link>          # ferryctl against the same profile
```

`click.sh` delivers the click straight to the app, skipping the question
Windows asks first ("is this point a control or part of the title bar?").
A control can therefore pass a `click.sh` test and still be dead to a real
mouse. For anything near the top of the window, check `hittest.sh` too.

## GPUI Kit

- Docs for agents: `https://gpui-kit.com/llms-full.txt` (large; the first
  ~54,000 lines are the English copy). Read the component's section before
  using it; the API moves between releases.
- Source is in `~/.cargo/registry/src/*/gpui-component-*`, `gpui-base-*`,
  `gpui-pre-*`.
- **Anything clickable in the title bar** must sit in a container with
  `.occlude()` and a mouse-down handler that stops propagation (see
  `render_title_bar`). The bar is the window's drag handle: without that,
  Windows starts a window drag on mouse-down and the control never gets the
  mouse-up, so real clicks do nothing. `scripts/hittest.sh X Y` must print
  `client` for such a control.
- A dialog treats Enter as "OK" and closes. A dialog with a text field that
  uses Enter itself needs `.on_ok(|_, _, _| false)` (see `AddDialog::open`).
- A `cx.theme()` borrow cannot be held across a call that takes
  `&mut Context`. Build child elements first, then read the theme.
- Dialog builders can run more than once: create entities outside them.
- Colours and fonts live in `crates/app/assets/ferry-theme.json` and
  `theme.rs`. Use theme tokens, not literal colours.
- The look follows Vercel's Geist design language: near-white `#FAFAFA` canvas,
  pure white `#FFFFFF` elevated surfaces, 1px `#EBEBEB` hairlines, `#171717` ink,
  `#0070F3` blue accent, Geist Sans & Geist Mono. Keep to it.

## Feeds

- `feed-rs` rejects a whole feed over some empty elements (YouTube sends an
  empty `<media:description>` for videos without one) and reads `MM:SS`
  durations as seconds. `feeds.rs` works around both; keep the tests that
  cover them. A parser that has failed must not be reused.

## Sources

- **YouTube channels.** The channel feed mixes in Shorts (often most of it).
  YouTube keeps three lists per channel, reachable as playlist feeds by
  swapping the `UC` of the channel id: `UULF` full-length videos, `UULV`
  live streams, `UUSH` Shorts. `youtube_channel_listing` uses the first two
  and uses the third to drop Shorts listed earlier. Feeds have no lengths
  and stop at 15, so `fill_in_channel` adds lengths and older videos with
  `yt-dlp --flat-playlist` (dates from that are approximate). YouTube's
  feeds sometimes answer 404 for every channel (seen 2026-11-15); the same
  lists are then read from the site with yt-dlp (`Found::YouTubeChannel`,
  `list_from_site`), and a listing with `approximate_dates` only adds new
  episodes, so rough dates never replace exact ones.
- **Playlists** are listed with `yt-dlp --flat-playlist`, not from a feed.
- **Search by name** (`search.rs`, `Engine::search`, results in the Add
  dialog). Podcasts and songs from Apple's iTunes Search API, channels and
  videos from yt-dlp (`ytsearchN:` and a results page with YouTube's
  channels-only filter). A song has no address, so it travels as a
  `ferry-song:?artist=…&title=…&secs=…` link (`SongLink`) and is fetched
  with `find_recording`, like a Spotify track. `ferryctl search <words>`.
- **Spotify.** `spotify.rs` reads the track list from Spotify's public embed
  page (`__NEXT_DATA__`); at most 100 tracks of a playlist. Audio comes from
  a YouTube Music song search, taking the first result whose length matches
  (`find_recording`). A Spotify podcast is matched by exact name to a feed in
  Apple's podcast directory. If Spotify changes that page, the tests in
  `spotify.rs` show the shape that was relied on.

## The phone

- Windows `adb.exe` is the only adb that sees the phone; Linux adb in WSL sees
  nothing. `ferry-core` finds it on `PATH` or in the winget location.
- Files go under `/storage/emulated/0/Podcasts` (podcast feeds, YouTube
  channels, long one-offs) or `/storage/emulated/0/Music` (Spotify lists,
  playlists, songs); `device_dir_for` decides, and `sort_on_device` moves
  files that are under the wrong one (`mv`, no round trip) at each sync.
  With the `device_categories` setting off, everything goes to Music. Only
  use Android's own audio folders: the Kompakt's player selects
  `is_music OR is_podcast OR is_audiobook` (read from its APK), and Android
  sets those from the folder, so a made-up top-level folder may not show.
  After a push the engine broadcasts `MEDIA_SCANNER_SCAN_FILE`; confirmed
  on MuditaOS K 1.6.1 that the file then appears in MediaStore with its
  tags. Moving between the two folders is not yet tried on the real phone.
- Say so before a test writes to the real phone, keep test files small, and
  remove them afterwards (including an emptied show folder). Don't launch
  apps or tap on the phone: it may be in use. Prefer the pretend phone.
- Each time the phone connects, `sync_device` runs: carry out removals asked
  for while it was away, reconcile records with the files really there,
  rename files whose names no longer match the naming setting (a pull,
  retag, push round trip, since tags cannot be edited on the phone), then
  send what is waiting.
- adb reports success for a shell reply that was cut short (adbd
  restarting after `adb tcpip`, Wi-Fi dropping), and right after a reboot
  adbd answers before the phone is unlocked (FBE, Before First Unlock),
  when `/storage/emulated/0` looks empty. An empty listing read that way
  made Ferry forget everything on the phone, so `storage_ready` and
  `list_files` require `sys.boot_completed = 1`, `sys.user.0.ce_available = true`
  (when file-encrypted), `/storage/emulated/0/Android`, and `ferry-end:0`.
  While a connected phone is not yet ready, the watcher retries syncing
  until it is unlocked. Any audio files on the phone under `Music`,
  `Podcasts`, or `Audiobooks` without a record come back via
  `adopt_from_device` (by name for feeds/collections, by downloaded byte
  size for renamed videos, or as standalone phone items for singles and
  other files).
- **Wi-Fi** (the `wifi` setting, off by default). While the phone is on the
  cable, `prepare_wifi` notes its `wlan0` address and runs `adb tcpip 5555`
  if `service.adb.tcp.port` is not already 5555; the phone's adbd restarts,
  so `device_restarting` keeps the watcher quiet meanwhile. While nothing
  is attached, the watcher tries `adb connect <address>` every 20 s on its
  own thread. A network connection's serial is `ip:port`
  (`DeviceInfo::over_wifi`); the cable wins when both are listed. Listening
  is lost when the phone restarts. Not yet tried on the real phone.
- Not yet confirmed on the real phone: that the Kompakt's own Music app
  shows files inside `Music/<show>/` (the media library does list them).
