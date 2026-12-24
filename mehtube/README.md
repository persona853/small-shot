# mehtube

youtube for a netbook from 2008. about 10 MB of ram while a 360p video plays.

one small program: no browser, no python, no mpv. it needs 32-bit linux, any cpu with SSE2, and `aplay` for sound.

## get it

```
wget -qO- https://github.com/persona853/small-shot/raw/mehtube/i | sh
```

no sudo. it also puts an icon on the desktop. run it again to update.

## keys

- `/` search, or paste a youtube link
- enter plays, `a` plays only the sound, `s` saves
- space pauses, left and right skip 10 seconds, `f` full screen, esc stops
- `c` subtitles on or off. the Subtitles button picks the language, and it remembers it

if it stutters, pick 240p at the top.

## good to know

- no login, no comments, no live streams
- it uses an unofficial way to reach youtube, so it can break. try More > Update
- a few videos need the backup (More > Get the backup), which uses python3 and yt-dlp

## remove it

```
rm ~/.local/bin/mehtube ~/.local/share/applications/mehtube.desktop "$(xdg-user-dir DESKTOP)/mehtube.desktop"
```

## made with

the code is in `source/`. inside is a cut-down [FFmpeg](https://ffmpeg.org) (LGPL 2.1 or later) and the DejaVu fonts, their licenses are in `licenses/`.
