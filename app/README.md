# Kompakt Music

Standalone e-ink music and podcast player for the **Mudita Kompakt** (`com.kongeskog.music`), built with Jetpack Compose and Mudita Mindful Design (MMD).

Works completely independently of Ferry, while seamlessly reading and writing standard `.m3u8` playlists in `/storage/emulated/0/Music/Playlists/`.

## Features

- **Recent** tab (sorted by newest added) and **Songs** tab with **Sort By** (Recently Added, Unlistened First, Title A–Z, Title Z–A, Artist A–Z, Duration) and **Filter** (`All`, `Unlistened`, `Music`, `Podcasts`).
- **Playlists** tab reading/writing standard `.m3u8` files in `/storage/emulated/0/Music/Playlists/` (create, rename, delete, add/remove/reorder tracks).
- **Folders** tab for browsing `Music/` and `Podcasts/` subfolders.
- **Background playback** via a DuraSpeed-safe foreground service with `MediaSession` (Bluetooth/headset controls) and automatic pause on headphone unplug.
- **Player controls:** Prev/Next track, `-10s` / `+10s` rewind & fast-forward, Repeat cycling (`Off` → `All` → `One`), Shuffle, Playback speed (`1.0x`–`2.0x`), seek bar, and Up Next queue.
- **Per-track resume** remembered across all tracks (even after listening to other songs/podcasts).
- **Listened checkbox** (manual toggle + auto-marked on completion) and on-device track editing & deletion.

## Build & Sideload

```sh
gradle assembleRelease
adb.exe install -r "$(wslpath -w "$PWD/app/build/outputs/apk/release/app-release.apk")"
# Optional: grant All Files access for on-device .m3u8 editing and audio file deletion:
adb.exe shell appops set com.kongeskog.music MANAGE_EXTERNAL_STORAGE allow
```
