//! Opening a scene file: what is read and refused, the worker that opens the scene's world and
//! a scene that waits for its world's folder. A scene file is only ever read.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use eframe::egui;
use project::{Axis, Lens, SceneFile, SceneMode, Sun};

use crate::ask_path::AskPath;
use crate::opening::{self, Answer, Held, Job, Opener, World};

/// What is said of a scene with a setting the window has no control for, before its name.
const ONLY_COMMAND_LINE: &str = "This scene has settings only the command line knows:";

/// A scene whose world was not found.
pub struct Waiting {
    scene: SceneFile,
    /// The scene file's name.
    file: String,
    path: PathBuf,
}

/// Where a scene and its world come from.
pub enum Source {
    /// A scene file, which names its world.
    File(PathBuf),
    /// A scene that waited, and the folder dropped for it.
    Folder(Box<Waiting>, String),
    /// A dropped folder with no scene.
    Plain(String),
}

/// What the worker tells besides its answer.
pub enum News {
    /// The world is open: show this scene.
    Open(Box<(SceneFile, PathBuf)>),
    /// The scene still waits for its world.
    Missing(Box<Waiting>),
}

/// The window's side of opening scenes.
pub struct Scenes {
    ask: AskPath,
    /// "Open scene" was pressed in this frame.
    wanted: bool,
    /// What the worker of the opening in hand tells.
    news: Option<Receiver<News>>,
    /// The scene the next dropped folder opens with.
    waiting: Option<Box<Waiting>>,
}

/// Whether a dropped or held path is taken for a scene file.
pub fn is_scene_file(path: &Path) -> bool {
    let json = path.extension();
    json.is_some_and(|e| e.eq_ignore_ascii_case("json")) && path.is_file()
}

impl Scenes {
    /// Asks for files with `ask`.
    pub fn new(ask: AskPath) -> Scenes {
        Scenes {
            ask,
            wanted: false,
            news: None,
            waiting: None,
        }
    }

    /// Whether a scene waits for its world's folder.
    pub fn waiting(&self) -> bool {
        self.waiting.is_some()
    }

    /// Asks for a scene file at the end of the frame.
    pub fn want_file(&mut self) {
        self.wanted = true;
    }

    /// Opens the system's window, starting in `start`, if a file is wanted.
    pub fn ask(&mut self, frame: &eframe::Frame, start: Option<&Path>, ctx: &egui::Context) {
        if std::mem::take(&mut self.wanted) {
            self.ask.scene_file(frame, start, ctx);
        }
    }

    /// Whether a file is wanted and the system's window has not answered yet.
    pub fn asking(&self) -> bool {
        self.wanted || self.ask.asking()
    }

    /// The file chosen, once.
    pub fn chosen(&mut self) -> Option<PathBuf> {
        self.ask.answer()
    }

    /// What dropping `path` opens; a waiting scene goes with a folder.
    pub fn dropped(&mut self, path: &Path) -> Source {
        if is_scene_file(path) {
            return Source::File(path.to_path_buf());
        }
        let folder = path.to_string_lossy().into_owned();
        match self.waiting.take() {
            Some(waiting) => Source::Folder(waiting, folder),
            None => Source::Plain(folder),
        }
    }

    /// Drops the waiting scene and what an earlier opening may still tell: something else is
    /// being opened.
    pub fn forget(&mut self) {
        self.waiting = None;
        self.news = None;
    }

    /// Opens what `source` names on a worker.
    pub fn start(
        &mut self,
        opener: Arc<Opener>,
        source: Source,
        job: Job<Arc<World>>,
        ctx: egui::Context,
    ) {
        self.forget();
        let (tell, news) = channel();
        self.news = Some(news);
        std::thread::spawn(move || {
            let mut held = opener.lock();
            if !job.cancelled() {
                work(&opener, &mut held, source, &tell, job);
                ctx.request_repaint();
            }
        });
    }

    /// The scene to show in the world that has just opened, with its file.
    pub fn take_scene(&mut self) -> Option<Box<(SceneFile, PathBuf)>> {
        match self.news.as_ref()?.try_recv() {
            Ok(News::Open(scene)) => Some(scene),
            _ => None,
        }
    }

    /// After a failed opening: keeps the scene that still waits for its world.
    pub fn keep_missing(&mut self) {
        if let Some(Ok(News::Missing(waiting))) = self.news.as_ref().map(Receiver::try_recv) {
            self.waiting = Some(waiting);
        }
    }
}

/// Reads and opens; the news goes first, so that it is there once the answer is.
fn work(
    opener: &Opener,
    held: &mut Held,
    source: Source,
    tell: &Sender<News>,
    job: Job<Arc<World>>,
) {
    let (news, answer) = read(opener, held, source);
    if let Some(news) = news {
        // Nobody listens once something else is being opened.
        let _ = tell.send(news);
    }
    job.done(answer);
}

/// The news and the answer of opening `source`.
fn read(opener: &Opener, held: &mut Held, source: Source) -> (Option<News>, Answer<Arc<World>>) {
    // A scene that waited goes on waiting when the folder dropped for it will not do.
    let waited = matches!(source, Source::Folder(..));
    let (waiting, spec) = match source {
        Source::Plain(spec) => return (None, opening::open(opener, held, &spec)),
        Source::Folder(waiting, folder) => (waiting, folder),
        Source::File(path) => {
            let waiting = match load(&path) {
                Ok(waiting) => Box::new(waiting),
                Err(message) => return (None, Err(message)),
            };
            let spec = waiting.scene.world.clone();
            if !opener.has(&spec) {
                let message = missing_text(&waiting.file);
                return (Some(News::Missing(waiting)), Err(message));
            }
            (waiting, spec)
        }
    };
    let (name, world) = match opening::open(opener, held, &spec) {
        Ok(opened) => opened,
        Err(message) => {
            return (waited.then_some(News::Missing(waiting)), Err(message));
        }
    };
    let dim = waiting.scene.dimension;
    let source = world.open.source();
    if !(source.dimensions().contains(&dim) && matches!(source.bounds(dim), Ok(Some(_)))) {
        let message = format!(
            "The scene \"{}\" is of the {}, which this world does not have.",
            waiting.file,
            project::dimension_name(dim)
        );
        return (waited.then_some(News::Missing(waiting)), Err(message));
    }
    let scene = Box::new((waiting.scene, waiting.path));
    (Some(News::Open(scene)), Ok((name, world)))
}

/// What is said of a scene whose world was not found.
fn missing_text(file: &str) -> String {
    format!("The world of \"{file}\" is not on this computer.\nDrop its folder here to open it.")
}

/// Reads a scene file the window can show; the error names the file, without its folders, which
/// would fill the tile.
fn load(path: &Path) -> Result<Waiting, String> {
    let file = path.file_name().unwrap_or(path.as_os_str());
    let file = file.to_string_lossy().into_owned();
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("\"{file}\": cannot read the file: {e}"))?;
    let scene = SceneFile::from_text(&text).map_err(|e| format!("\"{file}\": {e}"))?;
    match unshown(&scene) {
        Some(setting) => Err(format!("{ONLY_COMMAND_LINE} {setting}")),
        None => Ok(Waiting {
            scene,
            file,
            // Where "Save" writes, also after the program's folder has changed.
            path: std::path::absolute(path).unwrap_or_else(|_| path.to_path_buf()),
        }),
    }
}

/// The first setting of `scene` that the window has no control for.
fn unshown(scene: &SceneFile) -> Option<&'static str> {
    // What the window saves.
    let usual = SceneFile::for_box(String::new(), scene.dimension, scene.bounds);
    let (render, ours) = (&scene.render, &usual.render);
    let orthographic = matches!(scene.camera.lens, Lens::Orthographic { .. });
    let horizontal = matches!(
        scene.camera.lens,
        Lens::Perspective {
            axis: Axis::Horizontal,
            ..
        }
    );
    let angles = matches!(render.sun, Sun::Angles { .. });
    // By their names in the scene file.
    [
        (render.mode == SceneMode::Albedo, "mode"),
        (orthographic, "orthographic_height"),
        (horizontal, "horizontal_field_of_view"),
        (scene.image.bits != usual.image.bits, "bits"),
        (scene.biome.is_some(), "biome"),
        (render.tone != ours.tone, "tone"),
        (render.depth != ours.depth, "depth"),
        (render.seed != ours.seed, "seed"),
        (render.aimed_rays != ours.aimed_rays, "aimed_rays"),
        (angles, "sun"),
    ]
    .into_iter()
    .find_map(|(other, name)| other.then_some(name))
}

#[cfg(test)]
mod tests;
