# Bedrock chunk sections and NBT

How one sub-chunk record (tag 47, see `bedrock-database.md`) and the related NBT data are laid out. Checked on the test data on 2026-12-07.

## Sub-chunk record

A sub-chunk is a 16 x 16 x 16 section. Its value starts with a version byte.

| Version | Layout | Seen in test data |
| --- | --- | --- |
| 9 | version, layer count (u8), section y (i8), then the layers | All 494,622 sub-chunks of big-town, all of `4-chunks` |
| 8 | version, layer count (u8), then the layers (y only in the key) | No; same layers as 9, so supported at no cost |
| 1 | version, then one layer | No; supported (same layer format) |
| 0, 2 to 7 | Old numeric block ids | No: counted and skipped |

The y byte of version 9 equals the key's sub-chunk index in every big-town record.

**Layer count**: 1 or 2. Layer 0 is the block; layer 1 is a second block in the same cell, mostly water for waterlogged blocks. big-town: 452,477 sub-chunks with one layer, 42,145 with two.

## Layer (block storage)

1. **Header byte**: `bits = header >> 1`; the low bit is 0 on disk (palette stored as NBT). A low bit of 1 means numeric runtime ids, which are only used on the network: treat as an error for that layer.
2. **Index words**, unless `bits` is 0: `per = 32 / bits` indices per 32-bit little-endian word, `ceil(4096 / per)` words. Index `j` inside a word sits at bit `j * bits`. When 32 is not a multiple of `bits` (3, 5, 6), the top bits of each word are unused.
3. **Palette**: when `bits` is 0 there is no count and no words: exactly one NBT block state follows and fills the whole layer. Otherwise a palette count (i32 LE), then that many NBT block states.

Allowed `bits`: 0, 1, 2, 3, 4, 5, 6, 8, 16. big-town uses all of them (sub-chunk counts: 0: 1,186; 1: 9,461; 2: 17,372; 3: 177,381; 4: 215,375; 5: 64,470; 6: 9,292; 8: 341; 16: 9).

Word counts: 1 bit 128, 2 bits 256, 3 bits 410, 4 bits 512, 5 bits 683, 6 bits 820, 8 bits 1,024, 16 bits 2,048.

**Cell order inside a layer**: Bedrock counts y fastest, then z, then x: `i = (x << 8) | (z << 4) | y`. Checked on the bottom overworld sections: bedrock cells all have `i % 16` in 0 to 4, i.e. y 0 to 4 of section -4 (block y -64 to -60). Our own order is `(y << 8) | (z << 4) | x` (decision 22), so the reader converts.

The values of one layer end exactly at the end of the record (checked on three sections), or the next layer follows.

## Block state (palette entry)

One NBT compound (empty root name) with:

- `name`: string, for example `minecraft:air`, `minecraft:gold_block`;
- `states`: compound of properties; values are byte, int or string tags;
- `version`: int, the block data version (not part of the state's identity).

A state is identified by `name` plus `states`. Air is `minecraft:air`.

## Little-endian NBT

All NBT in the database and `level.dat` is little-endian.

- A named tag: type (1 byte), name (u16 LE length, then UTF-8 bytes), payload.
- Payloads by type: 0 end (none, closes a compound), 1 byte, 2 short (i16), 3 int (i32), 4 long (i64), 5 float (f32), 6 double (f64), 7 byte array (i32 count, bytes), 8 string (u16 length, bytes), 9 list (element type byte, i32 count, payloads without names), 10 compound (named tags until an end tag), 11 int array (i32 count, i32s), 12 long array (i32 count, i64s).
- Names and strings are UTF-8 in practice; the reader should accept invalid bytes lossily rather than fail.

## 3D data (tag 43), for later milestones

- 512 bytes: height map, 256 i16 LE, one per column (the column order is not checked yet; M4 checks it). Values in big-town (127 to 151) look like heights above the world bottom (-64).
- Then one biome storage per section from the bottom (24 in the overworld). Each starts with a header byte: 0xff means "same as the section below"; otherwise `bits = header >> 1` as above, low bit 1 (numeric biome ids). Words as above, then a palette of i32 biome ids (when `bits` is 0: one i32, no count).
- Checked: one big-town record parses to exactly its length (5,252 bytes, 9 storages then 15 repeats).

## Census target (from the trial, decision 10)

All dimensions of big-town: 1.70 billion non-air blocks in 3,629 block states. Which layers the trial counted is not recorded; our census prints layer 0 and layer 1 separately so the number can be matched.

Result (M1 T7, decision 35): layer 0 holds 1,702,309,383 non-air blocks (the trial's 1.70 billion is layer 0), layer 1 1,016,921. Distinct states: 3,736 (the trial's 3,629 came from 34 fewer sub-chunks and some older record versions).
