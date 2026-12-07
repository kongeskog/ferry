# Vendored crates

## gpui-pre-windows 0.3.12

A copy of the crates.io package `gpui-pre-windows` 0.3.12 (Zed's `gpui_windows`
crate, Apache-2.0, see `gpui-pre-windows/LICENSE-APACHE`) with one change so
that Ferry can be cross-compiled from Linux:

- `src/directx_renderer.rs`, module `shader_resources`: the HLSL shaders are
  compiled at startup with `D3DCompile` from source embedded via
  `include_str!`. Upstream reads `shaders.hlsl` from the build machine's
  source directory in debug builds (the path does not exist on the Windows
  machine that runs a cross-compiled binary) and precompiles with `fxc.exe`
  in release builds (only possible on a Windows host).
- `build.rs`: now does nothing, since shaders are no longer precompiled.
- `src/util.rs`, `load_cursor`: maps `CursorStyle::OpenHand` and
  `CursorStyle::ClosedHand` to synthesized 32×32 monochrome grab/grabbing hand
  cursors via `CreateCursor` instead of falling back to `IDC_ARROW`.

The workspace `Cargo.toml` points at this copy with `[patch.crates-io]`.

When upgrading `gpui-kit`, check which `gpui-pre-windows` version it pins,
re-copy that version from `~/.cargo/registry/src/*/gpui-pre-windows-<version>`
and re-apply the two changes above (search for "Ferry patch").
