# Shapes of the last blocks without a model (G5)

Design for the 46 names that were still pink on 2026-12-23. Sizes and image parts are read off the game's own images, sides are measured with `chunkray attach` on big-town. Units are 1/16 block, x east, y up, z south; image parts are `[u0, v0, u1, v1]` in texels. **Not proven** marks what no game picture has settled; the user compares one picture with the game afterwards.

**Built on 2026-12-23 (decision 201).** Where the images said otherwise the code follows the images: bamboo caps at v 0 to 3 and 4 to 7, the big dripleaf's stem u 2 to 14, lectern post and desk lowered to fit the cell; the decorated pot has no neck, because the tracer draws nothing outside a cell.

Rules for all: parts stay inside the cell unless the tracer allows more; faces on the cell side cull as other blocks do; a part is cut-out only when its image has holes there; light comes from `light.rs` (every part of the model gives it unless noted); a missing property counts as the first value named.

## G5a: plants of the big worlds

| Block | States | Shape |
| --- | --- | --- |
| `bamboo` | `bamboo_stalk_thickness` thin, thick; `bamboo_leaf_size` no_leaves, small_leaves, large_leaves | Stalk in the middle of the cell, full height: thin 2 x 2, thick 3 x 3. Image `bamboo_stem`: the four sides are the columns u 0 to 3, 3 to 6, 6 to 9, 9 to 12 (thin: the first 2 texels of each), the end caps the two small squares at the right (u 13 to 16, v 1 to 4 and 5 to 8; check). Leaves: two crossed planes over the whole cell, `bamboo_small_leaf` or `bamboo_leaf`. The game moves each stalk a little by its place; ours stands in the middle |
| `chorus_plant` | `minecraft:connection_<side>`; older blocks have none | Core box 4 to 12 on all axes; for each connected side an arm of the same cross-section to the cell side, without the faces where core and arm meet. Without stored connections they come from the neighbours: chorus plant and chorus flower on any side, end stone below. Image `chorus_plant`, the part that matches the place |
| `chorus_flower` | `age` 0 to 5 (5 = dead image) | Box x and z 2 to 14, y 0 to 14, and five plates 2 thick and 12 x 12 wide on the four sides (y 2 to 14) and on top (y 14 to 16) |
| `big_dripleaf` | `big_dripleaf_head`, `big_dripleaf_tilt` none, unstable, partial_tilt, full_tilt, `minecraft:cardinal_direction` | Stem in every cell: two crossed cut-out planes 6 wide with the stem image (u 5 to 11), 4 behind the middle, full height (to y 15 under a leaf). Head: a flat quad of the top image at y 15 over the whole cell, its tip (the image's lower edge) towards the front; the front edge hangs down with `big_dripleaf_side2` (4 high), the two long edges with `big_dripleaf_side1`. partial_tilt turns the leaf 22.5 degrees down about its back edge, full_tilt 45. Not proven: which side `cardinal_direction` names |
| `small_dripleaf_block` | `upper_block_bit`, `minecraft:cardinal_direction` | Lower half: crossed planes with the lower stem image. Upper half: crossed planes with the upper stem image and three leaves, 8 x 8 quads of `small_dripleaf_top` (u and v 0 to 8) at y 3, 8 and 12 in three different quarters of the cell, each with a 1 high rim of `small_dripleaf_side`. Not proven: which quarter has which height |

## G5b: small things

| Block | States | Shape |
| --- | --- | --- |
| `lantern`, `soul_lantern`, `*copper_lantern` | `hanging` | First frame of the image. Body 6 x 7 x 6 (sides `[0, 2, 6, 9]`, ends `[0, 9, 6, 15]`), neck 4 x 2 x 4 on it (sides `[1, 0, 5, 2]`, top `[1, 10, 5, 14]`), both in the middle. Standing: body from y 0, and a ring of the chain image (u 11 to 14) as two crossed 3 wide planes, 2 high, on the neck. Hanging: body from y 1, chain planes from the neck to y 16 |
| `candle`, `<colour>_candle` | `candles` 0 to 3 = one to four, `lit` | The candle of `models/candle.rs` (2 x 2, wick on top) with heights 6; 6, 5; 6, 5, 3; 6, 5, 5, 3, close together around the middle. Not proven: the places |
| `end_rod` | `facing_direction` 0 down, 1 up, 2 north, 3 south, 4 west, 5 east | Built upright: foot 4 x 1 x 4 (top `[2, 2, 6, 6]`, sides `[2, 6, 6, 7]`), rod 2 x 15 x 2 (sides `[0, 0, 2, 15]`, top `[2, 0, 4, 2]`); then turned so that the rod points where the direction says. Measured: 0 hangs from above, 1 stands on the ground. Not proven: 2 to 5 |
| `sea_pickle` | `cluster_count` 0 to 3 = one to four, `dead_bit` | Bodies 4 x 4 wide, 6, 4, 6 and 7 high (sides `[4, 5, 8, 11]`, top `[4, 1, 8, 5]`), open at the top with the dark image part `[8, 1, 12, 5]` just below the rim; living ones (`dead_bit` false) have the light shoots `[1, 0, 3, 5]` and `[13, 0, 15, 5]` as two crossed planes on top. Not proven: the places |
| `cocoa` | `age` 0 to 2, `direction` = side of the log: 0 south, 1 west, 2 north, 3 east (measured, 100%) | Pod 1 away from the log, top at y 12: 4 x 5 x 4, 6 x 7 x 6, 8 x 9 x 8 (width, height, depth). Image `cocoa_stage_<age>`: top and bottom at the upper left (4, 6, 7 texels wide), sides at the right edge from v 4. Stalk: one upright plane between pod top and log with the image's upper right 4 x 4 |
| `cactus` | - | Four full 16 x 16 cut-out quads of the side image, 1 inside each cell side (the spines stick out over the corners); top and bottom quads |
| `scaffolding` | - | Top quad at y 16, its image also seen from below; four legs 2 x 2 in the corners; between them a frame 2 high under the top; side image, the part that matches the place |
| `flower_pot` | plant in the block entity | Pot 6 x 6 x 6 in the middle, walls 1 thick, earth (`dirt`) at y 4; sides `[5, 10, 11, 16]`. In 3D the plant comes from the block entity (`details`): its cross model at 3/4 size with its foot at y 4; azaleas have own `potted_*` images; a cactus is a 4 x 4 column. Not proven: the size of plants |
| `decorated_pot` | `direction` | Body 14 x 16 x 14 with the side image; top and bottom from `decorated_pot_base` (32 x 32: the two 14 x 14 squares at v 13 to 27); the neck reaches above the cell: 6 x 6 wide to y 17 and a rim 8 x 8 to y 20, if the tracer allows it, else left out. Patterns of sherds are left out |

## G5c: the rest

| Block | States | Shape |
| --- | --- | --- |
| `composter` | `composter_fill_level` 0 to 8 | Open box, walls 2 thick, floor 2 thick; content as a flat quad 2 inside at y 1 + 2 x level (8: as 7) with the up slot's second image, level 8 the third |
| `cauldron` | `cauldron_liquid` water, lava, powder_snow; `fill_level` 0 to 6 | Outer sides y 3 to 16, walls 2 thick, inner floor at y 4, four corner feet to y 0 as the bottom image shows them; level n fills to y 4 + 11 x n / 6: water as the water block looks, lava giving light, powder snow opaque. Only lava gives light, not the iron |
| `lectern` | `minecraft:cardinal_direction` | Foot 16 x 2 x 16, post 8 x 13 x 8, desk 16 x 4 x 13 tilted 22.5 degrees towards the reader, who stands on the named side. The book is left out |
| `brewing_stand` | three slot bits | Rod 2 x 14 x 2 (`[7, 2, 9, 16]`), three feet 6 x 2 x 6 where the base image has its rings (x 9 to 15, z 5 to 11; x 1 to 7, z 1 to 7; x 1 to 7, z 9 to 15), and from the rod to each foot one upright plane 8 wide: the image's left half with a bottle in the slot, else the right half |
| `bell` | `attachment` standing, hanging, side, multiple; `direction` | Bell 6 x 7 x 6 (y 6 to 13) and rim 8 x 2 x 8 (y 4 to 6) from the three bell images. standing: two stone posts 2 x 16 x 4 and a dark oak bar 2 x 2 between them; hanging: a bar up to y 16; side: a bar to the wall; multiple: a bar from wall to wall |
| `anvil`, `chipped_anvil`, `damaged_anvil` | `minecraft:cardinal_direction` | From below: 12 x 4 x 12, 8 x 1 x 10, 4 x 5 x 8, 10 x 6 x 16 (the head, long axis as the top image has it). Not proven: whether the long axis lies along or across the named direction; choose along the side the game's `blocks.json` rotation of other blocks suggests and say so |
| `grindstone` | `attachment`, `direction` = front, wall opposite (measured) | Wheel 8 x 12 x 12, two pivots 2 x 6 x 6 at its sides, two legs 2 x 7 x 4 to the ground, the ceiling or the wall |
| `enchanting_table` | - | Box 12 high; the book is left out |
| `lightning_rod` and its 7 other names | `facing_direction` as `end_rod`, `powered_bit` | Rod 2 x 12 x 2 (`[0, 4, 2, 16]`), head 4 x 4 x 4 (`[0, 0, 4, 4]`) at its end |
| `heavy_core` | - | 8 x 8 x 8 on the ground: top `[0, 0, 8, 8]`, bottom `[8, 0, 16, 8]`, sides `[0, 8, 8, 16]` |
| `dragon_egg` | - | A stack of centred boxes, widest (14) between y 3 and 8, narrow (4) at the top |
| `conduit` | - | 6 x 6 x 6 in the middle, unwrapped from `conduit_base` |
| `portal` | `portal_axis` x, z | A slab 4 thick across the middle of the cell along the axis, see-through |
| `end_portal`, `end_gateway` | - | The `blocks.json` images are item pictures. end_portal: a flat quad at y 12; end_gateway: a full cube; both nearly black with `textures/environment/end_sky` or `textures/entity/end_portal` as the image, whichever looks right |
| `*shulker_box` | direction in the block entity; standing up without it | Full cube, closed: `textures/entity/shulker/shulker_<colour>` (silver for light gray, `undyed`): lid 16 x 12 x 16 unwrapped from 0, 0 and base 16 x 8 x 16 from 0, 28 |
| `skeleton_skull`, `wither_skeleton_skull`, `zombie_head`, `creeper_head`, `player_head`, `piglin_head`, `dragon_head`, old name `skull` | `facing_direction` 1 = on the ground, 2 to 5 = on a wall; kind of `skull` and the turn on the ground in the block entity | Box 8 x 8 x 8 on the ground, or 4 up against the wall, unwrapped from 0, 0 of `textures/entity/skulls/<kind>` (player: `textures/entity/steve`, piglin: `textures/entity/piglin/piglin`, ears left out). The dragon's head from the game's own geometry file with the reader of `details/geometry.rs`. In 3D the block entity turns heads on the ground and names the kind |
