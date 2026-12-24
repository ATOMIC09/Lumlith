//! The window that only says that no card can run the program. It draws on whatever the computer
//! has, software too.

use eframe::egui::{self, Align};
use eframe::egui_wgpu::{WgpuSetup, WgpuSetupCreateNew};
use eframe::wgpu;

use crate::app::Slot;
use crate::fonts::{regular, semibold};
use crate::{ICON_SIZE, LEAST_SIZE, icon, text, theme};

const HEADING: &str = "ChunkRay needs a graphics card with Vulkan.";
const HELP: &str = "None was found on this computer. A newer driver from the maker of the card \
                    may help.";

/// Shows the message until the window is closed. Nothing is read or started; a window that cannot
/// be made either is left out, as the error is printed all the same.
pub fn show(slot: &Slot) {
    // The first window never started, so what it was to start with is still there.
    let fonts = slot
        .lock()
        .ok()
        .and_then(|carried| carried.as_ref().map(|c| c.begin.fonts.clone()));
    let Some(fonts) = fonts else {
        return;
    };

    // Every API but those already tried is among egui's own; so is any adapter.
    let mut setup = WgpuSetupCreateNew::without_display_handle();
    setup.native_adapter_selector = Some(std::sync::Arc::new(|adapters, surface| {
        adapters
            .iter()
            .filter(|a| surface.is_none_or(|s| a.is_surface_supported(s)))
            // Real hardware before software.
            .min_by_key(|a| a.get_info().device_type == wgpu::DeviceType::Cpu)
            .cloned()
            .ok_or_else(|| "no adapter for the message".to_string())
    }));
    let mut native = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("ChunkRay")
            .with_icon(egui::IconData {
                rgba: icon::rgba(ICON_SIZE),
                width: ICON_SIZE,
                height: ICON_SIZE,
            })
            .with_inner_size(LEAST_SIZE),
        ..Default::default()
    };
    native.wgpu_options.wgpu_setup = WgpuSetup::CreateNew(setup);
    let _ = eframe::run_native(
        "ChunkRay",
        native,
        Box::new(move |cc| {
            cc.egui_ctx.set_fonts(fonts);
            Ok(Box::new(Page))
        }),
    );
}

struct Page;

impl eframe::App for Page {
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        let painter = ui.painter();
        let middle = ui.ctx().content_rect().center();
        let above = middle - egui::vec2(0.0, 14.0);
        let below = middle + egui::vec2(0.0, 14.0);
        let heading = semibold(17.0);
        text::line(painter, above, Align::Center, HEADING, heading, theme::TEXT);
        text::line(
            painter,
            below,
            Align::Center,
            HELP,
            regular(14.0),
            theme::QUIET,
        );
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        theme::BACKGROUND.to_normalized_gamma_f32()
    }
}
