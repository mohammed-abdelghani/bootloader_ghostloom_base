// Build script (docs/03-building.md): builds the UI font atlas from the vendored
// licensed font (assets/fonts/noto) via scripts/build_font_atlas.py
// (HarfBuzz + FreeType, pinned versions in scripts/requirements-assets.txt).
// The atlas is emitted into OUT_DIR and included with include_bytes! — the
// firmware never parses fonts, it only blits baked composites.
//
// If the Python tooling is unavailable the build still succeeds: an empty
// placeholder makes `text::builtin_atlas` return None and the UI falls
// back to the debug 5x7 font (missing assets stay visible, docs/02-components.md).

use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=../../assets/fonts/noto/NotoSansArabic.ttf");
    println!("cargo:rerun-if-changed=../../scripts/build_font_atlas.py");
    println!("cargo:rerun-if-changed=build.rs");

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap_or_default());
    let atlas = out_dir.join("ui-font.glf");
    let png = out_dir.join("ui-font-atlas.png");

    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap_or_default());
    let script = manifest.join("../../scripts/build_font_atlas.py");
    let font = manifest.join("../../assets/fonts/noto/NotoSansArabic.ttf");

    let ok = script.exists()
        && font.exists()
        && Command::new("python3")
            .args([
                script.to_str().unwrap_or_default(),
                font.to_str().unwrap_or_default(),
                atlas.to_str().unwrap_or_default(),
                png.to_str().unwrap_or_default(),
            ])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);

    if !ok {
        // Fallback: empty placeholder → parse fails → debug font.
        std::fs::write(&atlas, b"").map_err(|_| ()).ok();
    }
}
