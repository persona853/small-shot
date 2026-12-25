#!/bin/sh
# Builds the program. Runs on every linux with SSE2, nothing else needed on the pc it runs on.
# Needs rust with the 32 bit parts:  sudo apt install cargo libstd-rust-dev:i386 gcc-multilib
set -e
cd "$(dirname "$0")"
T=i686-unknown-linux-gnu
RUSTFLAGS="-C target-cpu=pentium-m -C target-feature=+crt-static --remap-path-prefix=$HOME=. --remap-path-prefix=$PWD=." cargo build --release --target $T
cp target/$T/release/mehchat mehchat
ls -l mehchat
