//! Gives `chunkray-app.exe` its icon and version details.

#[path = "src/icon.rs"]
mod icon;
#[path = "src/res.rs"]
mod res;

use std::path::PathBuf;

use image::ImageEncoder as _;

const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

fn main() {
    for file in ["build.rs", "src/icon.rs", "src/res.rs"] {
        println!("cargo:rerun-if-changed={file}");
    }
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") != "windows" || var("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
    let icons = SIZES.map(|size| {
        let rgba = icon::rgba(size);
        // The largest is stored as PNG, the rest as bitmaps.
        let data = if size < 256 {
            res::bitmap(size, &rgba)
        } else {
            let mut png = Vec::new();
            image::codecs::png::PngEncoder::new(&mut png)
                .write_image(&rgba, size, size, image::ExtendedColorType::Rgba8)
                .expect("the icon can be written as PNG");
            png
        };
        res::IconImage { size, data }
    });
    let part = |name: &str| var(name).parse().unwrap_or(0);
    let text = var("CARGO_PKG_VERSION");
    let version = res::Version {
        number: [
            part("CARGO_PKG_VERSION_MAJOR"),
            part("CARGO_PKG_VERSION_MINOR"),
            part("CARGO_PKG_VERSION_PATCH"),
        ],
        text: &text,
        product: "ChunkRay",
        description: "ChunkRay",
        file: "chunkray-app.exe",
        copyright: "AGPL-3.0",
    };
    let path = PathBuf::from(var("OUT_DIR")).join("chunkray-app.res");
    std::fs::write(&path, res::file(&icons, &version)).expect("the .res file can be written");
    println!("cargo:rustc-link-arg-bins={}", path.display());
}
