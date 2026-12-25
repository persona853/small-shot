#!/bin/sh
# installs MehTube for you only, no sudo. run it again to update.
set -e
url=https://raw.githubusercontent.com/persona853/small-shot/mehtube/mehtube/mehtube
sum=9fb6e246c2b2590d2955315ca64954c1da701c383d3d1da4b60f861eb19d1962
bin="$HOME/.local/bin"
apps="$HOME/.local/share/applications"

case "$(uname -s) $(uname -m)" in
  "Linux i"?86) ;;
  "Linux x86_64") echo "note: this is a 64-bit system, MehTube is 32-bit and may need libc6-i386 and libgcc-s1:i386" ;;
  *) echo "sorry, MehTube only runs on Linux on Intel or AMD PCs"; exit 1 ;;
esac

mkdir -p "$bin" "$apps"
new="$bin/mehtube.new"
echo "downloading MehTube (3 MB)..."
if command -v wget >/dev/null; then wget -qO "$new" "$url"; else curl -fsSLo "$new" "$url"; fi || {
  rm -f "$new"; echo "the download failed, check the wifi and try again"; exit 1; }
if [ "$(sha256sum "$new" | cut -d' ' -f1)" != "$sum" ]; then
  rm -f "$new"; echo "the download came out broken, try again"; exit 1
fi
chmod 755 "$new"
mv -f "$new" "$bin/mehtube"

entry="[Desktop Entry]
Type=Application
Name=MehTube
Comment=YouTube for old computers
Exec=\"$bin/mehtube\"
Icon=multimedia-video-player
Categories=AudioVideo;Video;Player;"
echo "$entry" > "$apps/mehtube.desktop"
# the desktop folder has another name in other languages, like Scrivania
desk="$(xdg-user-dir DESKTOP 2>/dev/null || true)"
[ -n "$desk" ] || desk="$HOME/Desktop"
mkdir -p "$desk"
echo "$entry" > "$desk/mehtube.desktop"
chmod 755 "$desk/mehtube.desktop"

command -v aplay >/dev/null || echo "for sound you also need: sudo apt install alsa-utils"
echo "done! open MehTube from the desktop or the menu, or type: ~/.local/bin/mehtube"
