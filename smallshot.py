#!/usr/bin/env python3
"""
SMALL SHOT, a little ghost for your desktop. Start this file.

    python3 smallshot.py              start it
    python3 smallshot.py --chat       only talk to it, in the terminal
    python3 smallshot.py --install    put it in the menu and on the desktop (Linux)

It starts with zero words. There are no ready made answers, it only says what it learned:
    - talk to it. What you type is an answer to what it said before.
    - click its speech bubble = that was good. Right click the bubble = that was bad.
    - type   how are you > meh   and it knows that answer.
    - show it a text file, or a whole exported chat (right click the ghost).
    - throw it, or close the window it sits on, and type something within a minute.
      Next time that happens it knows what to say.

YOUR FILES, change anything you want:
    settings.py    speeds, sizes, colours, how it talks
    brain.py       how it learns and thinks
    life.py        what it does, and the right click menu
    faces/         the drawings, normal PNG files. Open them in any paint program.

Save one of these while Small Shot is running and it changes right away. If you
make a mistake it shows you the file and the line, and keeps using the old version.

engine/ is the boring part: falling, finding your windows, drawing.
smallshot.shot is its memory. Copy that file and you have copied it.
There is no internet code anywhere in here.
"""
from engine.start import main

if __name__ == '__main__':
    main()
