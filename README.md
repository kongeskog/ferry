# Ferry

Audio ecosystem for the **Mudita Kompakt**: a Windows desktop companion that fetches podcasts, YouTube channels, and playlists onto the phone, paired with a standalone e-ink music and podcast player on the device.

## Components

| Directory | What it is | Guide |
|---|---|---|
| [`companion/`](companion/) | **Ferry Companion** — Windows desktop app (Rust + GPUI Kit) that follows podcasts, YouTube channels, and playlists, converts audio to tagged MP3, and syncs it to the Kompakt over USB or Wi-Fi adb. | [companion/README.md](companion/README.md) |
| [`app/`](app/) | **Ferry App** (`com.kongeskog.ferry`) — Standalone e-ink music and podcast player for the Mudita Kompakt (Kotlin + Jetpack Compose + Mudita Mindful Design). Reads/writes `.m3u8` playlists and syncs playback state with Ferry Companion. | [app/README.md](app/README.md) |

## Screenshots

### Desktop Companion

| | |
|---|---|
| ![Latest episodes](docs/screenshots/desktop-latest.png) | ![Subscription feed](docs/screenshots/desktop-feed.png) |
| ![On Kompakt](docs/screenshots/desktop-phone.png) | ![Playlist](docs/screenshots/desktop-playlist.png) |
| ![Add dialog](docs/screenshots/desktop-add.png) | ![Settings](docs/screenshots/desktop-settings.png) |

### Mudita Kompakt App

| | | |
|---|---|---|
| ![Podcasts](docs/screenshots/mobile-podcasts.png) | ![Shows](docs/screenshots/mobile-shows.png) | ![Music](docs/screenshots/mobile-music.png) |
| ![Now Playing](docs/screenshots/mobile-player.png) | ![Queue](docs/screenshots/mobile-queue.png) | ![Playlist tracks](docs/screenshots/mobile-playlist.png) |
| ![Playlists](docs/screenshots/mobile-playlists.png) | | |

## Installing from Releases

Download the latest release assets from the [Releases](https://github.com/kongeskog/ferry/releases) page:

- **Windows:** Run `Ferry-<version>-windows-x86_64.exe` (no installer required).
- **macOS (Apple Silicon):** Open `Ferry-<version>-macos-arm64.dmg` and drag **Ferry** to Applications. Install `ffmpeg` via Homebrew (`brew install ffmpeg`) if you convert video/YouTube/Spotify tracks.
- **Linux (`x86_64`):** Extract `Ferry-<version>-linux-x86_64.tar.gz` and run `./ferry` (install `ffmpeg` from your package manager for audio conversion).
- **Mudita Kompakt app:** Sideload the APK over adb:
  ```sh
  adb install -r Ferry-<version>.apk
  # Optional: grant All Files access for on-device .m3u8 editing and audio file deletion:
  adb shell appops set com.kongeskog.ferry MANAGE_EXTERNAL_STORAGE allow
  ```

## Building from source

### Desktop companion (`companion/`)

```sh
cd companion
scripts/install.sh        # release build, install to Windows, Start-menu shortcut
scripts/dev.sh            # quick debug build, install, run
cargo test -p ferry-core  # unit & fake-phone integration tests
```

### Android app (`app/`)

```sh
cd app
gradle assembleRelease
adb install -r app/build/outputs/apk/release/app-release.apk
```

## License

Apache-2.0 — see [LICENSE](LICENSE).
