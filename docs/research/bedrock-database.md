# Bedrock world database

How the installed game stores a world on disk, as needed for a read-only reader (decision 13). Every fact below was checked on the test data on 2026-12-07 with a throwaway script (not kept); the numbers are the acceptance targets for the M1 reader tasks.

## World folder

| Path | What it is |
| --- | --- |
| `level.dat` | World settings: 4-byte little-endian storage version (10 in big-town), 4-byte length of the rest, then one little-endian NBT compound with an empty root name (see `bedrock-chunks.md`) |
| `levelname.txt` | The world's display name, plain text |
| `db/` | The key-value database: everything else, including all chunks |
| `world_icon.jpeg`, `*_packs.json`, `behavior_packs/`, `resource_packs/` | Not needed for reading blocks |

Where the game keeps worlds on Windows (current installs): `%APPDATA%\Minecraft Bedrock\Users\<id>\games\com.mojang\minecraftWorlds\<folder>\`. Older installs used `%LOCALAPPDATA%\Packages\Microsoft.MinecraftUWP_8wekyb3d8bbwe\LocalState\games\com.mojang\minecraftWorlds\`. One folder per world; its name is random.

## The database: a log-structured key-value store

The game writes new records to a log file, then sorts them into immutable table files in the background. Tables are organised in levels: level 0 holds freshly flushed tables whose key ranges may overlap; levels 1 and up are each sorted and non-overlapping. Old values are not overwritten in place: a newer record with the same key hides the older one, and a deletion is itself a record (a tombstone). A reader must therefore look at every live file and keep, for each key, the record with the highest sequence number, dropping keys whose newest record is a deletion.

### Files in `db/`

| File | Content |
| --- | --- |
| `CURRENT` | One line: the name of the live manifest, for example `MANIFEST-1079569` |
| `MANIFEST-<n>` | The list of live table files and their levels, written as a log of edits |
| `<n>.ldb` | A table file (sorted, compressed blocks) |
| `<n>.log` | The write-ahead log: records not yet in a table |
| `LOCK`, `LOG`, `LOG.old`, `lost/` | Not read. `lost/` holds files set aside by a repair; big-town has one |

Only tables named in the manifest are live; a reader must not open others. File numbers may be printed with or without leading zeros (`000228.log`, `1078912.ldb`), so the reader matches by number.

### Log format (used by both `.log` files and the manifest)

- The file is cut into 32 KiB blocks. Each block holds fragments, each with a 7-byte header: checksum (4 bytes), length (2 bytes, little-endian), type (1 byte).
- Types: 1 = whole record, 2 = first fragment, 3 = middle, 4 = last. A record that does not fit is split across blocks. If fewer than 7 bytes are left in a block, they are padding and the reader skips to the next block.
- A zero type with zero length, or a header that runs past the end, ends the file (a crash can leave a cut tail; it is ignored, not an error).
- The checksum is a masked CRC-32C. The M1 reader does not verify it (speed; a bad record fails to decode and is skipped).

### Write batch (the record inside a `.log` file)

- 8 bytes: sequence number of the first operation (little-endian).
- 4 bytes: number of operations.
- Each operation: 1 byte kind (1 = put, 0 = delete), key length (varint), key, then for a put the value length (varint) and value.
- Operation `i` of the batch has sequence number `first + i`.

Varints are the usual base-128 form: low 7 bits first, high bit set when another byte follows.

### Manifest edits (the records inside `MANIFEST-<n>`)

Each record is a list of fields, each starting with a varint tag:

| Tag | Field | Payload |
| --- | --- | --- |
| 1 | comparator name | length-prefixed string (`leveldb.BytewiseComparator` in every test world) |
| 2 | log number | varint: the live `.log` file |
| 3 | next file number | varint |
| 4 | last sequence | varint |
| 5 | compaction pointer | varint level, length-prefixed key |
| 6 | deleted file | varint level, varint file number |
| 7 | new file | varint level, varint file number, varint size, length-prefixed smallest key, length-prefixed largest key |
| 9 | previous log number | varint |

Replaying all edits in order (add on 7, remove on 6) gives the live set. Only tags 1 to 7 and 9 appear in the test worlds. Any `.log` with a number at or above the log number is live (in practice there is one, or none after a clean close).

### Table format (`.ldb`)

- **Footer**: the last 48 bytes. Two block handles (meta-index, then index), each a pair of varints (offset, size), zero-padded to 40 bytes, then the 8-byte magic `57 fb 80 8b 24 75 47 db`.
- **Block**: `size` bytes of data, then a 5-byte trailer: 1 byte compression type, 4 bytes checksum (not verified in M1).
- **Compression types**: 0 = none, 2 = zlib stream with header, 4 = raw deflate (no header). Every block in every test world is type 4 (11,635 blocks in big-town). Others are an error for that block only.
- **Block contents**, after decompression: a run of entries, then `n` restart offsets (4 bytes each) and `n` itself (4 bytes, last). Each entry: shared key length, unshared key length, value length (three varints), the unshared key bytes, the value. The full key is the first `shared` bytes of the previous key plus the unshared bytes. The restart array allows binary search; a full scan ignores it.
- **Index block**: its entries map a separator key to a block handle (varints) of a data block. The meta-index (filters) is not needed.
- **Internal key**: the stored key is the user key followed by 8 bytes, a little-endian number whose low byte is the kind (1 = put, 0 = delete) and whose upper 56 bits are the sequence number.

### Test-data numbers (all live files, before and after merging)

| World | Live tables (levels) | Log | Records | Deletions | Distinct keys | Keys alive |
| --- | --- | --- | --- | --- | --- | --- |
| `big-town` | 151 (0: 1, 2: 3, 3: 147) | none | 913,155 | 853 | 910,468 | 909,645 |
| `4-chunks` | 1 | `000228.log` | 3,670 | 118 | 3,345 | 3,237 |
| `test-blocks` | 2 | none | 1,387 | 93 | 834 | 775 |

`test-world` and `4-chunks` hold most of their data only in the log: the log reader is needed from the start. A full Python scan of big-town (decompress every block, parse every record) took 7 s on one thread, so the format itself is not the bottleneck the trial saw.

## Key layout

Chunk records use binary keys; everything else uses text keys.

| Key length | Layout |
| --- | --- |
| 9 | x (i32 LE), z (i32 LE), tag (1 byte): overworld |
| 10 | as above, plus sub-chunk index (i8): overworld sub-chunk |
| 13 | x, z, dimension (i32 LE: 1 = nether, 2 = end), tag |
| 14 | as 13, plus sub-chunk index (i8) |

x and z are chunk coordinates (block coordinate floor-divided by 16). The sub-chunk index is the section's y (block y floor-divided by 16; -4 to 19 in the overworld).

Some text keys have the same lengths (`Overworld`, `BiomeData`, `mobevents`, `scoreboard`, `~local_player` in big-town). A key is a chunk key only if all of these hold: its length is 9, 10, 13 or 14; its tag is a known chunk tag; a 10- or 14-byte key has tag 47; a 13- or 14-byte key has dimension 1 or 2.

### Chunk tags

| Tag | Record | Needed |
| --- | --- | --- |
| 43 | 3D data: height map and biomes | M2 and M4 (biomes); format in `bedrock-chunks.md` |
| 44 | Chunk version (1 byte; 40, 41, 42 in big-town) | Listing |
| 45 | 2D data (older biome format) | Later, for old worlds |
| 47 | Sub-chunk (one 16-block-high section) | M1 |
| 49 | Block entities (NBT, concatenated) | Later (signs, banners) |
| 50 | Entities (older worlds; newer ones use `actorprefix` keys) | Later |
| 51, 58 | Pending and random ticks | No |
| 53, 54, 57, 63, 64, 65, 119 | Biome state, finalized state, spawners, metadata hash, blending, actor digest version, volumes | No |
| 48, 118 | Very old terrain format and version | No: such chunks are counted and skipped |

### What counts as a chunk (big-town, alive keys)

| Dimension | Any chunk key | Version record | Has sub-chunks |
| --- | --- | --- | --- |
| Overworld | 49,011 | 48,195 | 48,190 |
| Nether | 3,693 | 3,570 | 3,570 |
| End | 2,444 | 1,978 | 1,878 |

Sub-chunk records: 460,825 overworld, 26,543 nether, 7,254 end (494,622 in all). The trial's chunk counts (decision 10) are the "any chunk key" column; about 800 overworld positions hold only metadata (actor digests, finalized state) and no blocks.

## Rules for our reader

- Open every file read-only; never create `LOCK` or any other file in the world folder.
- Read only the files the manifest names, plus the live log.
- Newest sequence number wins; a deletion hides the key.
- A bad block, record or key is skipped and counted, never fatal.
