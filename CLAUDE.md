# Ferry

Consolidated repository for the Ferry audio ecosystem on the **Mudita Kompakt**.

| Directory | Component | Notes |
|---|---|---|
| `companion/` | Windows desktop companion (Rust, GPUI Kit) | See `companion/CLAUDE.md` and `companion/README.md`. Built in WSL2 and cross-compiled to `x86_64-pc-windows-msvc` via `cargo xwin`. |
| `app/` | Android e-ink music & podcast player (`com.kongeskog.music`, Compose + MMD) | See `app/README.md` and `../CLAUDE.md` for Kompakt Android/MMD guidelines. Built with system Gradle (`gradle assembleRelease`). |

## Shared conventions

- Both components work independently, and interoperate on the device via standard `/storage/emulated/0/Music/`, `/storage/emulated/0/Podcasts/`, `/storage/emulated/0/Music/Playlists/*.m3u8`, and playback state snapshot `/storage/emulated/0/Music/.kompakt-music-state.json`.
- Never commit `release.keystore`, `keystore.properties`, or `local.properties`.
