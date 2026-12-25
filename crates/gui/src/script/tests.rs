use super::*;
use crate::ask_path::Reply;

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
            (8, Step::Key(Key::Tab, false)),
            (9, Step::Shot(PathBuf::from("out/a.png"))),
        ]
    );
}

#[test]
fn pick_steps() {
    let text = "pick out/a b\npick cancel\npick later";
    let steps: Vec<Step> = parse(text).unwrap().into_iter().map(|s| s.1).collect();
    let folder = Step::Pick(Reply::Now(Some(PathBuf::from("out/a b"))));
    let rest = [Step::Pick(Reply::Now(None)), Step::Pick(Reply::Later)];
    assert_eq!(steps[0], folder);
    assert_eq!(steps[1..], rest);
    assert!(parse("pick").is_err());
}

#[test]
fn a_right_click() {
    let steps = parse("rclick 3 4").unwrap();
    assert_eq!(steps, [(1, Step::RightClick(pos2(3.0, 4.0)))]);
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
    let text = "scale 1.25\nkey Shift+Tab";
    let steps: Vec<Step> = parse(text).unwrap().into_iter().map(|s| s.1).collect();
    assert_eq!(steps, [Step::Scale(1.25), Step::Key(Key::Tab, true)]);
    let text = "hold W 3\nhold Shift 2\nsamples 64";
    let steps: Vec<Step> = parse(text).unwrap().into_iter().map(|s| s.1).collect();
    let with = |key, modifiers, frames| Step::Hold {
        key,
        modifiers,
        frames,
    };
    let held = |key, frames| with(key, Modifiers::NONE, frames);
    assert_eq!(
        steps,
        [
            held(Some(Key::W), 3),
            with(None, Modifiers::SHIFT, 2),
            Step::Samples(64)
        ]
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
    // Ctrl with a key: both go down and come up together.
    let steps = parse("hold Ctrl+W 30").unwrap();
    assert_eq!(steps[0].1, with(Some(Key::W), Modifiers::CTRL, 30));
    let frames = inputs(&steps[0].1);
    assert_eq!(frames.len(), 31);
    assert_eq!(
        frames[0].events[0],
        Event::ModifiersChanged(Modifiers::CTRL)
    );
    assert!(matches!(
        frames[0].events[1],
        Event::Key {
            key: Key::W,
            pressed: true,
            ..
        }
    ));
    assert_eq!(
        frames[30].events[0],
        Event::ModifiersChanged(Modifiers::NONE)
    );
    assert!(matches!(
        frames[30].events[1],
        Event::Key { pressed: false, .. }
    ));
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
        "key Shift+",
        "scale 3",
        "scale",
        "hold W",
        "hold Nope 3",
        "hold W 0",
        "hold Ctrl+ 3",
        "hold W+S 3",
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

#[test]
fn a_turn_of_the_sun() {
    let steps = parse("sunturn 90\nsunturn 360\nsunturn 0").unwrap();
    let turns: Vec<Step> = steps.into_iter().map(|s| s.1).collect();
    assert_eq!(turns, [90, 0, 0].map(Step::SunTurn));
    assert!(parse("sunturn -1").is_err());
    assert!(parse("sunturn east").is_err());
}

#[test]
fn update_steps() {
    let text = "installed\nunfinished\nupdated\nupdatefailed\nstage download 4 10 2\n\
                stage download 4 - 0\nstage ready\nstage nospace C:\nstage notverified";
    let steps: Vec<Step> = parse(text).unwrap().into_iter().map(|s| s.1).collect();
    let downloading = |total, per_second| {
        Shown::Stage(Stage::Downloading {
            bytes: 4,
            total,
            per_second,
        })
    };
    let failed = |failure| Shown::Stage(Stage::Failed(failure));
    let shown = [
        Shown::Installed,
        Shown::Unfinished,
        Shown::After(After::Updated),
        Shown::After(After::Failed),
        downloading(Some(10), 2),
        downloading(None, 0),
        Shown::Stage(Stage::Ready),
        failed(Failure::NoSpace("C:".to_string())),
        failed(Failure::NotVerified),
    ];
    assert_eq!(steps, shown.map(Step::Update));
    for wrong in [
        "stage",
        "stage download 1 2",
        "stage nospace",
        "installed x",
    ] {
        assert!(parse(wrong).is_err(), "{wrong}");
    }
}

#[test]
fn the_steps_of_whats_new() {
    let steps = parse("notes a b.md\nnotesfail\nnotesloading").unwrap();
    let steps: Vec<Step> = steps.into_iter().map(|s| s.1).collect();
    let file = Step::Notes(PathBuf::from("a b.md"));
    assert_eq!(steps, [file, Step::NotesFail, Step::NotesLoading]);
    assert!(parse("notes").is_err() && parse("notesfail now").is_err());
}
