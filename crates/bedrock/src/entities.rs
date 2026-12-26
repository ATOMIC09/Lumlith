//! Block entities (signs, banners, frames and so on) and armor stands, as typed values.
//! The layout of the records is written down in `docs/research/bedrock-entities.md`.

use rayon::prelude::*;
use world::{BlockState, ChunkPos, Dimension};

use crate::BedrockWorld;
use crate::db::{Entry, Location};
use crate::key::{ACTOR_PREFIX, TAG_BLOCK_ENTITIES, TAG_ENTITIES, chunk_key, entity_list_key};
use crate::nbt::{Tag, block_state_from_tag, read_root};

/// The colour of sign text that stores none: opaque black.
const BLACK: u32 = 0xFF00_0000;

/// The identifier of the one kind of entity that is read.
const ARMOR_STAND: &str = "minecraft:armor_stand";

/// Records handed to one thread at a time; neighbours in the list share database blocks.
const BATCH: usize = 256;

/// A box of blocks; `min` is inside, `max` is not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockBox {
    /// The lowest x, y and z inside.
    pub min: [i32; 3],
    /// The first x, y and z past the box.
    pub max: [i32; 3],
}

impl BlockBox {
    /// A box that holds every block.
    pub const ALL: BlockBox = BlockBox {
        min: [i32::MIN; 3],
        max: [i32::MAX; 3],
    };

    /// Whether the block at `pos` is inside.
    pub fn contains(&self, pos: [i32; 3]) -> bool {
        (0..3).all(|a| pos[a] >= self.min[a] && pos[a] < self.max[a])
    }

    /// Whether a chunk, or one up to `margin` chunks further out, has columns in the box.
    fn near(&self, chunk: ChunkPos, margin: i64) -> bool {
        [(chunk.x, 0), (chunk.z, 2)].into_iter().all(|(c, a)| {
            let lo = (i64::from(c) - margin) * 16;
            let hi = (i64::from(c) + margin) * 16 + 16;
            lo < i64::from(self.max[a]) && hi > i64::from(self.min[a])
        })
    }
}

/// A stack of items.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    /// The item name, such as `minecraft:iron_sword`.
    pub name: String,
    /// The `Damage` field: the variant or wear of some items.
    pub damage: i16,
    /// How many are stacked.
    pub count: u8,
    /// The block state, when the item is a block.
    pub block: Option<BlockState>,
    /// The id of the map a filled map shows.
    pub map_id: Option<i64>,
    /// The dye colour of a dyed item (leather armor), ARGB.
    pub custom_colour: Option<u32>,
    /// Armor trim: pattern and material.
    pub trim: Option<(String, String)>,
    /// Whether the item has enchantments.
    pub enchanted: bool,
    /// The dye number of a shield's cloth and its patterns, the lowest first.
    pub cloth: Option<(i32, Vec<BannerPattern>)>,
}

/// The text on one side of a sign.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignSide {
    /// The lines, formatting codes included; empty when there is no text.
    pub lines: Vec<String>,
    /// The text colour, ARGB.
    pub colour: u32,
    /// Whether the text glows (glow ink).
    pub glow: bool,
}

/// One pattern layer of a banner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BannerPattern {
    /// The short pattern code.
    pub code: String,
    /// The dye number, counted like a banner's base colour.
    pub colour: i32,
}

/// What a block entity holds.
#[derive(Clone, Debug, PartialEq)]
pub enum BlockEntityKind {
    /// A sign or hanging sign.
    Sign {
        /// Whether it is a hanging sign.
        hanging: bool,
        /// The front text.
        front: SignSide,
        /// The back text; empty on old signs.
        back: SignSide,
        /// Whether the text is waxed.
        waxed: bool,
    },
    /// A banner.
    Banner {
        /// The dye number of the cloth: 0 is black, 15 is white.
        base: i32,
        /// Whether it is the ominous banner.
        ominous: bool,
        /// The patterns, the lowest first.
        patterns: Vec<BannerPattern>,
    },
    /// A bed.
    Bed {
        /// The dye number: 0 is white, 15 is black (the other way round from banners).
        colour: u8,
    },
    /// An item frame or glow item frame.
    Frame {
        /// Whether it is a glow item frame.
        glow: bool,
        /// The item inside, if any.
        item: Option<Item>,
        /// How far the item is turned, in degrees.
        rotation: f32,
    },
    /// A shelf.
    Shelf {
        /// The three slots.
        items: Box<[Option<Item>; 3]>,
    },
    /// A chest or trapped chest.
    Chest {
        /// x and z of the other half of a double chest, when this half records it.
        pair: Option<[i32; 2]>,
        /// Whether this half leads the pair.
        lead: bool,
    },
    /// A head or skull.
    Skull {
        /// The stored type number; the block name also tells the type.
        skull_type: i8,
        /// The turn of a skull on the floor, in degrees.
        rotation: f32,
    },
    /// A decorated pot.
    DecoratedPot {
        /// The four sides as item names; empty when the pot records none.
        sherds: Vec<String>,
        /// The stored item, if any.
        item: Option<Item>,
    },
    /// A flower pot.
    FlowerPot {
        /// The plant in the pot, if any.
        plant: Option<BlockState>,
    },
    /// A lectern.
    Lectern {
        /// Whether a book lies on it.
        book: bool,
    },
    /// An enchanting table.
    EnchantTable {
        /// The turn of its book, in radians.
        turn: f32,
    },
    /// Any other block entity.
    Other(OtherEntity),
}

/// A block entity without a variant of its own.
#[derive(Clone, Debug, PartialEq)]
pub struct OtherEntity {
    /// Its `id`.
    pub id: String,
    /// The stored `facing` of a shulker box, numbered like `facing_direction`.
    pub facing: Option<u8>,
}

impl From<&str> for OtherEntity {
    fn from(id: &str) -> Self {
        Self {
            id: id.to_string(),
            facing: None,
        }
    }
}

impl BlockEntityKind {
    /// The `id` the world stores for this kind.
    pub fn id(&self) -> &str {
        match self {
            Self::Sign { hanging: false, .. } => "Sign",
            Self::Sign { hanging: true, .. } => "HangingSign",
            Self::Banner { .. } => "Banner",
            Self::Bed { .. } => "Bed",
            Self::Frame { glow: false, .. } => "ItemFrame",
            Self::Frame { glow: true, .. } => "GlowItemFrame",
            Self::Shelf { .. } => "Shelf",
            Self::Chest { .. } => "Chest",
            Self::Skull { .. } => "Skull",
            Self::DecoratedPot { .. } => "DecoratedPot",
            Self::FlowerPot { .. } => "FlowerPot",
            Self::Lectern { .. } => "Lectern",
            Self::EnchantTable { .. } => "EnchantTable",
            Self::Other(other) => &other.id,
        }
    }
}

/// The data of one block beyond its block state.
#[derive(Clone, Debug, PartialEq)]
pub struct BlockEntity {
    /// The block's x, y and z.
    pub pos: [i32; 3],
    /// What it holds.
    pub kind: BlockEntityKind,
}

/// An armor stand.
#[derive(Clone, Debug, PartialEq)]
pub struct ArmorStand {
    /// x, y and z of its feet.
    pub pos: [f64; 3],
    /// Which way it faces, in degrees.
    pub yaw: f32,
    /// Helmet, chestplate, leggings and boots.
    pub armor: [Option<Item>; 4],
    /// The item in the main hand.
    pub main_hand: Option<Item>,
    /// The item in the other hand.
    pub off_hand: Option<Item>,
    /// The number of the pose.
    pub pose: i32,
}

/// What a read gives.
#[derive(Clone, Debug, PartialEq)]
pub struct Found<T> {
    /// The values, ordered by x, z, then y.
    pub values: Vec<T>,
    /// Records, or the rest of a record, skipped because they cannot be read.
    pub damaged: u64,
    /// Entities that a chunk lists but the database does not hold.
    pub missing: u64,
}

impl<T> Default for Found<T> {
    fn default() -> Self {
        Found {
            values: Vec::new(),
            damaged: 0,
            missing: 0,
        }
    }
}

impl<T> Found<T> {
    fn join(mut self, mut other: Self) -> Self {
        self.values.append(&mut other.values);
        self.damaged += other.damaged;
        self.missing += other.missing;
        self
    }
}

fn int(tag: &Tag, key: &str) -> Option<i32> {
    tag.get(key).and_then(Tag::as_int)
}

fn text<'a>(tag: &'a Tag, key: &str) -> Option<&'a str> {
    tag.get(key).and_then(Tag::as_str)
}

fn float(tag: Option<&Tag>) -> Option<f32> {
    match tag {
        Some(&Tag::Float(v)) => Some(v),
        _ => None,
    }
}

fn list<'a>(tag: &'a Tag, key: &str) -> &'a [Tag] {
    match tag.get(key) {
        Some(Tag::List(items)) => items,
        _ => &[],
    }
}

/// An item compound; `None` for an empty slot.
fn item(tag: &Tag) -> Option<Item> {
    let name = text(tag, "Name").filter(|n| !n.is_empty())?;
    let count = int(tag, "Count").unwrap_or(1).clamp(0, 255) as u8;
    if count == 0 {
        return None;
    }
    let extra = tag.get("tag");
    let trim = extra.and_then(|t| t.get("Trim")).and_then(|t| {
        Some((
            text(t, "Pattern")?.to_string(),
            text(t, "Material")?.to_string(),
        ))
    });
    let cloth = extra
        .filter(|_| name == "minecraft:shield")
        .filter(|t| t.get("Base").is_some() || t.get("Patterns").is_some())
        .map(|t| (int(t, "Base").unwrap_or(0), patterns(t)));
    Some(Item {
        name: name.to_string(),
        damage: int(tag, "Damage").unwrap_or(0) as i16,
        count,
        block: tag.get("Block").and_then(|b| block_state_from_tag(b).ok()),
        map_id: match extra.and_then(|t| t.get("map_uuid")) {
            Some(&Tag::Long(id)) => Some(id),
            _ => None,
        },
        custom_colour: extra.and_then(|t| int(t, "customColor")).map(|c| c as u32),
        trim,
        enchanted: extra.is_some_and(|t| !list(t, "ench").is_empty()),
        cloth,
    })
}

/// The pattern layers of a banner's or a shield's compound.
fn patterns(tag: &Tag) -> Vec<BannerPattern> {
    list(tag, "Patterns")
        .iter()
        .filter_map(|p| {
            Some(BannerPattern {
                code: text(p, "Pattern")?.to_string(),
                colour: int(p, "Color")?,
            })
        })
        .collect()
}

/// The first `N` slots of a list of item compounds.
fn slots<const N: usize>(items: &[Tag]) -> [Option<Item>; N] {
    std::array::from_fn(|i| items.get(i).and_then(item))
}

/// One side of a sign, from the compound that holds its fields.
fn sign_side(tag: Option<&Tag>) -> SignSide {
    let lines = match tag.and_then(|t| text(t, "Text")) {
        Some(s) if !s.is_empty() => s.split('\n').map(str::to_string).collect(),
        _ => Vec::new(),
    };
    SignSide {
        lines,
        colour: tag
            .and_then(|t| int(t, "SignTextColor"))
            .map_or(BLACK, |c| c as u32),
        glow: tag
            .and_then(|t| int(t, "IgnoreLighting"))
            .is_some_and(|v| v != 0),
    }
}

/// The typed form of a block entity compound; `None` without an `id` and a position.
pub fn block_entity(tag: &Tag) -> Option<BlockEntity> {
    let id = text(tag, "id")?;
    let pos = [int(tag, "x")?, int(tag, "y")?, int(tag, "z")?];
    let kind = match id {
        "Sign" | "HangingSign" => {
            // Old signs hold the fields of their one text at the top level.
            let front = tag.get("FrontText").or(Some(tag));
            BlockEntityKind::Sign {
                hanging: id == "HangingSign",
                front: sign_side(front),
                back: sign_side(tag.get("BackText")),
                waxed: int(tag, "IsWaxed").is_some_and(|v| v != 0),
            }
        }
        "Banner" => BlockEntityKind::Banner {
            base: int(tag, "Base").unwrap_or(0),
            ominous: int(tag, "Type") == Some(1),
            patterns: patterns(tag),
        },
        "Bed" => BlockEntityKind::Bed {
            colour: int(tag, "color").unwrap_or(0) as u8,
        },
        "ItemFrame" | "GlowItemFrame" => BlockEntityKind::Frame {
            glow: id == "GlowItemFrame",
            item: tag.get("Item").and_then(item),
            rotation: float(tag.get("ItemRotation")).unwrap_or(0.0),
        },
        "Shelf" => BlockEntityKind::Shelf {
            items: Box::new(slots(list(tag, "Items"))),
        },
        "Chest" => BlockEntityKind::Chest {
            pair: int(tag, "pairx")
                .zip(int(tag, "pairz"))
                .map(|(x, z)| [x, z]),
            lead: int(tag, "pairlead").is_some_and(|v| v != 0),
        },
        "Skull" => BlockEntityKind::Skull {
            skull_type: int(tag, "SkullType").unwrap_or(-1) as i8,
            rotation: float(tag.get("Rotation")).unwrap_or(0.0),
        },
        "DecoratedPot" => BlockEntityKind::DecoratedPot {
            sherds: list(tag, "sherds")
                .iter()
                .filter_map(|s| s.as_str().map(str::to_string))
                .collect(),
            item: tag.get("item").and_then(item),
        },
        "FlowerPot" => BlockEntityKind::FlowerPot {
            plant: tag
                .get("PlantBlock")
                .and_then(|b| block_state_from_tag(b).ok()),
        },
        "Lectern" => BlockEntityKind::Lectern {
            book: int(tag, "hasBook").is_some_and(|v| v != 0) && tag.get("book").is_some(),
        },
        "EnchantTable" => BlockEntityKind::EnchantTable {
            turn: float(tag.get("rott")).unwrap_or(0.0),
        },
        other => BlockEntityKind::Other(OtherEntity {
            id: other.to_string(),
            facing: int(tag, "facing")
                .filter(|_| other == "ShulkerBox")
                .and_then(|f| u8::try_from(f).ok()),
        }),
    };
    Some(BlockEntity { pos, kind })
}

/// The typed form of an armor stand compound; `None` without a position.
fn armor_stand(tag: &Tag) -> Option<ArmorStand> {
    let pos = list(tag, "Pos");
    let [x, y, z] = [0, 1, 2].map(|i| float(pos.get(i)).map(f64::from));
    Some(ArmorStand {
        pos: [x?, y?, z?],
        yaw: float(list(tag, "Rotation").first()).unwrap_or(0.0),
        armor: slots(list(tag, "Armor")),
        main_hand: list(tag, "Mainhand").first().and_then(item),
        off_hand: list(tag, "Offhand").first().and_then(item),
        pose: tag
            .get("Pose")
            .and_then(|p| int(p, "PoseIndex"))
            .unwrap_or(0),
    })
}

/// Calls `f` for each compound of a record that holds several, one after another. Returns false
/// when the record stops in something that cannot be read; what came before has been passed on.
fn for_each_compound(mut bytes: &[u8], mut f: impl FnMut(&Tag)) -> bool {
    while !bytes.is_empty() {
        let Ok((_, tag, used)) = read_root(bytes) else {
            return false;
        };
        f(&tag);
        bytes = &bytes[used..];
    }
    true
}

/// Adds the block entities of one record to `found`.
fn read_block_entities(bytes: &[u8], area: &BlockBox, found: &mut Found<BlockEntity>) {
    let mut damaged = 0;
    let whole = for_each_compound(bytes, |tag| match block_entity(tag) {
        Some(e) if area.contains(e.pos) => found.values.push(e),
        Some(_) => {}
        None => damaged += 1,
    });
    found.damaged += damaged + u64::from(!whole);
}

/// Adds the armor stands of one record to `found`.
fn read_armor_stands(bytes: &[u8], area: &BlockBox, found: &mut Found<ArmorStand>) {
    let mut damaged = 0;
    let whole = for_each_compound(bytes, |tag| {
        if text(tag, "identifier") != Some(ARMOR_STAND) {
            return;
        }
        match armor_stand(tag) {
            Some(a) if area.contains(a.pos.map(|v| v.floor() as i32)) => found.values.push(a),
            Some(_) => {}
            None => damaged += 1,
        }
    });
    found.damaged += damaged + u64::from(!whole);
}

/// Where a record lies, so that records of one database block are read together.
fn place(entry: &Entry) -> (u8, u32, u64, u32) {
    match entry.loc {
        Location::Table { file, block, entry } => (0, file, block.offset, entry),
        Location::Log { file, op } => (1, file, 0, op),
    }
}

/// Reads records in parallel; `read` adds the values of one record to what was found.
fn read_all<T: Send>(
    world: &BedrockWorld,
    mut records: Vec<(Vec<u8>, Entry)>,
    read: impl Fn(&[u8], &mut Found<T>) + Sync,
) -> Found<T> {
    records.sort_unstable_by_key(|(_, e)| place(e));
    records
        .par_chunks(BATCH)
        .map(|batch| {
            let mut found = Found::default();
            for (key, entry) in batch {
                if world
                    .db()
                    .with_value(key, entry, |v| read(v, &mut found))
                    .is_err()
                {
                    found.damaged += 1;
                }
            }
            found
        })
        .reduce(Found::default, Found::join)
}

impl BedrockWorld {
    /// The block entities of `dim` whose block is in `area`.
    pub fn block_entities(&self, dim: Dimension, area: &BlockBox) -> Found<BlockEntity> {
        let records = self
            .records_of(dim)
            .filter(|(pos, _)| area.near(**pos, 0))
            .filter_map(|(pos, rec)| {
                let key = chunk_key(dim, *pos, TAG_BLOCK_ENTITIES);
                rec.block_entities.map(|e| (key, e))
            })
            .collect();
        let mut found = read_all(self, records, |v, f| read_block_entities(v, area, f));
        found.values.sort_by_key(|e| (e.pos[0], e.pos[2], e.pos[1]));
        found
    }

    /// The block entities of one chunk; none when the record cannot be read.
    pub fn chunk_block_entities(&self, dim: Dimension, pos: ChunkPos) -> Vec<BlockEntity> {
        let mut found = Found::default();
        let entry = self.chunk_records(dim, pos).and_then(|r| r.block_entities);
        if let Some(entry) = entry {
            let area = BlockBox {
                min: [i32::MIN; 3],
                max: [i32::MAX; 3],
            };
            let key = chunk_key(dim, pos, TAG_BLOCK_ENTITIES);
            // A record that cannot be read leaves its chests single.
            let _ = self
                .db()
                .with_value(&key, &entry, |v| read_block_entities(v, &area, &mut found));
        }
        found.values
    }

    /// The armor stands that the chunk at `pos` lists; they may stand just past its edge.
    /// Records that cannot be read are skipped.
    pub fn chunk_armor_stands(&self, dim: Dimension, pos: ChunkPos) -> Vec<ArmorStand> {
        let mut found = Found::default();
        let area = BlockBox::ALL;
        if let Some(entry) = self.entity_list(dim, pos) {
            let mut ids = Vec::new();
            let _ = self
                .db()
                .with_value(&entity_list_key(dim, pos), &entry, |v| {
                    ids.extend_from_slice(v.as_chunks::<8>().0);
                });
            for id in ids {
                if let Some(entry) = self.actor(&id) {
                    let key = [ACTOR_PREFIX, id.as_slice()].concat();
                    let _ = self
                        .db()
                        .with_value(&key, &entry, |v| read_armor_stands(v, &area, &mut found));
                }
            }
        }
        if let Some(entry) = self.chunk_records(dim, pos).and_then(|r| r.entities) {
            let key = chunk_key(dim, pos, TAG_ENTITIES);
            let _ = self
                .db()
                .with_value(&key, &entry, |v| read_armor_stands(v, &area, &mut found));
        }
        found.values
    }

    /// The armor stands of `dim` that stand in `area`.
    pub fn armor_stands(&self, dim: Dimension, area: &BlockBox) -> Found<ArmorStand> {
        // A chunk may list an entity that stands just past its edge, hence the margin.
        let lists: Vec<(Vec<u8>, Entry)> = self
            .entity_lists()
            .filter(|((d, pos), _)| *d == dim && area.near(*pos, 1))
            .map(|((d, pos), e)| (entity_list_key(d, pos), e))
            .collect();
        let ids: Found<[u8; 8]> = read_all(self, lists, |v, f| {
            let (ids, rest) = v.as_chunks::<8>();
            f.values.extend_from_slice(ids);
            f.damaged += u64::from(!rest.is_empty());
        });
        let mut unique = ids.values;
        unique.sort_unstable();
        unique.dedup();

        let mut missing = 0;
        let actors = unique
            .iter()
            .filter_map(|id| {
                let found = self.actor(id);
                missing += u64::from(found.is_none());
                found.map(|e| ([ACTOR_PREFIX, id.as_slice()].concat(), e))
            })
            .collect();
        let mut found = read_all(self, actors, |v, f| read_armor_stands(v, area, f));

        // Older worlds keep entities in a record of the chunk.
        let old = self
            .records_of(dim)
            .filter(|(pos, _)| area.near(**pos, 1))
            .filter_map(|(pos, rec)| {
                let key = chunk_key(dim, *pos, TAG_ENTITIES);
                rec.entities.map(|e| (key, e))
            })
            .collect();
        found = found.join(read_all(self, old, |v, f| read_armor_stands(v, area, f)));

        found.damaged += ids.damaged;
        found.missing += missing;
        found.values.sort_by(|a, b| {
            let key = |s: &ArmorStand| [s.pos[0], s.pos[2], s.pos[1]];
            let (a, b) = (key(a), key(b));
            a[0].total_cmp(&b[0])
                .then(a[1].total_cmp(&b[1]))
                .then(a[2].total_cmp(&b[2]))
        });
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // All names, texts and numbers below are made up.

    fn compound(fields: &[(&str, Tag)]) -> Tag {
        Tag::Compound(
            fields
                .iter()
                .map(|(k, v)| (k.to_string(), v.clone()))
                .collect(),
        )
    }

    fn string(s: &str) -> Tag {
        Tag::String(s.to_string())
    }

    fn entity(id: &str, extra: &[(&str, Tag)]) -> Tag {
        let mut fields = vec![
            ("id", string(id)),
            ("x", Tag::Int(-3)),
            ("y", Tag::Int(70)),
            ("z", Tag::Int(20)),
        ];
        fields.extend_from_slice(extra);
        compound(&fields)
    }

    fn kind(id: &str, extra: &[(&str, Tag)]) -> BlockEntityKind {
        let e = block_entity(&entity(id, extra)).unwrap();
        assert_eq!(e.pos, [-3, 70, 20]);
        assert_eq!(e.kind.id(), id);
        e.kind
    }

    fn stack(name: &str, count: i8) -> Tag {
        compound(&[
            ("Name", string(name)),
            ("Count", Tag::Byte(count)),
            ("Damage", Tag::Short(0)),
        ])
    }

    fn name_of(item: &Option<Item>) -> Option<&str> {
        item.as_ref().map(|i| i.name.as_str())
    }

    #[test]
    fn new_sign_has_two_sides() {
        let side = |t: &str, colour: i32, glow: i8| {
            compound(&[
                ("Text", string(t)),
                ("SignTextColor", Tag::Int(colour)),
                ("IgnoreLighting", Tag::Byte(glow)),
            ])
        };
        let k = kind(
            "HangingSign",
            &[
                ("FrontText", side("north\n\u{a7}cgate ประตู", -5231066, 1)),
                ("BackText", side("", -16777216, 0)),
                ("IsWaxed", Tag::Byte(1)),
            ],
        );
        let BlockEntityKind::Sign {
            hanging,
            front,
            back,
            waxed,
        } = k
        else {
            panic!("not a sign");
        };
        assert!(hanging && waxed && front.glow && !back.glow);
        assert_eq!(front.lines, ["north", "\u{a7}cgate ประตู"]);
        assert_eq!(front.colour, 0xFFB0_2E26);
        assert_eq!(back.colour, BLACK);
        assert!(back.lines.is_empty());
    }

    #[test]
    fn old_sign_has_its_text_at_the_top() {
        let k = kind(
            "Sign",
            &[
                ("Text", string("old mill")),
                ("SignTextColor", Tag::Int(-1)),
                ("IgnoreLighting", Tag::Byte(1)),
            ],
        );
        let BlockEntityKind::Sign { front, back, .. } = k else {
            panic!("not a sign");
        };
        assert_eq!(front.lines, ["old mill"]);
        assert_eq!(front.colour, 0xFFFF_FFFF);
        assert!(front.glow);
        assert!(back.lines.is_empty() && !back.glow);
    }

    #[test]
    fn a_shield_keeps_its_dye_and_patterns() {
        let pattern = compound(&[("Pattern", string("bo")), ("Color", Tag::Int(1))]);
        let shield = |extra| {
            let tag = compound(&[("Name", string("minecraft:shield")), ("tag", extra)]);
            item(&tag).unwrap().cloth
        };
        let extra = compound(&[
            ("Base", Tag::Int(4)),
            ("Patterns", Tag::List(vec![pattern])),
        ]);
        let border = BannerPattern {
            code: "bo".into(),
            colour: 1,
        };
        assert_eq!(shield(extra), Some((4, vec![border])));
        assert_eq!(shield(compound(&[("Damage", Tag::Int(2))])), None);
    }

    #[test]
    fn banner_and_bed() {
        let pattern = compound(&[("Pattern", string("bs")), ("Color", Tag::Int(4))]);
        assert_eq!(
            kind(
                "Banner",
                &[
                    ("Base", Tag::Int(15)),
                    ("Type", Tag::Int(1)),
                    ("Patterns", Tag::List(vec![pattern])),
                ]
            ),
            BlockEntityKind::Banner {
                base: 15,
                ominous: true,
                patterns: vec![BannerPattern {
                    code: "bs".into(),
                    colour: 4
                }],
            }
        );
        assert_eq!(
            kind("Bed", &[("color", Tag::Byte(14))]),
            BlockEntityKind::Bed { colour: 14 }
        );
    }

    #[test]
    fn frames_hold_an_item_or_nothing() {
        let empty = kind("ItemFrame", &[]);
        assert_eq!(
            empty,
            BlockEntityKind::Frame {
                glow: false,
                item: None,
                rotation: 0.0
            }
        );
        let block = compound(&[
            ("name", string("minecraft:oak_log")),
            ("states", compound(&[("pillar_axis", string("y"))])),
        ]);
        let mut fields = vec![
            ("Name", string("minecraft:oak_log")),
            ("Count", Tag::Byte(1)),
            ("Block", block),
        ];
        let extra = compound(&[
            ("map_uuid", Tag::Long(-77)),
            ("customColor", Tag::Int(-1)),
            (
                "Trim",
                compound(&[("Pattern", string("p")), ("Material", string("m"))]),
            ),
            ("ench", Tag::List(vec![compound(&[])])),
        ]);
        fields.push(("tag", extra));
        let k = kind(
            "GlowItemFrame",
            &[
                ("Item", compound(&fields)),
                ("ItemRotation", Tag::Float(45.0)),
            ],
        );
        let BlockEntityKind::Frame {
            glow: true,
            item: Some(item),
            rotation,
        } = k
        else {
            panic!("not a filled glow frame");
        };
        assert_eq!(rotation, 45.0);
        assert_eq!(item.block.unwrap().name, "minecraft:oak_log");
        assert_eq!(item.map_id, Some(-77));
        assert_eq!(item.custom_colour, Some(0xFFFF_FFFF));
        assert_eq!(item.trim, Some(("p".into(), "m".into())));
        assert!(item.enchanted);
    }

    #[test]
    fn shelf_slots_keep_their_places() {
        let items = Tag::List(vec![
            stack("", 0),
            stack("minecraft:stick", 3),
            compound(&[]),
        ]);
        let BlockEntityKind::Shelf { items } = kind("Shelf", &[("Items", items)]) else {
            panic!("not a shelf");
        };
        assert_eq!(
            items.each_ref().map(name_of),
            [None, Some("minecraft:stick"), None]
        );
        assert_eq!(items[1].as_ref().unwrap().count, 3);
        assert_eq!(
            kind("Shelf", &[]),
            BlockEntityKind::Shelf {
                items: Box::new([None, None, None])
            }
        );
    }

    #[test]
    fn chest_skull_pots_and_others() {
        assert_eq!(
            kind(
                "Chest",
                &[
                    ("pairx", Tag::Int(-2)),
                    ("pairz", Tag::Int(20)),
                    ("pairlead", Tag::Byte(1)),
                ]
            ),
            BlockEntityKind::Chest {
                pair: Some([-2, 20]),
                lead: true
            }
        );
        assert_eq!(
            kind("Chest", &[]),
            BlockEntityKind::Chest {
                pair: None,
                lead: false
            }
        );
        assert_eq!(
            kind(
                "Skull",
                &[("SkullType", Tag::Byte(5)), ("Rotation", Tag::Float(-45.0))]
            ),
            BlockEntityKind::Skull {
                skull_type: 5,
                rotation: -45.0
            }
        );
        let sherds = Tag::List(vec![string("minecraft:brick"); 4]);
        let BlockEntityKind::DecoratedPot { sherds, item } = kind(
            "DecoratedPot",
            &[("sherds", sherds), ("item", stack("minecraft:stick", 2))],
        ) else {
            panic!("not a pot");
        };
        assert_eq!(sherds.len(), 4);
        assert_eq!(name_of(&item), Some("minecraft:stick"));
        let plant = compound(&[("name", string("minecraft:poppy"))]);
        let BlockEntityKind::FlowerPot { plant } = kind("FlowerPot", &[("PlantBlock", plant)])
        else {
            panic!("not a flower pot");
        };
        assert_eq!(plant.unwrap().name, "minecraft:poppy");
        assert_eq!(kind("Bell", &[]), BlockEntityKind::Other("Bell".into()));
        assert_eq!(block_entity(&compound(&[("id", string("Bed"))])), None);
    }

    #[test]
    fn armor_stand_fields() {
        let floats = |v: &[f32]| Tag::List(v.iter().map(|&f| Tag::Float(f)).collect());
        let tag = compound(&[
            ("identifier", string(ARMOR_STAND)),
            ("Pos", floats(&[-2.5, 64.0, 8.5])),
            ("Rotation", floats(&[90.0, 0.0])),
            (
                "Armor",
                Tag::List(vec![
                    stack("minecraft:iron_helmet", 1),
                    compound(&[]),
                    compound(&[]),
                    stack("minecraft:iron_boots", 1),
                    compound(&[]),
                ]),
            ),
            ("Mainhand", Tag::List(vec![stack("minecraft:bow", 1)])),
            ("Offhand", Tag::List(vec![compound(&[])])),
            ("Pose", compound(&[("PoseIndex", Tag::Int(3))])),
        ]);
        let a = armor_stand(&tag).unwrap();
        assert_eq!(a.pos, [-2.5, 64.0, 8.5]);
        assert_eq!((a.yaw, a.pose), (90.0, 3));
        assert_eq!(
            a.armor.each_ref().map(name_of),
            [
                Some("minecraft:iron_helmet"),
                None,
                None,
                Some("minecraft:iron_boots")
            ]
        );
        assert_eq!(name_of(&a.main_hand), Some("minecraft:bow"));
        assert_eq!(a.off_hand, None);
        assert_eq!(armor_stand(&compound(&[])), None);
    }

    /// The bytes of `{id, x, y, z}` as one root compound.
    fn record(id: &str, x: i32) -> Vec<u8> {
        fn name(v: &mut Vec<u8>, s: &str) {
            v.extend_from_slice(&(s.len() as u16).to_le_bytes());
            v.extend_from_slice(s.as_bytes());
        }
        let mut v = vec![10];
        name(&mut v, "");
        v.push(8);
        name(&mut v, "id");
        name(&mut v, id);
        for (key, value) in [("x", x), ("y", 64), ("z", 0)] {
            v.push(3);
            name(&mut v, key);
            v.extend_from_slice(&value.to_le_bytes());
        }
        v.push(0);
        v
    }

    fn ids(bytes: &[u8], area: &BlockBox) -> (Vec<String>, u64) {
        let mut found = Found::default();
        read_block_entities(bytes, area, &mut found);
        let ids = found.values.iter().map(|e| e.kind.id().to_string());
        (ids.collect(), found.damaged)
    }

    #[test]
    fn two_compounds_in_one_record() {
        let bytes = [record("Bell", 1), record("Barrel", 2)].concat();
        let (all, damaged) = ids(&bytes, &BlockBox::ALL);
        assert_eq!(all, ["Bell", "Barrel"]);
        assert_eq!(damaged, 0);
        let area = BlockBox {
            min: [2, 0, 0],
            max: [3, 65, 1],
        };
        assert_eq!(ids(&bytes, &area).0, ["Barrel"]);
    }

    #[test]
    fn cut_record_keeps_what_came_before() {
        let first = record("Bell", 1);
        let both = [first.clone(), record("Barrel", 2)].concat();
        for cut in 1..both.len() {
            let (found, damaged) = ids(&both[..cut], &BlockBox::ALL);
            assert_eq!(found.len(), usize::from(cut >= first.len()), "cut {cut}");
            assert_eq!(damaged, u64::from(cut != first.len()), "cut {cut}");
        }
    }

    #[test]
    fn chunks_near_a_box() {
        let area = BlockBox {
            min: [-1, 0, 16],
            max: [1, 10, 32],
        };
        let near = |x, z, m| area.near(ChunkPos { x, z }, m);
        assert!(near(-1, 1, 0) && near(0, 1, 0));
        assert!(!near(1, 1, 0) && !near(0, 0, 0) && !near(0, 2, 0));
        assert!(near(1, 1, 1) && near(0, 2, 1));
        assert!(BlockBox::ALL.near(ChunkPos { x: -500, z: 500 }, 1));
    }
}
