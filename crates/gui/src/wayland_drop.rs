//! winit 0.30 does not forward file drops on Wayland. Listen on the same
//! display as the window, with a separate queue so winit keeps its events.

use std::ffi::OsString;
use std::io::Read;
use std::os::fd::AsFd as _;
use std::os::unix::ffi::OsStringExt as _;
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::mpsc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use calloop::{EventLoop, channel};
use calloop_wayland_source::WaylandSource;
use eframe::egui;
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle, RawWindowHandle};
use wayland_client::backend::Backend;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_data_device::{self, WlDataDevice};
use wayland_client::protocol::wl_data_device_manager::{DndAction, WlDataDeviceManager};
use wayland_client::protocol::wl_data_offer::{self, WlDataOffer};
use wayland_client::protocol::{wl_registry, wl_seat::WlSeat};
use wayland_client::{
    Connection, Dispatch, Proxy, QueueHandle, WEnum, delegate_noop, event_created_child,
};

const URI_LIST: &str = "text/uri-list";

enum Files {
    Hover(Vec<PathBuf>),
    Drop(Vec<PathBuf>),
}

pub struct FileDrops {
    files: mpsc::Receiver<Files>,
    held: Vec<PathBuf>,
    stop: channel::Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl FileDrops {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Option<Self> {
        let window = cc.winit_window()?.clone();
        let RawDisplayHandle::Wayland(display) = window.display_handle().ok()?.as_raw() else {
            return None;
        };
        let RawWindowHandle::Wayland(handle) = window.window_handle().ok()?.as_raw() else {
            return None;
        };
        // SAFETY: The worker keeps the winit window and its display alive
        // until listen has dropped the guest connection and every proxy.
        let backend = unsafe { Backend::from_foreign_display(display.display.as_ptr().cast()) };
        let (send, files) = mpsc::channel();
        let (stop, exit) = channel::channel();
        let state = State {
            ctx: cc.egui_ctx.clone(),
            surface: handle.surface.as_ptr() as usize,
            send,
            uri_offer: None,
            drag: None,
        };
        let worker = thread::Builder::new()
            .name("Wayland file drops".into())
            .spawn(move || {
                if let Err(error) = listen(Connection::from_backend(backend), state, exit) {
                    eprintln!("Wayland file drops unavailable: {error}");
                }
                drop(window);
            })
            .ok()?;
        Some(Self {
            files,
            held: Vec::new(),
            stop,
            worker: Some(worker),
        })
    }

    pub fn feed(&mut self, raw: &mut egui::RawInput) {
        for files in self.files.try_iter() {
            match files {
                Files::Hover(paths) => self.held = paths,
                Files::Drop(paths) => {
                    self.held.clear();
                    raw.dropped_files
                        .extend(paths.into_iter().map(crate::app::dropped_file));
                }
            }
        }
        raw.hovered_files
            .extend(self.held.iter().map(|path| egui::HoveredFile {
                path: Some(path.clone()),
                ..Default::default()
            }));
    }
}

impl Drop for FileDrops {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

struct State {
    ctx: egui::Context,
    surface: usize,
    send: mpsc::Sender<Files>,
    uri_offer: Option<WlDataOffer>,
    drag: Option<Drag>,
}

struct Drag {
    offer: WlDataOffer,
    paths: Vec<PathBuf>,
    copy: bool,
}

fn listen(
    connection: Connection,
    mut state: State,
    exit: channel::Channel<()>,
) -> Result<(), Box<dyn std::error::Error>> {
    let (globals, queue) = registry_queue_init::<State>(&connection)?;
    let handle = queue.handle();
    let manager: WlDataDeviceManager = globals.bind(&handle, 1..=3, ())?;
    let seat: WlSeat = globals.bind(&handle, 1..=5, ())?;
    let device = manager.get_data_device(&seat, &handle, ());
    let mut events = EventLoop::try_new()?;
    let signal = events.get_signal();
    events
        .handle()
        .insert_source(exit, move |_, _, _| signal.stop())?;
    WaylandSource::new(connection.clone(), queue).insert(events.handle())?;
    let result = events.run(None, &mut state, |_| {});
    state.end_drag(false);
    if device.version() >= 2 {
        device.release();
    }
    if seat.version() >= 5 {
        seat.release();
    }
    connection.flush()?;
    Ok(result?)
}

delegate_noop!(State: ignore WlSeat);
delegate_noop!(State: ignore WlDataDeviceManager);
impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(
        _: &mut Self,
        _: &wl_registry::WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}

impl State {
    fn notify(&self, files: Files) {
        if self.send.send(files).is_ok() {
            self.ctx.request_repaint();
        }
    }

    fn end_drag(&mut self, dropped: bool) {
        let Some(drag) = self.drag.take() else { return };
        if dropped && drag.copy && !drag.paths.is_empty() {
            if drag.offer.version() >= 3 {
                drag.offer.finish();
            }
            self.notify(Files::Drop(drag.paths));
        } else {
            self.notify(Files::Hover(Vec::new()));
        }
        drag.offer.destroy();
    }
}

impl Dispatch<WlDataDevice, ()> for State {
    event_created_child!(State, WlDataDevice, [0 => (WlDataOffer, ())]);

    fn event(
        state: &mut Self,
        _: &WlDataDevice,
        event: wl_data_device::Event,
        _: &(),
        connection: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_device::Event::Enter {
                serial,
                surface,
                id: Some(offer),
                ..
            } => {
                state.end_drag(false);
                if state.uri_offer.take().as_ref() != Some(&offer)
                    || surface.id().as_ptr() as usize != state.surface
                {
                    offer.accept(serial, None);
                    offer.destroy();
                    return;
                }
                offer.accept(serial, Some(URI_LIST.into()));
                let legacy = offer.version() < 3;
                if !legacy {
                    offer.set_actions(DndAction::Copy, DndAction::Copy);
                }
                // Wayland permits reading the list on enter. Only a drop opens it.
                let paths = read_paths(connection, &offer).unwrap_or_default();
                state.notify(Files::Hover(paths.clone()));
                state.drag = Some(Drag {
                    offer,
                    paths,
                    copy: legacy,
                });
            }
            wl_data_device::Event::Leave => state.end_drag(false),
            wl_data_device::Event::Drop => state.end_drag(true),
            // The clipboard has its own data device. Never read selections here.
            wl_data_device::Event::Selection { id: Some(offer) } => {
                if state.uri_offer.as_ref() == Some(&offer) {
                    state.uri_offer = None;
                }
                offer.destroy();
            }
            _ => {}
        }
    }
}

impl Dispatch<WlDataOffer, ()> for State {
    fn event(
        state: &mut Self,
        offer: &WlDataOffer,
        event: wl_data_offer::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_data_offer::Event::Offer { mime_type } if mime_type == URI_LIST => {
                state.uri_offer = Some(offer.clone());
            }
            wl_data_offer::Event::Action { dnd_action } => {
                if let Some(drag) = &mut state.drag
                    && drag.offer == *offer
                {
                    drag.copy = dnd_action == WEnum::Value(DndAction::Copy);
                }
            }
            _ => {}
        }
    }
}

/// Limit both the size and the time the file manager can hold up this worker.
fn read_paths(
    connection: &Connection,
    offer: &WlDataOffer,
) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    let (mut reader, writer) = UnixStream::pair()?;
    offer.receive(URI_LIST.into(), writer.as_fd());
    drop(writer);
    connection.flush()?;
    let deadline = Instant::now() + Duration::from_secs(1);
    let mut bytes = Vec::new();
    let mut buf = [0; 4096];
    while bytes.len() <= 1024 * 1024 {
        reader.set_read_timeout(Some(deadline.saturating_duration_since(Instant::now())))?;
        let n = reader.read(&mut buf)?;
        if n == 0 {
            return Ok(local_paths(&bytes));
        }
        bytes.extend_from_slice(&buf[..n]);
    }
    Ok(Vec::new())
}

fn local_paths(bytes: &[u8]) -> Vec<PathBuf> {
    bytes
        .split(|&b| b == b'\n')
        .filter_map(|line| {
            let uri = line.strip_suffix(b"\r").unwrap_or(line);
            let path = uri.strip_prefix(b"file:")?;
            let path = if let Some(rest) = path.strip_prefix(b"//") {
                rest.strip_prefix(b"localhost").unwrap_or(rest)
            } else {
                path
            };
            if !path.starts_with(b"/") {
                return None;
            }
            let decoded = percent_encoding::percent_decode(path).collect::<Vec<_>>();
            (!decoded.contains(&0)).then(|| PathBuf::from(OsString::from_vec(decoded)))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_files_and_folders_keep_their_names_and_order() {
        let paths = local_paths(b"# comment\r\nfile:///tmp/a%20b+%23.zip\r\n\nfile://localhost/tmp/%E0%B9%84%E0%B8%97%E0%B8%A2/\nfile:/tmp/%FF.mcworld");
        assert_eq!(
            paths,
            [
                PathBuf::from("/tmp/a b+#.zip"),
                PathBuf::from("/tmp/ไทย/"),
                PathBuf::from(OsString::from_vec(b"/tmp/\xff.mcworld".to_vec()))
            ]
        );
    }

    #[test]
    fn skip_remote_relative_and_invalid_paths() {
        let list = b"https://example.org/\nfile://server/dir\nfile://localhost.evil/dir\nfile:dir\nfile:///tmp/zero%00name\n";
        assert!(local_paths(list).is_empty());
    }
}
