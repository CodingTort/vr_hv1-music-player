#!/bin/bash
# package.sh <folder with lavanda and vrmusic-tui> <output folder> [x86_64|aarch64]
# Makes the .tar.gz with install.sh, and, if their tools are there, the .deb,
# .rpm and Arch packages (nfpm) and the AppImage (appimagetool).
set -e
here=$(dirname "$(realpath "$0")")
root=$(realpath "$here/../..")
bin=$(realpath "$1")
arch=${3:-x86_64}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
mkdir -p "$2"
out=$(realpath "$2")
work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT

name=lavanda-$version-$arch-linux
mkdir -p "$work/$name/assets/fonts"
cp "$bin/lavanda" "$bin/vrmusic-tui" "$root/scripts/vrmusic" "$here/install.sh" "$root"/{README.md,CHANGELOG.md,LICENSE} "$work/$name/"
cp "$root"/assets/{lavanda.desktop,tux.svg,tux.png} "$work/$name/assets/"
cp "$root"/assets/fonts/*.txt "$work/$name/assets/fonts/"
tar -C "$work" --owner=0 --group=0 -czf "$out/$name.tar.gz" "$name"

if [ -x "$(command -v nfpm)" ]; then
    case $arch in x86_64) export ARCH=amd64 ;; aarch64) export ARCH=arm64 ;; esac
    export VERSION=$version FILES=$bin ROOT=$root
    for kind in deb rpm archlinux; do
        nfpm package --config "$here/nfpm.yaml" --packager $kind --target "$out/" > /dev/null
    done
fi

if [ -x "$(command -v appimagetool)" ]; then
    app=$work/AppDir
    mkdir -p "$app/usr/bin" "$app/usr/lib"
    cp "$bin/lavanda" "$bin/vrmusic-tui" "$app/usr/bin/"
    cp "$here/AppRun" "$app/AppRun"
    cp "$root/assets/lavanda.desktop" "$app/"
    cp "$root/assets/tux.png" "$app/tort-music-player.png"
    ln -s tort-music-player.png "$app/.DirIcon"
    cp "$root/LICENSE" "$root"/assets/fonts/*.txt "$app/usr/"
    [ -z "$FALLBACK_LIBS" ] || cp -L "$FALLBACK_LIBS"/* "$app/usr/lib/"
    ARCH=$arch appimagetool --no-appstream ${RUNTIME:+--runtime-file "$RUNTIME"} "$app" "$out/lavanda-$version-$arch.AppImage" > /dev/null
fi
ls -l "$out"
