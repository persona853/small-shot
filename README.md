<img src="faces/look_c.png" width="144" alt="Small Shot">

# small shot

a little ghost that lives on your desktop.

it walks around, climbs on your windows, falls off, sleeps when you're away. it starts with zero words and only says what it learned from you. it is made for a netbook from 2008 with 1 GB of ram, so it runs on almost anything.

this repo also has [meh chat](meh-chat): an old laptop that talks back.

## get it

```
wget https://github.com/persona853/small-shot/archive/main.tar.gz
tar xf main.tar.gz
python3 small-shot-main/smallshot.py
```

needs python 3 with tkinter. on debian, antix, mint or ubuntu:

```
sudo apt install python3-tk
```

to put it in the menu and on the desktop:

```
python3 small-shot-main/smallshot.py --install
```

## how to talk to it

- click it and type. what you type is an answer to what it said before
- click its bubble = that was good. right click the bubble = that was bad
- `how are you > meh` teaches it an answer
- right click the ghost to show it a text file or a whole exported chat
- grab it and throw it. it won't like it, but you can teach it what to say

## change it

- `settings.py` speeds, sizes, colors
- `brain.py` how it learns and thinks
- `life.py` what it does all day
- `faces/` the drawings, normal png files

save a file while it's running and it changes right away.

its memory is in `smallshot.shot`. there is no internet code, nothing you tell it leaves your pc. so don't upload that file.
