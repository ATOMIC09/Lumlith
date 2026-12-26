//! The views that read block states only against the 3D scene, cell by cell (needs
//! `LUMLITH_PACKS`, and `LUMLITH_DATA` for the world test).

use std::collections::BTreeMap;
use std::path::PathBuf;

use bedrock::BedrockWorld;
use bedrock::atlas::load_texture;
use bedrock::chest_halves::{ChunkEntities, ViewSource};
use bedrock::details::{self, Sources, block_details};
use bedrock::entities::{
    ArmorStand, BannerPattern, BlockBox, BlockEntity, BlockEntityKind, Item, OtherEntity, SignSide,
};
use bedrock::font::Font;
use bedrock::models::build_model;
use bedrock::packs::{PackStack, read_latest};
use bedrock::scene_cells::BedrockCells;
use bedrock::view_data::AIR;
use blocks::Registry;
use scene::{RenderBox, Scene, build};
use world::{
    Biomes, BlockState, Bounds, Chunk, ChunkPos, Dimension, PropValue, Section, SectionLayer,
    WorldError, WorldSource,
};

const DIM: Dimension = Dimension::Overworld;

/// A made-up image name of a map's picture.
const MAP_PICTURE: &str = "world/map/7/0000000000000000";

fn packs() -> Option<(PathBuf, PackStack)> {
    let Some(dir) = std::env::var_os("LUMLITH_PACKS").map(PathBuf::from) else {
        eprintln!("LUMLITH_PACKS is not set; skipping");
        return None;
    };
    let stack = PackStack::open(&dir).unwrap();
    Some((dir, stack))
}

fn state(name: &str, properties: &[(&str, PropValue)]) -> BlockState {
    let properties = properties
        .iter()
        .map(|(n, v)| (n.to_string(), v.clone()))
        .collect();
    BlockState::new(format!("minecraft:{name}"), properties)
}

/// Blocks and their block entities.
#[derive(Default)]
struct Made {
    blocks: BTreeMap<[i32; 3], BlockState>,
    entities: Vec<BlockEntity>,
    /// In the order of the 3D scene: by x, z, then y.
    stands: Vec<ArmorStand>,
}

impl Made {
    fn add(&mut self, pos: [i32; 3], block: BlockState, kind: Option<BlockEntityKind>) {
        self.blocks.insert(pos, block);
        self.entities
            .extend(kind.map(|kind| BlockEntity { pos, kind }));
    }
}

fn in_chunk(pos: [i32; 3], chunk: ChunkPos) -> bool {
    (pos[0] >> 4, pos[2] >> 4) == (chunk.x, chunk.z)
}

impl WorldSource for Made {
    fn dimensions(&self) -> Vec<Dimension> {
        vec![DIM]
    }

    fn chunks(&self, _: Dimension) -> Result<Vec<ChunkPos>, WorldError> {
        Ok([[0, 0], [1, 0], [0, 1], [1, 1]]
            .map(|[x, z]| ChunkPos { x, z })
            .to_vec())
    }

    fn read_chunk(&self, dim: Dimension, pos: ChunkPos) -> Result<Option<Chunk>, WorldError> {
        let mut sections: BTreeMap<i8, SectionLayer> = BTreeMap::new();
        for (&at, block) in self.blocks.iter().filter(|(at, _)| in_chunk(**at, pos)) {
            let layer = sections
                .entry((at[1] >> 4) as i8)
                .or_insert_with(|| SectionLayer {
                    palette: vec![BlockState::new("minecraft:air", vec![])],
                    indices: vec![0; 4096],
                });
            let [x, y, z] = at.map(|v| (v & 15) as usize);
            layer.indices[(y << 8) | (z << 4) | x] = layer.palette.len() as u16;
            layer.palette.push(block.clone());
        }
        let sections = sections
            .into_iter()
            .map(|(y, layer)| Section {
                y,
                layers: vec![layer],
            })
            .collect();
        Ok(Some(Chunk {
            pos,
            dimension: dim,
            sections,
            biomes: Biomes {
                palette: vec!["unknown".to_string()],
                columns: vec![0; 256],
            },
        }))
    }

    fn bounds(&self, _: Dimension) -> Result<Option<Bounds>, WorldError> {
        Ok(None)
    }
}

impl ChunkEntities for Made {
    fn block_entities_of(&self, _: Dimension, pos: ChunkPos) -> Vec<BlockEntity> {
        let here = self.entities.iter().filter(|e| in_chunk(e.pos, pos));
        here.cloned().collect()
    }

    fn armor_stands_of(&self, _: Dimension, pos: ChunkPos) -> Vec<ArmorStand> {
        let foot = |s: &ArmorStand| s.pos.map(|v| v.floor() as i32);
        let here = self.stands.iter().filter(|s| in_chunk(foot(s), pos));
        here.cloned().collect()
    }

    // Map 7 has a picture; any other has no record.
    fn map_image(&self, id: i64) -> Option<String> {
        (id == 7).then(|| MAP_PICTURE.to_string())
    }
}

/// The parts of a cell's model, in a fixed order.
fn parts(scene: &Scene, registry: &Registry, [x, y, z]: [i32; 3]) -> Vec<String> {
    let Some(id) = scene.model_id(scene.cell(x, y, z)) else {
        return Vec::new();
    };
    let mut out: Vec<String> = registry
        .get(id)
        .parts
        .iter()
        .map(|p| format!("{p:?}"))
        .collect();
    out.sort();
    out
}

/// Compares every cell of `bbox` as the 3D scene and as the views build it; the number of cells
/// the details changed.
fn compare(
    (dir, stack): &(PathBuf, PackStack),
    world: &dyn WorldSource,
    entities: &dyn ChunkEntities,
    (records, stands): (&[BlockEntity], &[ArmorStand]),
    bbox: RenderBox,
) -> usize {
    let mut registry = Registry::new();
    let mut cells = BedrockCells::new(stack, &mut registry);
    let (scene, _) = build(world, bbox, &mut cells).unwrap();
    let plain = scene;
    let mut font = Font::from_packs(dir, stack);
    let mut sources = Sources {
        font: &mut font,
        has_image: &|key| stack.files.contains_key(key),
        read: &|path| read_latest(dir, stack, path),
        image: &|key| load_texture(stack, key).ok(),
        map: &|id| entities.map_image(id),
        block_model: &|state| build_model(stack, state),
    };
    let mut found = block_details(
        records,
        |[x, y, z]| {
            if !bbox.contains(x, y, z) {
                return None;
            }
            let id = plain.model_id(plain.cell(x, y, z))?;
            Some((registry.states(id), registry.get(id)))
        },
        &mut sources,
        || false,
    );
    details::armor_stands(
        stands,
        &|path| read_latest(dir, stack, path),
        &sources,
        &mut found,
        || false,
    );
    let mut cells = BedrockCells::new(stack, &mut registry);
    let (plain_again, _) = build(world, bbox, &mut cells).unwrap();
    let before = plain;
    let (full, _) = details::apply(plain_again, &mut registry, &found.list).unwrap();

    let view = ViewSource::new(world, Some(entities)).with_stands(stack);
    let mut view_registry = Registry::new();
    let mut cells = BedrockCells::new(stack, &mut view_registry);
    let (seen, _) = build(&view, bbox, &mut cells).unwrap();

    let mut changed = 0;
    let [x0, y0, z0] = bbox.min;
    let [x1, y1, z1] = bbox.max;
    for y in y0..y1 {
        for z in z0..z1 {
            for x in x0..x1 {
                let at = [x, y, z];
                let want = parts(&full, &registry, at);
                let got = parts(&seen, &view_registry, at);
                assert!(got == want, "cell {at:?}");
                changed += usize::from(want != parts(&before, &registry, at));
            }
        }
    }
    // The pictures the views made for them can be read by their keys.
    // (Map pictures are read from open worlds; `maps` tests that.)
    for key in found.images.keys() {
        assert!(load_texture(stack, key).is_ok(), "{key}");
    }
    changed
}

fn item(name: &str, block: Option<BlockState>) -> Item {
    Item {
        name: format!("minecraft:{name}"),
        damage: 0,
        count: 1,
        block,
        map_id: (name == "filled_map").then_some(7),
        custom_colour: None,
        trim: None,
        enchanted: false,
        cloth: None,
    }
}

#[test]
fn every_kind_looks_as_in_the_3d_scene() {
    let Some(packs) = packs() else { return };
    let int = PropValue::Int;
    let text = |s: &str| PropValue::Str(s.to_string());
    let side = |lines: &[&str]| SignSide {
        lines: lines.iter().map(|l| l.to_string()).collect(),
        colour: 0xFF00_0000,
        glow: false,
    };
    let banner = |base| BlockEntityKind::Banner {
        base,
        ominous: false,
        patterns: vec![BannerPattern {
            code: "bs".into(),
            colour: 4,
        }],
    };
    let frame = |name: &str, block| BlockEntityKind::Frame {
        glow: false,
        item: Some(item(name, block)),
        rotation: 45.0,
    };

    let mut made = Made::default();
    for x in 0..16 {
        let bed = state("bed", &[("direction", int(0))]);
        let colour = x as u8;
        made.add([x, 0, 0], bed, Some(BlockEntityKind::Bed { colour }));
        // Banners on section borders, turned every way, up to the edge of the chunk.
        let standing = state("standing_banner", &[("ground_sign_direction", int(x))]);
        made.add([x, 15, 2], standing, Some(banner(x)));
    }
    let sign = state("standing_sign", &[("ground_sign_direction", int(2))]);
    let kind = BlockEntityKind::Sign {
        hanging: false,
        front: side(&["made up", "text"]),
        back: side(&["back"]),
        waxed: false,
    };
    made.add([0, 0, 4], sign, Some(kind));
    let wall = |facing| state("wall_banner", &[("facing_direction", int(facing))]);
    // Hangs into a section that is not there, over the border of the chunk in x.
    made.add([15, 32, 4], wall(3), Some(banner(1)));
    made.add([16, 32, 4], wall(2), Some(banner(2)));
    // Into the cell of a standing banner, and beside a fence.
    made.add([4, 17, 2], wall(3), Some(banner(3)));
    made.add([9, 31, 4], state("oak_fence", &[]), None);
    made.add([10, 32, 4], wall(4), Some(banner(5)));
    let frame_state = state("frame", &[("facing_direction", int(3))]);
    let log = state("oak_log", &[("pillar_axis", text("y"))]);
    made.add([0, 0, 6], frame_state.clone(), Some(frame("diamond", None)));
    made.add(
        [1, 0, 6],
        frame_state.clone(),
        Some(frame("oak_log", Some(log))),
    );
    made.add([2, 0, 6], frame_state, Some(frame("filled_map", None)));
    let shelf = state(
        "oak_shelf",
        &[("minecraft:cardinal_direction", text("south"))],
    );
    let items = Box::new([Some(item("apple", None)), None, Some(item("stick", None))]);
    made.add([3, 0, 6], shelf, Some(BlockEntityKind::Shelf { items }));
    for (x, name) in ["skeleton_skull", "dragon_head", "skull"]
        .into_iter()
        .enumerate()
    {
        let head = state(name, &[("facing_direction", int(1))]);
        let kind = BlockEntityKind::Skull {
            skull_type: 5,
            // At a diagonal turn the dragon's snout pokes a hair into the next cell, which the
            // views leave out.
            rotation: 0.0,
        };
        made.add([4 + x as i32 * 2, 0, 8], head, Some(kind));
    }
    let shulker = BlockEntityKind::Other(OtherEntity {
        id: "ShulkerBox".into(),
        facing: Some(5),
    });
    made.add([0, 0, 10], state("red_shulker_box", &[]), Some(shulker));
    let poppy = BlockEntityKind::FlowerPot {
        plant: Some(state("poppy", &[])),
    };
    made.add([2, 0, 10], state("flower_pot", &[]), Some(poppy));
    // Decorated pots turned every way, one on another and under a block.
    for (x, y, direction) in [(8, 0, 0), (10, 0, 1), (12, 15, 2), (12, 16, 3), (14, 0, 2)] {
        let pot = state("decorated_pot", &[("direction", int(direction))]);
        let name = |n: &str| format!("minecraft:{n}");
        let sherds = if x == 14 {
            vec![name("brick"); 4]
        } else {
            [
                "guster_pottery_sherd",
                "brick",
                "angler_pottery_sherd",
                "flow_pottery_sherd",
            ]
            .map(name)
            .to_vec()
        };
        let kind = BlockEntityKind::DecoratedPot { sherds, item: None };
        made.add([x, y, 12], pot, Some(kind));
    }
    made.add([14, 1, 12], state("stone", &[]), None);
    let chest = state("chest", &[("minecraft:cardinal_direction", text("south"))]);
    for (x, pair) in [(15, Some([16, 10])), (16, None)] {
        let kind = BlockEntityKind::Chest { pair, lead: true };
        made.add([x, 0, 10], chest.clone(), Some(kind));
    }

    for (x, side) in ["north", "south", "west", "east"].into_iter().enumerate() {
        // Lecterns on a section border, so that the book reaches into the section above.
        let desk = state("lectern", &[("minecraft:cardinal_direction", text(side))]);
        let kind = BlockEntityKind::Lectern { book: true };
        made.add([x as i32 * 2, 15, 12], desk, Some(kind));
        let kind = BlockEntityKind::EnchantTable {
            turn: x as f32 * 1.3 - 2.0,
        };
        made.add(
            [x as i32 * 2, 15, 14],
            state("enchanting_table", &[]),
            Some(kind),
        );
    }

    made.entities
        .sort_by_key(|e| (e.pos[0], e.pos[2], e.pos[1]));
    let bbox = RenderBox::new(DIM, [0, 0, 0], [32, 48, 16]).unwrap();
    let changed = compare(&packs, &made, &made, (&made.entities, &[]), bbox);
    assert!(changed > 55, "{changed}");

    // The air cells under and over banners say that they hold no block.
    let view = ViewSource::new(&made, Some(&made));
    let chunk = view.read_chunk(DIM, ChunkPos { x: 0, z: 0 }).unwrap();
    let chunk = chunk.unwrap();
    assert_eq!(chunk.block(0, 0, 16, 2).unwrap().name, AIR);
    assert_eq!(chunk.block(0, 15, 31, 4).unwrap().name, AIR);
    assert!(chunk.block(0, 15, 30, 4).is_none());
}

#[test]
fn framed_maps_show_their_picture_or_the_paper() {
    let Some(packs) = packs() else { return };
    let mut made = Made::default();
    let frame = state("glow_frame", &[("facing_direction", PropValue::Int(5))]);
    for (x, id) in [(0, 7), (2, 8)] {
        let mut map = item("filled_map", None);
        map.map_id = Some(id);
        let kind = BlockEntityKind::Frame {
            glow: true,
            item: Some(map),
            rotation: 0.0,
        };
        made.add([x, 0, 0], frame.clone(), Some(kind));
    }
    let bbox = RenderBox::new(DIM, [0, 0, 0], [16, 16, 16]).unwrap();
    assert_eq!(
        compare(&packs, &made, &made, (&made.entities, &[]), bbox),
        2
    );

    let view = ViewSource::new(&made, Some(&made));
    let mut registry = Registry::new();
    let mut cells = BedrockCells::new(&packs.1, &mut registry);
    let (seen, _) = build(&view, bbox, &mut cells).unwrap();
    let shows = |x, image: &str| {
        let parts = parts(&seen, &registry, [x, 0, 0]).concat();
        parts.contains(&format!("\"{image}\""))
    };
    assert!(shows(0, MAP_PICTURE));
    assert!(shows(2, "textures/map/map_background"));
}

#[test]
fn equal_data_gives_equal_states() {
    let mut made = Made::default();
    for x in 0..8 {
        let bed = state("bed", &[]);
        made.add([x, 0, 0], bed, Some(BlockEntityKind::Bed { colour: 3 }));
    }
    let view = ViewSource::new(&made, Some(&made));
    let chunk = view.read_chunk(DIM, ChunkPos { x: 0, z: 0 }).unwrap();
    // Air, the eight beds as made and one marked bed.
    assert_eq!(chunk.unwrap().sections[0].layers[0].palette.len(), 10);
}

#[test]
fn armor_stands_look_as_in_the_3d_scene() {
    let Some(packs) = packs() else { return };
    let stand = |pos, yaw, pose, armor: [Option<&str>; 4]| ArmorStand {
        pos,
        yaw,
        armor: armor.map(|a| a.map(|name| item(name, None))),
        main_hand: None,
        off_hand: None,
        pose,
    };
    let mut leather = item("leather_chestplate", None);
    leather.custom_colour = Some(0xFF20_40C0);

    let mut made = Made::default();
    // A pair half a block apart on the border of two chunks, one of them in leather.
    let full = ["diamond_helmet", "iron_chestplate", "golden_leggings"].map(Some);
    let full = [full[0], full[1], full[2], Some("iron_boots")];
    made.stands.push(stand([15.75, 0.0, 4.5], 30.0, 8, full));
    let mut dyed = stand([16.25, 0.0, 4.5], -90.0, 3, [None; 4]);
    dyed.armor[1] = Some(leather);
    made.stands.push(dyed);
    // On the corner of two chunks, on a slab's height and over a section border.
    let head = [Some("dragon_head"), None, None, None];
    made.stands.push(stand([16.0, 15.5, 16.0], 135.0, 0, head));
    let pumpkin = [Some("carved_pumpkin"), None, None, None];
    made.stands.push(stand([3.5, 0.0, 9.5], 180.0, 1, pumpkin));
    // Trims on both layers, one of them of the armor's own material.
    let worn = ["diamond_helmet", "iron_chestplate", "golden_leggings"].map(Some);
    let mut trims = stand([3.5, 0.0, 4.5], 45.0, 0, [worn[0], worn[1], worn[2], None]);
    for (slot, pattern, material) in [
        (0, "bolt", "copper"),
        (1, "flow", "iron"),
        (2, "vex", "gold"),
    ] {
        let trim = Some((pattern.to_string(), material.to_string()));
        trims.armor[slot].as_mut().unwrap().trim = trim;
    }
    made.stands.push(trims);
    // Mob heads of the new and the old names.
    let head = [Some("creeper_head"), None, None, None];
    made.stands.push(stand([6.5, 0.0, 4.5], -30.0, 4, head));
    let mut old = stand([10.5, 0.0, 4.5], 90.0, 0, [Some("skull"), None, None, None]);
    old.armor[0].as_mut().unwrap().damage = 2;
    made.stands.push(old);
    // A tool, a bow and a block.
    let mut holds = stand([12.5, 0.0, 9.5], 90.0, 4, [None; 4]);
    holds.main_hand = Some(item("iron_pickaxe", None));
    holds.off_hand = Some(item("bow", None));
    made.stands.push(holds);
    let log = state("oak_log", &[("pillar_axis", PropValue::Str("y".into()))]);
    let mut holds = stand([14.5, 0.0, 9.5], 0.0, 9, [None; 4]);
    holds.main_hand = Some(item("oak_log", Some(log)));
    made.stands.push(holds);
    // Into the cells of a block, a banner and water.
    made.stands.push(stand([8.5, 0.0, 9.5], 0.0, 0, [None; 4]));
    made.stands.sort_by(|a, b| a.pos[0].total_cmp(&b.pos[0]));
    made.add([8, 0, 9], state("oak_fence", &[]), None);
    let kind = BlockEntityKind::Banner {
        base: 2,
        ominous: false,
        patterns: Vec::new(),
    };
    let banner = state(
        "standing_banner",
        &[("ground_sign_direction", PropValue::Int(0))],
    );
    made.add([9, 0, 9], banner, Some(kind));
    made.add([16, 0, 4], state("water", &[]), None);

    let bbox = RenderBox::new(DIM, [0, 0, 0], [32, 32, 32]).unwrap();
    let records = (&made.entities[..], &made.stands[..]);
    let changed = compare(&packs, &made, &made, records, bbox);
    assert!(changed > 20, "{changed}");
}

/// The rows of stands of the second town: with armor, and with dragon heads.
#[test]
fn stands_of_a_town_look_as_in_the_3d_scene() {
    let Some(data) = std::env::var_os("LUMLITH_DATA").map(PathBuf::from) else {
        eprintln!("LUMLITH_DATA is not set; skipping");
        return;
    };
    let Some(packs) = packs() else { return };
    let world = BedrockWorld::open(&data.join("big-town2")).unwrap();
    for (min, max) in [
        ([152, 70, 72], [176, 80, 88]),
        ([0, 100, 348], [16, 108, 364]),
        ([160, 66, 152], [176, 72, 168]),
    ] {
        let bbox = RenderBox::new(DIM, min, max).unwrap();
        let area = BlockBox { min, max };
        let found = world.block_entities(DIM, &area).values;
        let near = BlockBox {
            min: min.map(|v| v - 2),
            max: max.map(|v| v + 2),
        };
        let stands = world.armor_stands(DIM, &near).values;
        assert!(!stands.is_empty(), "{min:?}");
        let changed = compare(&packs, &world, &world, (&found, &stands), bbox);
        println!(
            "{} stands, box {min:?} to {max:?}, {changed} cells",
            stands.len()
        );
    }
}

#[test]
fn test_blocks5_looks_as_in_the_3d_scene() {
    let Some(data) = std::env::var_os("LUMLITH_DATA").map(PathBuf::from) else {
        eprintln!("LUMLITH_DATA is not set; skipping");
        return;
    };
    let Some(packs) = packs() else { return };
    let world = BedrockWorld::open(&data.join("test-blocks5")).unwrap();
    let found = world.block_entities(DIM, &BlockBox::ALL).values;
    let low: [i32; 3] = std::array::from_fn(|a| found.iter().map(|e| e.pos[a]).min().unwrap() - 2);
    let high: [i32; 3] = std::array::from_fn(|a| found.iter().map(|e| e.pos[a]).max().unwrap() + 3);
    let bbox = RenderBox::new(DIM, low, high).unwrap();
    let changed = compare(&packs, &world, &world, (&found, &[]), bbox);
    println!(
        "{} block entities, box {low:?} to {high:?}, {changed} cells changed by details",
        found.len()
    );
    assert!(changed > 0);
}
