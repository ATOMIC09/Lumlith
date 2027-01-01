#!/usr/bin/env bash
# Build the two Linux AppImages from a checkout. See docs/appimage.md.
set -euo pipefail
umask 022
export LC_ALL=C

case $# in
    0|1) destination=${1-out/appimage} ;;
    4)   destination=$4 ;; # Prebuilt binaries from a separate Ubuntu build root.
    *)
        echo "usage: $0 [new-output-dir]" >&2
        echo "       $0 <binary-dir> <runtime-dir> <ubuntu-root> <new-output-dir>" >&2
        exit 2 ;;
esac
output=$(realpath -m -- "$destination")
if [[ -e "$output" || -L "$destination" ]]; then
    echo "Choose a new output folder. Already present: $destination" >&2
    exit 1
fi
if [[ $(uname -sm) != "Linux x86_64" ]]; then
    echo "Build the AppImages on x86-64 Linux." >&2
    exit 1
fi
if (( $# == 4 )); then
    binaries=$(realpath -e -- "$1")
    runtime=$(realpath -e -- "$2")
    root=$(realpath -e -- "$3")
else
    root=/
fi
cd "$(dirname -- "$0")/../.."

parent=$(dirname -- "$output")
mkdir -p "$parent"
stage=$(mktemp -d "$parent/.appimage.XXXXXXXX")
trap 'rm -r -- "$stage"' EXIT
mkdir "$stage/files"

# Verify downloads before caching them. A changed cache entry must also fail closed.
fetch() {
    local name=$1 url=$2 digest=$3
    if [[ ! -e "$tools/$name" ]]; then
        curl --proto '=https' --proto-redir '=https' --fail --silent --show-error \
            --location --retry 2 --output "$stage/$name" "$url"
        (cd "$stage" && echo "$digest  $name" | sha256sum -c -)
        mv -- "$stage/$name" "$tools/$name"
    else
        (cd "$tools" && echo "$digest  $name" | sha256sum -c -)
    fi
}

# Match the OpenSSL libraries and notices to the build system.
if [[ -f "$root/usr/share/doc/libssl3t64/copyright" ]]; then
    ssl_lib="$root/usr/lib/x86_64-linux-gnu"
    ssl_notice="$root/usr/share/doc/libssl3t64/copyright"
elif [[ -f "$root/usr/share/licenses/openssl-3/LICENSE.txt" ]]; then
    ssl_lib="$root/usr/lib"
    ssl_notice="$root/usr/share/licenses/openssl-3/LICENSE.txt"
    export PKG_CONFIG_PATH="/usr/lib/openssl-3/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
else
    echo "Install libssl-dev on Ubuntu 24.04 or openssl-3 on Arch Linux." >&2
    exit 1
fi
if command -v magick >/dev/null; then
    image=magick
else
    image=convert
fi
for command in cargo rustc file patchelf desktop-file-validate "$image"; do
    command -v "$command" >/dev/null || { echo "Missing build tool: $command" >&2; exit 1; }
done

if (( $# == 4 )); then
    # The original prebuilt mode uses a locally supplied runtime and appimagetool.
    (cd "$runtime" && sha256sum -c - <<'HASHES'
617aa77314d57c8b8e4fae9c3f0b35af7b30d5529cb69e98f64f92510ed98a46  runtime-x86_64
aa154fc9070614bbe7921f89db11efd1dba7a1f3a41685958110e2230f9c0ca1  APPIMAGE-RUNTIME-LICENSE
HASHES
    )
    packager=(appimagetool)
else
    tools="$PWD/target/appimage/tools"
    mkdir -p "$tools"
    fetch appimagetool-x86_64.AppImage \
        https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-x86_64.AppImage \
        ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0
    fetch runtime-x86_64 \
        https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64 \
        2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d
    fetch APPIMAGE-RUNTIME-LICENSE \
        https://raw.githubusercontent.com/AppImage/type2-runtime/dd6cebedcbddde9c82f89b011e8e1d40b6e43868/LICENSE \
        aa154fc9070614bbe7921f89db11efd1dba7a1f3a41685958110e2230f9c0ca1
    chmod +x "$tools/appimagetool-x86_64.AppImage"
    packager=("$tools/appimagetool-x86_64.AppImage" --appimage-extract-and-run)
    runtime=$tools
    build=${CARGO_TARGET_DIR:-target}
    binaries="$build/release"
    # Encoded flags keep spaces in the checkout path intact.
    (
        export CARGO_PROFILE_RELEASE_STRIP=symbols
        export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$PWD=lumlith"$'\x1f'"--remap-path-prefix=$HOME=home"
        cargo build --release --locked --target-dir "$build" -p gui -p cli
    )
fi
cargo run --quiet --locked -p xtask -- licences-linux > "$stage/THIRD-PARTY-LICENCES.txt"

# Render the existing icon with the same standalone module the GUI build uses.
rustc --edition=2024 -o "$stage/icon" - <<'RS'
#[path = "crates/gui/src/icon.rs"]
mod icon;
fn main() -> std::io::Result<()> {
    use std::io::Write;
    std::io::stdout().write_all(&icon::rgba(256))
}
RS
"$stage/icon" | "$image" -size 256x256 -depth 8 rgba:- -strip "$stage/icon.png"

package() {
    local bin=$1 name=$2 file=$3 terminal=$4
    local dir="$stage/$bin.AppDir" doc="$stage/$bin.AppDir/usr/share/doc/lumlith"
    local exe="$dir/usr/bin/$bin"
    mkdir -p "$dir/usr/bin" "$doc"
    install -m755 "$binaries/$bin" "$exe"
    ln -s "usr/bin/$bin" "$dir/AppRun"
    install -m644 LICENSE "$stage/THIRD-PARTY-LICENCES.txt" "$runtime/APPIMAGE-RUNTIME-LICENSE" "$doc/"
    if [[ "$bin" == lumlith-app ]]; then
        # Resolve the GUI's OpenSSL without changing the environment of child processes.
        patchelf --print-needed "$exe" | grep -Fx 'libssl.so.3' >/dev/null || {
            echo 'Build the GUI against OpenSSL 3.' >&2
            exit 1
        }
        mkdir "$dir/usr/lib"
        install -m644 "$ssl_lib"/lib{ssl,crypto}.so.3 "$dir/usr/lib/"
        patchelf --set-rpath "\$ORIGIN/../lib" "$exe"
        patchelf --set-rpath "\$ORIGIN" "$dir/usr/lib/libssl.so.3"
        install -m644 "$ssl_notice" "$doc/OPENSSL-NOTICES"
        if [[ -f "$root/usr/share/common-licenses/Apache-2.0" ]]; then
            install -m644 "$root/usr/share/common-licenses/Apache-2.0" "$doc/"
        fi
    fi

    install -m644 "$stage/icon.png" "$dir/$bin.png"
    ln -s "$bin.png" "$dir/.DirIcon"
    cat > "$dir/$bin.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=$name
Exec=$bin
Icon=$bin
Terminal=$terminal
Categories=Graphics;3DGraphics;
DESKTOP
    desktop-file-validate "$dir/$bin.desktop"
    ARCH=x86_64 "${packager[@]}" --no-appstream --runtime-file "$runtime/runtime-x86_64" \
        --comp zstd --mksquashfs-opt=-processors --mksquashfs-opt=4 \
        "$dir" "$stage/files/$file"
    chmod 755 "$stage/files/$file"
}

package lumlith-app Lumlith Lumlith-x86_64.AppImage false
package lumlith 'Lumlith CLI' Lumlith-CLI-x86_64.AppImage true
(
    cd "$stage/files"
    sha256sum -- *.AppImage > SHA256SUMS
    stat -c '%n %s bytes' -- *.AppImage
)
mv -T -- "$stage/files" "$output"
