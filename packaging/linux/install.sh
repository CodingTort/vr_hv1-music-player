#!/bin/sh
# Installs vr_hv1's Music Player for the current user (~/.local): the desktop
# app (lavanda), the terminal client (vrmusic-tui) and vrmusic, which runs the
# terminal client in tmux. System-wide: sudo PREFIX=/usr/local ./install.sh
# Remove:  ./install.sh --uninstall
set -e
cd "$(dirname "$0")"
PREFIX="${PREFIX:-$HOME/.local}"
FILES="bin/lavanda bin/vrmusic-tui bin/vrmusic share/applications/lavanda.desktop share/icons/hicolor/scalable/apps/tort-music-player.svg share/icons/hicolor/256x256/apps/tort-music-player.png"
if [ "$1" = "--uninstall" ]; then
    for f in $FILES; do rm -f "$PREFIX/$f"; done
    echo "Removed from $PREFIX"
    exit 0
fi
install -Dm755 lavanda "$PREFIX/bin/lavanda"
install -Dm755 vrmusic-tui "$PREFIX/bin/vrmusic-tui"
install -Dm755 vrmusic "$PREFIX/bin/vrmusic"
install -Dm644 assets/lavanda.desktop "$PREFIX/share/applications/lavanda.desktop"
install -Dm644 assets/tux.svg "$PREFIX/share/icons/hicolor/scalable/apps/tort-music-player.svg"
install -Dm644 assets/tux.png "$PREFIX/share/icons/hicolor/256x256/apps/tort-music-player.png"
echo "Installed to $PREFIX. Launch \"vr_hv1's Music Player\" from your app launcher, or run: lavanda (vrmusic in a terminal)"
