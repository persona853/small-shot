#!/bin/sh
# Meh Chat: downloads everything, puts it on the desktop and in the menu.
# Run it again any time to update. Your settings.txt stays as it is.
#   sh install.sh --no-draw     without the drawing part (saves 432 MB)
set -e
R="${MEH_FROM:-https://github.com/persona853/small-shot}"
D="$HOME/mehchat"
mkdir -p "$D"; cd "$D"
echo "1 of 4  the program"
wget -q -O .new.tar.gz "$R/archive/main.tar.gz"
rm -rf .new; mkdir .new; tar xzf .new.tar.gz -C .new --strip-components=2 small-shot-main/meh-chat; rm .new.tar.gz
rm -f mehchat; mv .new/mehchat mehchat; chmod +x mehchat
cp .new/icon.png .
[ -f settings.txt ] || cp .new/settings.txt .
rm -rf .new

# get <release> <name> <file>: only if it is not here yet. A broken download goes on where it stopped
get() {
  wget -q -O .want "$R/releases/download/$1/$2.sha256"
  if [ -f "$3" ] && [ "$(sha256sum "$3" | cut -d' ' -f1)" = "$(cat .want)" ]; then
    echo "        already here"
  else
    wget -c --progress=dot:giga -O ".$2" "$R/releases/download/$1/$3"
    if [ "$(sha256sum ".$2" | cut -d' ' -f1)" != "$(cat .want)" ]; then
      rm -f ".$2" .want; echo "The download broke. Please start me again."; exit 1
    fi
    mv ".$2" "$3"
  fi
  rm -f .want
}
echo "2 of 4  the brain (143 MB)"
get brain model model.meh
if [ "$1" = "--no-draw" ]; then
  echo "3 of 4  no drawing"
else
  echo "3 of 4  the paint, so he can draw (432 MB)"
  get art art art.meh
fi
echo "4 of 4  the desktop"
./mehchat --install
echo
./mehchat --speed
