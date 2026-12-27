#!/bin/sh
# gets the newest mehcraft, unpacks it and starts it. your downloaded minecraft files stay
cd "$HOME" || exit 1
R=https://github.com/persona853/small-shot/raw/mehcraft
wget -O mehcraft.tgz $R/mehcraft.tgz && wget -q -O mehcraft.sum $R/sum || { echo "download failed, try again"; exit 1; }
[ "$(sha256sum mehcraft.tgz | cut -c1-16)" = "$(cat mehcraft.sum)" ] || { echo "the file is damaged, try again"; exit 1; }
tar xzf mehcraft.tgz 2>/dev/null || { echo "could not unpack"; exit 1; }
sync
exec sh mehcraft-game/start.sh
