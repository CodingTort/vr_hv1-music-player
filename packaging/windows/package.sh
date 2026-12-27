#!/bin/sh
# package.sh <folder with lavanda.exe and vrmusic-tui.exe> <output folder>
# Makes the zip that runs from anywhere, and the installer (needs makensis).
set -e
here=$(dirname "$(realpath "$0")")
root=$here/../..
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
name=lavanda-$version-x86_64-windows
mkdir -p "$2"
out=$(realpath "$2")
folder=$out/$name
rm -rf "${folder:?}"
mkdir "$folder"
cp "$1/lavanda.exe" "$folder/lavanda.exe"
cp "$1/vrmusic-tui.exe" "$folder/vrmusic.exe"
sed 's/$/\r/' "$here/README.txt" > "$folder/README.txt"
# (The fonts built into the player have licences of their own.)
for licence in "$root/LICENSE" "$root"/assets/fonts/*.txt; do
    cat "$licence"
    printf '\n\n'
done | sed 's/$/\r/' > "$folder/LICENSE.txt"
(cd "$out" && rm -f "$name.zip" && python3 -m zipfile -c "$name.zip" "$name")
cd "$here"
"${MAKENSIS:-makensis}" -V2 -INPUTCHARSET UTF8 -DVERSION="$version" -DFILES="$folder" -DOUT="$out/lavanda-$version-windows-setup.exe" installer.nsi
rm -rf "${folder:?}"
ls -l "$out/$name.zip" "$out/lavanda-$version-windows-setup.exe"
