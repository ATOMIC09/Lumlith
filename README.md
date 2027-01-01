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

**Linux x86-64** has separate AppImages for the window and command line.
[Build them from source](#linux-appimages) for now. The latest release has Windows files only.

## Features

**Worlds**

- Bedrock Edition and Java Edition in one list, with a tab for each
- Java worlds from version 1.13 to the newest, each with its version
- Reads worlds directly, without converting them
- Opens `.mcworld` files and worlds in `.zip` files
- Overworld, Nether and End
- World information: version, size, chunks, blocks and biomes
- A list of the blocks that the installed game does not have

**Views**

- Map with block textures, terrain shading, water depth and a chunk grid
- Isometric view from four directions
- 3D view that shows the look of the render
- "Hide above" to cut away roofs and terrain at any height
- Find blocks, biomes and signs, and save places with a name

**Images**

- Looks to choose from: Preview, Fancy as in the game, Path tracing, and Vibrant with coloured skies, clear water and haze
- Path tracing on the GPU, with a noise filter
- Blur in front of and behind the build, sunbeams, light through stained glass
- 360° pictures
- Several views of one build, rendered in one go
- A render shows itself while it runs and can be finished early
- Saves PNG, 16-bit PNG and EXR; Ctrl+C copies the picture
- Sun and moon, clouds with shadows at any height, and fog
- The light and sky of the Nether and the End
- Scenes can be saved and opened again
- The whole map or isometric view, or the part in view, saved as one picture

Textures and models are loaded from the installed game: Bedrock Edition's for Bedrock worlds, Java Edition's for Java worlds. None are included here.

| Map | Isometric |
| --- | --- |
| ![Map](docs/images/map.jpg) | ![Isometric view](docs/images/isometric.jpg) |

| Day | Night |
| --- | --- |
| ![River and stone gate by day](docs/images/day.jpg) | ![Pond with a chicken statue at night](docs/images/night.jpg) |

## Requirements

- Windows 10 or 11, 64 bit, or Linux x86-64. The Linux window runs on Wayland and X11.
- A graphics card with Vulkan for the window and GPU rendering
- For Java worlds, Java Edition 1.14 or newer, started at least once
- For Bedrock worlds, Minecraft for Windows or the [Bedrock game files on Linux](docs/appimage.md#minecraft-bedrock-on-linux). Lumlith looks for native and Flatpak installs of mcpelauncher.

## Usage

1. Close the world in Minecraft, then open it from the list at the start. Other world folders, `.mcworld` and `.zip` files can be dropped into the window.
   On Linux, close Minecraft and use a copy of the world. Lumlith cannot tell whether the game has it open.
2. On **Map**, press **Draw box for 3D** and drag over the part you want to render.

   ![The map with a box drawn around a part of the town](docs/images/window-map.jpg)

3. Open **3D** and place the camera: drag to look around, fly with the keys below. Set the time of day, the resolution and the samples at the right.
4. Press **Render**. The picture so far appears below the button; a click on it shows it large. **Finish now** saves it as it is. The finished image is saved in the folder at **Save to**.

   ![The 3D view with a finished render below the button](docs/images/window-3d.jpg)

**Isometric** shows the world at an angle. Turn it with `Q` and `E` or the arrows at the right, and choose a **Look** at the right: **Path tracing** gives the light of a finished render.

![The isometric view with path tracing on](docs/images/window-isometric.jpg)

<sub>The screenshots of the window are from v1.1.0.</sub>

**Find** on the map and the isometric view looks for blocks, biomes, signs and coordinates. Blocks that stand close together are one group; the arrows lead from group to group, and from block to block inside one. A right click on the map saves a place with a name. Places are kept by Lumlith; nothing is written into the world. "Places" shows or hides them, also in screenshots.

**Save** at the top keeps the box, the camera and everything else under **Scene** in a file, whose name then stands beside the world. A click on that name leads to **Save as** and **Open scene**.

A click on the world's name at the top shows the information about it. **Copy** takes it as text for a problem report, without your name or the world's name.

At each start Lumlith asks GitHub for the newest version number. It sends only its own version. This can be turned off under **Lumlith** at the top left.

| Keys | |
| --- | --- |
| `W` `A` `S` `D` | Move the view (Map, Isometric), fly (3D) |
| `E` / `Q` | Up / down (3D), turn the view (Isometric) |
| `Ctrl` | Move faster |
| `P` | Screenshot |
| `Ctrl` + `C` | Copy the picture |
| `Ctrl` + `F` | Find (Map, Isometric) |
| `Home` | Back to the start |

### Java worlds

- **Game:** Lumlith takes the textures and models from the newest Java Edition that is installed, 1.14 or newer. If the game is in another place, choose its folder under **Lumlith** at the top left.
- **World:** it can be older or newer than the installed game, but not older than 1.13. To open an older one, open it in a newer Minecraft first, which converts it.
- **Pink blocks:** the installed game does not have them. The top bar says how many kinds there are, and a click lists them. If the world is newer than the game, start the newest Minecraft once in the launcher, then open the world again. Blocks from mods stay pink.

### Command line

On Linux, run `./out/appimage/Lumlith-CLI-x86_64.AppImage` in place of `.\lumlith` below.

On Windows, download `lumlith-cli` from the [latest release](../../releases/latest), rename it to `lumlith.exe` and open a terminal in its folder.

```
.\lumlith worlds
.\lumlith info <world> --count
.\lumlith map <world> --blocks-per-pixel 1 --out map.png
.\lumlith render --scene scene.json --gpu --out render.png
```

The window writes scene files with **Save**. `.\lumlith --help` lists all commands.

## Build

Install [Rust with rustup](https://rustup.rs) to use the toolchain in `rust-toolchain.toml`.
On Linux, install the [build dependencies](docs/appimage.md#build-and-package) first.

```
cargo build --release
```

This builds `lumlith-app` (window) and `lumlith` (command line) in `target/release`. The structure of the code is described in [docs/architecture.md](docs/architecture.md).

### Linux AppImages

After installing the [build packages](docs/appimage.md#build-and-package), run this from the repository root on x86-64 Linux.

```sh
bash crates/xtask/appimage.sh
```

Each program works on its own. To keep an earlier build, pass a new output folder as the last argument.

| Program | Run from the repository root |
| --- | --- |
| Window | `./out/appimage/Lumlith-x86_64.AppImage` |
| Command line | `./out/appimage/Lumlith-CLI-x86_64.AppImage worlds` |

See the [Linux guide](docs/appimage.md) for build packages, checksums, running without FUSE and finding game files.

## Licence

[AGPL-3.0](LICENSE). Libraries inside the programs: [THIRD-PARTY-LICENCES.txt](THIRD-PARTY-LICENCES.txt)

Not an official Minecraft product. Not approved by or associated with Mojang or Microsoft.
