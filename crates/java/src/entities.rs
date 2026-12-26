//! The entities that are drawn: item frames, paintings and armor stands.

use crate::carried::{item, short};
use crate::nbt::Tag;
use crate::things::{ARMOR_STAND, ITEM_FRAME, PAINTING};

/// The most things that are taken from one chunk.
pub(crate) const MAX_THINGS: usize = 4096;
/// Places beyond these are damaged.
const FAR: f64 = 3.0e7;
const HIGH: f64 = 2048.0;
/// The pose the game gives an armor stand: head, body, arms and legs, in degrees.
const POSE: [(&str, [f64; 3]); 6] = [
    ("Head", [0.0, 0.0, 0.0]),
    ("Body", [0.0, 0.0, 0.0]),
    ("LeftArm", [-10.0, 0.0, -10.0]),
    ("RightArm", [-15.0, 0.0, 10.0]),
    ("LeftLeg", [-1.0, 0.0, -1.0]),
    ("RightLeg", [1.0, 0.0, 1.0]),
];

/// A thing and the cells it shows in, all in world block coordinates.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Thing {
    /// The thing's own cell.
    pub own: [i32; 3],
    pub name: String,
    /// Sorted by key.
    pub properties: Vec<(String, String)>,
    /// The lowest and highest cell it shows in, both included.
    pub low: [i32; 3],
    pub high: [i32; 3],
}

fn number(tag: &Tag) -> Option<f64> {
    let value = match tag {
        Tag::Float(v) => f64::from(*v),
        Tag::Double(v) => *v,
        other => f64::from(other.as_int()?),
    };
    value.is_finite().then_some(value)
}

fn triple(tag: &Tag) -> Option<[f64; 3]> {
    if let Some([x, y, z]) = tag.as_int_array() {
        return Some([f64::from(*x), f64::from(*y), f64::from(*z)]);
    }
    match tag.as_list()? {
        [x, y, z] => Some([number(x)?, number(y)?, number(z)?]),
        _ => None,
    }
}

fn near(place: [f64; 3]) -> Option<[f64; 3]> {
    let [x, y, z] = place;
    (x.abs() < FAR && y.abs() < HIGH && z.abs() < FAR).then_some(place)
}

fn cell_of(place: [f64; 3]) -> [i32; 3] {
    place.map(|v| v.floor() as i32)
}

fn flag(tag: &Tag, key: &str) -> bool {
    tag.get(key).and_then(Tag::as_int).is_some_and(|v| v != 0)
}

/// Properties as they are listed, sorted by key.
fn properties(mut list: Vec<(&str, String)>) -> Vec<(String, String)> {
    list.sort_by(|a, b| a.0.cmp(b.0));
    list.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

/// `x`, `y`, `z` of a place within its cell, in sixteenths.
fn within(place: [f64; 3], cell: [i32; 3]) -> [(&'static str, String); 3] {
    let at = |i: usize| (((place[i] - f64::from(cell[i])) * 16.0).round() as i32).to_string();
    [("x", at(0)), ("y", at(1)), ("z", at(2))]
}

fn frame(tag: &Tag, glow: bool, version: i32) -> Option<Thing> {
    let hung = |key| tag.get(key).and_then(Tag::as_int);
    let stored = tag
        .get("block_pos")
        .and_then(triple)
        .or_else(|| {
            let [x, y, z] = [hung("TileX")?, hung("TileY")?, hung("TileZ")?];
            Some([f64::from(x), f64::from(y), f64::from(z)])
        })
        .or_else(|| tag.get("Pos").and_then(triple))?;
    let cell = cell_of(near(stored)?);
    let facing = match tag.get("Facing")?.as_int()? {
        0 => "down",
        1 => "up",
        2 => "north",
        3 => "south",
        4 => "west",
        5 => "east",
        _ => return None,
    };
    let rotation = tag.get("ItemRotation").and_then(Tag::as_int).unwrap_or(0);
    let mut list = vec![
        ("facing", facing.to_owned()),
        ("glow", glow.to_string()),
        ("invisible", flag(tag, "Invisible").to_string()),
        ("rotation", rotation.rem_euclid(8).to_string()),
    ];
    if let Some(item) = tag.get("Item").and_then(|t| item(t, version)) {
        list.push(("item", item.to_text()));
    }
    Some(Thing {
        own: cell,
        name: ITEM_FRAME.to_owned(),
        properties: properties(list),
        low: cell,
        high: cell,
    })
}

/// Width and height of a painting in blocks; unknown ones count as one.
fn painting_size(variant: &str) -> (i32, i32) {
    match variant {
        "graham" | "prairie_ride" | "wanderer" => (1, 2),
        "courbet" | "creebet" | "pool" | "sea" | "sunset" => (2, 1),
        "baroque" | "bust" | "earth" | "fire" | "humble" | "match" | "skull_and_roses"
        | "stage" | "void" | "water" | "wind" | "wither" => (2, 2),
        "bouquet" | "cavebird" | "cotan" | "dennis" | "endboss" | "fern" | "owlemons"
        | "sunflowers" | "tides" => (3, 3),
        "backyard" | "pond" => (3, 4),
        "changing" | "fighters" | "finding" | "lowmist" | "passage" => (4, 2),
        "donkey_kong" | "skeleton" => (4, 3),
        "burning_skull" | "orb" | "pigscene" | "pointer" | "unpacked" => (4, 4),
        _ => (1, 1),
    }
}

fn painting(tag: &Tag) -> Option<Thing> {
    let middle = near(triple(tag.get("Pos")?)?)?;
    let facing = tag.get("facing").or_else(|| tag.get("Facing"))?.as_int()?;
    let facing = ["south", "west", "north", "east"].get(usize::try_from(facing).ok()?)?;
    let variant = tag.get("variant").or_else(|| tag.get("Motive"))?.as_str()?;
    let variant = short(variant);
    let (width, height) = painting_size(variant);
    let cell = cell_of(middle);
    // The axis the picture is wide in.
    let along = if matches!(*facing, "south" | "north") {
        0
    } else {
        2
    };
    let (mut low, mut high) = (cell, cell);
    for (axis, size) in [(along, width), (1, height)] {
        let half = f64::from(size) / 2.0;
        low[axis] = (middle[axis] - half + 0.01).floor() as i32;
        high[axis] = (middle[axis] + half - 0.01).floor() as i32;
    }
    let mut list = vec![
        ("facing", (*facing).to_owned()),
        ("variant", variant.to_owned()),
    ];
    list.extend(within(middle, cell));
    Some(Thing {
        own: cell,
        name: PAINTING.to_owned(),
        properties: properties(list),
        low,
        high,
    })
}

fn pose(tag: &Tag) -> String {
    let stored = tag.get("Pose");
    let degrees: Vec<String> = POSE
        .iter()
        .flat_map(|(part, usual)| {
            stored
                .and_then(|p| p.get(part))
                .and_then(triple)
                .unwrap_or(*usual)
        })
        .map(|v| (v.round() as i32).to_string())
        .collect();
    format!("[{}]", degrees.join(","))
}

/// What the stand wears and holds, in the forms before and from 1.21.5.
fn equipment(tag: &Tag, version: i32) -> Vec<(&'static str, String)> {
    let new = |key| tag.get("equipment")?.get(key);
    let old = |list, at: usize| tag.get(list)?.as_list()?.get(at);
    [
        ("feet", new("feet").or_else(|| old("ArmorItems", 0))),
        ("legs", new("legs").or_else(|| old("ArmorItems", 1))),
        ("chest", new("chest").or_else(|| old("ArmorItems", 2))),
        ("head", new("head").or_else(|| old("ArmorItems", 3))),
        ("main", new("mainhand").or_else(|| old("HandItems", 0))),
        ("off", new("offhand").or_else(|| old("HandItems", 1))),
    ]
    .into_iter()
    .filter_map(|(key, stored)| Some((key, item(stored?, version)?.to_text())))
    .collect()
}

fn armor_stand(tag: &Tag, version: i32) -> Option<Thing> {
    let foot = near(triple(tag.get("Pos")?)?)?;
    let yaw = tag
        .get("Rotation")
        .and_then(Tag::as_list)
        .and_then(|r| number(r.first()?))
        .unwrap_or(0.0);
    let small = flag(tag, "Small");
    let cell = cell_of(foot);
    // It reaches 0.6 blocks to each side and 2.1 up, a small one half of that.
    let scale = if small { 0.5 } else { 1.0 };
    let (side, tall) = (0.6 * scale, 2.1 * scale);
    let low = cell_of([foot[0] - side, foot[1], foot[2] - side]);
    let high =
        [foot[0] + side, foot[1] + tall, foot[2] + side].map(|v| (v - 1e-6).ceil() as i32 - 1);
    let mut list = vec![
        ("arms", flag(tag, "ShowArms").to_string()),
        ("base", (!flag(tag, "NoBasePlate")).to_string()),
        ("invisible", flag(tag, "Invisible").to_string()),
        ("pose", pose(tag)),
        ("small", small.to_string()),
        ("yaw", ((yaw.round() as i64).rem_euclid(360)).to_string()),
    ];
    list.extend(within(foot, cell));
    list.extend(equipment(tag, version));
    Some(Thing {
        own: cell,
        name: ARMOR_STAND.to_owned(),
        properties: properties(list),
        low,
        high,
    })
}

/// The drawn things of a list of entities of this data version, in the list's order.
pub(crate) fn things(list: &[Tag], version: i32) -> Vec<Thing> {
    list.iter()
        .filter_map(|tag| match short(tag.get("id")?.as_str()?) {
            "item_frame" => frame(tag, false, version),
            "glow_item_frame" => frame(tag, true, version),
            "painting" => painting(tag),
            "armor_stand" => armor_stand(tag, version),
            _ => None,
        })
        .take(MAX_THINGS)
        .collect()
}
