<img src="icon.png" width="96" alt="meh">

# meh chat

a very old laptop with a very small brain and a very big ego.

it is a chat with a tiny language model (135 million numbers) that runs completely inside a netbook from 2008: one core, 900 MHz, 32 bit, 1 GB of ram. no internet, no account, nobody listening.

> **you:** are you slow?
> **meh:** I Am Not Slow. I Am Building Suspense.

## get it

```
wget github.com/persona853/small-shot/raw/main/meh-chat/install.sh
sh install.sh
```

it lands on the desktop and in the menu. one file, written in rust, needs nothing else. any linux with an X server (or XWayland) and a processor with SSE2, 32 or 64 bit.

your chat is saved in `chat.json`, only on your pc. he reads the last two answers again when he wakes up, more doesn't fit in his head. the New button clears it.

right click on a bubble copies it. arrow up brings back what you wrote before. Esc closes him.

## how it is fast on a pc that is not

- he reads your message while you are still typing. when you press Enter he usually knows it already
- he tries four ways to do the math when he wakes up and keeps the fastest one for your processor. one of them is MMX, from 1997
- his numbers are 8 bit, so the whole brain is 143 MB
- he only thinks about words he would really say
- the window talks to the screen directly and only sends the rows that changed

`./mehchat --speed` shows how fast he is on your pc.

## what is true and what isn't

his battery, the time, his memory, sums and opening programs come from code, so they are right. everything else he makes up with great confidence. don't ask him anything important.

## change it

- `settings.txt` colors, sizes, how crazy he is. no building needed
- `lines/` everything he was taught. add lines, then start the "School" workflow and he learns them
- `src/facts.rs` the true things. add your own
- `src/math.rs` and `src/brain.rs` the engine
- `src/window.rs` the window
- `build.sh` builds it after you changed something in `src/`
- `school/` the training
- `python/` the first version, python and C

## where things come from

his brain is [SmolLM2-135M-Instruct](https://huggingface.co/HuggingFaceTB/SmolLM2-135M-Instruct) by Hugging Face (Apache 2.0), trained further on the lines in this folder. the letters are DejaVu Sans ([license](assets/font-license.txt)), inside the program as a smaller copy.
