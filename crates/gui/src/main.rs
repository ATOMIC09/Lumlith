//! The `chunkray-app` window.

// No console window when started from the desktop.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod app;
mod areas;
mod box_settings;
mod box_view;
mod close_ask;
mod column;
mod dates;
mod fly;
mod fonts;
mod layout;
mod map_layers;
mod map_screen;
mod map_worker;
mod number_field;
mod open_file;
mod opened;
mod opening;
mod options;
mod output_fields;
mod pictures;
mod preview_column;
mod preview_parts;
mod preview_screen;
mod preview_worker;
mod queue_host;
mod queue_view;
mod render_box;
mod renders;
mod save;
mod scan;
mod script;
mod shelf;
mod status;
mod theme;
mod time_strip;
mod view;
mod wall;

use std::io::Write as _;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use eframe::egui;
use eframe::egui_wgpu::{WgpuSetup, WgpuSetupCreateNew};

/// The first size of the window, in points.
const FIRST_SIZE: [f32; 2] = [1600.0, 1000.0];
/// The least size of the window, in points.
const LEAST_SIZE: [f32; 2] = [800.0, 500.0];

fn main() -> ExitCode {
    let start = Instant::now();
    attach_console();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let options = match options::parse(&args) {
        Ok(options::Command::Help) => {
            let _ = writeln!(std::io::stdout(), "{}", options::USAGE);
            return ExitCode::SUCCESS;
        }
        Ok(options::Command::Run(options)) => options,
        Err(e) => return fail(&format!("{e}\n{}", options::USAGE)),
    };
    match run(&options, start) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => fail(&e),
    }
}

/// Prints an error and returns the failing exit code.
fn fail(text: &str) -> ExitCode {
    let _ = writeln!(std::io::stderr(), "error: {text}");
    ExitCode::FAILURE
}

/// Reads all that is needed before the window, then runs it.
fn run(options: &options::Options, start: Instant) -> Result<(), String> {
    let script = match &options.script {
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("cannot read the script: {e}"))?;
            Some(script::parse(&text)?)
        }
        None => None,
    };
    let items = scan::list(&options.folders).map_err(|e| format!("cannot list the worlds: {e}"))?;
    let fonts = fonts::system_fonts()?;

    let scripted = script.is_some();
    // How a script run ended; stays `None` if the window closes before the end.
    let outcome: Arc<Mutex<Option<Result<(), String>>>> = Arc::default();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title("ChunkRay")
        .with_inner_size(FIRST_SIZE)
        .with_min_inner_size(LEAST_SIZE);
    if scripted {
        // Any size up to the script's, away from the user's screen and focus.
        viewport = viewport
            .with_clamp_size_to_monitor_size(false)
            .with_resizable(false)
            .with_position([-20000.0, -20000.0])
            .with_active(false)
            .with_taskbar(false);
    }

    let adapter = options.adapter.clone();
    let folders = options.folders.clone();
    let world = options.world.clone();
    let scenes_dir = options.scenes_dir.clone().or_else(project::scenes_dir);
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.native_adapter_selector = Some(Arc::new(move |adapters, surface| {
        gpu::choose_from(adapters, adapter.as_deref(), surface)
    }));
    setup.device_descriptor = Arc::new(|_| gpu::Gpu::descriptor());
    let mut native = eframe::NativeOptions {
        viewport,
        system_font_fallback: true,
        // The map's pixels must be those of the tiles.
        dithering: false,
        ..Default::default()
    };
    native.wgpu_options.wgpu_setup = WgpuSetup::CreateNew(setup);
    if scripted {
        // A hidden window that waits for the screen is slowed to a few frames a second.
        native.wgpu_options.surface.present_mode = eframe::wgpu::PresentMode::AutoNoVsync;
    }

    let app_outcome = Arc::clone(&outcome);
    eframe::run_native(
        "ChunkRay",
        native,
        Box::new(move |cc| {
            let begin = app::Begin {
                folders,
                scenes_dir,
                items,
                world,
                fonts,
                script,
                outcome: app_outcome,
                start,
            };
            let app = app::App::new(cc, begin)?;
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| e.to_string())?;

    if !scripted {
        return Ok(());
    }
    let ended = outcome.lock().ok().and_then(|mut o| o.take());
    ended.unwrap_or_else(|| Err("the window closed before the script ended".to_string()))
}

/// Joins the terminal the program was started from, so that its text shows there.
#[cfg(windows)]
fn attach_console() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn AttachConsole(process_id: u32) -> i32;
    }
    /// Stands for the process that started this one.
    const PARENT: u32 = u32::MAX;
    // SAFETY: the call takes no pointers; without a parent console it only fails.
    // Redirected output keeps its target.
    unsafe {
        AttachConsole(PARENT);
    }
}

#[cfg(not(windows))]
fn attach_console() {}
