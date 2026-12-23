# Block entities and armor stands in a Bedrock world

What the database holds beyond blocks and biomes, as far as ChunkRay reads it. Checked on test
worlds and on one large played world, all written by a recent game version. All names, texts and
numbers in the examples are made up. See [bedrock-database.md](bedrock-database.md) for keys,
records and NBT, and `crates/bedrock/src/entities.rs` for the reader.

## Where they are

| Data | Key | Value |
|---|---|---|
| Block entities of a chunk | chunk key, tag 49 | NBT compounds, one after another |
| Entity list of a chunk | `digp`, x, z (Int32), then the dimension (Int32) if not the overworld | 8-byte ids, one after another; may be empty |
| One entity | `actorprefix`, then the 8-byte id | one NBT compound |
| Entities of older worlds | chunk key, tag 50 | NBT compounds (unproven: none of the checked worlds has this record) |

In the large world a few ids are listed by a chunk without an entity record (counted as missing),
and several hundred entity records are listed by no chunk. ChunkRay reads only listed ones. That
the game ignores the others is unproven.

## Block entities

Every compound has `id` (String) and `x`, `y`, `z` (Int, the block's own position). Most also have
`BlockEntityVersion`, and some `isMovable`. What the block state already says (facing, standing or
on a wall, wood kind, occupied) is not repeated here.

A record can be absent for a detail: the fields below marked optional are left out when there is
nothing to store.

### `Sign`, `HangingSign`

```
{id: "Sign", x: 4, y: 65, z: -9, IsWaxed: 0b,
 FrontText: {Text: "North gate\nopen", SignTextColor: -5231066, IgnoreLighting: 1b,
             HideGlowOutline: 0b, PersistFormatting: 1b, FilteredText: "", TextOwner: "0"},
 BackText:  {Text: "", SignTextColor: -16777216, IgnoreLighting: 0b, ...}}
```

- `Text` is one string, lines separated by `\n`. It may hold any Unicode, and formatting codes (the
  section sign and one character), which are kept as they are.
- `SignTextColor` is ARGB as a signed Int.
- `IgnoreLighting` 1 means glowing text (glow ink).
- Older worlds are said to keep `Text`, `SignTextColor` and `IgnoreLighting` at the top level,
  with one side only. ChunkRay reads that form; **unproven**, no checked world has it.

Colours seen on signs dyed in the order of the colour list (without a dye: black):

| Dye | ARGB | Dye | ARGB |
|---|---|---|---|
| white | `FFF0F0F0` | green | `FF5E7C16` |
| light gray | `FF9D9D97` | cyan | `FF169C9C` |
| gray | `FF474F52` | light blue | `FF3AB3DA` |
| black | `FF000000` | blue | `FF3C44AA` |
| brown | `FF835432` | purple | `FF8932B8` |
| red | `FFB02E26` | magenta | `FFC74EBD` |
| orange | `FFF9801D` | pink | `FFF38BAA` |
| yellow | `FFFED83D` | | |
| lime | `FF80C71F` | | |

### `Banner`

```
{id: "Banner", x: 0, y: 70, z: 3, Base: 11, Type: 0,
 Patterns: [{Pattern: "bs", Color: 0}, {Pattern: "mc", Color: 1}]}
```

- `Base` and each pattern's `Color` are dye numbers: **0 black**, 1 red, 2 green, 3 brown, 4 blue,
  5 purple, 6 cyan, 7 light gray, 8 gray, 9 pink, 10 lime, 11 yellow, 12 light blue, 13 magenta,
  14 orange, **15 white**. This is the reverse of the bed's numbering. Checked: a render of the
  16 base colours placed in a row matches the game's picture of the same row.
- `Type` 1 is the ominous banner; it has no `Patterns`.
- `Patterns` is optional, lowest layer first. `Pattern` is a short code; each one names an image
  `textures/entity/banner/banner_<name>`, white with the pattern in its alpha. The codes and names
  are listed in `crates/bedrock/src/details/banner.rs`; that every code gets its right image is
  **unproven** against the game.

### `Bed`

```
{id: "Bed", x: 1, y: 64, z: 1, color: 14b}
```

`color` (Byte): 0 white, 1 orange, 2 magenta, 3 light blue, 4 yellow, 5 lime, 6 pink, 7 gray,
8 light gray, 9 cyan, 10 purple, 11 blue, 12 brown, 13 green, 14 red, 15 black. Checked against
beds placed in the order of the colour list. Both halves of a bed have a record.

### `ItemFrame`, `GlowItemFrame`

```
{id: "ItemFrame", x: 8, y: 66, z: 2, ItemDropChance: 1f, ItemRotation: 135f,
 Item: {Name: "minecraft:compass", Count: 1b, Damage: 0s, WasPickedUp: 0b}}
```

- An empty frame has no `Item` and no `ItemRotation`.
- `ItemRotation` (Float) is in degrees; steps of 45 were seen. The item turns clockwise as seen
  from in front of the frame. At 0 the top of its picture is up on a wall, north on a floor and
  south under a ceiling (checked against the game on frames placed by a player facing north;
  whether another facing turns floor and ceiling frames is **unproven**).
- A frame with a map has `item_frame_map_bit` in its block state. Such a map was seen with 135
  stored in every frame of a wall of maps, so ChunkRay does not turn maps (**unproven** what the
  game does with the number).

### `Shelf`

```
{id: "Shelf", x: -5, y: 64, z: 12,
 Items: [{Name: "", Count: 0b, Damage: 0s}, {Name: "minecraft:clock", Count: 1b, Damage: 0s},
         {Name: "", Count: 0b, Damage: 0s}]}
```

Three slots; an empty slot has an empty `Name`. A shelf that never held anything has no `Items`.
Slot 0 is on the left of a viewer in front of the shelf.

### `Chest` (also trapped chests)

```
{id: "Chest", x: 20, y: 64, z: 7, pairx: 21, pairz: 7, pairlead: 1b, Items: [], Findable: 0b}
```

`pairx` and `pairz` are the other half of a double chest, `pairlead` marks the leading half. Often
**only the leading half has these fields**, so a pair has to be found from either side by looking
for the half that names the other. Where both have them, one leads. The large chest is drawn from
one 128 x 64 image (`textures/entity/chest/double_normal`, `trapped_double`, `copper_*_double`).

### `Skull`

```
{id: "Skull", x: 2, y: 71, z: 2, SkullType: 0b, Rotation: -45f}
```

`Rotation` (Float, degrees) turns a skull on the floor. `SkullType` -1, 0 and 5 were seen; the block
name also says which head it is, so the number is not needed (its meaning is **unproven**).

### `DecoratedPot`

```
{id: "DecoratedPot", x: 3, y: 60, z: 3, animation: 0b,
 sherds: ["minecraft:brick", "minecraft:brick", "minecraft:brick", "minecraft:brick"],
 item: {Name: "", Count: 0b, Damage: 0s}}
```

`sherds` is optional and has four item names, `minecraft:brick` for a plain side. Which entry is
which side: **unproven**.

### `FlowerPot`

```
{id: "FlowerPot", x: 6, y: 65, z: 6,
 PlantBlock: {name: "minecraft:poppy", states: {}, version: 1}}
```

`PlantBlock` is a block state as in a sub-chunk palette; an empty pot has none.

### Others

`Barrel`, `Lectern`, `Campfire`, `Beacon`, `MobSpawner`, `PistonArm` and the rest are read with
their `id` and position only.

## Items

`Name` (String), `Damage` (Short), `Count` (Byte), `WasPickedUp`; an empty slot is `{}` or has an
empty `Name`. Optional:

- `Block`: a block state (`name`, `states`, `version`), when the item is a block;
- `tag.map_uuid` (Long): the map a filled map shows;
- `tag.customColor` (Int, ARGB): dyed leather;
- `tag.Trim`: `Pattern` and `Material` (Strings), armor trim;
- `tag.ench`: a list of enchantments (`id`, `lvl`);
- `tag.Damage` (Int): wear.

## Armor stands

One entity compound, among others:

```
{identifier: "minecraft:armor_stand", Pos: [10.5f, 64f, -3.5f], Rotation: [90f, 0f],
 Armor: [{Name: "minecraft:golden_helmet", Count: 1b, Damage: 0s}, {}, {}, {}, {}],
 Mainhand: [{}], Offhand: [{}], Pose: {PoseIndex: 0, LastSignal: 0}}
```

- `Pos` is the middle of the foot, in blocks. `Rotation` is yaw and pitch in degrees. Yaw 0 faces
  south (+z) and 90 faces west; checked against the game on stands in eight turns.
- `Armor` is helmet, chestplate, leggings, boots, and a fifth entry that was always empty (its use
  is **unproven**).
- `Mainhand` and `Offhand` are lists of one item.
- `Pose.PoseIndex` numbers the pose; 0 and 1 were seen. The numbers are those of the game's
  animation controller of the stand: 0 default, 1 none, 2 solemn, 3 athena, 4 brandish, 5 honor,
  6 entertain, 7 salute, 8 riposte, 9 zombie, 10 cancan A, 11 cancan B, 12 hero. Only pose 0 is
  checked against the game.
- No field for a small armor stand was found.

### How a stand is drawn

All of it comes from the game's packs at runtime (the latest pack that has a file wins):

| What | File |
|---|---|
| Shape of the stand (`geometry.armor_stand`) | `models/entity/armor_stand.geo.json` |
| Picture of the stand | `textures/entity/armor_stand` |
| Turns of the poses | `animations/armor_stand.animation.json` |
| Picture and shape of an armor item | `attachables/<item>.json` (turtle: `turtle_shell_helmet.json`) |
| Armor shapes | `models/mobs.json`, `models/entity/zombie.v1.0.geo.json` |

- Model units are 1/16 block. The front of a model is towards -z and its right hand side towards
  -x. A bone turns about its `pivot`: x first, then y, then z, with x and z counted against the
  right-handed sense and y with it (the last read from the pose files, **unproven** against the
  game).
- An older geometry is written `name:parent`; a bone of the child changes the parent's bone of the
  same name, and `reset` drops its cubes. Armor bones follow the stand's bone of the same name,
  whatever the case of the letters.
- A pose turns a bone by `"-this + n"`, which puts `n` in place of the geometry's own turn.
- Leather pictures mark the dyed texels with alpha 255; other visible texels have alpha 1 and keep
  their colour. Without `customColor` ChunkRay dyes brown (`A06540`); that colour and the reading
  of alpha 1 as solid are **unproven** against the game.
- A pumpkin on the head is its block at 10/16 size around the middle of the head (size
  **unproven**).
- Not drawn: items in the hands, armor trims, the shine of enchanted items, heads on a stand.

## Old and new worlds

All checked worlds use the forms above: `FrontText` and `BackText` on signs, entities under
`digp` and `actorprefix`. The older forms (top-level sign text, tag 50) are handled by the reader
but **unproven** against real data.
