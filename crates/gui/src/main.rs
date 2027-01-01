//! The `lumlith-app` window.

// No console window when started from the desktop.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod about;
mod app;
mod areas;
mod ask_path;
mod bar_panel;
mod block_name;
mod box_settings;
mod box_view;
mod card;
mod changed;
mod choose;
mod chunk_grid;
mod close_ask;
mod column;
mod copy_picture;
mod dates;
mod file_list;
mod file_row;
mod find;
mod fly;
mod focus;
mod folder_field;
mod fonts;
mod help;
mod icon;
mod iso_pick;
mod iso_screen;
mod iso_worker;
mod large_view;
mod layout;
mod leave;
mod light;
mod look_hold;
mod look_row;
mod look_sample;
mod map_layers;
mod map_save;
mod map_saving;
mod map_screen;
mod map_worker;
mod menu;
#[cfg(windows)]
mod message;
mod missing;
mod newer;
mod no_card;
mod number_field;
mod open_file;
mod opened;
mod opening;
mod options;
mod output_fields;
mod picture_layer;
mod picture_row;
mod pictures;
mod pins;
mod pixels;
mod preview_column;
mod preview_parts;
mod preview_screen;
mod preview_tabs;
mod preview_worker;
mod queue_host;
mod queue_view;
mod render_box;
mod renders;
// The build script's writer of the icon and version details, here for its tests.
#[cfg(test)]
mod res;
mod row_button;
// The build script's check of the source's address, likewise.
mod save;
mod save_picture;
mod saving;
mod scan;
mod scene_ask;
mod scene_bar;
mod scene_doc;
mod scene_open;
mod script;
mod self_update;
mod shelf;
mod slide;
mod slider;
#[cfg(test)]
mod source;
mod status;
mod switch;
mod text;
mod theme;
mod time_strip;
#[cfg(windows)]
mod uninstall;
mod update_box;
mod view;
mod view_keys;
mod views;
mod views_box;
mod wall;
#[cfg(target_os = "linux")]
mod wayland_drop;
mod world_info;
mod world_packs;

use std::io::Write as _;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::path::Path;
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use eframe::egui;
use eframe::egui_wgpu::{WgpuError, WgpuSetup, WgpuSetupCreateNew};
use eframe::wgpu::Backends;

use app::{Carried, Geometry, Slot};
use card::{Card, Losses, Waiting};
use choose::Which;

/// The first size of the window, in points.
const FIRST_SIZE: [f32; 2] = [1600.0, 1000.0];
/// The least size of the window, in points.
const LEAST_SIZE: [f32; 2] = [800.0, 500.0];
/// The wait before a window that could not be made after a loss is tried again.
const NEXT_TRY: Duration = Duration::from_secs(1);
/// Said when the program gives up.
const TOO_OFTEN: &str = "The graphics card was reset too often, so Lumlith has stopped.";
/// The size of the window's icon; the system scales it down.
const ICON_SIZE: u32 = 256;

fn main() -> ExitCode {
    let start = Instant::now();
    attach_console();
    card::quiet_panics();
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let options = match options::parse(&args) {
        Ok(options::Command::Help) => {
            let _ = writeln!(std::io::stdout(), "{}", options::USAGE);
            return ExitCode::SUCCESS;
        }
        #[cfg(windows)]
        Ok(options::Command::Uninstall { code, data }) => return uninstall::run(&code, data),
        #[cfg(windows)]
        Ok(options::Command::Apply {
            installer,
            program,
            args,
        }) => return self_update::apply::run(&installer, &program, &args),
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
    // Looked at before this window marks itself.
    #[cfg(windows)]
    let other_window = uninstall::is_open();
    #[cfg(not(windows))]
    let other_window = false;
    // Tells `--uninstall` that Lumlith is open; a script run is no window of the user's.
    #[cfg(windows)]
    if options.script.is_none() || self_update::SCRIPTS_COUNT {
        uninstall::mark_open();
    }
    self_update::clean(options.script.is_some(), other_window);
    let script = match &options.script {
        Some(path) => {
            let text = std::fs::read_to_string(path)
                .map_err(|e| format!("cannot read the script: {e}"))?;
            Some(script::Script::new(script::parse(&text)?))
        }
        None => None,
    };
    let fonts = fonts::system_fonts()?;

    let scripted = script.is_some();
    // How a script run ended; stays `None` if the window closes before the end.
    let outcome: Arc<Mutex<Option<Result<(), String>>>> = Arc::default();

    // A script neither reads nor writes the user's own settings.
    let settings = options
        .settings
        .clone()
        .or_else(|| project::settings_path().filter(|_| !scripted));
    let saving = saving::Saving::new(
        options.scenes_dir.clone(),
        project::scenes_dir(),
        settings,
        scripted,
    );
    let places = project::Places::from(options.folders.clone());
    places.choose_game(saving.chosen(Which::Game).map(Path::to_path_buf));
    places.choose_worlds(saving.chosen(Which::Worlds).map(Path::to_path_buf));
    places.choose_java(saving.chosen(Which::Java).map(Path::to_path_buf));
    let items = scan::list(&places).map_err(|e| format!("cannot list the worlds: {e}"))?;

    let begin = app::Begin {
        places,
        saving,
        newer: newer::Newer::default(),
        update: self_update::SelfUpdate::new(options.after, options.script.is_some()),
        notes: about::Notes::default(),
        items,
        world: options.world.clone(),
        fonts,
        script,
        scripted,
        outcome: Arc::clone(&outcome),
        start,
    };
    let slot: Slot = Arc::new(Mutex::new(Some(Carried { begin, old: None })));
    run_windows(&slot, options.adapter.as_deref(), scripted)?;
    ran(scripted, &outcome)
}

/// How a run whose window has closed ended.
fn ran(scripted: bool, outcome: &app::Outcome) -> Result<(), String> {
    if !scripted {
        return Ok(());
    }
    let ended = outcome.lock().ok().and_then(|mut o| o.take());
    ended.unwrap_or_else(|| Err("the window closed before the script ended".to_string()))
}

/// Ends the program at once, with the exit code [`main`] would give; nothing is dropped.
fn end(scripted: bool, outcome: &app::Outcome) -> ! {
    let code = match ran(scripted, outcome) {
        Ok(()) => 0,
        Err(e) => {
            fail(&e);
            1
        }
    };
    let _ = std::io::stdout().flush();
    leave::now(code)
}

/// Runs the window, and a new one after each loss of the graphics device.
fn run_windows(slot: &Slot, adapter: Option<&str>, scripted: bool) -> Result<(), String> {
    let mut losses = Losses::default();
    let mut waiting = Waiting::default();
    let mut lost_before = false;
    loop {
        let window = slot.lock().ok().and_then(|carried| {
            let old = carried.as_ref()?.old.as_ref()?;
            old.window
        });
        let card = Arc::new(Card::default());
        let native = native_options(adapter, scripted, window, &card);
        let (theirs, watched) = (Arc::clone(slot), Arc::clone(&card));
        let ran = catch_unwind(AssertUnwindSafe(|| {
            eframe::run_native(
                "Lumlith",
                native,
                Box::new(move |cc| Ok(Box::new(app::App::new(cc, theirs, watched)?))),
            )
        }));
        // A window that ends for the loss of its device leaves the slot filled.
        let left = slot.lock().is_ok_and(|carried| carried.is_some());
        match ran {
            Ok(Ok(())) if !left => return Ok(()),
            Ok(Ok(())) => {}
            Ok(Err(e)) if !lost_before => {
                let Some(why) = no_card(&e) else {
                    return Err(e.to_string());
                };
                // Whoever started the program without a terminal would see nothing at all.
                if !scripted {
                    no_card::show(slot);
                }
                return Err(why);
            }
            // The driver may take long to come back: waiting for it is not a loss.
            Ok(Err(e)) => {
                let _ = writeln!(std::io::stderr(), "no window yet: {e}");
                card.release();
                if !waiting.go_on(Instant::now()) {
                    return Err(TOO_OFTEN.to_string());
                }
                std::thread::sleep(NEXT_TRY);
                continue;
            }
            // After a loss, a window that fails before it has started is the card's trouble too.
            Err(panic) => {
                let starting = lost_before && left && card.lost();
                if !left || !(starting || card::of_the_card(card.check(), panic.as_ref())) {
                    resume_unwind(panic);
                }
            }
        }
        waiting.over();
        card.release();
        lost_before = true;
        if !losses.open_again(Instant::now()) {
            return Err(TOO_OFTEN.to_string());
        }
    }
}

/// Why a window could not be made, if it is that no card fits.
fn no_card(error: &eframe::Error) -> Option<String> {
    match error {
        // Without Vulkan on the computer, there is nothing to draw the window on.
        eframe::Error::Wgpu(WgpuError::CreateSurfaceError(_)) => Some(gpu::NO_CARD.to_string()),
        eframe::Error::Wgpu(WgpuError::CustomNativeAdapterSelectionError(text)) => {
            (text == gpu::NO_CARD || text == gpu::NO_CARD_FOR_WINDOW).then(|| text.clone())
        }
        _ => None,
    }
}

/// How a window and its device are made: the same way each time.
fn native_options(
    adapter: Option<&str>,
    scripted: bool,
    window: Option<Geometry>,
    card: &Arc<Card>,
) -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Lumlith")
        .with_icon(egui::IconData {
            rgba: icon::rgba(ICON_SIZE),
            width: ICON_SIZE,
            height: ICON_SIZE,
        })
        .with_inner_size(FIRST_SIZE)
        .with_min_inner_size(LEAST_SIZE);
    if let Some(window) = window {
        viewport = viewport
            .with_inner_size(window.size)
            .with_maximized(window.maximized);
        if let Some(place) = window.place.filter(|_| !window.maximized) {
            viewport = viewport.with_position(place);
        }
    }
    if scripted {
        // Any size up to the script's, away from the user's screen and focus.
        viewport = viewport
            .with_clamp_size_to_monitor_size(false)
            .with_resizable(false)
            .with_position([-20000.0, -20000.0])
            .with_active(false)
            .with_taskbar(false);
    }

    let adapter = adapter.map(str::to_string);
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    // The only APIs used; what the environment asks for (WGPU_BACKEND) stays in force.
    setup.instance_descriptor.backends &= Backends::VULKAN | Backends::METAL;
    setup.native_adapter_selector = Some(Arc::new(move |adapters, surface| {
        gpu::choose_from(adapters, adapter.as_deref(), surface)
    }));
    setup.device_descriptor = Arc::new(gpu::Gpu::descriptor);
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
    let card = Arc::clone(card);
    native.wgpu_options.on_surface_status = Arc::new(move |status| card.surface(status));
    native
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
