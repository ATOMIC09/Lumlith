//! Which layers a block shows, with which pictures and where.

use world::BlockState;

use super::banner;
use super::book;
use super::old_pictures;
use super::place::{Map, angle, clockwise, facing, rotation};
use crate::state::{is_true, property, short_name};
use crate::things::Data;

/// How far the cloth of a banner swings out from its upper edge, in degrees.
const SWING: f32 = -2.25;

/// How far the dragon head's lower jaw hangs open with no power, in radians.
const GAPE: f32 = 0.2;

/// The jaw's hinge in the frame of the dragon head's layer.
const HINGE: [f32; 3] = [0.0, -2.99, -6.0];

/// One layer in the cell, or some of its parts.
pub(super) struct Piece {
    pub(super) layer: &'static str,
    pub(super) image: String,
    /// From the layer's frame to the cell, after `pose`.
    pub(super) map: Map,
    /// A further pose of single parts in the layer's frame.
    pub(super) pose: Box<dyn Fn(&str) -> Map>,
    pub(super) takes: fn(&str) -> bool,
}

fn piece(layer: &'static str, image: impl Into<String>, map: Map) -> Piece {
    Piece {
        layer,
        image: image.into(),
        map,
        pose: Box::new(|_| Map::shift([0.0; 3])),
        takes: |_| true,
    }
}

/// The first of the pictures the game has, else the first.
fn first(has: &dyn Fn(&str) -> bool, keys: [String; 2]) -> String {
    let [a, b] = keys;
    if !has(&a) && has(&b) { b } else { a }
}

fn data(state: &BlockState) -> Option<Data> {
    Data::from_text(&property(state, crate::things::DATA)?)
}

/// The pieces of a block that has no boxes in the files.
pub(super) fn pieces(state: &BlockState, has: &dyn Fn(&str) -> bool) -> Option<Vec<Piece>> {
    let name = short_name(state);
    match name {
        "chest" => Some(chest(state, "normal", has)),
        "trapped_chest" => Some(chest(state, "trapped", has)),
        "ender_chest" => Some(chest(state, "ender", has)),
        "shulker_box" => Some(shulker(state, "shulker")),
        "decorated_pot" => Some(pot(state, has)),
        "conduit" => Some(vec![piece(
            "conduit#shell",
            "entity/conduit/base",
            Map::shift([8.0; 3]),
        )]),
        _ => copper_chest(state, name, has)
            .or_else(|| coloured_shulker(state, name))
            .or_else(|| head(state, name, has))
            .or_else(|| golem(state, name, has))
            .or_else(|| banners(state, name, has))
            .or_else(|| bed(state, name))
            .or_else(|| sign(state, name)),
    }
}

/// The pieces that belong to a block besides the boxes of its files.
pub(super) fn additions(state: &BlockState, has: &dyn Fn(&str) -> bool) -> Option<Vec<Piece>> {
    let book_picture = || {
        first(
            has,
            [
                "entity/enchanting_table_book".into(),
                "entity/enchantment/enchanting_table_book".into(),
            ],
        )
    };
    match short_name(state) {
        "bell" => Some(vec![piece(
            "bell",
            "entity/bell/bell_body",
            Map::shift([0.0; 3]),
        )]),
        "lectern" if is_true(state, "has_book") => {
            let turn = clockwise(angle(&facing(state, "north")) + 180.0);
            let mut open = piece("book", book_picture(), book::on_the_desk().then(turn));
            open.pose = Box::new(book::open);
            Some(vec![open])
        }
        "enchanting_table" => {
            let mut closed = piece("book", book_picture(), book::over_the_table());
            closed.pose = Box::new(book::closed);
            closed.takes = |part| !part.starts_with("flip_page");
            Some(vec![closed])
        }
        _ => None,
    }
}

fn chest(state: &BlockState, picture: &str, has: &dyn Fn(&str) -> bool) -> Vec<Piece> {
    let turn = clockwise(angle(&facing(state, "north")));
    // Only chests that can pair have a type.
    let (layer, end) = match property(state, "type").as_deref() {
        Some("left") if picture != "ender" => ("double_chest_left", "_left"),
        Some("right") if picture != "ender" => ("double_chest_right", "_right"),
        _ => ("chest", ""),
    };
    let name = format!("{picture}{end}");
    let image = old_pictures::chest_key(&name, has);
    vec![piece(layer, image, turn)]
}

fn copper_chest(state: &BlockState, name: &str, has: &dyn Fn(&str) -> bool) -> Option<Vec<Piece>> {
    let name = name.strip_prefix("waxed_").unwrap_or(name);
    let picture = match name {
        "copper_chest" => "copper",
        "exposed_copper_chest" => "copper_exposed",
        "weathered_copper_chest" => "copper_weathered",
        "oxidized_copper_chest" => "copper_oxidized",
        _ => return None,
    };
    Some(chest(state, picture, has))
}

/// The turn that points the top of a shulker box where it faces.
fn upright_to(facing: &str) -> Map {
    let middle = [8.0; 3];
    let x = |degrees| Map::turn(0, degrees, middle);
    let z = |degrees| Map::turn(2, degrees, middle);
    match facing {
        "down" => x(180.0),
        "south" => x(90.0),
        "north" => z(180.0).then(x(90.0)),
        "west" => z(90.0).then(x(90.0)),
        "east" => z(-90.0).then(x(90.0)),
        _ => Map::shift([0.0; 3]),
    }
}

fn shulker(state: &BlockState, picture: &str) -> Vec<Piece> {
    let map =
        Map::scale([1.0, -1.0, -1.0], [8.0, 24.0, 8.0]).then(upright_to(&facing(state, "up")));
    vec![piece(
        "shulker_box",
        format!("entity/shulker/{picture}"),
        map,
    )]
}

fn coloured_shulker(state: &BlockState, name: &str) -> Option<Vec<Piece>> {
    let colour = name.strip_suffix("_shulker_box")?;
    banner::dye(colour)?;
    Some(shulker(state, &format!("shulker_{colour}")))
}

fn head(state: &BlockState, name: &str, has: &dyn Fn(&str) -> bool) -> Option<Vec<Piece>> {
    let (kind, wall) = ["_wall_skull", "_wall_head", "_skull", "_head"]
        .iter()
        .find_map(|end| Some((name.strip_suffix(end)?, end.starts_with("_wall"))))?;
    let (layer, picture) = match kind {
        "skeleton" => ("skeleton_skull", "skeleton/skeleton"),
        "wither_skeleton" => ("wither_skeleton_skull", "skeleton/wither_skeleton"),
        "zombie" => ("zombie_head", "zombie/zombie"),
        "creeper" => ("creeper_head", "creeper/creeper"),
        "piglin" => ("piglin_head", "piglin/piglin"),
        "dragon" => ("dragon_skull", "enderdragon/dragon"),
        "player" => ("player_head", "player/wide/steve"),
        _ => return None,
    };
    // At no turn the face looks north.
    let stand = Map::scale([-1.0, -1.0, 1.0], [8.0, 0.0, 8.0]);
    let map = if wall {
        let towards = angle(&facing(state, "north"));
        // Back against the wall behind, and up.
        let back = clockwise(towards).apply([8.0, 0.0, 4.0]);
        stand
            .then(clockwise(towards + 180.0))
            .then(Map::shift([back[0] - 8.0, 4.0, back[2] - 8.0]))
    } else {
        stand.then(clockwise(rotation(state)))
    };
    // Games before 1.19.3 have one Steve, not one for each width of arms.
    let picture = match kind {
        "player" => first(has, [format!("entity/{picture}"), "entity/steve".into()]),
        _ => format!("entity/{picture}"),
    };
    let mut head = piece(layer, picture, map);
    if kind == "dragon" {
        // The table holds the boxes at rest; the game turns the jaw when it draws the head.
        head.pose = Box::new(|part| match part {
            "jaw" => Map::turn(0, GAPE.to_degrees(), HINGE),
            _ => Map::shift([0.0; 3]),
        });
    }
    Some(vec![head])
}

fn golem(state: &BlockState, name: &str, has: &dyn Fn(&str) -> bool) -> Option<Vec<Piece>> {
    let name = name.strip_prefix("waxed_").unwrap_or(name);
    let age = name.strip_suffix("copper_golem_statue")?;
    let end = match age {
        "" => "",
        "exposed_" => "_exposed",
        "weathered_" => "_weathered",
        "oxidized_" => "_oxidized",
        _ => return None,
    };
    // The standing statue was measured with the ground at y 24, the other poses with it at 0.
    let (layer, ground) = match property(state, "copper_golem_pose").as_deref() {
        Some("running") => ("copper_golem_running", 0.0),
        Some("sitting") => ("copper_golem_sitting", 0.0),
        Some("star") => ("copper_golem_star", 0.0),
        _ => ("copper_golem", 24.0),
    };
    let map = Map::scale([-1.0, -1.0, 1.0], [8.0, ground, 8.0])
        .then(clockwise(angle(&facing(state, "north")) + 180.0));
    // Games before 26.1 put the age before the golem's name.
    let picture = first(
        has,
        [
            format!("entity/copper_golem/copper_golem{end}"),
            format!("entity/copper_golem/{age}copper_golem"),
        ],
    );
    Some(vec![piece(layer, picture, map)])
}

fn pot(state: &BlockState, has: &dyn Fn(&str) -> bool) -> Vec<Piece> {
    let turn = clockwise(angle(&facing(state, "north")) + 180.0);
    let sherds = match data(state) {
        Some(Data::Pot { sherds }) => sherds,
        _ => Default::default(),
    };
    let base = "entity/decorated_pot/decorated_pot_base";
    let mut pieces = vec![piece("decorated_pot_base", base, turn)];
    let sides: [fn(&str) -> bool; 4] = [
        |part| part == "back",
        |part| part == "left",
        |part| part == "right",
        |part| part == "front",
    ];
    for (takes, sherd) in sides.into_iter().zip(sherds) {
        let picture = match sherd
            .as_deref()
            .and_then(|s| s.strip_suffix("_pottery_sherd"))
        {
            // 1.19.4 has the words the other way round.
            Some(kind) => first(
                has,
                [
                    format!("entity/decorated_pot/{kind}_pottery_pattern"),
                    format!("entity/decorated_pot/pottery_pattern_{kind}"),
                ],
            ),
            None => "entity/decorated_pot/decorated_pot_side".to_string(),
        };
        let mut side = piece("decorated_pot_sides", picture, turn);
        side.takes = takes;
        pieces.push(side);
    }
    pieces
}

fn banners(state: &BlockState, name: &str, has: &dyn Fn(&str) -> bool) -> Option<Vec<Piece>> {
    let (colour, wall) = match name.strip_suffix("_wall_banner") {
        Some(colour) => (colour, true),
        None => (name.strip_suffix("_banner")?, false),
    };
    banner::dye(colour)?;
    let patterns = match data(state) {
        Some(Data::Banner { patterns }) => patterns,
        _ => Vec::new(),
    };
    let wood = first(has, banner::plain_pictures());
    let cloth = banner::key(colour, &patterns, has);
    // The upper edge of the cloth that it swings about.
    let (main, flag, turn, edge) = if wall {
        let turn = angle(&facing(state, "north"));
        ("wall_banner", "wall_banner#flag", turn, [0.0, -20.5, 8.5])
    } else {
        let edge = [0.0, -44.0, -2.0];
        (
            "standing_banner",
            "standing_banner#flag",
            rotation(state),
            edge,
        )
    };
    let third = 2.0 / 3.0;
    let map = Map::scale([third, -third, -third], [8.0, 0.0, 8.0]).then(clockwise(turn));
    let mut cloth = piece(flag, cloth, map);
    cloth.pose = Box::new(move |_| Map::turn(0, SWING, edge));
    Some(vec![piece(main, wood, map), cloth])
}

fn bed(state: &BlockState, name: &str) -> Option<Vec<Piece>> {
    let colour = name.strip_suffix("_bed")?;
    banner::dye(colour)?;
    let layer = match property(state, "part").as_deref() {
        Some("head") => "bed_head",
        _ => "bed_foot",
    };
    // Laid down, the pillow towards +z before the turn.
    let lay = Map::axes(
        [[-1.0, 0.0, 0.0], [0.0, 0.0, -1.0], [0.0, -1.0, 0.0]],
        [16.0, 9.0, 16.0],
    );
    let map = lay.then(clockwise(angle(&facing(state, "north"))));
    Some(vec![piece(layer, format!("entity/bed/{colour}"), map)])
}

fn sign(state: &BlockState, name: &str) -> Option<Vec<Piece>> {
    let towards = || clockwise(angle(&facing(state, "north")));
    let third = 2.0 / 3.0;
    let small = Map::scale([third, -third, -third], [8.0, 8.0, 8.0]);
    let hung = Map::scale([1.0, -1.0, -1.0], [8.0, 10.0, 8.0]);
    let (wood, layer, map, hanging) = if let Some(wood) = name.strip_suffix("_wall_hanging_sign") {
        (wood, "hanging_sign/wall", hung.then(towards()), true)
    } else if let Some(wood) = name.strip_suffix("_hanging_sign") {
        let layer = if is_true(state, "attached") {
            "hanging_sign/ceiling_middle"
        } else {
            "hanging_sign/ceiling"
        };
        (wood, layer, hung.then(clockwise(rotation(state))), true)
    } else if let Some(wood) = name.strip_suffix("_wall_sign") {
        let map = small.then(Map::shift([0.0, -5.0, -7.0])).then(towards());
        (wood, "sign/wall", map, false)
    } else {
        let wood = name.strip_suffix("_sign")?;
        let map = small.then(clockwise(rotation(state)));
        (wood, "sign/standing", map, false)
    };
    let folder = if hanging { "signs/hanging" } else { "signs" };
    Some(vec![piece(layer, format!("entity/{folder}/{wood}"), map)])
}
