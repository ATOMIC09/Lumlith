//! Driving the window from a file, without a person.

use crate::about::Given;
use crate::ask_path::Reply;
use crate::self_update::{After, Failure, Stage};
use std::collections::VecDeque;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use eframe::egui::{
    self, DroppedFile, DroppedFileHandle, Event, HoveredFile, Key, Modifiers, MouseWheelSource,
    MouseWheelUnit, PointerButton, Pos2, TouchPhase, pos2, vec2,
};

/// The display scales a script can set.
const SCALES: [f32; 4] = [1.0, 1.25, 1.5, 2.0];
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
/// The longest a `sleep` may be, well inside [`STUCK_LIMIT`].
const MOST_SLEEP: f64 = 30.0;

/// The rounds of GPU work the preview's and the isometric view's workers have started.
static GPU_ROUNDS: AtomicU64 = AtomicU64::new(0);

/// When the isometric view showed a new height under its ceiling, since the last mark.
static HEIGHTS: Mutex<Vec<Instant>> = Mutex::new(Vec::new());

/// The share a script holds the isometric view's swing at.
static SWING_HELD: Mutex<Option<f64>> = Mutex::new(None);

/// The share of its time a script holds a flight at.
static FLIGHT_HELD: Mutex<Option<f64>> = Mutex::new(None);

/// The share of its time a flight of the view is to be held at.
pub fn flight_held() -> Option<f64> {
    *FLIGHT_HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// When a picture of a swing reached the screen, with the number of its turn and whether it was
/// a half one, since the last mark.
static SWINGS: Mutex<Vec<(u64, Instant, bool)>> = Mutex::new(Vec::new());

/// Why turns were made without a swing, since the last mark.
static AT_ONCE: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// The share of its way a swing is to be held at.
pub fn swing_held() -> Option<f64> {
    *SWING_HELD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Notes that a picture of the swing of turn `id` is on screen, for `mark`.
pub fn swing_shown(id: u64, half: bool) {
    let mut shown = SWINGS.lock().unwrap_or_else(PoisonError::into_inner);
    shown.push((id, Instant::now(), half));
}

/// Notes a turn without a swing, for `mark`.
pub fn turned_at_once(why: &str) {
    let mut all = AT_ONCE.lock().unwrap_or_else(PoisonError::into_inner);
    all.push(why.to_string());
}

/// The lines `mark` prints of the turns: the pictures of swings and the time between them, and
/// the turns made at once.
fn swing_lines(label: &str, shown: Vec<(u64, Instant, bool)>, at_once: Vec<String>) -> Vec<String> {
    let mut lines: Vec<String> = at_once
        .into_iter()
        .map(|why| format!("mark {label}: turned at once, {why}"))
        .collect();
    let mut apart: Vec<Duration> = shown
        .windows(2)
        .filter(|w| w[0].0 == w[1].0)
        .map(|w| w[1].1 - w[0].1)
        .collect();
    apart.sort_unstable();
    let ms = |d: Option<&Duration>| d.map_or(0.0, |d| d.as_secs_f64() * 1000.0);
    if !shown.is_empty() {
        lines.push(format!(
            "mark {label}: {} swing pictures, {} half, apart median {:.1} ms, longest {:.1} ms",
            shown.len(),
            shown.iter().filter(|s| s.2).count(),
            ms(apart.get(apart.len() / 2)),
            ms(apart.last()),
        ));
    }
    lines
}

/// Notes that all of the view shows another height, for `mark`.
pub fn height_shown() {
    let mut heights = HEIGHTS.lock().unwrap_or_else(PoisonError::into_inner);
    heights.push(Instant::now());
}

/// What `mark` says of the heights shown at these times; `None` for fewer than two.
fn ceiling_line(label: &str, mut at: Vec<Instant>) -> Option<String> {
    let (first, last) = (*at.first()?, *at.last()?);
    let mut apart: Vec<Duration> = at.windows(2).map(|w| w[1] - w[0]).collect();
    apart.sort_unstable();
    let ms = |d: &Duration| d.as_secs_f64() * 1000.0;
    let rate = apart.len() as f64 / (last - first).as_secs_f64();
    let longest = ms(apart.last()?);
    at.clear();
    Some(format!(
        "mark {label}: {} heights, {rate:.1} per second, median {:.1} ms, longest {longest:.1} ms",
        apart.len() + 1,
        ms(&apart[apart.len() / 2])
    ))
}

/// Counts a round of a worker's GPU work, for `mark`.
pub fn gpu_round() {
    GPU_ROUNDS.fetch_add(1, Ordering::Relaxed);
}

/// One line of a script.
#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    /// Sets the window's size.
    Size(f32, f32),
    /// Sets the pixels per point.
    Scale(f32),
    /// Waits until everything is drawn.
    Wait,
    /// Moves the pointer.
    Move(Pos2),
    /// Clicks at a place.
    Click(Pos2),
    /// Clicks there with the right button.
    RightClick(Pos2),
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
    /// Presses a key, `true` for with Shift.
    Key(Key, bool),
    /// Holds a physical key, Shift, Ctrl or several of them for this many frames.
    Hold {
        /// The key; `None` for modifiers alone.
        key: Option<Key>,
        /// Shift and Ctrl, held with it.
        modifiers: Modifiers,
        /// The frames it is held.
        frames: u32,
    },
    /// Sets how many samples the preview goes to in this run.
    Samples(u32),
    /// Turns path tracing on or off.
    PathTrace(bool),
    /// Turns the isometric view's sun by this many degrees.
    SunTurn(u16),
    /// Holds the isometric view's swing at this share of its way, or no longer.
    Swing(Option<f64>),
    /// Holds the view's flights at this share of their time, or no longer.
    Flight(Option<f64>),
    /// Does nothing for this long.
    Sleep(Duration),
    /// Saves a screenshot.
    Shot(PathBuf),
    /// Holds folders over the window.
    Hover(Vec<PathBuf>),
    /// Takes held folders away again.
    Unhover,
    /// Drops folders on the window.
    Drop(Vec<PathBuf>),
    /// Answers the next question for a folder or a file; `None` cancels it.
    Pick(Reply),
    /// Answers the look for a newer version with this tag; a script run asks nobody.
    Newest(String),
    /// Changes what the window shows of the update; nothing is started.
    Update(Shown),
    /// Gives "What's new" the text of this file as the release's.
    Notes(PathBuf),
    /// Has the fetch for "What's new" fail.
    NotesFail,
    /// Leaves "What's new" loading.
    NotesLoading,
    /// Presses the keys that copy, as the system tells the window of them.
    Copy,
    /// Gives the window the focus back.
    Focus,
    /// Asks the window to close, as its close button does.
    Close,
    /// Shows the window on the screen, so that its frame times are real.
    Visible,
    /// Fails unless a drawn text contains this.
    Expect(String),
    /// Makes trouble with the graphics card.
    Fault(Fault),
}

/// What a script has the window show of the update.
#[derive(Clone, Debug, PartialEq)]
pub enum Shown {
    /// The program counts as installed and signed.
    Installed,
    /// This stage of an update.
    Stage(Stage),
    /// The program was started after an update.
    After(After),
    /// Renders count as unfinished.
    Unfinished,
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
        "scale" => rest
            .parse()
            .ok()
            .filter(|f| SCALES.contains(f))
            .map(Step::Scale),
        "wait" if rest.is_empty() => Some(Step::Wait),
        "move" => pair().map(|(x, y)| Step::Move(pos2(x, y))),
        "click" => pair().map(|(x, y)| Step::Click(pos2(x, y))),
        "rclick" => pair().map(|(x, y)| Step::RightClick(pos2(x, y))),
        "scroll" => match numbers()?[..] {
            [points] => Some(Step::Scroll(points)),
            _ => None,
        },
        "drag" => drag(rest),
        "press" => press(rest),
        "release" if rest.is_empty() => Some(Step::Release),
        "copy" if rest.is_empty() => Some(Step::Copy),
        "notch" => rest
            .parse()
            .ok()
            .filter(|n: &i32| (1..=MOST_FRAMES).contains(&n.unsigned_abs()))
            .map(Step::Notch),
        "type" if !rest.is_empty() => Some(Step::Type(rest.to_string())),
        "mark" if !rest.is_empty() => Some(Step::Mark(rest.to_string())),
        "key" => key(rest),
        "hold" => hold(rest),
        "samples" => rest.parse().ok().filter(|&n| n > 0).map(Step::Samples),
        "pathtrace" => match rest {
            "on" => Some(Step::PathTrace(true)),
            "off" => Some(Step::PathTrace(false)),
            _ => None,
        },
        "swing" => match rest {
            "off" => Some(Step::Swing(None)),
            _ => rest
                .parse()
                .ok()
                .filter(|s| (0.0..=1.0).contains(s))
                .map(|s| Step::Swing(Some(s))),
        },
        "flight" => match rest {
            "off" => Some(Step::Flight(None)),
            _ => rest
                .parse()
                .ok()
                .filter(|s| (0.0..=1.0).contains(s))
                .map(|s| Step::Flight(Some(s))),
        },
        "sunturn" => rest.parse().ok().map(|n: u16| Step::SunTurn(n % 360)),
        "sleep" => rest
            .parse()
            .ok()
            .filter(|&s: &f64| s > 0.0 && s <= MOST_SLEEP)
            .map(|s| Step::Sleep(Duration::from_secs_f64(s))),
        "shot" if !rest.is_empty() => Some(Step::Shot(PathBuf::from(rest))),
        "hover" => paths(rest).map(Step::Hover),
        "unhover" if rest.is_empty() => Some(Step::Unhover),
        "drop" => paths(rest).map(Step::Drop),
        "pick" if rest == "cancel" => Some(Step::Pick(Reply::Now(None))),
        "pick" if rest == "later" => Some(Step::Pick(Reply::Later)),
        "pick" if !rest.is_empty() => Some(Step::Pick(Reply::Now(Some(PathBuf::from(rest))))),
        "newest" if !rest.is_empty() => Some(Step::Newest(rest.to_string())),
        "notes" if !rest.is_empty() => Some(Step::Notes(PathBuf::from(rest))),
        "notesfail" if rest.is_empty() => Some(Step::NotesFail),
        "notesloading" if rest.is_empty() => Some(Step::NotesLoading),
        "installed" if rest.is_empty() => Some(Step::Update(Shown::Installed)),
        "stage" => stage(rest).map(|s| Step::Update(Shown::Stage(s))),
        "updated" if rest.is_empty() => Some(Step::Update(Shown::After(After::Updated))),
        "updatefailed" if rest.is_empty() => Some(Step::Update(Shown::After(After::Failed))),
        "unfinished" if rest.is_empty() => Some(Step::Update(Shown::Unfinished)),
        "focus" if rest.is_empty() => Some(Step::Focus),
        "close" if rest.is_empty() => Some(Step::Close),
        "visible" if rest.is_empty() => Some(Step::Visible),
        "lose" if rest.is_empty() => Some(Step::Fault(Fault::Lose)),
        "gpuerror" if rest.is_empty() => Some(Step::Fault(Fault::Error)),
        "expect" if !rest.is_empty() => Some(Step::Expect(rest.to_string())),
        _ => None,
    }
}

/// The stage of `stage download <bytes> <all|-> <per second>`, `ready`, `notfinished`,
/// `nospace <drive>`, `notverified` or `notstarted`.
fn stage(rest: &str) -> Option<Stage> {
    let words: Vec<&str> = rest.split_whitespace().collect();
    let failed = |failure| Some(Stage::Failed(failure));
    match words[..] {
        ["download", bytes, all, per_second] => Some(Stage::Downloading {
            bytes: bytes.parse().ok()?,
            total: match all {
                "-" => None,
                all => Some(all.parse().ok()?),
            },
            per_second: per_second.parse().ok()?,
        }),
        ["ready"] => Some(Stage::Ready),
        ["notfinished"] => failed(Failure::NotFinished),
        ["nospace", drive] => failed(Failure::NoSpace(drive.to_string())),
        ["notverified"] => failed(Failure::NotVerified),
        ["notstarted"] => failed(Failure::NotStarted),
        _ => None,
    }
}

/// The step `key [Shift+]<name>`.
fn key(rest: &str) -> Option<Step> {
    let (name, shift) = match rest.strip_prefix("Shift+") {
        Some(name) => (name, true),
        None => (rest, false),
    };
    Key::from_name(name).map(|key| Step::Key(key, shift))
}

/// The step `hold [Shift+][Ctrl+]<key> <frames>`; `Shift` and `Ctrl` may also stand alone.
fn hold(rest: &str) -> Option<Step> {
    let (name, frames) = rest.split_once(char::is_whitespace)?;
    let mut key = None;
    let mut modifiers = Modifiers::NONE;
    for part in name.split('+') {
        match part {
            "Shift" => modifiers.shift = true,
            "Ctrl" => modifiers.ctrl = true,
            // One key besides them.
            _ if key.is_none() => key = Some(Key::from_name(part)?),
            _ => return None,
        }
    }
    let frames = frames.trim().parse().ok();
    let frames = frames.filter(|n| (1..=MOST_HELD).contains(n))?;
    Some(Step::Hold {
        key,
        modifiers,
        frames,
    })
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
    let key = |key, pressed, shift: bool| Event::Key {
        key,
        physical_key: None,
        pressed,
        repeat: false,
        modifiers: if shift { Modifiers::SHIFT } else { modifiers },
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
        Step::RightClick(pos) => [
            events(vec![
                Event::PointerMoved(*pos),
                button_event(*pos, PointerButton::Secondary, true),
            ]),
            events(vec![button_event(*pos, PointerButton::Secondary, false)]),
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
        Step::Copy => [events(vec![Event::Copy])].into(),
        Step::Key(k, shift) => [
            events(vec![key(*k, true, *shift)]),
            events(vec![key(*k, false, *shift)]),
        ]
        .into(),
        Step::Hold {
            key,
            modifiers: with,
            frames,
        } => {
            let event = |pressed| {
                let mut all = Vec::new();
                if *with != modifiers {
                    let now = if pressed { *with } else { modifiers };
                    all.push(Event::ModifiersChanged(now));
                }
                all.extend(key.map(|key| Event::Key {
                    key,
                    physical_key: Some(key),
                    pressed,
                    repeat: false,
                    modifiers: *with,
                }));
                events(all)
            };
            let mut all: VecDeque<Input> = [event(true)].into();
            all.extend((1..*frames).map(|_| Input::default()));
            all.push_back(event(false));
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
        | Step::Scale(_)
        | Step::Wait
        | Step::Shot(_)
        | Step::Expect(_)
        | Step::Mark(_)
        | Step::Samples(_)
        | Step::PathTrace(_)
        | Step::SunTurn(_)
        | Step::Swing(_)
        | Step::Flight(_)
        | Step::Sleep(_)
        | Step::Fault(_)
        | Step::Close
        | Step::Pick(_)
        | Step::Newest(_)
        | Step::Update(_)
        | Step::Notes(_)
        | Step::NotesFail
        | Step::NotesLoading
        // Needs the place of the press, which the runner holds.
        | Step::Release
        | Step::Visible => VecDeque::new(),
    }
}

/// A script being run.
pub struct Script {
    steps: VecDeque<(usize, Step)>,
    input: VecDeque<Input>,
    /// Where the last `press` or `move` left the pointer.
    pressed: Pos2,
    held: Vec<PathBuf>,
    /// When the step in hand was begun.
    begun: Option<Instant>,
    calm: u32,
    /// The preview's samples, once a step has set them.
    samples: Option<u32>,
    /// What a step asks the path tracing switch to be.
    path_tracing: Option<bool>,
    /// What a step answers the next question for a folder with.
    pick: Option<Reply>,
    /// The tag a step answers the look for a newer version with.
    newest: Option<String>,
    /// What a step has the window show of the update.
    update: Option<Shown>,
    /// What a step gives "What's new".
    notes: Option<Given>,
    /// The isometric view's sun turn, once a step has set it.
    sun_turn: Option<u16>,
    /// The pixels per point of the run.
    scale: f32,
    /// Frames since `visible` showed the window.
    shown: u32,
    shot: Option<Receiver<Arc<egui::ColorImage>>>,
    done: Arc<AtomicUsize>,
    /// The frame and work times since the last mark.
    times: Vec<(Duration, Duration)>,
    marked: Instant,
    /// The preview's finished pictures since the last mark, once it has been on screen.
    pictures: Option<u32>,
    /// The heights that reached the screen since the last mark, with how long each took.
    heights: Vec<(Option<i32>, Duration)>,
    /// How long each light that reached the screen since the last mark took.
    lights: Vec<Duration>,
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
            path_tracing: None,
            pick: None,
            newest: None,
            update: None,
            notes: None,
            sun_turn: None,
            scale: 1.0,
            shown: 0,
            shot: None,
            done,
            times: Vec::new(),
            marked: Instant::now(),
            pictures: None,
            heights: Vec::new(),
            lights: Vec::new(),
            fault: None,
        }
    }

    /// The trouble a step has asked for since the last call.
    pub fn take_fault(&mut self) -> Option<Fault> {
        self.fault.take()
    }

    /// The value of the path tracing switch a step has asked for since the last call.
    pub fn take_path_tracing(&mut self) -> Option<bool> {
        self.path_tracing.take()
    }

    /// The answer a step has set for the next question for a folder, taken once.
    pub fn take_pick(&mut self) -> Option<Reply> {
        self.pick.take()
    }

    /// The tag a step has set as the newest release, taken once.
    pub fn take_newest(&mut self) -> Option<String> {
        self.newest.take()
    }

    /// What a step has set the window to show of the update, taken once.
    pub fn take_update(&mut self) -> Option<Shown> {
        self.update.take()
    }

    /// What a step has given "What's new", taken once.
    pub fn take_notes(&mut self) -> Option<Given> {
        self.notes.take()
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
        self.heights.clear();
        self.lights.clear();
    }

    /// The pixels per point a window of this run has.
    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// How many samples the preview goes to, if a step has said.
    pub fn samples(&self) -> Option<u32> {
        self.samples
    }

    /// The degrees the isometric view's sun is turned, if a step has said.
    pub fn sun_turn(&self) -> Option<u16> {
        self.sun_turn
    }

    /// Takes a frame's time since the one before, and the time the window's thread spent on it.
    pub fn timed(&mut self, frame: Duration, work: Duration) {
        self.times.push((frame, work));
    }

    /// Takes the pictures the preview finished since the frame before.
    pub fn pictured(&mut self, pictures: u32) {
        *self.pictures.get_or_insert(0) += pictures;
    }

    /// Takes the heights that reached the map since the frame before.
    pub fn heights(&mut self, shown: Vec<(Option<i32>, Duration)>) {
        self.heights.extend(shown);
    }

    /// Takes the lights that reached the map since the frame before.
    pub fn lights(&mut self, shown: Vec<Duration>) {
        self.lights.extend(shown);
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
            Step::Scale(scale) => {
                if first {
                    self.scale = *scale;
                    ctx.set_pixels_per_point(*scale);
                } else if (ctx.pixels_per_point() - scale).abs() < 0.001 {
                    return Ok(true);
                } else if spent > REPLY_LIMIT {
                    return Err(format!("the scale stayed at {}", ctx.pixels_per_point()));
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
                if let Some(line) = heights_line(label, since, &self.heights) {
                    let _ = writeln!(std::io::stdout(), "{line}");
                }
                self.heights.clear();
                if let Some(line) = lights_line(label, since, &self.lights) {
                    let _ = writeln!(std::io::stdout(), "{line}");
                }
                self.lights.clear();
                let shown =
                    std::mem::take(&mut *HEIGHTS.lock().unwrap_or_else(PoisonError::into_inner));
                if let Some(line) = ceiling_line(label, shown) {
                    let _ = writeln!(std::io::stdout(), "{line}");
                }
                let swings =
                    std::mem::take(&mut *SWINGS.lock().unwrap_or_else(PoisonError::into_inner));
                let at_once =
                    std::mem::take(&mut *AT_ONCE.lock().unwrap_or_else(PoisonError::into_inner));
                for line in swing_lines(label, swings, at_once) {
                    let _ = writeln!(std::io::stdout(), "{line}");
                }
                let rounds = GPU_ROUNDS.swap(0, Ordering::Relaxed);
                let _ = writeln!(std::io::stdout(), "mark {label}: {rounds} GPU rounds");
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
            Step::Pick(answer) => {
                self.pick = Some(answer.clone());
                Ok(true)
            }
            Step::Newest(tag) => {
                self.newest = Some(tag.clone());
                Ok(true)
            }
            Step::Update(shown) => {
                self.update = Some(shown.clone());
                Ok(true)
            }
            Step::Notes(path) => {
                let text = std::fs::read_to_string(path)
                    .map_err(|e| format!("cannot read the notes: {e}"))?;
                self.notes = Some(Given::text(&text));
                Ok(true)
            }
            Step::NotesFail => {
                self.notes = Some(Given::Failed);
                Ok(true)
            }
            Step::NotesLoading => {
                self.notes = Some(Given::Loading);
                Ok(true)
            }
            Step::PathTrace(on) => {
                self.path_tracing = Some(*on);
                Ok(true)
            }
            Step::SunTurn(degrees) => {
                self.sun_turn = Some(*degrees);
                Ok(true)
            }
            Step::Flight(share) => {
                *FLIGHT_HELD.lock().unwrap_or_else(PoisonError::into_inner) = *share;
                Ok(true)
            }
            Step::Swing(held) => {
                *SWING_HELD.lock().unwrap_or_else(PoisonError::into_inner) = *held;
                Ok(true)
            }
            Step::Sleep(long) => Ok(spent >= *long),
            Step::Fault(fault) => {
                self.fault = Some(*fault);
                Ok(true)
            }
            Step::Close => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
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
                // A `release` lets go where the pointer was last put.
                if let Step::Press { to, .. } | Step::Move(to) = step {
                    self.pressed = *to;
                }
                self.input = inputs(step);
                Ok(true)
            }
        }
    }
}

/// The line `mark` prints of the heights that reached the screen, if any did.
fn heights_line(label: &str, since: Duration, shown: &[(Option<i32>, Duration)]) -> Option<String> {
    let mut times: Vec<Duration> = shown.iter().map(|s| s.1).collect();
    times.sort_unstable();
    let mut heights: Vec<Option<i32>> = shown.iter().map(|s| s.0).collect();
    heights.sort_unstable();
    heights.dedup();
    let ms = |d: &Duration| d.as_secs_f64() * 1000.0;
    Some(format!(
        "mark {label}: {} heights shown, {:.1} per second, from change to screen median {:.1} ms, \
         longest {:.1} ms",
        heights.len(),
        heights.len() as f64 / since.as_secs_f64().max(0.001),
        ms(times.get(times.len() / 2)?),
        ms(times.last()?),
    ))
}

/// The line `mark` prints of the lights that reached the screen, if any did.
fn lights_line(label: &str, since: Duration, shown: &[Duration]) -> Option<String> {
    let mut times = shown.to_vec();
    times.sort_unstable();
    let ms = |d: &Duration| d.as_secs_f64() * 1000.0;
    Some(format!(
        "mark {label}: {} lights shown, {:.1} per second, from change to screen median {:.1} ms, \
         longest {:.1} ms",
        times.len(),
        times.len() as f64 / since.as_secs_f64().max(0.001),
        ms(times.get(times.len() / 2)?),
        ms(times.last()?),
    ))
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
mod tests;
