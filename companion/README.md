# Ferry

Ferry is a small Windows app that puts audio on a Mudita Kompakt:

- Follow podcasts and YouTube channels, and keep playlists and albums.
- Press one button on an episode or track: it is downloaded and sent to the
  phone, and nothing is left on the computer.
- See what is on the phone, and remove things from it, even while it is
  unplugged.

Everything ends up as tagged MP3, which is what the Kompakt's music player
handles best.

## Starting it

Open the Start menu and type **Ferry**.

If it isn't there yet, build and install it from WSL (see
[Building](#building)):

```sh
scripts/install.sh
```

## Using it

**Add something.** Press **Add** (or Ctrl+N) and paste a link, or type a
name and press Enter to search. Search lists podcasts, YouTube channels,
videos and songs under that name; click one, then **Subscribe** or
**Download audio**.

| You paste | Ferry does |
|---|---|
| A podcast feed, e.g. `https://allinchamathjason.libsyn.com/rss` | Follows the show |
| A YouTube channel | Follows it: full-length videos and live streams, no Shorts |
| A YouTube or YouTube Music playlist | Keeps the whole list (up to 500 items) |
| A Spotify playlist or album | Keeps the track list (see [Spotify](#spotify)) |
| A Spotify podcast | Finds the show's public feed and follows that |
| A single video, song or Spotify track | Fetches its audio once |
| A website that has a feed | Follows that feed |
| A direct link to an audio or video file | Fetches it |

If a link is on the clipboard when you press Add, it is offered and already
selected; press Enter to look it up, or paste over it.

**Put things on the phone.** Press the arrow on a row. Ferry downloads the
audio and, if the Kompakt is plugged in, sends it straight on. The row then
says **On Kompakt**. A show has **Put the latest 3 on the Kompakt**; a
playlist has **Put all … on the Kompakt**.

If the phone is not plugged in, the row says **Waiting for Kompakt**. The
file is kept in a private outbox and sent by itself the next time the phone
is connected, then removed from the computer.

**On Kompakt** (in the sidebar) lists everything on the phone (in `Music`,
`Podcasts` and `Audiobooks`), along with anything waiting to be sent. It works
while the phone is unplugged, and is checked against the phone each time it is
plugged in: something you deleted on the phone disappears from the list.

**Remove from the phone.** Press the bin on a row that is on the Kompakt.
With the phone plugged in it is deleted at once. Without it, the row says
**Will be removed** and it is deleted the next time the phone is connected;
**Keep** takes that back.

**Open on YouTube / Spotify.** Click a video, track or episode's title or
thumbnail to open it on its source site.

### Keyboard

| Keys | Action |
|---|---|
| Ctrl+N | Add a link |
| Ctrl+R or F5 | Check everything you follow for new episodes |
| Ctrl+Enter | Send what is waiting now |
| Ctrl+1, Ctrl+2 | Latest, On Kompakt |
| Ctrl+, | Settings |

## The phone

Ferry copies files with **adb**, Android's developer connection, so the
Kompakt needs **USB debugging** switched on in its developer options. The
first time, unlock the phone and tap **Allow** on its prompt.

On the phone, podcasts and YouTube channels go to `Podcasts/<show>/`, and
Spotify lists and other playlists to `Music/<playlist>/`. One-off downloads
go to a `Singles` folder: in `Music` for a song, in `Podcasts` for anything
20 minutes or longer that was not added as a song. The Kompakt's player
shows both folders in the same list.

Episode titles are left as published. If you would rather have a show's
episodes in date order in the phone's player (which sorts by title), turn on
**Date in front of episode titles** in Settings. Changing it also renames
what is already on the phone, the next time it is connected.

### Without the cable

Turn on **Connect over Wi-Fi** in Settings, then plug the Kompakt in once
with its Wi-Fi switched on. From then on Ferry finds the phone by itself
whenever it and the computer are on the same Wi-Fi network, and the sidebar
says **On Wi-Fi**. Sending, removing and syncing all work as with the cable,
a little slower.

- The phone forgets this when it is restarted. Plug it in once and it is
  set up again.
- Ferry looks for the phone every 20 seconds or so, so it can take a moment
  to appear.
- If the phone gets a different address from the router, plug it in once.

No cable or no USB debugging? While something is waiting, **On Kompakt →
Copy to folder…** copies it to an SD card or any folder instead.

## Search

Podcasts and songs are looked up in Apple's public directory, channels and
videos on YouTube. What you type is sent to those two services and nowhere
else. A song found this way is fetched like a Spotify track: Ferry looks for
a recording of the same length on YouTube Music, so it is occasionally a
different version.

## Spotify

Spotify's own audio is protected, and Ferry does not touch it. What Spotify
shares publicly is the *list*: which tracks a playlist or album contains,
with artist and length. Ferry reads that list and looks each track up on
YouTube Music, choosing a recording of the same length.

Things to know:

- A match is occasionally a different version of the song (a live take, a
  remaster). Remove it and fetch the right one from a YouTube link instead.
- Spotify shares only the first 100 tracks of a playlist this way.
- A podcast that exists only inside Spotify cannot be followed.

## Navidrome

Set up a Navidrome or Subsonic server under **Settings → Navidrome → Set up…**.
Saving it syncs the whole server library into a **Navidrome** subscription in the
sidebar; **Sync now** in Settings or **Ctrl+R** refreshes it. Albums, playlists and
songs from the server also join the results in **Add** by name. A song downloads once,
and an album or playlist can be subscribed as well. Navidrome downloads keep the shared
`Music/<Artist>/<Album>/` layout on the Kompakt so the Android apps can play and reuse
the files offline.

## Settings

| Setting | Default | What it does |
|---|---|---|
| Send straight away | On | Send as soon as a download finishes or the phone is plugged in |
| Connect over Wi-Fi | Off | Reach the phone without the cable (see [Without the cable](#without-the-cable)) |
| Sort into Music and Podcasts | On | Shows and channels in `Podcasts`, songs and playlists in `Music`. Off puts everything in `Music`. Files already on the phone are moved at the next connection |
| A folder for each show | On | `<show>/` folders rather than loose files |
| Date in front of episode titles | Off | `2026-11-14 Episode name` |
| Leave out Shorts | On | YouTube channels list full-length videos only |
| Keep a copy here too | Off | Also keep every file in a folder on this computer |
| Audio quality | Standard | For audio that has to be converted to MP3 |

## Where things are kept

| What | Where |
|---|---|
| What you follow, what is on the phone, settings, log | `%LOCALAPPDATA%\Ferry` |
| Downloads on their way to the phone | `%LOCALAPPDATA%\Ferry\outbox` |
| Copies, if you turned them on | `C:\Users\<you>\Music\Ferry` (changeable) |
| Helper tools | `%LOCALAPPDATA%\Ferry\tools` |

Podcasts need no extra tools. Video sites, playlists and Spotify tracks use
three free tools that Ferry fetches for itself the first time: **yt-dlp**
(reads video sites), **ffmpeg** (converts to MP3) and **Deno** (YouTube
needs it). That is about 270 MB to download and 290 MB on disk, once.

## If something goes wrong

- **A video or song fails.** Video sites change often. Open Settings and
  press **Update yt-dlp**, then try again.
- **The phone shows "Not connected".** Check the cable, unlock the phone, and
  make sure USB debugging is on. If it says "Tap Allow on the phone", do that.
  Over Wi-Fi: check the phone's Wi-Fi is on and on the same network as the
  computer, and plug it in once if it has been restarted.
- **A row says "Failed".** Hover over the word to see why, then press
  **Try again**, or press the bin next to it (or **Clear failed** at the top of
  **On Kompakt**) to remove it.
- **A YouTube channel shows no lengths or pictures.** They are filled in
  with yt-dlp, which is installed the first time you fetch a video.
- **Something else.** `%LOCALAPPDATA%\Ferry\ferry.log` records warnings and
  errors.

## Building

Ferry is written in Rust with [GPUI Kit](https://gpui-kit.com). It is built in
WSL and cross-compiled into a native Windows program; nothing needs to be
installed on the Windows side.

One-time setup in WSL:

```sh
rustup target add x86_64-pc-windows-msvc
cargo install cargo-xwin
sudo apt install clang llvm lld      # provides clang-cl, lld-link, llvm-rc
```

Then, from this folder:

```sh
scripts/install.sh        # optimised build, install, Start-menu shortcut
scripts/dev.sh            # quick debug build, install, run
cargo test -p ferry-core  # tests for everything that isn't the window
```

More detail for working on the code is in [CLAUDE.md](CLAUDE.md).

## Credits

- Interface: [GPUI](https://gpui.rs) and [GPUI Kit](https://gpui-kit.com)
  (Apache-2.0). `vendor/` holds a lightly patched copy of GPUI's Windows
  crate; see `vendor/README.md`.
- Typeface: [Geist](https://vercel.com/font) and Geist Mono (SIL Open Font
  License, `crates/app/assets/fonts/Geist-OFL.txt`).
- Icons, including the sailboat in the app icon: [Lucide](https://lucide.dev)
  (ISC).
- At run time: [yt-dlp](https://github.com/yt-dlp/yt-dlp),
  [FFmpeg](https://ffmpeg.org), [Deno](https://deno.com) and Android's adb.

Download only what you have the right to keep a copy of.
