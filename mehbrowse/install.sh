#!/bin/sh
# installs MehBrowse for you only, no sudo. run it again to update.
set -e
url=https://raw.githubusercontent.com/persona853/small-shot/browse/mehbrowse/mehbrowse
sum=74762ab0f57ede38d3989808c3346a63492c0a2c90b3eb9e63335b20a5601df8
bin="$HOME/.local/bin"
apps="$HOME/.local/share/applications"

case "$(uname -s) $(uname -m)" in
  "Linux i"?86) ;;
  "Linux x86_64") echo "note: this is a 64-bit system, MehBrowse is 32-bit and may need libc6-i386 and libgcc-s1:i386" ;;
  *) echo "sorry, MehBrowse only runs on Linux on Intel or AMD PCs"; exit 1 ;;
esac

mkdir -p "$bin" "$apps"
new="$bin/mehbrowse.new"
echo "downloading MehBrowse (17 MB)..."
if command -v wget >/dev/null; then wget -qO "$new" "$url"; else curl -fsSLo "$new" "$url"; fi || {
  rm -f "$new"; echo "the download failed, check the wifi and try again"; exit 1; }
if [ "$(sha256sum "$new" | cut -d' ' -f1)" != "$sum" ]; then
  rm -f "$new"; echo "the download came out broken, try again"; exit 1
fi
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

echo "done! open MehBrowse from the desktop or the menu, or type: ~/.local/bin/mehbrowse"
