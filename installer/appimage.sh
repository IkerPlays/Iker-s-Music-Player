#!/usr/bin/env bash
# Uso: installer/appimage.sh salida.AppImage
set -euo pipefail
dir=$(mktemp -d)/IkersMusic.AppDir
mkdir -p "$dir/usr/bin"
cp target/release/ikers-music "$dir/usr/bin/"
cp assets/icon.png "$dir/ikers-music.png"
cat > "$dir/ikers-music.desktop" <<DESKTOP
[Desktop Entry]
Type=Application
Name=Iker's Music Player
Exec=ikers-music
Icon=ikers-music
Categories=AudioVideo;Audio;Player;
DESKTOP
ln -s usr/bin/ikers-music "$dir/AppRun"
tool=$(mktemp -d)/appimagetool
curl -fsSL -o "$tool" https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage
chmod +x "$tool"
ARCH=x86_64 "$tool" --appimage-extract-and-run "$dir" "$1"
