# Ferry

Audio ecosystem for the **Mudita Kompakt**: a Windows desktop companion that fetches podcasts, YouTube channels, and playlists onto the phone, paired with a standalone e-ink music and podcast player on the device.

## Components

| Directory | What it is | Guide |
|---|---|---|
| [`companion/`](companion/) | **Ferry Companion** — Windows desktop app (Rust + GPUI Kit) that follows podcasts, YouTube channels, and playlists, converts audio to tagged MP3, and syncs it to the Kompakt over USB or Wi-Fi adb. | [companion/README.md](companion/README.md) |
| [`app/`](app/) | **Ferry App** (`com.kongeskog.music`) — Standalone e-ink music and podcast player for the Mudita Kompakt (Kotlin + Jetpack Compose + Mudita Mindful Design). Reads/writes `.m3u8` playlists and syncs playback state with Ferry Companion. | [app/README.md](app/README.md) |

## Installing from Releases

Download the latest release assets from the [Releases](https://github.com/kongeskog/ferry/releases) page:

- **Windows companion:** Run `Ferry-<version>-windows-x86_64.exe` (no installer required).
- **Mudita Kompakt app:** Sideload the APK over adb:
  ```sh
  adb install -r Ferry-<version>.apk
  # Optional: grant All Files access for on-device .m3u8 editing and audio file deletion:
  adb shell appops set com.kongeskog.music MANAGE_EXTERNAL_STORAGE allow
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
