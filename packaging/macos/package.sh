#!/bin/bash
# package.sh <folder with lavanda and vrmusic-tui> <output folder>
# Makes "vr_hv1's Music Player.app" and a .dmg with it. Runs on a Mac.
set -e
here=$(cd "$(dirname "$0")" && pwd)
root=$here/../..
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
work=$(mktemp -d)
trap 'rm -rf "${work:?}"' EXIT
app="$work/disk/vr_hv1's Music Player.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources" "$2" "$work/icon.iconset"
cp "$1/lavanda" "$1/vrmusic-tui" "$app/Contents/MacOS/"
cp "$root/LICENSE" "$root"/assets/fonts/*.txt "$app/Contents/Resources/"
sed "s/@VERSION@/$version/" "$here/Info.plist" > "$app/Contents/Info.plist"
for size in 16 32 128 256; do
    sips -z $size $size "$root/assets/tux.png" --out "$work/icon.iconset/icon_${size}x$size.png" > /dev/null
done
iconutil -c icns "$work/icon.iconset" -o "$app/Contents/Resources/icon.icns"
# Not Apple's signature (that costs money every year), but without any, Macs
# with an Apple chip don't start programs at all.
codesign --force --deep --sign - "$app"
ln -s /Applications "$work/disk/Applications"
hdiutil create -quiet -ov -volname "Music Player" -srcfolder "$work/disk" -format UDZO "$2/lavanda-$version-macos.dmg"
ls -l "$2"
