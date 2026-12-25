#!/bin/sh
# installs MehBrowse for you only, no sudo. run it again to update.
set -e
url=https://raw.githubusercontent.com/persona853/small-shot/browse/mehbrowse/mehbrowse-0.2.gz
sum=f4ff8084b5967efba73304c2413ef6b2217d02d5037296c43db9471fb4d6c346
bin="$HOME/.local/bin"
apps="$HOME/.local/share/applications"

case "$(uname -s) $(uname -m)" in
  "Linux i"?86) ;;
  "Linux x86_64") echo "note: this is a 64-bit system, MehBrowse is 32-bit and may need libc6-i386 and libgcc-s1:i386" ;;
  *) echo "sorry, MehBrowse only runs on Linux on Intel or AMD PCs"; exit 1 ;;
esac

mkdir -p "$bin" "$apps"
new="$bin/mehbrowse.new"
echo "downloading MehBrowse 0.2 (7 MB)..."
if command -v wget >/dev/null; then wget -qO "$new.gz" "$url"; else curl -fsSLo "$new.gz" "$url"; fi || {
  rm -f "$new.gz"; echo "the download failed, check the wifi and try again"; exit 1; }
if [ "$(sha256sum "$new.gz" | cut -d' ' -f1)" != "$sum" ]; then
  rm -f "$new.gz"; echo "the download came out broken, try again"; exit 1
fi
gzip -dc "$new.gz" > "$new" || { rm -f "$new" "$new.gz"; echo "couldn't unpack it, is the disk full?"; exit 1; }
rm -f "$new.gz"
chmod 755 "$new"
mv -f "$new" "$bin/mehbrowse"

entry="[Desktop Entry]
Type=Application
Name=MehBrowse
Comment=Web browser for old computers
Exec=\"$bin/mehbrowse\"
Icon=web-browser
Categories=Network;WebBrowser;"
echo "$entry" > "$apps/mehbrowse.desktop"
# the desktop folder has another name in other languages, like Scrivania
desk="$(xdg-user-dir DESKTOP 2>/dev/null || true)"
[ -n "$desk" ] || desk="$HOME/Desktop"
mkdir -p "$desk"
echo "$entry" > "$desk/mehbrowse.desktop"
chmod 755 "$desk/mehbrowse.desktop"

if pidof mehbrowse >/dev/null 2>&1; then echo "MehBrowse is still open: close it and open it again to get the new one"; fi
echo "done! open MehBrowse from the desktop or the menu, or type: ~/.local/bin/mehbrowse"
