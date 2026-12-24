"""The speech bubble."""
import math
import sys
import time

import settings

KEY = '#ff00fe'         # on Windows this colour is see-through


def clear_colour():
    return KEY if sys.platform.startswith('win') else settings.PAPER


class Bubble:
    """The speech bubble."""

    def __init__(self, body):
        import tkinter as tk
        self.b, self.tk = body, tk
        self.t = body.window()
        self.c = tk.Canvas(self.t, highlightthickness=0, bd=0, bg=KEY if body.clear == KEY else settings.INK)
        self.c.pack()
        self.c.bind('<Button-1>', lambda e: body.judged(True))
        self.c.bind('<Button-3>', lambda e: body.judged(False))
        self.is_note = False
        self.until, self.size = 0, (0, 0)

    def show(self, text, secs=None, note=False):
        c, self.is_note = self.c, note
        c.delete('all')
        i = c.create_text(0, 0, text=text, font=self.b.font, width=270, anchor='nw')
        x0, y0, x1, y1 = c.bbox(i)
        w, h, r = x1 - x0 + 26, y1 - y0 + 18, 3 if note else 13
        w = max(w, 46)
        pts = []
        for cx, cy, a in ((w - r - 2, r + 1, -90), (w - r - 2, h - r - 2, 0)):
            pts += [(cx + r * math.cos(math.radians(a + k * 15)), cy + r * math.sin(math.radians(a + k * 15))) for k in range(7)]
        self.above = self.b.y - self.b.tall - h - 14 > self.b.area[1]
        self.tail = tail = max(20, min(w - 22, int(w * .3)))
        if self.above:
            pts += [(tail + 12, h - 2), (tail, h + 11), (tail, h - 2)]
        for cx, cy, a in ((r + 1, h - r - 2, 90), (r + 1, r + 1, 180)):
            pts += [(cx + r * math.cos(math.radians(a + k * 15)), cy + r * math.sin(math.radians(a + k * 15))) for k in range(7)]
        c.create_polygon([v for p in pts for v in p], fill='#ffe9a8' if note else settings.PAPER, outline=settings.INK, width=2)
        c.coords(i, w / 2, h / 2)
        c.itemconfig(i, anchor='center', fill=settings.INK, justify='center')
        c.tag_raise(i)
        self.size = (w, h + 13)
        c.config(width=w, height=h + 13)
        rects = []
        for y in range(h + 13):
            xs = []
            for (ax, ay), (bx, by) in zip(pts, pts[1:] + pts[:1]):
                if (ay <= y + .5) != (by <= y + .5):
                    xs.append(ax + (y + .5 - ay) * (bx - ax) / (by - ay))
            xs.sort()
            rects += [(max(0, int(a) - 1), max(0, y - 1), int(b) - int(a) + 3, 3) for a, b in zip(xs[::2], xs[1::2])]
        self.until = time.time() + (secs or min(12, settings.BUBBLE_TIME + len(text) * .075))
        self.t.geometry('+%d+%d' % (-2000, -2000))      # cut it out where you can't see it, then bring it over
        self.t.deiconify()
        self.t.update()
        self.b.screen.shape(self.t, rects)
        self.place()
        self.t.lift()
        self.up = True
    up = False

    def place(self):
        w, h = self.size
        l, t, r, b = self.b.area
        if self.above:
            x, y = self.b.x + 12 - self.tail, self.b.y - self.b.tall - h
        else:                                       # no room above, so next to it
            x = self.b.x + self.b.half + 12 if self.b.x + self.b.half + 12 + w < r else self.b.x - self.b.half - 12 - w
            y = self.b.y - self.b.tall + 6
        self.t.geometry('+%d+%d' % (max(l + 2, min(r - w - 2, x)), max(t + 2, y)))

    def hide(self):
        if self.up:
            self.t.withdraw()
        self.up = False
