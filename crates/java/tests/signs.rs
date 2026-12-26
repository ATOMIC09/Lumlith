//! The text of signs, in every form it was stored in.

mod built;
mod common;

use built::*;
use common::*;
use java::Tag;
use java::things::{Data, Run, Side};

fn run(of: &str) -> Run {
    Run {
        text: of.to_owned(),
        ..Run::default()
    }
}

/// The four lines of the front of a sign whose block entity has `rest`.
fn front_of(tag: &str, version: i32, rest: Vec<(&str, Tag)>) -> (Side, Side) {
    let sign = [1, 2, 3];
    let root = chunk_of(
        version,
        vec![blocks_at(
            0,
            &[([1, 2, 3], block("minecraft:oak_sign", &[]))],
        )],
        vec![block_entity("minecraft:sign", sign, rest)],
    );
    let (_temp, world) = world_of(tag, version, &[(0, 0, root)], &[]);
    match data_at(&read(&world, 0, 0), sign) {
        Some(Data::Sign { front, back }) => (front, back),
        other => panic!("no sign: {other:?}"),
    }
}

#[test]
fn old_sign_has_a_front_of_json() {
    let (front, back) = front_of(
        "sign-old",
        OLD,
        vec![
            ("Text1", text(r#"{"extra":[{"text":"Reset"}],"text":""}"#)),
            ("Text2", text(r#""plain""#)),
            ("Text3", text(r#"{"text":""}"#)),
            ("Text4", text("not json")),
            ("Color", text("red")),
            ("GlowingText", byte(1)),
        ],
    );
    assert_eq!(front.colour, "red");
    assert!(front.glowing);
    assert_eq!(front.lines[0], [run("Reset")]);
    assert_eq!(front.lines[1], [run("plain")]);
    assert!(front.lines[2].is_empty());
    assert_eq!(front.lines[3], [run("not json")]);
    assert_eq!(back, Side::default());
}

#[test]
fn sign_of_two_sides_in_json_with_inherited_styles() {
    let line = r##"{"text":"a","color":"gold","bold":true,"extra":[{"text":"b"},
        {"text":"c","bold":false,"color":"#12AB00","italic":true,"extra":["d"]},
        {"translate":"some.key","underlined":true},{"translate":"k","fallback":"f"},
        {"selector":"@p"},{"score":{}}]}"##;
    let side = |lines: [&str; 4]| {
        compound(vec![
            ("messages", list(lines.map(text).to_vec())),
            ("color", text("blue")),
            ("has_glowing_text", byte(0)),
        ])
    };
    let (front, back) = front_of(
        "sign-json",
        3900,
        vec![
            ("front_text", side([line, r#""""#, r#""""#, r#""""#])),
            (
                "back_text",
                side([r#"["x",{"text":"y"}]"#, "null", "", r#"{"text":"z"}"#]),
            ),
        ],
    );
    let gold = Run {
        colour: Some("#ffaa00".to_owned()),
        bold: true,
        ..Run::default()
    };
    let green = Run {
        colour: Some("#12ab00".to_owned()),
        italic: true,
        ..Run::default()
    };
    let with = |style: &Run, of: &str| Run {
        text: of.to_owned(),
        ..style.clone()
    };
    let under = Run {
        underlined: true,
        ..gold.clone()
    };
    assert_eq!(
        front.lines[0],
        [
            with(&gold, "a"),
            with(&gold, "b"),
            with(&green, "c"),
            with(&green, "d"),
            with(&under, "some.key"),
            with(&gold, "f"),
        ]
    );
    assert_eq!(front.colour, "blue");
    assert_eq!(back.lines[0], [run("x"), run("y")]);
    assert!(back.lines[1].is_empty() && back.lines[2].is_empty());
    assert_eq!(back.lines[3], [run("z")]);
}

#[test]
fn sign_of_data_and_mixed_forms() {
    let compound_line = compound(vec![
        ("text", text("a")),
        ("color", text("red")),
        ("strikethrough", byte(1)),
        ("obfuscated", byte(1)),
        (
            "extra",
            list(vec![
                // A list of mixed kinds is stored as compounds with an empty key.
                compound(vec![("", text("b"))]),
                compound(vec![("text", text("c")), ("obfuscated", byte(0))]),
            ]),
        ),
    ]);
    let lines = list(vec![
        compound(vec![("", compound_line)]),
        compound(vec![("", text(r#"{"text":"no json"}"#))]),
        compound(vec![("", list(vec![text("l"), text("m")]))]),
        compound(vec![("", text(""))]),
    ]);
    let (front, back) = front_of(
        "sign-data",
        NEW,
        vec![("front_text", compound(vec![("messages", lines)]))],
    );
    let red = Run {
        colour: Some("#ff5555".to_owned()),
        strikethrough: true,
        obfuscated: true,
        ..Run::default()
    };
    let part = |of: &str, obfuscated| Run {
        text: of.to_owned(),
        obfuscated,
        ..red.clone()
    };
    assert_eq!(
        front.lines[0],
        [part("a", true), part("b", true), part("c", false)]
    );
    assert_eq!(front.lines[1], [run(r#"{"text":"no json"}"#)]);
    assert_eq!(front.lines[2], [run("l"), run("m")]);
    assert_eq!(front.colour, "black");
    assert_eq!(back, Side::default());

    // Data in a chunk of the time of JSON is read too.
    let (front, _) = front_of(
        "sign-mixed",
        OLD,
        vec![("Text1", compound(vec![("text", text("data"))]))],
    );
    assert_eq!(front.lines[0], [run("data")]);
}
