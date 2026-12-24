# ChunkRay

A renderer for Minecraft Bedrock worlds, written in Rust. It draws a world as a map, as an isometric view and as path-traced 3D images.

![House on a hill at sunrise](docs/images/sunrise.jpg)

## Features

- Reads Bedrock worlds directly and never writes to them
- Map with block textures, terrain shading and water depth
- Isometric view from four directions
- Path tracing on the GPU, with a noise filter
- Time of day, clouds and fog
- "Hide above" to cut away roofs and terrain at any height
- A window and a command line

Textures and models are loaded from the installed game. None are included here.

| Map | Isometric |
| --- | --- |
| ![Map](docs/images/map.jpg) | ![Isometric view](docs/images/isometric.jpg) |

| Day | Night |
| --- | --- |
| ![River and stone gate by day](docs/images/day.jpg) | ![Pond with a chicken statue at night](docs/images/night.jpg) |

## Requirements

- Windows 10 or 11, 64 bit
- A graphics card with Vulkan
- Minecraft for Windows (Bedrock Edition), installed


## Usage

Download `chunkray-app.exe` from [Releases](../../releases) and start it. Worlds of the installed game are listed at the start. Other world folders can be dropped into the window. A world must be closed in Minecraft before it is opened.

To render an image, draw a box on the map, open **3D**, place the camera and press **Render**.

| Keys | |
| --- | --- |
| `W` `A` `S` `D` | Move the view (Map, Isometric), fly (3D) |
| `E` / `Q` | Up / down (3D), turn the view (Isometric) |
| `Ctrl` | Move faster |
| `P` | Save the picture |
| `Home` | Back to the start |

### Command line

```
chunkray worlds
chunkray map <world> --blocks-per-pixel 1 --out map.png
chunkray render --scene scene.json --gpu --out render.png
```

The window writes scene files with **Save scene**. `chunkray --help` lists all commands.

## Build

Needs a current stable [Rust](https://rustup.rs).

```
cargo build --release
```

This builds `chunkray-app` (window) and `chunkray` (command line) in `target/release`. The structure of the code is described in [docs/architecture.md](docs/architecture.md).

## Licence

[AGPL-3.0](LICENSE). Libraries inside the programs: [THIRD-PARTY-LICENCES.txt](THIRD-PARTY-LICENCES.txt)

Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft.
