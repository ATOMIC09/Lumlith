//! Prints what the installed game holds:
//! `cargo run --release -p java --example game -- <game folder, or a jar>`.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use java::GameFiles;
use java::versions::{installed, newest};

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("give the game folder or a jar");
        return ExitCode::FAILURE;
    };
    match run(path) {
        Ok(0) => ExitCode::SUCCESS,
        Ok(_) => ExitCode::FAILURE,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

/// Returns the number of pictures that failed to decode.
fn run(path: PathBuf) -> Result<usize, String> {
    let jar = if path.is_file() {
        path
    } else {
        let start = Instant::now();
        let found = installed(&path);
        println!(
            "versions found: {} in {:.3} s",
            found.len(),
            start.elapsed().as_secs_f64()
        );
        for v in &found {
            let folder = v.jar.file_stem().unwrap_or_default().to_string_lossy();
            println!(
                "  {:<8} data {:<5} stable {:<5} folder {folder}",
                v.id, v.data_version, v.stable
            );
        }
        newest(&path)
            .ok_or("no release from 1.20 on is installed")?
            .jar
    };

    let start = Instant::now();
    let files = GameFiles::open(&jar).map_err(|e| e.to_string())?;
    let opened = start.elapsed().as_secs_f64();
    let count = |prefix: &str, end: &str| files.names(prefix).filter(|n| n.ends_with(end)).count();
    let names = files
        .json("assets/minecraft/lang/en_us.json")
        .map_err(|e| e.to_string())?;
    let version = files.version();
    println!(
        "chosen: {} (data {}, stable {})",
        version.id, version.data_version, version.stable
    );
    println!(
        "blockstates: {}",
        count("assets/minecraft/blockstates/", ".json")
    );
    println!(
        "block models: {}",
        count("assets/minecraft/models/block/", ".json")
    );
    println!("pictures: {}", count("assets/minecraft/textures/", ".png"));
    println!(
        "biomes: {}",
        count("data/minecraft/worldgen/biome/", ".json")
    );
    println!("names: {}", names.as_object().map_or(0, |n| n.len()));
    println!(
        "packed entries in memory: {:.1} MB",
        files.packed_len() as f64 / 1e6
    );
    println!("opened in {opened:.3} s");

    let start = Instant::now();
    let (mut decoded, mut failed) = (0, 0);
    let textures = "assets/minecraft/textures/";
    for folder in ["block/", "entity/"] {
        for name in files.names(&format!("{textures}{folder}")) {
            let Some(key) = name
                .strip_prefix(textures)
                .and_then(|n| n.strip_suffix(".png"))
            else {
                continue;
            };
            decoded += 1;
            if let Err(e) = files.texture(key) {
                println!("  {e}");
                failed += 1;
            }
        }
    }
    println!(
        "block and entity pictures: {decoded} decoded, {failed} failed, in {:.3} s",
        start.elapsed().as_secs_f64()
    );
    Ok(failed)
}
