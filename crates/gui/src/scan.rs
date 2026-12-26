//! Reading the list of worlds, which of them the game has open, and whether there is a Java
//! game, off the window's thread.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::SystemTime;

use eframe::egui;
use project::{Error, JavaVersion, Places, WorldEntry};

/// A world of the wall.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    /// The world as listed.
    pub world: WorldEntry,
    /// When its picture was last changed.
    pub picture_date: Option<SystemTime>,
    /// True while the game has it open.
    pub in_game: bool,
}

/// The listed worlds with the dates of their pictures; none is taken to be open in the game.
pub fn items(worlds: Vec<WorldEntry>) -> Vec<Item> {
    worlds
        .into_iter()
        .map(|world| Item {
            picture_date: world
                .picture
                .as_ref()
                .and_then(|p| p.metadata().ok()?.modified().ok()),
            in_game: false,
            world,
        })
        .collect()
}

/// The worlds, newest first. A machine without the game has none.
pub fn list(places: &Places) -> Result<Vec<Item>, Error> {
    match places.worlds_newest_first() {
        Ok(worlds) => Ok(items(worlds)),
        Err(Error::NoWorldsFolder) => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// What to read.
enum Ask {
    /// The list, the dates and what the game has open.
    List,
    /// Only what the game has open, of these world folders.
    InGame(Vec<PathBuf>),
    /// Whether there is a Java game.
    Java,
}

/// What was read.
pub enum Found {
    /// A new list.
    List(Vec<Item>),
    /// Whether the game has each folder open.
    InGame(Vec<(PathBuf, bool)>),
    /// Whether an installed Java Edition that can be read is there, and its version.
    Java(bool, Option<JavaVersion>),
}

/// One worker that answers in the order it is asked.
pub struct Scanner {
    ask: Sender<Ask>,
    found: Receiver<Found>,
    pending: usize,
}

impl Scanner {
    /// Starts the worker; `ctx` is woken for each answer.
    pub fn new(places: Places, ctx: egui::Context) -> Scanner {
        let (ask, asked) = channel();
        let (send, found) = channel();
        std::thread::spawn(move || {
            while let Ok(ask) = asked.recv() {
                let answer = match ask {
                    // A list that cannot be read leaves the wall as it is.
                    Ask::List => match list(&places) {
                        Ok(mut items) => {
                            for item in &mut items {
                                item.in_game = project::open_in_game(&item.world.path);
                            }
                            Found::List(items)
                        }
                        Err(_) => Found::InGame(Vec::new()),
                    },
                    Ask::InGame(dirs) => Found::InGame(
                        dirs.into_iter()
                            .map(|d| {
                                let open = project::open_in_game(&d);
                                (d, open)
                            })
                            .collect(),
                    ),
                    Ask::Java => {
                        let (found, version) = places.java_game();
                        Found::Java(found, version)
                    }
                };
                if send.send(answer).is_err() {
                    return;
                }
                ctx.request_repaint();
            }
        });
        Scanner {
            ask,
            found,
            pending: 0,
        }
    }

    /// Asks for the list to be read again, and the Java game to be looked for.
    pub fn read_list(&mut self) {
        self.send(Ask::List);
        self.find_java();
    }

    /// Asks whether there is a Java game.
    pub fn find_java(&mut self) {
        self.send(Ask::Java);
    }

    /// Asks which of these worlds the game has open.
    pub fn check(&mut self, items: &[Item]) {
        self.send(Ask::InGame(
            items.iter().map(|i| i.world.path.clone()).collect(),
        ));
    }

    fn send(&mut self, ask: Ask) {
        if self.ask.send(ask).is_ok() {
            self.pending += 1;
        }
    }

    /// The next answer that has arrived.
    pub fn take(&mut self) -> Option<Found> {
        let found = self.found.try_recv().ok()?;
        self.pending -= 1;
        Some(found)
    }

    /// True while an answer is awaited.
    pub fn busy(&self) -> bool {
        self.pending > 0
    }
}
