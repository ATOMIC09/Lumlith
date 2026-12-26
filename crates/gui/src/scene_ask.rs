//! The question asked before a scene is thrown away: what was asked for, what the answer does
//! with it, and the save it may wait for.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui::{self, Color32, Id, Rect, Sense, vec2};
use project::{SceneFile, file_stem, numbered_name};

use crate::close_ask::{button, modal};
use crate::focus::Region;
use crate::fonts::regular;
use crate::newer::Version;
use crate::save::{self, Saved};
use crate::saving::{Kind, Saving};
use crate::text::shown;
use crate::theme;

/// The buttons.
const SAVE: &str = "Save";
const DONT_SAVE: &str = "Don't save";
const CANCEL: &str = "Cancel";
/// The widest the question's text gets; a longer name is shortened.
const MOST_WIDE: f32 = 420.0;
/// The least width, that of the three buttons with room to their left.
const LEAST_WIDE: f32 = 290.0;

/// A box that is to be made, which would start a new scene.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewBox {
    /// "Draw box": the next drag draws one.
    Draw,
    /// 3D makes one around this block.
    Here([i32; 3]),
}

/// What was asked for and would throw the scene away.
#[derive(Clone, Debug, PartialEq)]
pub enum Then {
    /// A new box.
    NewBox(NewBox),
    /// "Open scene": the system's window comes next.
    ChooseScene,
    /// A scene file or a world folder that was dropped or chosen.
    Drop(PathBuf),
    /// Another world, from its tile.
    World(PathBuf),
    /// The program's update, which closes the window.
    Update(Version),
    /// The window's end.
    Close,
}

/// A button of the question.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// "Save", then what was asked for.
    Save,
    /// What was asked for, without saving.
    DontSave,
    /// Nothing happens.
    Cancel,
}

/// A scene to be written for "Save".
pub struct ToSave {
    /// The scene's number in the window.
    pub serial: u64,
    /// The scene.
    pub scene: SceneFile,
    /// Its file, once it has one.
    pub file: Option<PathBuf>,
    /// The world's name, for the name of a new file.
    pub world: String,
}

/// The name filled in where a scene's place is asked for: its file's name, else the world's with
/// a number that is free in `folder`.
pub fn proposed_name(file_name: Option<&str>, world: &str, folder: Option<&Path>) -> String {
    match file_name {
        Some(name) => format!("{name}.json"),
        None => {
            let folder = folder.unwrap_or(Path::new(""));
            numbered_name(folder, &file_stem(world), "json", &[])
        }
    }
}

/// Saves as "Save" in the top bar does: to the scene's file, or where the system's window says.
/// What became of it arrives in the receiver, which ends without a word after a cancel.
pub fn write(what: ToSave, saving: &mut Saving) -> Receiver<Saved> {
    let (send, saved) = channel();
    let ToSave {
        scene, file, world, ..
    } = what;
    match file {
        Some(file) => {
            let _ = send.send(save::save(&file, scene));
        }
        None => {
            let name = proposed_name(None, &world, saving.scene_folder());
            let write = Box::new(move |chosen: PathBuf| {
                let _ = send.send(save::save(&chosen, scene));
            });
            saving.want_save(Kind::Scene, name, write);
        }
    }
    saved
}

/// The state of the question.
#[derive(Default)]
pub struct SceneAsk {
    /// What waits for the answer.
    then: Option<Then>,
    /// The save chosen, on its way, with the scene's number.
    saving: Option<(u64, Receiver<Saved>)>,
    /// What had the focus before the question; `None` until it was first shown.
    before: Option<Option<Id>>,
}

impl SceneAsk {
    /// Whether something waits for the answer: nothing else is done meanwhile.
    pub fn asking(&self) -> bool {
        self.then.is_some()
    }

    /// `then` was asked for, `unsaved` saying whether it would lose something. Returns it if it
    /// may be done at once. While a question is open, another wish is dropped.
    pub fn want(&mut self, then: Then, unsaved: bool) -> Option<Then> {
        if self.asking() {
            return None;
        }
        if !unsaved {
            return Some(then);
        }
        self.then = Some(then);
        None
    }

    /// "Save" was chosen and is on its way.
    pub fn save_started(&mut self, serial: u64, saved: Receiver<Saved>) {
        self.saving = Some((serial, saved));
    }

    /// Whether "Save" was chosen and has not ended.
    pub fn save_runs(&self) -> bool {
        self.saving.is_some()
    }

    /// How the save ended, once: with the scene's number and what became of it, or `None`
    /// after a cancel in the system's window.
    pub fn save_ended(&mut self) -> Option<Option<(u64, Saved)>> {
        let (serial, saved) = self.saving.as_ref()?;
        let ended = match saved.try_recv() {
            Ok(saved) => Some((*serial, saved)),
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => None,
        };
        self.saving = None;
        Some(ended)
    }

    /// What was asked for, now that nothing stands against it: "Don't save", or the file is
    /// written.
    pub fn go_on(&mut self, ctx: &egui::Context) -> Option<Then> {
        self.end(ctx);
        self.then.take()
    }

    /// "Cancel", a cancel of the system's window or a failed write: nothing goes on.
    pub fn cancel(&mut self, ctx: &egui::Context) {
        self.end(ctx);
        self.then = None;
    }

    /// Gives the focus back to what had it.
    fn end(&mut self, ctx: &egui::Context) {
        self.saving = None;
        let Some(before) = self.before.take() else {
            return;
        };
        ctx.memory_mut(|m| match before {
            Some(before) => m.request_focus(before),
            None => {
                if let Some(held) = m.focused() {
                    m.surrender_focus(held);
                }
            }
        });
        ctx.request_repaint();
    }

    /// The question in the middle of the darkened window, of the scene in the file `name`;
    /// returns the button pressed. While the save runs no button answers.
    pub fn show(
        &mut self,
        ctx: &egui::Context,
        name: Option<&str>,
        drawn: &mut Vec<String>,
    ) -> Option<Answer> {
        let first = self.before.is_none();
        self.before
            .get_or_insert_with(|| ctx.memory(|m| m.focused()));
        let runs = self.save_runs();
        let shown = modal("scene ask").show(ctx, |ui| {
            let room = (ui.ctx().content_rect().width() - 80.0).min(MOST_WIDE);
            let wide = |words: &str| {
                let galley = ui.painter().layout_no_wrap(
                    shown(words).into_owned(),
                    regular(14.0),
                    Color32::WHITE,
                );
                galley.size().x.ceil()
            };
            let says = says(name, room, wide);
            let widths = [SAVE, DONT_SAVE, CANCEL].map(|word| wide(word) + 28.0);
            let width = wide(&says).max(LEAST_WIDE);
            let (area, _) = ui.allocate_exact_size(vec2(width, 76.0), Sense::hover());
            let galley =
                ui.painter()
                    .layout_no_wrap(shown(&says).into_owned(), regular(14.0), theme::TEXT);
            ui.painter().galley(area.min.round(), galley, theme::TEXT);
            // From the right.
            let mut right = area.right();
            let mut place = |width: f32| {
                let min = egui::pos2(right - width, area.bottom() - 36.0);
                right = min.x - 8.0;
                Rect::from_min_size(min, vec2(width, 36.0))
            };
            let cancel = place(widths[2]);
            let discard = place(widths[1]);
            let keep = place(widths[0]);
            let pressed = [
                (keep, SAVE, true, Answer::Save),
                (discard, DONT_SAVE, false, Answer::DontSave),
                (cancel, CANCEL, false, Answer::Cancel),
            ]
            .map(|(rect, word, main, answer)| {
                button(ui, rect, word, main, Region::Question).then_some(answer)
            });
            // The focus stays in the question, on "Save" at first.
            let ids = [SAVE, DONT_SAVE, CANCEL].map(|word| Id::unique(("close ask", word)));
            let held = ui.memory(|m| m.focused());
            if first || !held.is_some_and(|held| ids.contains(&held)) {
                ui.memory_mut(|m| m.request_focus(ids[0]));
                ui.ctx().request_repaint();
            }
            (says, pressed.into_iter().flatten().next())
        });
        let dismissed = shown.should_close();
        let (says, pressed) = shown.inner;
        drawn.extend([&says, SAVE, DONT_SAVE, CANCEL].map(String::from));
        pressed
            .or(dismissed.then_some(Answer::Cancel))
            .filter(|_| !runs)
    }
}

/// The question's words, the name shortened with "…" until they are no wider than `room` as
/// `wide` measures them.
fn says(name: Option<&str>, room: f32, wide: impl Fn(&str) -> f32) -> String {
    let Some(name) = name else {
        return "Save this scene?".to_string();
    };
    let ask = |name: &str| format!("Save changes to \"{name}\"?");
    let mut words = ask(name);
    let mut kept = name.to_string();
    while wide(&words) > room && kept.pop().is_some() {
        words = ask(&format!("{}\u{2026}", kept.trim_end()));
    }
    words
}

/// Whether opening what was dropped throws the scene away: a scene file does, and a world folder
/// does unless it is the world the scene is of and no scene waits for a folder.
pub fn drop_loses(scene_file: bool, world: bool, same_world: bool, waiting: bool) -> bool {
    scene_file || (world && (!same_world || waiting))
}

#[cfg(test)]
mod tests {
    use project::SceneBox;
    use world::Dimension;

    use super::*;

    fn reasons() -> [Then; 8] {
        [
            Then::NewBox(NewBox::Draw),
            Then::NewBox(NewBox::Here([1, 2, 3])),
            Then::ChooseScene,
            Then::Drop(PathBuf::from("a.json")),
            Then::Drop(PathBuf::from("world")),
            Then::World(PathBuf::from("world")),
            Then::Update(crate::newer::number("1.2.0").unwrap()),
            Then::Close,
        ]
    }

    fn scene() -> SceneFile {
        let bounds = SceneBox {
            min: [0; 3],
            max: [16; 3],
        };
        SceneFile::for_box("w".to_string(), Dimension::Overworld, bounds)
    }

    #[test]
    fn without_the_dot_nothing_is_asked() {
        for then in reasons() {
            let mut ask = SceneAsk::default();
            assert_eq!(ask.want(then.clone(), false), Some(then));
            assert!(!ask.asking());
        }
    }

    #[test]
    fn each_reason_waits_for_its_answer() {
        let ctx = egui::Context::default();
        for then in reasons() {
            let mut ask = SceneAsk::default();
            assert_eq!(ask.want(then.clone(), true), None);
            assert!(ask.asking(), "{then:?}");
            // "Don't save".
            assert_eq!(ask.go_on(&ctx), Some(then.clone()));
            assert!(!ask.asking());
            // "Cancel".
            ask.want(then, true);
            ask.cancel(&ctx);
            assert!(!ask.asking());
            assert_eq!(ask.go_on(&ctx), None);
        }
    }

    #[test]
    fn a_second_wish_gets_no_second_question() {
        let ctx = egui::Context::default();
        let mut ask = SceneAsk::default();
        ask.want(Then::ChooseScene, true);
        assert_eq!(ask.want(Then::Close, true), None);
        assert_eq!(ask.want(Then::Close, false), None, "also without the dot");
        assert_eq!(ask.go_on(&ctx), Some(Then::ChooseScene));
    }

    #[test]
    fn save_writes_the_scenes_file_and_says_so() {
        let ctx = egui::Context::default();
        let name = format!("lumlith-gui-ask-{}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&dir);
        let mut saving = Saving::default();
        let mut ask = SceneAsk::default();
        ask.want(Then::Close, true);
        let what = |file| ToSave {
            serial: 3,
            scene: scene(),
            file: Some(file),
            world: "w".to_string(),
        };
        let file = dir.join("a.json");
        ask.save_started(3, write(what(file.clone()), &mut saving));
        assert!(ask.save_runs());
        let (serial, saved) = ask.save_ended().unwrap().unwrap();
        assert_eq!((serial, saved.path()), (3, Some(file.as_path())));
        assert!(!ask.save_runs() && ask.asking(), "it goes on only now");
        assert_eq!(ask.go_on(&ctx), Some(Then::Close));

        // A write that fails says why, and then nothing goes on.
        ask.want(Then::Close, true);
        let below = file.join("b.json");
        ask.save_started(3, write(what(below), &mut saving));
        let (_, saved) = ask.save_ended().unwrap().unwrap();
        assert!(saved.path().is_none() && saved.note().is_some());
        ask.cancel(&ctx);
        assert_eq!(ask.go_on(&ctx), None);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_cancel_of_the_systems_window_is_told() {
        let mut ask = SceneAsk::default();
        ask.want(Then::Close, true);
        let (send, saved) = channel::<Saved>();
        ask.save_started(1, saved);
        assert!(ask.save_ended().is_none(), "still open");
        // As the window drops what it was to write.
        drop(send);
        assert!(matches!(ask.save_ended(), Some(None)));
    }

    #[test]
    fn the_name_of_a_new_scene_and_of_one_with_a_file() {
        assert_eq!(proposed_name(Some("Cherry"), "Town", None), "Cherry.json");
        let none = std::env::temp_dir().join("lumlith-gui-ask-none");
        let name = proposed_name(None, "Town", Some(&none));
        assert_eq!(name, "Town 1.json");
    }

    #[test]
    fn a_long_name_is_shortened_in_the_question() {
        let wide = |words: &str| words.chars().count() as f32;
        assert_eq!(says(None, 10.0, wide), "Save this scene?");
        assert_eq!(
            says(Some("House"), 100.0, wide),
            "Save changes to \"House\"?"
        );
        let short = says(Some("Cherry house at sunset"), 30.0, wide);
        assert_eq!(short, "Save changes to \"Cherry hou\u{2026}\"?");
        assert!(wide(&short) <= 30.0);
    }

    #[test]
    fn what_a_drop_throws_away() {
        assert!(drop_loses(true, false, false, false), "a scene file");
        assert!(drop_loses(false, true, false, false), "another world");
        assert!(!drop_loses(false, true, true, false), "the same world");
        assert!(drop_loses(false, true, true, true), "a waiting scene");
        assert!(!drop_loses(false, false, false, false), "no world");
        assert!(!drop_loses(false, false, false, true));
    }
}
