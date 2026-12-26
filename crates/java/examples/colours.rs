//! Prints the biome colours, fog, sky pictures and block names of the installed game:
//! `cargo run --release -p java --example colours -- <game folder, or a jar>`.

use std::path::PathBuf;
use std::process::ExitCode;

use java::biomes::id_of;
use java::versions::newest;
use java::{BiomeTints, GameFiles, Names, sky};
use world::BlockState;

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("give the game folder or a jar");
        return ExitCode::FAILURE;
    };
    match run(path) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run(path: PathBuf) -> Result<(), String> {
    let jar = if path.is_file() {
        path
    } else {
        newest(&path)
            .ok_or("no release from 1.14 on is installed")?
            .jar
    };
    let game = GameFiles::open(&jar).map_err(|e| e.to_string())?;
    let tints = BiomeTints::load(&game)?;
    let names = Names::load(&game);
    println!("version {}", game.version().id);

    println!(
        "{:<34} {:>5}  {:<7} {:<7} {:<7} {:<7}",
        "biome", "id", "grass", "foliage", "dry", "water"
    );
    let hex = |c: [u8; 3]| format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2]);
    for (name, c) in tints.iter() {
        let id = id_of(name);
        let shown = names.biome(id.into()).unwrap_or_default();
        println!(
            "{shown:<34} {id:>5}  {} {} {} {}",
            hex(c.grass),
            hex(c.foliage),
            hex(c.dry_foliage),
            hex(c.water)
        );
    }
    println!("{} biomes", tints.iter().count());

    println!("fog of the Nether:");
    for (id, colour) in sky::nether_fogs(&game) {
        let shown = names.biome(id).unwrap_or_default();
        println!("  {shown:<20} {id:>5}  {}", hex(colour));
    }

    println!("sky pictures:");
    for (what, picture) in [
        ("sun", sky::sun(&game)),
        ("full moon", sky::full_moon(&game)),
        ("clouds", sky::clouds(&game)),
        ("end sky", sky::end_sky(&game)),
        ("end flash", sky::end_flash(&game)),
    ] {
        match picture {
            Some(p) => println!("  {what:<10} {} x {}", p.width, p.height),
            None => println!("  {what:<10} none"),
        }
    }

    let folder = "assets/minecraft/blockstates/";
    let ids: Vec<&str> = game
        .names(folder)
        .filter_map(|p| p.strip_prefix(folder)?.strip_suffix(".json"))
        .collect();
    println!("{} block names:", ids.len());
    let mut shown: Vec<String> = ids
        .iter()
        .map(|id| names.block(&BlockState::new(format!("minecraft:{id}"), vec![])))
        .collect();
    shown.sort();
    for name in shown {
        println!("{name}");
    }
    Ok(())
}
