// Ferry patch: upstream compiles the HLSL shaders here with fxc.exe for
// release builds on a Windows host. This copy compiles them at startup from
// source embedded in the binary instead (see `shader_resources` in
// `src/directx_renderer.rs`), so there is nothing to do at build time.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
}
