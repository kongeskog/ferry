//! Draws Ferry's app icon and writes it as `crates/app/assets/ferry.ico`
//! (all the sizes Windows asks for) and `ferry.png`.
//!
//! Run from the repository root:  cargo run -p make-icon
//!
//! The sailboat outline is the "sailboat" icon from Lucide (ISC licence).

use std::path::Path;

use anyhow::{Context, Result};
use image::codecs::ico::{IcoEncoder, IcoFrame};
use image::{ExtendedColorType, RgbaImage};
use resvg::{tiny_skia, usvg};

const ICON_SVG: &str = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256">
  <rect x="10" y="10" width="236" height="236" rx="56" fill="#171717"/>
  <g transform="translate(53 50) scale(6.25)" fill="none" stroke="#FFFFFF"
     stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round">
    <path d="M10 2v15"/>
    <path d="M7 22a4 4 0 0 1-4-4 1 1 0 0 1 1-1h16a1 1 0 0 1 1 1 4 4 0 0 1-4 4z"/>
    <path d="M9.159 2.46a1 1 0 0 1 1.521-.193l9.977 8.98A1 1 0 0 1 20 13H4a1 1 0 0 1-.824-1.567z"/>
  </g>
</svg>"##;

const SIZES: [u32; 7] = [16, 24, 32, 48, 64, 128, 256];

fn render(tree: &usvg::Tree, side: u32) -> Result<RgbaImage> {
    let mut pixmap = tiny_skia::Pixmap::new(side, side).context("empty image")?;
    let scale = side as f32 / tree.size().width();
    resvg::render(
        tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    // tiny-skia stores premultiplied alpha; image files want straight alpha.
    let mut rgba = Vec::with_capacity((side * side * 4) as usize);
    for pixel in pixmap.pixels() {
        let colour = pixel.demultiply();
        rgba.extend_from_slice(&[colour.red(), colour.green(), colour.blue(), colour.alpha()]);
    }
    RgbaImage::from_raw(side, side, rgba).context("wrong buffer size")
}

fn main() -> Result<()> {
    let assets = Path::new("crates/app/assets");
    anyhow::ensure!(assets.is_dir(), "run this from the repository root");
    let tree = usvg::Tree::from_str(ICON_SVG, &usvg::Options::default())?;

    let mut frames = Vec::new();
    for side in SIZES {
        let image = render(&tree, side)?;
        frames.push(IcoFrame::as_png(
            image.as_raw(),
            side,
            side,
            ExtendedColorType::Rgba8,
        )?);
    }
    let ico = std::fs::File::create(assets.join("ferry.ico"))?;
    IcoEncoder::new(ico).encode_images(&frames)?;
    render(&tree, 256)?.save(assets.join("ferry.png"))?;
    println!("wrote {}", assets.join("ferry.ico").display());
    Ok(())
}
