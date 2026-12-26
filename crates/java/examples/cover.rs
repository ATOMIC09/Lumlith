//! Builds the model of every state of every block and says what is missing:
//! `cargo run --release -p java --example cover -- <game folder, or a jar>`.

mod common;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use java::build;

fn main() -> ExitCode {
    let Some(path) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("give the game folder or a jar");
        return ExitCode::FAILURE;
    };
    let files = match common::open(&path) {
        Ok(files) => files,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::FAILURE;
        }
    };
    let start = Instant::now();
    let (mut states, mut built, mut fallbacks, mut missing) = (0u64, 0u64, 0u64, 0u64);
    let mut fallback_names = BTreeSet::new();
    let mut missing_keys = BTreeSet::new();
    let blocks = common::blocks(&files);
    for name in &blocks {
        for state in common::states(&files, name) {
            states += 1;
            let mut fallback = false;
            for choice in 0..build::choices(&files, &state) {
                let (_, model) = build::model(&files, &state, choice);
                fallback |= model.fallback;
                if model.fallback {
                    continue;
                }
                for face in model.parts.iter().flat_map(|p| p.model_faces()) {
                    if face.image.is_empty() || !files.has_texture(&face.image) {
                        missing += 1;
                        missing_keys.insert(format!("{name}: {}", face.image));
                    }
                }
            }
            if fallback {
                fallbacks += 1;
                fallback_names.insert(name.clone());
            } else {
                built += 1;
            }
        }
    }
    println!("version {}", files.version().id);
    println!("blocks {}, states {states}", blocks.len());
    println!("built {built}, fallback {fallbacks}");
    println!("faces with a missing picture {missing}");
    for key in missing_keys.iter().take(20) {
        println!("  {key}");
    }
    let names: Vec<String> = fallback_names.into_iter().collect();
    println!("fallback blocks ({}): {}", names.len(), names.join(" "));
    println!("time {:.3} s", start.elapsed().as_secs_f64());
    if missing == 0 {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
