//! Compiles the app icon and version details into the Windows executable.
//! Cross-compiling from Linux needs `llvm-rc` on PATH (scripts/dev.sh adds it).

fn main() {
    println!("cargo:rerun-if-changed=assets/ferry.rc");
    println!("cargo:rerun-if-changed=assets/ferry.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile(
            "assets/ferry.rc",
            embed_resource::ParamsIncludeDirs(["assets"]),
        )
        .manifest_optional()
        .expect("could not compile assets/ferry.rc (is llvm-rc on PATH?)");
    }
}
