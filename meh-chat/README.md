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

it lands on the desktop and in the menu. linux on any pc with SSE2, 32 or 64 bit.

your chat is saved in `chat.json`, only on your pc. he reads the last two answers again when he wakes up, more doesn't fit in his head. the New button clears it.

## what is true and what isn't

his battery, the time, his memory, sums and opening programs come from code, so they are right. everything else he makes up with great confidence. don't ask him anything important.

## change it

- `settings.py` colors, sizes, how crazy he is
- `facts.py` the true things. add your own
- `lines/` everything he was taught. add lines, then start the "School" workflow and he learns them
- `brain.c` the engine
- `school/` the training

## where the brain comes from

[SmolLM2-135M-Instruct](https://huggingface.co/HuggingFaceTB/SmolLM2-135M-Instruct) by Hugging Face (Apache 2.0), trained further on the lines in this folder.
