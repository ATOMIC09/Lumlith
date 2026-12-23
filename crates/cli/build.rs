//! Gives `chunkray.exe` its version details. It has no icon, so that one sees which of the two
//! programs to open.

#[path = "../gui/src/res.rs"]
mod res;

use std::path::PathBuf;

fn main() {
    for file in ["build.rs", "../gui/src/res.rs"] {
        println!("cargo:rerun-if-changed={file}");
    }
    let var = |name: &str| std::env::var(name).unwrap_or_default();
    if var("CARGO_CFG_TARGET_OS") != "windows" || var("CARGO_CFG_TARGET_ENV") != "msvc" {
        return;
    }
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
        description: "ChunkRay command line",
        file: "chunkray.exe",
        copyright: "AGPL-3.0",
    };
    let path = PathBuf::from(var("OUT_DIR")).join("chunkray.res");
    std::fs::write(&path, res::file(&[], &version)).expect("the .res file can be written");
    println!("cargo:rustc-link-arg-bins={}", path.display());
}
