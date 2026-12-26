<p align="center"><img src="docs/images/icon.png" width="128" alt="Lumlith icon"></p>

<h1 align="center">Lumlith</h1>

<p align="center">
  <a href="../../releases/latest"><img src="https://img.shields.io/github/v/release/ATOMIC09/Lumlith" alt="Latest version"></a>
  <a href="../../releases"><img src="https://img.shields.io/github/downloads/ATOMIC09/Lumlith/total" alt="Downloads"></a>
  <a href="../../stargazers"><img src="https://img.shields.io/github/stars/ATOMIC09/Lumlith" alt="Stars"></a>
  <a href="../../actions/workflows/checks.yml"><img src="https://img.shields.io/github/actions/workflow/status/ATOMIC09/Lumlith/checks.yml?branch=main&label=checks" alt="Checks"></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/licence-AGPL--3.0-blue" alt="Licence: AGPL-3.0"></a>
</p>

Lumlith shows Minecraft worlds as a map, as an isometric view and as path-traced 3D images. It has a window and a command line, and is written in Rust.

It opens worlds of both Bedrock Edition and Java Edition.

![House on a hill at sunrise](docs/images/sunrise.jpg)

## Download

- **[Setup for Windows](../../releases/latest/download/lumlith-setup-windows-x64.msi)**
- [Portable for Windows](../../releases/latest/download/lumlith-app-windows-x64.exe)
- [Command line for Windows](../../releases/latest/download/lumlith-cli-windows-x64.exe)

## Features

**Worlds**

- Bedrock Edition and Java Edition (1.13 and newer) in one list
- Reads worlds directly, without converting them
- Overworld, Nether and End
- Version, size, chunks, blocks and biomes of a world, and which of its blocks the installed game does not have

**Views**

- Map with block textures, terrain shading, water depth and a chunk grid
- Isometric view from four directions
- 3D view with a path-traced preview
- "Hide above" to cut away roofs and terrain at any height

**Images**

- Path tracing on the GPU, with a noise filter
- Sun and moon, clouds with shadows, and fog
- The light and sky of the Nether and the End
- Scenes can be saved and opened again
- The whole map, or the part in view, saved as one picture

Textures and models are loaded from the installed game: Bedrock Edition's for Bedrock worlds, Java Edition's for Java worlds. None are included here.

| Map | Isometric |
| --- | --- |
| ![Map](docs/images/map.jpg) | ![Isometric view](docs/images/isometric.jpg) |

| Day | Night |
| --- | --- |
| ![River and stone gate by day](docs/images/day.jpg) | ![Pond with a chicken statue at night](docs/images/night.jpg) |

## Requirements

- Windows 10 or 11, 64 bit
- A graphics card with Vulkan
- Minecraft, installed. For Bedrock worlds: Minecraft for Windows. For Java worlds: Java Edition 1.14 or newer, started at least once

## Usage

1. Close the world in Minecraft, then open it from the list at the start. Other world folders can be dropped into the window.
2. On **Map**, press **Draw box for 3D** and drag over the part you want to render.

   ![The map with a box drawn around a part of the town](docs/images/window-map.jpg)

3. Open **3D** and place the camera: drag to look around, fly with the keys below. Set the time of day, the resolution and the samples at the right.
4. Press **Render**. The finished image appears below the button and is saved in the folder at **Save to**.

   ![The 3D view with a finished render below the button](docs/images/window-3d.jpg)

**Isometric** shows the world at an angle. Turn it with `Q` and `E` or the arrows at the right, and switch on **Path tracing** for the light of a finished render.

![The isometric view with path tracing on](docs/images/window-isometric.jpg)

**Save** at the top keeps the box, the camera and everything else under **Scene** in a file, whose name then stands beside the world. A click on that name leads to **Save as** and **Open scene**.

At each start Lumlith asks GitHub for the newest version number. It sends only its own version. This can be turned off under **Lumlith** at the top left.

| Keys | |
| --- | --- |
| `W` `A` `S` `D` | Move the view (Map, Isometric), fly (3D) |
| `E` / `Q` | Up / down (3D), turn the view (Isometric) |
| `Ctrl` | Move faster |
| `P` | Screenshot |
| `Home` | Back to the start |

### Command line

Download `lumlith-cli` from the [latest release](../../releases/latest) and rename it to `lumlith.exe`. Then open a terminal in its folder:

```
.\lumlith worlds
.\lumlith map <world> --blocks-per-pixel 1 --out map.png
.\lumlith render --scene scene.json --gpu --out render.png
```

The window writes scene files with **Save**. `.\lumlith --help` lists all commands.

## Build

Needs a current stable [Rust](https://rustup.rs).

```
cargo build --release
```

This builds `lumlith-app` (window) and `lumlith` (command line) in `target/release`. The structure of the code is described in [docs/architecture.md](docs/architecture.md).

## Licence

[AGPL-3.0](LICENSE). Libraries inside the programs: [THIRD-PARTY-LICENCES.txt](THIRD-PARTY-LICENCES.txt)

Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft.
