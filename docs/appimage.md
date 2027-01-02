# Local Linux AppImages

The local builder creates two independent x86-64 AppImages from the workspace version.
It does not publish a release or change the Windows packages.

| File | Entry point | Example from the output folder |
| --- | --- | --- |
| `Lumlith-x86_64.AppImage` | `lumlith-app` | `./Lumlith-x86_64.AppImage` |
| `Lumlith-CLI-x86_64.AppImage` | `lumlith` | `./Lumlith-CLI-x86_64.AppImage info synthetic:demo` |

Use `chmod +x` on a copied file if its executable bit was lost. If FUSE is
unavailable, put `--appimage-extract-and-run` before the program arguments.
Run as a regular user. The GUI uses X11 or Wayland, system fonts, the desktop file
portal and a Vulkan-capable graphics driver. GPU commands also need Vulkan.

Close Minecraft and work on a copy of the save. On Linux the game-open checks
cannot detect an active world. Java Edition uses `~/.minecraft` or `--java-dir`
with a game folder or client jar. No game files are included.

## Minecraft Bedrock on Linux

The window and CLI look for mcpelauncher under the following data folders.
The [launcher FAQ](https://minecraft-linux.github.io/faq/index.html) lists the
default world locations.

* Native install: `$XDG_DATA_HOME/mcpelauncher`, normally `~/.local/share/mcpelauncher`.
* Flatpak: `~/.var/app/io.mrarm.mcpelauncher/data/mcpelauncher`.

The world list includes `games/com.mojang/minecraftWorlds` under both locations.
Run `./Lumlith-CLI-x86_64.AppImage worlds` to see the list. In the window a
chosen worlds folder adds to the list. An explicit `--worlds-dir` replaces the
automatic Bedrock folders.

For textures Lumlith looks under `versions/<version>/assets/assets`. It uses
the highest numbered version with vanilla resources and behavior packs, preferring
the native install on a tie. The sibling `behavior_packs` folder supplies biome data.
For a custom location, choose the game's `resource_packs` folder in the window
or pass `--packs-dir` when rendering. The command line takes precedence over
the chosen game folder, which takes precedence over automatic detection.

## Build and package

Build on Ubuntu 24.04 x86-64 with [rustup](https://rustup.rs) and the packages below.
The builder also supports Arch Linux x86-64. Use the older build environment when
sharing files across distributions. The host's glibc sets the minimum for the result.

```sh
# Ubuntu 24.04
sudo apt install build-essential git curl file ca-certificates pkg-config libssl-dev libwayland-dev libxkbcommon-dev imagemagick patchelf desktop-file-utils squashfs-tools

# Arch Linux
sudo pacman -S --needed base-devel git curl file ca-certificates pkgconf openssl-3 wayland libxkbcommon imagemagick patchelf desktop-file-utils squashfs-tools
```

Run the following as a regular user in a checkout. Rustup reads `rust-toolchain.toml`.
For a source archive, set `LUMLITH_SOURCE` to the public repository URL.

```sh
bash crates/xtask/appimage.sh
(cd out/appimage && sha256sum -c SHA256SUMS)
./out/appimage/Lumlith-CLI-x86_64.AppImage info synthetic:demo
```

The output directory must be new. To keep an earlier build, pass a different path,
for example `bash crates/xtask/appimage.sh out/another-build`. If FUSE is unavailable,
try `./out/appimage/Lumlith-CLI-x86_64.AppImage --appimage-extract-and-run worlds`.

The first build needs network access for Cargo and the following packaging inputs.

* [appimagetool 1.9.1](https://github.com/AppImage/appimagetool/releases/tag/1.9.1)
* [Type 2 runtime 20251108](https://github.com/AppImage/type2-runtime/releases/tag/20251108)
  and its [licence](https://github.com/AppImage/type2-runtime/blob/dd6cebedcbddde9c82f89b011e8e1d40b6e43868/LICENSE)

The builder checks their SHA-256 hashes on every build and caches them under
`target/appimage/tools`. It uses the locked Rust dependencies and generates Linux
library notices in the staging directory. The tracked Windows list stays unchanged.
Each image includes the notices under `usr/share/doc/lumlith`. The GUI also carries
OpenSSL 3 from the build system. Rebuild it after OpenSSL security updates.
The host supplies glibc, graphics drivers and desktop services.

For a separate Ubuntu build root, the original packaging command also accepts
four paths. Supply the stripped binaries, a directory with the original runtime
and licence, the Ubuntu root and a new output directory, in that order. This
mode uses `appimagetool` from `PATH`. It still needs the checkout and Rust toolchain
to draw the icon and generate notices from the same lockfile as the binaries.

## Check locally

The CLI demo above should end with `total  21 chunks`, as in the `info_demo`
integration test. It needs no game files. For a window check with Xvfb installed,
run the following from the repository root.

```sh
printf 'wait\nshot %s/out/first-page.png\nclose\n' "$PWD" > out/check-window.txt
xvfb-run -a ./out/appimage/Lumlith-x86_64.AppImage --appimage-extract-and-run --script "$PWD/out/check-window.txt"
```

Check `out/first-page.png` and the exit status. A scripted drop bypasses the desktop.
To check drag and drop on Wayland or X11, run the GUI without a script and drag a
copy of a world ZIP from a file manager onto the dashed strip. The window should
show the filename while hovering and open the map when the file is released.
Keep game data and screenshots of personal worlds out of the pull request.
