# mehcraft

minecraft java 26.4.1 on a netbook from 2008: 900 MHz, 32-bit, 1 GB of ram. goal: a photo of the title screen.

```
wget https://github.com/persona853/small-shot/raw/mehcraft/go
sh go
```

after the first time, start it with `sh mehcraft-game/start.sh`

needs java 25 and python 3:

```
sudo apt install openjdk-25-jre-headless
```

- there are no minecraft files in here. the script gets the game from mojang's own servers and runs it in demo mode
- on your pc it makes a copy of the game without mojang's signature, because checking it is very slow here. that's why the title screen says "modded"
- the menu loads first. blocks, items, mobs and sounds wait until you open a world. a small tool changes about 20 classes in your own copy for that, the source is in `build-scripts/mehfast`
- `sh mehcraft-game/start.sh normal` starts the game without those changes, like it always loads
- `mehpatch.jar` is one class from lwjgl, for a bug with callbacks on 32-bit java 25
- the libraries are open source. licenses and build scripts are inside the file

`test.tgz` is the first window test.

## Worlds

Play Demo World opens a ready-made world (made by the normal game in the cloud, a normal save folder), so Meh doesn't have to build the land itself. An older demo world is moved to `mehcraft-game/game/run/old-worlds`, never deleted. Models, block numbers and strongholds are worked out when they are needed. Characters outside the game's own fonts (Chinese, for example) show as boxes.

## Frame rate

In a world the picture is drawn at half size and stretched (`PIXELS=1 sh start.sh` turns that off, `PIXELS=3` is even coarser). Mobs more than 16 blocks away stand still, there are no ambient particles, and the world waits for the picture instead of the other way round, so it can run slower than normal. The terminal shows the frame rate.

## The fast Java

`java.txz` is OpenJDK 24.0.2 built for 32-bit processors with SSE2, with its compilers (Java 25 only has an interpreter there), plus small changes so it can run Java 25 programs. Licence: GPLv2 with Classpath Exception. The source commit, all changes and the build commands are in `mehcraft-game/build-scripts/java`. `OLDJAVA=1 sh start.sh` uses the system Java instead.

## The block renderer

`natives/libmehland.so` (source: `build-scripts/land/land.c`) draws nearly everything in a world (land, water, mobs, hand, sky, text, menus) and shows the finished picture, without the general OpenGL library. It is written for SSE2 processors without a usable graphics chip. Anything it doesn't recognise is still drawn by Mesa. `OLDDRAW=1 sh start.sh` turns it off. The terminal shows where the time goes about once a minute.
