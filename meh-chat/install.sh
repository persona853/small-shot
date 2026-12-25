#!/bin/sh
# Meh Chat: downloads everything, puts it on the desktop and in the menu.
# Run it again any time to update. Your settings.txt stays as it is.
set -e
R="${MEH_FROM:-https://github.com/persona853/small-shot}"
D="$HOME/mehchat"
mkdir -p "$D"; cd "$D"
echo "1 of 3  the program"
wget -q -O .new.tar.gz "$R/archive/main.tar.gz"
rm -rf .new; mkdir .new; tar xzf .new.tar.gz -C .new --strip-components=2 small-shot-main/meh-chat; rm .new.tar.gz
rm -f mehchat; mv .new/mehchat mehchat; chmod +x mehchat
cp .new/icon.png .
[ -f settings.txt ] || cp .new/settings.txt .
rm -rf .new
echo "2 of 3  the brain (about 143 MB)"
wget -q -O .want "$R/releases/download/brain/model.sha256"
if [ -f model.meh ] && [ "$(sha256sum model.meh | cut -d' ' -f1)" = "$(cat .want)" ]; then
  echo "        already here"
else
  wget -c --progress=dot:giga -O .model "$R/releases/download/brain/model.meh"
  if [ "$(sha256sum .model | cut -d' ' -f1)" != "$(cat .want)" ]; then
    rm -f .model; echo "The download broke. Please start me again."; exit 1
  fi
  mv .model model.meh
fi
rm -f .want
echo "3 of 3  the desktop"
./mehchat --install
echo
./mehchat --speed
