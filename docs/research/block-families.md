# Block shape families in big-town

Shape families ranked by use in big-town (all dimensions, layer 0 plus layer 1), from `out/census-big-town-all.tsv` (M1 T7: 3,736 states, 779 names). The grouping is a first pass by name made for this ranking; M2 tasks build the real family rules. Checked on 2026-12-07.

## Ranking

Non-air blocks: 1,703,326,304 (both layers).

| # | Family | Blocks | Share | Names | States | Most used |
| --- | --- | ---: | ---: | ---: | ---: | --- |
| 1 | Cube (incl. pillar axis, per-side faces) | 1,628,784,734 | 95.62% | 320 | 505 | deepslate, stone, netherrack, tuff, bedrock |
| 2 | Liquid | 60,863,760 | 3.57% | 5 | 62 | water, lava, bubble_column, flowing_water |
| 3 | Leaves (cube, cut-out) | 8,084,933 | 0.47% | 11 | 29 | oak, birch, dark oak, spruce leaves |
| 4 | Cross plant (two crossed quads) | 2,761,920 | 0.16% | 74 | 265 | pointed_dripstone, short_grass, seagrass, kelp, cave_vines |
| 5 | Flat cover (faces on sides or ground) | 1,363,581 | 0.080% | 10 | 333 | vine, sculk_vein, leaf_litter, glow_lichen, pink_petals |
| 6 | Snow layer | 626,492 | 0.037% | 1 | 9 | snow_layer |
| 7 | Special (one-off shapes) | 196,309 | 0.012% | 75 | 348 | bamboo, grass_path, chorus_plant, big_dripleaf, farmland, chest |
| 8 | Fence | 185,714 | 0.011% | 11 | 121 | oak_fence, nether_brick_fence |
| 9 | Double plant | 146,103 | 0.0086% | 9 | 33 | tall_grass, double_plant, sunflower |
| 10 | Stairs | 84,960 | 0.0050% | 47 | 812 | waxed_oxidized_cut_copper, purpur, deepslate_tile, oak |
| 11 | Rail | 58,360 | 0.0034% | 3 | 20 | rail, golden_rail |
| 12 | Carpet | 55,730 | 0.0033% | 17 | 55 | moss_carpet, white_carpet |
| 13 | Pane and bars | 33,011 | 0.0019% | 14 | 121 | glass_pane, iron_bars |
| 14 | Slab | 32,004 | 0.0019% | 66 | 109 | waxed_cut_copper, deepslate_tile, oak |
| 15 | Torch | 15,496 | 0.0009% | 4 | 21 | torch, soul_torch, redstone_torch |
| 16 | Button, pressure plate, lever, hook | 7,638 | 0.0004% | 20 | 67 | wooden_button, lever |
| 17 | Coral wall fan | 7,522 | 0.0004% | 5 | 20 | horn_coral_wall_fan |
| 18 | Crop | 5,375 | 0.0003% | 8 | 60 | wheat, beetroot, potatoes |
| 19 | Wall | 4,854 | 0.0003% | 17 | 264 | cobblestone_wall, deepslate_tile_wall |
| 20 | Trapdoor | 4,752 | 0.0003% | 17 | 145 | copper trapdoors, trapdoor |
| 21 | Door | 1,846 | 0.0001% | 12 | 171 | wooden_door, copper doors |
| 22 | Sign and banner | 958 | 0.0001% | 23 | 105 | wall_banner, wall_sign |
| 23 | Fence gate | 252 | 0.00001% | 9 | 60 | fence_gate, spruce_fence_gate |

"Special" holds 75 names with their own shapes: bamboo, chorus plant and flower, big dripleaf, sculk sensor and shrieker, path and farmland (15/16 high), chest, bed, lantern, hopper, sea pickle, end rod, candle, cocoa, cactus, scaffolding, flower pot, shelves, item frames, repeaters and comparators, cauldron, campfire, anvil, skulls, decorated pot, vault and spawners. Chests, beds, signs, banners, skulls and decorated pots take entity textures, not terrain textures.

Families 1 to 6 cover 99.95% of non-air blocks; the long tail (families 7 to 23) holds most of the distinct states (2,532 of 3,736).

## State facts that shape the rules

- **Stored connections.** Newer records store fence, pane and bar connections (`minecraft:connection_east` etc., with the `minecraft:` prefix inside the property name), wall connections (`wall_connection_type_*`, `wall_post_bit`), stair corners (`corner`) and redstone wire sides (`redstone_east` etc.). Older records do not: big-town stairs 597 states with `corner` (25,975 blocks) and 215 without (58,985 blocks); glass panes 13,713 blocks without connections; most fences (157,376 of 185,714 blocks) without. So a neighbour pass is still needed, used only when the state lacks the property.
- **Common properties** (states using them): `upside_down_bit` 957, `weirdo_direction` 812 (stairs), `open_bit` 397, `cardinal_direction` 373, `direction` 261, `facing_direction` 252, `upper_block_bit` 242, `door_hinge_bit` 171, `vertical_half` 109, `pillar_axis` 102, `multi_face_direction_bits` 88, `liquid_depth` 60, `huge_mushroom_bits` 21, `rail_direction` 20, `vine_direction_bits` 16.
- **Old names**: `stone_block_slab`, `stone_block_slab4`, `double_stone_block_slab` with `stone_slab_type` (149 blocks) need an upgrade to today's slab names.
- **Layer 1** holds 1,016,921 blocks, mostly water in waterlogged cells; a cell's model is the pair (layer 0, layer 1), with the liquid as parts of the same model.
