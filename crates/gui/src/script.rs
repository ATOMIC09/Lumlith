//! Driving the window from a file, without a person.

use std::collections::VecDeque;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, DroppedFile, DroppedFileHandle, Event, HoveredFile, Key, Modifiers, MouseWheelSource,
    MouseWheelUnit, PointerButton, Pos2, TouchPhase, pos2, vec2,
};

/// The most frames a `drag` or `notch` may take.
const MOST_FRAMES: u32 = 1000;
/// The most frames a `hold` may take: the frames of a hidden window can be very short.
const MOST_HELD: u32 = 100_000;
/// How long `wait` may take.
const WAIT_LIMIT: Duration = Duration::from_secs(60);
/// How long a new size or a screenshot may take.
const REPLY_LIMIT: Duration = Duration::from_secs(20);
/// Frames in a row without change after which all is drawn.
const CALM_FRAMES: u32 = 3;
/// Frames the window is shown before the script goes on after `visible`.
const SHOWN_FRAMES: u32 = 10;
/// How long no step may finish before the program is stopped from outside its window.
const STUCK_LIMIT: Duration = Duration::from_secs(90);

/// One line of a script.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Sets the window's size.
    Size(f32, f32),
    /// Waits until everything is drawn.
    Wait,
    /// Moves the pointer.
    Move(Pos2),
    /// Clicks at a place.
    Click(Pos2),
    /// Turns the wheel; positive moves down the page.
    Scroll(f32),
    /// Drags with a button from one place to another in this many moves.
    Drag {
        /// Where the button is pressed.
        from: Pos2,
        /// Where it is released.
        to: Pos2,
        /// The number of moves.
        frames: u32,
        /// The button held.
        button: PointerButton,
    },
    /// Drags with the left button and keeps it held.
    Press {
        /// Where the button is pressed.
        from: Pos2,
        /// Where the pointer is left.
        to: Pos2,
        /// The number of moves.
        frames: u32,
    },
    /// Releases the button of a `press`.
    Release,
    /// Turns the wheel by whole notches; positive is away from the user.
    Notch(i32),
    /// Types a text.
    Type(String),
    /// Prints the frame times since the last mark.
    Mark(String),
    /// Presses a key.
    Key(Key),
    /// Holds a physical key, or else Shift, for this many frames.
    Hold {
        /// The key; `None` for Shift.
        key: Option<Key>,
        /// The frames it is held.
        frames: u32,
    },
    /// Sets how many samples the preview goes to in this run.
    Samples(u32),
    /// Saves a screenshot.
    Shot(PathBuf),
    /// Holds folders over the window.
    Hover(Vec<PathBuf>),
    /// Takes held folders away again.
    Unhover,
    /// Drops folders on the window.
    Drop(Vec<PathBuf>),
    /// Gives the window the focus back.
    Focus,
    /// Shows the window on the screen, so that its frame times are real.
    Visible,
    /// Fails unless a drawn text contains this.
    Expect(String),
    /// Makes trouble with the graphics card.
    Fault(Fault),
}

/// Trouble a script makes with the window's graphics device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// The device is destroyed.
    Lose,
    /// One invalid call.
    Error,
}

/// Reads a script; each step keeps its line number.
pub fn parse(text: &str) -> Result<Vec<(usize, Step)>, String> {
    let mut steps = Vec::new();
    for (i, line) in text.lines().enumerate() {
        let number = i + 1;
        // `#` starts a comment at the start of a line or after a space.
        let end = line
            .char_indices()
            .find(|&(at, c)| {
                c == '#'
                    && line[..at]
                        .chars()
                        .next_back()
                        .is_none_or(char::is_whitespace)
            })
            .map_or(line.len(), |(at, _)| at);
        let line = line[..end].trim();
        if line.is_empty() {
            continue;
        }
        let (word, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        let step = step(word, rest.trim())
            .ok_or_else(|| format!("script line {number}: unknown step '{line}'"))?;
        steps.push((number, step));
    }
    Ok(steps)
}

/// The step of a line's first word and the rest.
fn step(word: &str, rest: &str) -> Option<Step> {
    let numbers = || -> Option<Vec<f32>> {
        rest.split_whitespace()
            .map(|n| n.parse().ok().filter(|n: &f32| n.is_finite()))
            .collect()
    };
    let pair = || match numbers()?[..] {
        [a, b] => Some((a, b)),
        _ => None,
    };
    match word {
        "size" => pair()
            .filter(|&(w, h)| w >= 1.0 && h >= 1.0)
            .map(|(w, h)| Step::Size(w, h)),
        "wait" if rest.is_empty() => Some(Step::Wait),
        "move" => pair().map(|(x, y)| Step::Move(pos2(x, y))),
        "click" => pair().map(|(x, y)| Step::Click(pos2(x, y))),
        "scroll" => match numbers()?[..] {
            [points] => Some(Step::Scroll(points)),
            _ => None,
        },
        "drag" => drag(rest),
        "press" => press(rest),
        "release" if rest.is_empty() => Some(Step::Release),
        "notch" => rest
            .parse()
            .ok()
            .filter(|n: &i32| (1..=MOST_FRAMES).contains(&n.unsigned_abs()))
            .map(Step::Notch),
        "type" if !rest.is_empty() => Some(Step::Type(rest.to_string())),
        "mark" if !rest.is_empty() => Some(Step::Mark(rest.to_string())),
        "key" => Key::from_name(rest).map(Step::Key),
        "hold" => hold(rest),
        "samples" => rest.parse().ok().filter(|&n| n > 0).map(Step::Samples),
        "shot" if !rest.is_empty() => Some(Step::Shot(PathBuf::from(rest))),
        "hover" => paths(rest).map(Step::Hover),
        "unhover" if rest.is_empty() => Some(Step::Unhover),
        "drop" => paths(rest).map(Step::Drop),
        "focus" if rest.is_empty() => Some(Step::Focus),
        "visible" if rest.is_empty() => Some(Step::Visible),
        "lose" if rest.is_empty() => Some(Step::Fault(Fault::Lose)),
        "gpuerror" if rest.is_empty() => Some(Step::Fault(Fault::Error)),
        "expect" if !rest.is_empty() => Some(Step::Expect(rest.to_string())),
        _ => None,
    }
}

/// The step `hold <key> <frames>`.
fn hold(rest: &str) -> Option<Step> {
    let (name, frames) = rest.split_once(char::is_whitespace)?;
    let key = match name {
        "Shift" => None,
        _ => Some(Key::from_name(name)?),
    };
    let frames = frames.trim().parse().ok();
    let frames = frames.filter(|n| (1..=MOST_HELD).contains(n))?;
    Some(Step::Hold { key, frames })
}

/// The step `drag <x0> <y0> <x1> <y1> <frames> [left|right|middle]`.
fn drag(rest: &str) -> Option<Step> {
    let mut words: Vec<&str> = rest.split_whitespace().collect();
    let button = match words.last() {
        Some(&"left") => Some(PointerButton::Primary),
        Some(&"right") => Some(PointerButton::Secondary),
        Some(&"middle") => Some(PointerButton::Middle),
        _ => None,
    };
    if button.is_some() {
        words.pop();
    }
    let [x0, y0, x1, y1, frames] = words[..] else {
        return None;
    };
    let number = |n: &str| n.parse().ok().filter(|n: &f32| n.is_finite());
    Some(Step::Drag {
        from: pos2(number(x0)?, number(y0)?),
        to: pos2(number(x1)?, number(y1)?),
        frames: frames
            .parse()
            .ok()
            .filter(|n| (1..=MOST_FRAMES).contains(n))?,
        button: button.unwrap_or(PointerButton::Primary),
    })
}

/// The step `press <x0> <y0> <x1> <y1> <frames>`.
fn press(rest: &str) -> Option<Step> {
    // A sixth word would name a button.
    if rest.split_whitespace().count() != 5 {
        return None;
    }
    match drag(rest)? {
        Step::Drag {
            from, to, frames, ..
        } => Some(Step::Press { from, to, frames }),
        _ => None,
    }
}

/// The paths of a step; several are separated by `|`, which no Windows path has.
fn paths(rest: &str) -> Option<Vec<PathBuf>> {
    rest.split('|')
        .map(|p| Some(p.trim()).filter(|p| !p.is_empty()).map(PathBuf::from))
        .collect()
}

/// A file as the script drops it.
#[derive(Debug)]
struct Dropped(PathBuf);

impl DroppedFile for Dropped {
    fn path(&self) -> &Path {
        &self.0
    }

    fn bytes(&self) -> Result<Vec<u8>, String> {
        std::fs::read(&self.0).map_err(|e| e.to_string())
    }
}

/// The input of one frame.
#[derive(Default)]
struct Input {
    events: Vec<Event>,
    /// What is held over the window from this frame on; `None` leaves it.
    held: Option<Vec<PathBuf>>,
    dropped: Vec<PathBuf>,
}

/// A button pressed at `from` and moved to `to` in `frames` moves.
fn held_drag(from: Pos2, to: Pos2, frames: u32, button: PointerButton) -> VecDeque<Input> {
    let start = Input {
        events: vec![Event::PointerMoved(from), button_event(from, button, true)],
        ..Input::default()
    };
    let moves = (1..=frames).map(|i| Input {
        events: vec![Event::PointerMoved(from.lerp(to, i as f32 / frames as f32))],
        ..Input::default()
    });
    std::iter::once(start).chain(moves).collect()
}

fn button_event(pos: Pos2, button: PointerButton, pressed: bool) -> Event {
    Event::PointerButton {
        pos,
        button,
        pressed,
        modifiers: Modifiers::NONE,
    }
}

/// The input of a step, one for each frame.
fn inputs(step: &Step) -> VecDeque<Input> {
    let modifiers = Modifiers::NONE;
    let wheel = |unit, y| Event::MouseWheel {
        unit,
        delta: vec2(0.0, y),
        phase: TouchPhase::Move,
        source: MouseWheelSource::Wheel,
        modifiers,
    };
    let key = |key, pressed| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers,
    };
    let events = |events| Input {
        events,
        ..Input::default()
    };
    match step {
        Step::Move(pos) => [events(vec![Event::PointerMoved(*pos)])].into(),
        Step::Click(pos) => [
            events(vec![
                Event::PointerMoved(*pos),
                button_event(*pos, PointerButton::Primary, true),
            ]),
            events(vec![button_event(*pos, PointerButton::Primary, false)]),
        ]
        .into(),
        Step::Scroll(points) => [events(vec![wheel(MouseWheelUnit::Point, -points)])].into(),
        Step::Drag {
            from,
            to,
            frames,
            button,
        } => {
            let mut all = held_drag(*from, *to, *frames, *button);
            all.push_back(events(vec![button_event(*to, *button, false)]));
            all
        }
        Step::Press { from, to, frames } => held_drag(*from, *to, *frames, PointerButton::Primary),
        Step::Notch(n) => (0..n.unsigned_abs())
            .map(|_| events(vec![wheel(MouseWheelUnit::Line, n.signum() as f32)]))
            .collect(),
        Step::Type(text) => [events(vec![Event::Text(text.clone())])].into(),
        Step::Key(k) => [events(vec![key(*k, true)]), events(vec![key(*k, false)])].into(),
        Step::Hold { key, frames } => {
            let event = |pressed| match *key {
                Some(key) => Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers,
                },
                None if pressed => Event::ModifiersChanged(Modifiers::SHIFT),
                None => Event::ModifiersChanged(modifiers),
            };
            let mut all: VecDeque<Input> = [events(vec![event(true)])].into();
            all.extend((1..*frames).map(|_| Input::default()));
            all.push_back(events(vec![event(false)]));
            all
        }
        Step::Hover(paths) => [Input {
            held: Some(paths.clone()),
            ..Input::default()
        }]
        .into(),
        Step::Unhover => [Input {
            held: Some(Vec::new()),
            ..Input::default()
        }]
        .into(),
        Step::Drop(paths) => [Input {
            held: Some(Vec::new()),
            dropped: paths.clone(),
            ..Input::default()
        }]
        .into(),
        Step::Focus => [events(vec![Event::WindowFocused(true)])].into(),
        Step::Size(..)
        | Step::Wait
        | Step::Shot(_)
        | Step::Expect(_)
        | Step::Mark(_)
        | Step::Samples(_)
        | Step::Fault(_)
        // Needs the place of the press, which the runner holds.
        | Step::Release
        | Step::Visible => VecDeque::new(),
    }
}

/// A script being run.
pub struct Script {
    steps: VecDeque<(usize, Step)>,
    input: VecDeque<Input>,
    /// Where the last `press` left the pointer.
    pressed: Pos2,
    held: Vec<PathBuf>,
    /// When the step in hand was begun.
    begun: Option<Instant>,
    calm: u32,
    /// The preview's samples, once a step has set them.
    samples: Option<u32>,
    /// Frames since `visible` showed the window.
    shown: u32,
    shot: Option<Receiver<Arc<egui::ColorImage>>>,
    done: Arc<AtomicUsize>,
    /// The frame and work times since the last mark.
    times: Vec<(Duration, Duration)>,
    marked: Instant,
    /// The preview's finished pictures since the last mark, once it has been on screen.
    pictures: Option<u32>,
    /// What a step asks to be done to the device.
    fault: Option<Fault>,
}

impl Script {
    /// Makes the runner and the thread that stops a run that hangs.
    pub fn new(steps: Vec<(usize, Step)>) -> Script {
        let done = Arc::new(AtomicUsize::new(0));
        let watched = Arc::clone(&done);
        std::thread::spawn(move || {
            let mut seen = 0;
            loop {
                std::thread::sleep(STUCK_LIMIT);
                let now = watched.load(Ordering::Relaxed);
                if now == seen {
                    eprintln!("error: the script made no progress");
                    std::process::exit(1);
                }
                seen = now;
            }
        });
        Script {
            steps: steps.into(),
            input: VecDeque::new(),
            pressed: Pos2::ZERO,
            held: Vec::new(),
            begun: None,
            calm: 0,
            samples: None,
            shown: 0,
            shot: None,
            done,
            times: Vec::new(),
            marked: Instant::now(),
            pictures: None,
            fault: None,
        }
    }

    /// The trouble a step has asked for since the last call.
    pub fn take_fault(&mut self) -> Option<Fault> {
        self.fault.take()
    }

    /// Makes ready to go on in a new window; the step in hand starts again.
    pub fn restart(&mut self) {
        self.input.clear();
        self.held.clear();
        self.begun = None;
        self.calm = 0;
        self.shot = None;
        self.times.clear();
        self.marked = Instant::now();
        self.pictures = None;
    }

    /// How many samples the preview goes to, if a step has said.
    pub fn samples(&self) -> Option<u32> {
        self.samples
    }

    /// Takes a frame's time since the one before, and the time the window's thread spent on it.
    pub fn timed(&mut self, frame: Duration, work: Duration) {
        self.times.push((frame, work));
    }

    /// Takes the pictures the preview finished since the frame before.
    pub fn pictured(&mut self, pictures: u32) {
        *self.pictures.get_or_insert(0) += pictures;
    }

    /// Replaces the window's input by that of the script.
    pub fn feed(&mut self, raw: &mut egui::RawInput) {
        let input = self.input.pop_front().unwrap_or_default();
        raw.events = input.events;
        raw.focused = true;
        if let Some(held) = input.held {
            self.held = held;
        }
        raw.hovered_files = self
            .held
            .iter()
            .map(|p| HoveredFile {
                path: Some(p.clone()),
                ..Default::default()
            })
            .collect();
        raw.dropped_files = input
            .dropped
            .into_iter()
            .map(|p| Arc::new(Dropped(p)) as DroppedFileHandle)
            .collect();
    }

    /// Goes on after a frame; `changing` is true while the frame was not the last word,
    /// `drawn` holds its texts and `map` the lines a screenshot of an opened world prints.
    /// Returns how the run ended, once it has.
    pub fn advance(
        &mut self,
        ctx: &egui::Context,
        changing: bool,
        drawn: &[String],
        map: Option<&str>,
    ) -> Option<Result<(), String>> {
        ctx.request_repaint();
        self.calm = if changing { 0 } else { self.calm + 1 };
        if !self.input.is_empty() {
            return None;
        }
        let Some((number, step)) = self.steps.front().cloned() else {
            return Some(Ok(()));
        };
        match self.run(ctx, &step, drawn, map) {
            Ok(false) => None,
            Ok(true) => {
                self.steps.pop_front();
                self.begun = None;
                self.done.fetch_add(1, Ordering::Relaxed);
                None
            }
            Err(e) => Some(Err(format!("script line {number}: {e}"))),
        }
    }

    /// Does what one frame can of a step; true when the step is done.
    fn run(
        &mut self,
        ctx: &egui::Context,
        step: &Step,
        drawn: &[String],
        map: Option<&str>,
    ) -> Result<bool, String> {
        let first = self.begun.is_none();
        let spent = self.begun.get_or_insert_with(Instant::now).elapsed();
        match step {
            Step::Size(w, h) => {
                let wanted = vec2(*w, *h).round();
                let size = ctx.content_rect().size();
                if first {
                    ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(wanted));
                } else if (size - wanted).length() < 0.5 {
                    return Ok(true);
                } else if spent > REPLY_LIMIT {
                    return Err(format!("the window stayed at {}x{}", size.x, size.y));
                }
                Ok(false)
            }
            Step::Visible => {
                if first {
                    self.shown = 0;
                    // The window was made inactive, so showing it does not take the focus.
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos2(40.0, 40.0)));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
                } else {
                    self.shown += 1;
                }
                Ok(self.shown >= SHOWN_FRAMES)
            }
            Step::Wait if self.calm >= CALM_FRAMES => Ok(true),
            Step::Wait if spent > WAIT_LIMIT => {
                Err("the window was still busy after 60 s".to_string())
            }
            Step::Wait => Ok(false),
            Step::Expect(text) if drawn.iter().any(|d| d.contains(text)) => Ok(true),
            Step::Expect(text) => Err(format!("no drawn text contains '{text}'")),
            Step::Mark(label) => {
                let since = self.marked.elapsed();
                let line = mark_line(label, since, &self.times);
                let _ = writeln!(std::io::stdout(), "{line}");
                if let Some(pictures) = self.pictures.take() {
                    let rate = f64::from(pictures) / since.as_secs_f64().max(0.001);
                    let _ = writeln!(
                        std::io::stdout(),
                        "mark {label}: {rate:.1} pictures per second"
                    );
                }
                self.times.clear();
                self.marked = Instant::now();
                Ok(true)
            }
            Step::Shot(path) => {
                let Some(receiver) = &self.shot else {
                    let (send, receive) = channel();
                    let woken = ctx.clone();
                    ctx.request_screenshot(move |image| {
                        let _ = send.send(image);
                        woken.request_repaint();
                    });
                    self.shot = Some(receive);
                    return Ok(false);
                };
                if let Ok(image) = receiver.try_recv() {
                    self.shot = None;
                    save(path, &image)?;
                    if let Some(line) = map {
                        let _ = writeln!(std::io::stdout(), "{line}");
                    }
                    return Ok(true);
                }
                if spent > REPLY_LIMIT {
                    return Err("no screenshot arrived".to_string());
                }
                Ok(false)
            }
            Step::Samples(n) => {
                self.samples = Some(*n);
                Ok(true)
            }
            Step::Fault(fault) => {
                self.fault = Some(*fault);
                Ok(true)
            }
            Step::Release => {
                let released = button_event(self.pressed, PointerButton::Primary, false);
                self.input = [Input {
                    events: vec![released],
                    ..Input::default()
                }]
                .into();
                Ok(true)
            }
            _ => {
                if let Step::Press { to, .. } = step {
                    self.pressed = *to;
                }
                self.input = inputs(step);
                Ok(true)
            }
        }
    }
}

/// The line `mark` prints.
fn mark_line(label: &str, since: Duration, times: &[(Duration, Duration)]) -> String {
    let ms = |d: Option<Duration>| d.unwrap_or_default().as_secs_f64() * 1000.0;
    let mut frames: Vec<Duration> = times.iter().map(|t| t.0).collect();
    frames.sort_unstable();
    // The least time that 95 of 100 frames do not exceed.
    let most = frames.get((frames.len() * 95).div_ceil(100).saturating_sub(1));
    format!(
        "mark {label}: {} ms, {} frames, 95% within {:.1} ms, longest {:.1} ms, \
         longest work {:.1} ms",
        since.as_millis(),
        frames.len(),
        ms(most.copied()),
        ms(frames.last().copied()),
        ms(times.iter().map(|t| t.1).max()),
    )
}

/// Writes a screenshot as an opaque PNG.
fn save(path: &Path, image: &egui::ColorImage) -> Result<(), String> {
    let [width, height] = image.resolution();
    let rgb: Vec<u8> = image
        .pixels()
        .iter()
        .flat_map(|p| [p.r(), p.g(), p.b()])
        .collect();
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).map_err(|e| format!("cannot make the folder: {e}"))?;
    }
    image::RgbImage::from_raw(width as u32, height as u32, rgb)
        .ok_or("the screenshot has the wrong size")?
        .save_with_format(path, image::ImageFormat::Png)
        .map_err(|e| format!("cannot write the screenshot: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_step() {
        let text = "# a run\nsize 800 500\nwait # settle\n\nmove 1 2\nclick 3 4\nscroll -40\nkey Tab\nshot out/a.png\n";
        let steps = parse(text).unwrap();
        assert_eq!(
            steps,
            [
                (2, Step::Size(800.0, 500.0)),
                (3, Step::Wait),
                (5, Step::Move(pos2(1.0, 2.0))),
                (6, Step::Click(pos2(3.0, 4.0))),
                (7, Step::Scroll(-40.0)),
                (8, Step::Key(Key::Tab)),
                (9, Step::Shot(PathBuf::from("out/a.png"))),
            ]
        );
    }

    #[test]
    fn folder_steps() {
        let text = "hover a b\nunhover\ndrop a | b\nfocus\nexpect Open in\nvisible";
        let steps: Vec<Step> = parse(text).unwrap().into_iter().map(|s| s.1).collect();
        let path = |p: &str| PathBuf::from(p);
        assert_eq!(
            steps,
            [
                Step::Hover(vec![path("a b")]),
                Step::Unhover,
                Step::Drop(vec![path("a"), path("b")]),
                Step::Focus,
                Step::Expect("Open in".to_string()),
                Step::Visible,
            ]
        );
    }

    #[test]
    fn map_steps() {
        let text = "drag 1 2 3 4 5\ndrag 1 2 3 4 5 right\ndrag 1 2 3 4 1 middle\n\
                    drag 1 2 3 4 1000 left\nnotch -3\ntype 12 -40\nmark after zoom";
        let steps: Vec<Step> = parse(text).unwrap().into_iter().map(|s| s.1).collect();
        let drag = |frames, button| Step::Drag {
            from: pos2(1.0, 2.0),
            to: pos2(3.0, 4.0),
            frames,
            button,
        };
        assert_eq!(
            steps,
            [
                drag(5, PointerButton::Primary),
                drag(5, PointerButton::Secondary),
                drag(1, PointerButton::Middle),
                drag(1000, PointerButton::Primary),
                Step::Notch(-3),
                Step::Type("12 -40".to_string()),
                Step::Mark("after zoom".to_string()),
            ]
        );
    }

    #[test]
    fn a_drag_presses_moves_and_releases() {
        let step = parse("drag 0 0 30 60 3 right").unwrap().remove(0).1;
        let events: Vec<Vec<Event>> = inputs(&step).into_iter().map(|i| i.events).collect();
        assert_eq!(events.len(), 5);
        let press = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let moved = |x, y| vec![Event::PointerMoved(pos2(x, y))];
        let start = pos2(0.0, 0.0);
        assert_eq!(events[0], [Event::PointerMoved(start), press(start, true)]);
        assert_eq!(
            events[1..4],
            [moved(10.0, 20.0), moved(20.0, 40.0), moved(30.0, 60.0)]
        );
        assert_eq!(events[4], [press(pos2(30.0, 60.0), false)]);
    }

    #[test]
    fn a_press_stays_down_until_release() {
        let steps = parse("press 0 0 30 60 3\nrelease").unwrap();
        let (from, to) = (pos2(0.0, 0.0), pos2(30.0, 60.0));
        let press = Step::Press {
            from,
            to,
            frames: 3,
        };
        assert_eq!(steps, [(1, press.clone()), (2, Step::Release)]);
        let events: Vec<Vec<Event>> = inputs(&press).into_iter().map(|i| i.events).collect();
        assert_eq!(events.len(), 4);
        let down = button_event(from, PointerButton::Primary, true);
        assert_eq!(events[0], [Event::PointerMoved(from), down]);
        assert_eq!(events[3], [Event::PointerMoved(to)]);
    }

    #[test]
    fn a_notch_a_frame() {
        let frames = inputs(&Step::Notch(-2));
        assert_eq!(frames.len(), 2);
        for frame in frames {
            assert!(matches!(
                frame.events[..],
                [Event::MouseWheel {
                    unit: MouseWheelUnit::Line,
                    delta,
                    ..
                }] if delta == vec2(0.0, -1.0)
            ));
        }
    }

    #[test]
    fn a_mark_sums_up_its_frames() {
        let ms = Duration::from_millis;
        let times: Vec<_> = (1..=20).rev().map(|i| (ms(i), ms(i / 2))).collect();
        assert_eq!(
            mark_line("a", ms(250), &times),
            "mark a: 250 ms, 20 frames, 95% within 19.0 ms, longest 20.0 ms, longest work 10.0 ms"
        );
        assert_eq!(
            mark_line("b", ms(0), &[]),
            "mark b: 0 ms, 0 frames, 95% within 0.0 ms, longest 0.0 ms, longest work 0.0 ms"
        );
    }

    #[test]
    fn preview_steps() {
        let faults = parse("lose\ngpuerror").unwrap();
        let faults: Vec<Step> = faults.into_iter().map(|s| s.1).collect();
        assert_eq!(faults, [Fault::Lose, Fault::Error].map(Step::Fault));
        let text = "hold W 3\nhold Shift 2\nsamples 64";
        let steps: Vec<Step> = parse(text).unwrap().into_iter().map(|s| s.1).collect();
        let held = |key, frames| Step::Hold { key, frames };
        assert_eq!(
            steps,
            [held(Some(Key::W), 3), held(None, 2), Step::Samples(64)]
        );
        // A press, two frames with the key still down, then the release.
        let frames: Vec<usize> = inputs(&steps[0]).iter().map(|i| i.events.len()).collect();
        assert_eq!(frames, [1, 0, 0, 1]);
        let shift: Vec<Vec<Event>> = inputs(&steps[1]).into_iter().map(|i| i.events).collect();
        let changed = |m| vec![Event::ModifiersChanged(m)];
        assert_eq!(
            shift,
            [changed(Modifiers::SHIFT), vec![], changed(Modifiers::NONE)]
        );
    }

    #[test]
    fn mistakes_name_their_line() {
        for bad in [
            "jump",
            "size 800",
            "size 0 5",
            "wait 3",
            "move a b",
            "scroll",
            "key Nope",
            "hold W",
            "hold Nope 3",
            "hold W 0",
            "samples 0",
            "shot",
            "hover",
            "drop a |",
            "unhover x",
            "focus x",
            "visible x",
            "expect",
            "drag 1 2 3 4",
            "drag 1 2 3 4 0",
            "drag 1 2 3 4 1001",
            "drag 1 2 3 4 5 up",
            "drag 1 2 3 x 5",
            "press 1 2 3 4",
            "press 1 2 3 4 5 left",
            "release now",
            "notch",
            "notch 0",
            "notch 1.5",
            "type",
            "mark",
        ] {
            let error = parse(&format!("wait\n{bad}")).unwrap_err();
            assert!(error.starts_with("script line 2:"), "{bad}: {error}");
        }
    }

    #[test]
    fn a_click_releases_in_the_next_frame() {
        assert_eq!(inputs(&Step::Click(pos2(1.0, 1.0))).len(), 2);
        assert!(inputs(&Step::Wait).is_empty());
    }
}
