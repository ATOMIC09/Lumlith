//! Tells the program where its source is, and gives `lumlith-app.exe` its icon, version
//! details and a manifest.

#[path = "src/icon.rs"]
mod icon;
#[path = "src/res.rs"]
mod res;
#[path = "src/source.rs"]
mod source;

use std::path::{Path, PathBuf};
use std::process::Command;

use image::ImageEncoder as _;

/// Names version 6 of the common controls, for the task dialog of `--uninstall`. Under the number
/// 2 it holds only where the program asks for it, not for the whole process.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
        processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>
"#;

const SIZES: [u32; 9] = [16, 20, 24, 32, 40, 48, 64, 128, 256];

fn main() {
    for file in ["build.rs", "src/icon.rs", "src/res.rs", "src/source.rs"] {
        println!("cargo:rerun-if-changed={file}");
    }
    source_address();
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
        product: "Lumlith",
        description: "Lumlith",
        file: "lumlith-app.exe",
        copyright: "AGPL-3.0",
    };
    let path = PathBuf::from(var("OUT_DIR")).join("lumlith-app.res");
    let mut file = res::file(&icons, &version);
    res::add_manifest(&mut file, 2, MANIFEST);
    std::fs::write(&path, file).expect("the .res file can be written");
    println!("cargo:rustc-link-arg-bins={}", path.display());
}

/// Hands the address of the source to the code: of `LUMLITH_SOURCE`, else of the remote
/// `origin`; empty when there is none that may be shown. What was found is never printed.
fn source_address() {
    println!("cargo:rerun-if-env-changed=LUMLITH_SOURCE");
    // `None` also without git and outside a repository.
    let git = |args: &[&str]| {
        let out = Command::new("git").args(args).output().ok()?;
        String::from_utf8(out.stdout)
            .ok()
            .filter(|_| out.status.success())
    };
    // In a worktree `.git` is a file: git knows where the config lies.
    if let Some(dir) = git(&["rev-parse", "--git-common-dir"]) {
        let config = Path::new(dir.trim()).join("config");
        if config.is_file() {
            println!("cargo:rerun-if-changed={}", config.display());
        }
    }
    let remote = std::env::var("LUMLITH_SOURCE")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| git(&["remote", "get-url", "origin"]));
    let address = remote.and_then(|r| source::source_address(&r));
    println!(
        "cargo:rustc-env=LUMLITH_SOURCE_ADDRESS={}",
        address.unwrap_or_default()
    );
}
