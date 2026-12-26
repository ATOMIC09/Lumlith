//! A scene whose world lies in a file renders as the world's folder does (needs `LUMLITH_PACKS`,
//! `LUMLITH_DATA` and a GPU).

use std::path::{Path, PathBuf};

use project::{
    Device, Folders, JobState, LoadedScene, Outputs, RenderJob, SceneBox, SceneFile,
    finish_removals,
};
use world::Dimension;
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

/// A temporary folder, removed when dropped.
struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Puts the files of the world in `dir` into the folder `under` of the archive.
fn add(zip: &mut ZipWriter<std::fs::File>, dir: &Path, under: &str) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = format!("{under}{}", path.file_name().unwrap().to_str().unwrap());
        if path.is_dir() {
            add(zip, &path, &format!("{name}/"));
        } else {
            zip.start_file(name, SimpleFileOptions::default()).unwrap();
            std::io::copy(&mut std::fs::File::open(path).unwrap(), zip).unwrap();
        }
    }
}

#[test]
fn a_scene_of_a_world_in_a_file_renders() {
    let _guard = gpu::test_lock();
    let (Some(data), Some(packs)) = (
        std::env::var_os("LUMLITH_DATA"),
        std::env::var_os("LUMLITH_PACKS"),
    ) else {
        eprintln!("LUMLITH_DATA or LUMLITH_PACKS is not set; skipping");
        return;
    };
    let device = match gpu::Gpu::open(None) {
        Ok(g) => g,
        Err(e) if e.contains("no graphics card") => return,
        Err(e) => panic!("{e}"),
    };
    let name = format!("lumlith-worldfile-render-{}", std::process::id());
    let tmp = Temp(std::env::temp_dir().join(name));
    std::fs::create_dir_all(&tmp.0).unwrap();
    let source = PathBuf::from(data).join("4-chunks");
    let file = tmp.0.join("four.zip");
    let mut zip = ZipWriter::new(std::fs::File::create(&file).unwrap());
    add(&mut zip, &source, "four/");
    zip.finish().unwrap();

    let folders = Folders {
        packs_dir: Some(packs.into()),
        snapshot_dir: Some(tmp.0.join("unpacked")),
        ..Folders::default()
    };
    let packs = folders.open_packs().unwrap();
    let tints = packs.load_tints().unwrap();
    let render = |world: &Path| {
        let world = world.to_str().unwrap().to_string();
        let bounds = SceneBox {
            min: [-32, -64, -32],
            max: [32, 128, 32],
        };
        let mut scene = SceneFile::for_box(world, Dimension::Overworld, bounds);
        (scene.image.width, scene.image.height) = (64, 36);
        scene.render.samples = 2;
        let file = tmp.0.join("scene.json");
        scene.save(&file).unwrap();
        let scene = SceneFile::load(&file).unwrap();
        let opened = folders.open_world(&scene.world).unwrap();
        let state = JobState::default();
        let colours = tints.colours("plains").unwrap();
        let bbox = scene.render_box().unwrap();
        let loaded = LoadedScene::load(&opened, &packs, &tints, colours, true, bbox, &state)
            .unwrap()
            .unwrap();
        let png = tmp.0.join("image.png");
        let job = RenderJob {
            camera: scene.camera(),
            settings: scene.settings(None),
            mode: scene.mode(),
            device: Device::Open(device.clone()),
            aimed: scene.render.aimed_rays,
            clean: true,
            outputs: Outputs {
                png: png.clone(),
                depth: scene.png_depth(),
                exr: None,
            },
            pace: Default::default(),
        };
        job.run(&loaded, &state).unwrap().unwrap();
        std::fs::read(png).unwrap()
    };
    assert_eq!(render(&file.join("four")), render(&source));
    finish_removals();
}

/// Prints how long the list and the opening of the file `LUMLITH_WORLD_FILE` take:
/// `cargo test --release -p project --test world_file -- --ignored --nocapture`.
#[test]
#[ignore = "timing only"]
fn print_the_world_file_times() {
    let Some(file) = std::env::var_os("LUMLITH_WORLD_FILE") else {
        eprintln!("LUMLITH_WORLD_FILE is not set; skipping");
        return;
    };
    let file = PathBuf::from(file);
    let folders = Folders::default();
    let start = std::time::Instant::now();
    let list = folders.worlds_in_file(&file).unwrap();
    println!(
        "list of {} worlds {:.3} s",
        list.worlds().len(),
        start.elapsed().as_secs_f64()
    );
    let text = list.worlds()[0].path.to_str().unwrap().to_string();
    drop(list);
    let start = std::time::Instant::now();
    let opened = folders.open_world(&text).unwrap();
    println!("unpack and open {:.3} s", start.elapsed().as_secs_f64());
    drop(opened);
    finish_removals();
}
