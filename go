#!/bin/sh
# gets mehcraft, unpacks it and starts it
cd "$HOME" || exit 1
wget -O mehcraft.tgz https://github.com/persona853/small-shot/raw/mehcraft/mehcraft.tgz || { echo "download failed, try again"; exit 1; }
echo "bf60fb13f5a213e7" > /tmp/want; sha256sum mehcraft.tgz | cut -c1-16 > /tmp/got
cmp -s /tmp/want /tmp/got || { echo "the file is damaged, try again"; exit 1; }
tar xzf mehcraft.tgz 2>/dev/null || { echo "could not unpack"; exit 1; }
sync
exec sh mehcraft-game/start.sh
