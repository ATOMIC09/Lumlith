# Bedrock resource packs

How the installed game stores block textures and the data that maps each block and side to a texture. Checked read-only on the installed game (version 1.26.65) on 2026-12-07. No game file is copied into this repository; only counts and format facts are recorded here.

## Where the packs are

- Windows (store install): `C:\XboxGames\Minecraft for Windows\Content\data\resource_packs\`. The drive can differ; other OSes and installs need an option.
- 76 folders. The ones that matter for blocks are `vanilla` and the 56 versioned packs `vanilla_<version>` (`vanilla_1.14` to `vanilla_1.26.65`).
- Ignored: `vanilla_base` (materials, texts), `vanilla_music`, `vanilla_trial`, `chemistry*` (Education), `experimental_*` (only for worlds with that experiment on), `editor`, `oreui`, `persona`, `platform_*`, `script_ui`, `beta`.
- Every pack has `manifest.json` (`header.uuid`, `header.version`). `vanilla` and all `vanilla_<version>` packs share one uuid; the versioned packs have `version` equal to their folder's version.

## How packs stack

- Order: `vanilla` first, then `vanilla_<version>` in numeric version order (1.14 < 1.16 < 1.16.100 < 1.21.130 < 1.26.0). Later packs win.
- The versioned packs are small deltas (2 to 109 files). For example `deepslate`, `candles` and `huge_fungus` textures exist only in versioned packs, not in `vanilla`.
- **Texture files** are identified by their path without extension (`textures/blocks/stone`). A later pack replaces the file whatever the extension: `vanilla` has `grass_side_snowed.png`, `vanilla_1.21.90` has `grass_side_snowed.tga`; the two decode to identical pixels. No pack holds both extensions for one path.
- **`blocks.json`** entries merge **per field**: `vanilla_1.21.70` has `"orange_terracotta": {"sound": "terracotta"}`, which must not drop the `textures` field from an earlier pack. Replacing whole entries leaves 16 big-town names (1.17 million blocks) without textures.
- **`terrain_texture.json`**: entries of `texture_data` replace whole keys.
- **`flipbook_textures.json`**: a list; entries are keyed by `atlas_tile`.
- Totals over the stack: 1,352 `blocks.json` entries, 1,367 terrain keys, 64 flipbooks; 105 block entries, 29 terrain keys and 3,192 texture files are overridden by a later pack.

## Archive files (`.brarchive`)

Most pack files are no longer loose: they sit in `<pack>/__brarchive/<folder>.brarchive`, one archive per folder. `__brarchive/textures/blocks.brarchive` holds the files of `textures/blocks/`; subfolders have their own archive (`__brarchive/textures/blocks/deepslate.brarchive` holds `textures/blocks/deepslate/`). `blocks.json`, `terrain_texture.json` and `flipbook_textures.json` are still loose files.

Layout (all integers little-endian; checked on every archive under `textures/` of the 57 packs):

| Offset | Size | Field |
| --- | --- | --- |
| 0 | 8 | Magic `7d 27 25 b1 a0 52 70 26` |
| 8 | 4 | Entry count `n` |
| 12 | 4 | Version, always 1 |
| 16 | 256 per entry | Entry: name length (u8), name (UTF-8, up to 247 bytes, zero padded), data offset (u32 at entry byte 248), data size (u32 at entry byte 252) |
| 16 + 256 n | rest | File data, uncompressed, back to back; offsets count from here |

The data region is exactly the sum of the entry sizes in every archive checked. Names are file names without the folder (`acacia_trapdoor.png`).

## Block texture files

Final stack, under `textures/blocks/` (subfolders included):

- 2,592 images: 1,243 PNG and 1,349 TGA; 134 of them in subfolders (`deepslate/`, `candles/`, `huge_fungus/`).
- PNG: 8-bit RGBA, 8-bit RGB, palette (2, 4 or 8 bits).
- TGA: type 2 (uncompressed, 24 or 32 bits), type 10 (run-length, 32 bits), type 1 (colour-mapped, 8 bits, 24-bit palette: the two water normal maps; the `image` crate cannot read these, so ChunkRay has its own TGA decoder). Nearly all have the bottom-left origin (descriptor bit 5 clear), so rows must be flipped: decoded that way, `grass_side_snowed.tga` equals the PNG of the same name pixel for pixel; not flipped, it does not.
- Sizes: 2,368 are 16 x 16; 42 are larger squares (40 of 32 x 32); 174 are tall strips (16 x 64 up to 32 x 1,024), the animation frames of flipbooks stacked vertically; 8 others are the conduit's model textures (24 x 12, 32 x 16, 8 x 8). Corrected in M2 T2: the first count of 178 strips mixed in 4 wide conduit images.
- 1,293 `<name>.texture_set.json` files give physically based extras (`color`, `metalness_emissive_roughness_subsurface` textures). Not needed for M2; a possible source of emission for M3.
- Colour maps (grass, foliage, swamp, birch, evergreen, dry foliage, mangrove swamp foliage) are in `__brarchive/textures/colormap.brarchive`; per-biome water colours are in `vanilla/biomes_client.json`. Needed for biome tint (M3 and M4), not for M2.

## Alpha is not always transparency

Alpha classes of the final block images (checked with an independent decoder on 2026-12-07):

| Kind | Alpha all 255 | Only 0 and 255 | Other values | All 0 |
| --- | ---: | ---: | ---: | ---: |
| PNG colour | 711 | 480 | 52 (glass, ice, cauldron water, ...) | 0 |
| TGA colour | 0 | 50 (leaves, plants, kelp, cactus, scaffolding, `grass_side`) | 0 | 1 (`grass_side_snowed`) |
| TGA texture-set maps (`_mers` and others) | 139 | 0 | 276 | 881 |

- `grass_side_snowed.tga` has the same RGB as the older PNG but alpha 0 everywhere, while the game draws it opaque: for grass faces alpha is the tint mask (0 = no tint), not transparency.
- So opacity cannot come from texture alpha alone: the block family decides whether a face is opaque, cut-out or blended, and alpha is read as coverage only for cut-out and blended families.
- Most TGA files are texture-set maps, not colour textures.

## Game JSON is not strict JSON

`blocks.json` in `vanilla`, `vanilla_1.20.0`, `vanilla_1.21.50` and `vanilla_1.21.110` holds `//` comments; `biomes_client.json` starts with a `/* */` comment. The reader strips comments (outside strings) and trailing commas before parsing. Files may start with a UTF-8 byte order mark.

## From a block to its textures

1. **Block name to `blocks.json` key.** The world's name without `minecraft:`. Over big-town's 778 non-air names: 769 match exactly; 4 match after turning `snake_case` into `camelCase` (`sea_lantern` to `seaLantern`, `trip_wire`, `piston_arm_collision`, `sticky_piston_arm_collision`); 2 need an alias (`grass_block` to `grass`, `iron_chain` to `chain`); 3 are old names that no file knows (`stone_block_slab`, `stone_block_slab4`, `double_stone_block_slab`: 11 states, 149 blocks; they carry `stone_slab_type` and need our own upgrade rule).
2. **Entry to faces.** `textures` is one terrain key for all faces (584 big-town names), or `up`, `down`, `side` (118), or `up`, `down`, `north`, `south`, `east`, `west` (73). Other fields: `carried_textures` (inventory icon, ignored), `isotropic` (face texture turned at random per block), `ambient_occlusion_exponent`, `sound`.
3. **Terrain key to images.** `texture_data[key].textures` is one path (1,043 keys), a list (323), or an object with `path` and `overlay_color` or `tint_color`. A list is a set of variants picked by a state value, for example leaves `[fancy, opaque]`, pointed dripstone `[up, down]`, mushroom blocks 16 entries by `huge_mushroom_bits`, grass side 16 biome overlays plus a snowed variant. Which index to take is a rule of the block's family. 125 big-town names use at least one key written as a list; 104 use a key with more than one variant (21 lists hold one item; corrected in M2 T3).
4. **Path to image** through the stack above. Over all big-town names: 0 keys missing, 0 images missing. Three terrain paths in the whole stack have no image (`cake`, `hanging_pale_moss_middle`, `hanging_pale_moss_tip`); none is used by big-town.

**Not in the data**: block shapes (except a few fields), which faces take a biome tint (grass top, leaves, vines, water and others), light emission, and transparency classes. These are our own rules (decision 14).

## Flipbooks

Each flipbook names a strip image and the terrain key it animates (`atlas_tile`), with `ticks_per_frame`, optional `frames` order and `replicate`. Frames are squares (width x width) stacked from the top. A still render takes frame 0 (or the first index of `frames`).

## Open questions

- Whether the game applies only the versioned packs up to a world's base game version. M2 applies all of them (the current look).
- The alpha of `grass_side` is an overlay mask (the trial's lesson), not transparency; other masks may exist. Checked per family.
