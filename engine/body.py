"""
The body: falling, jumping, being thrown, and playing the functions from life.py.

self.mode is one of
    free     life.py decides what it does
    held     you are holding it
    fall     nothing under its feet
    jump     on its way to somewhere
    land     just came down
    read     reading something you gave it
    sleep
beat() runs a few times a second and does a little bit each time.
"""
import inspect
import math
import random
import sys
import time
import traceback

import settings
from . import rules
from .bubble import Bubble, clear_colour
from .files import read_file
from .ghost import Ghost
from .pictures import FEET, Pictures
from .screen import Screen

EYES = ('r', 'dr', 'd', 'dl', 'l', 'ul', 'u', 'ur')


class Body:
    def __init__(self, brain):
        import tkinter as tk
        import tkinter.font as tkfont
        self.tk, self.brain, self.ghost = tk, brain, Ghost(brain, self)
        self.r = tk.Tk(className='smallshot')
        self.r.withdraw()
        self.r.title('Small Shot')
        self.clear = clear_colour()
        self.font = tkfont.nametofont('TkDefaultFont').copy()
        self.font.configure(size=settings.FONT_SIZE, weight='bold')
        self.screen, self.pics, self.files = Screen(), Pictures(tk), rules.Watcher()
        self.t = self.window()
        self.label = tk.Label(self.t, bd=0, highlightthickness=0, bg=self.clear)
        self.label.pack()
        self.area = self.screen.area(self.r)
        self.measure()
        self.bubble = Bubble(self)
        self._box()
        l, t, r, b = self.area
        self.x, self.y, self.vx, self.vy = float(l + 60), float(b), 0., 0.
        self.left, self.on, self.on_at, self.wins = False, None, (0, 0), []     # on = the window under its feet, None = the floor
        self.mode, self.anim, self.jump_to = 'free', 'look', None
        self.script, self.step, self.asked, self.rest = None, None, False, 0
        self.shown, self.pos = None, ''
        self.t0 = self.last = self.moved = time.time()
        self.last_look = self.last_save = self.last_files = self.slept = 0
        self.talk_until = self.happy_until = self.quiet_until = 0
        self.blink = time.time() + 2
        self.next_talk = time.time() + random.uniform(*settings.TALKS_EVERY)
        self.book, self.grab, self.pointer = None, None, (0, 0)
        self.hidden = self.thrown = self.hard = False
        for w, f in (('<ButtonPress-1>', self.press), ('<B1-Motion>', self.drag), ('<ButtonRelease-1>', self.release), ('<Button-3>', self.right)):
            self.label.bind(w, f)
        self.r.protocol('WM_DELETE_WINDOW', self.close)
        self.r.report_callback_exception = lambda kind, e, tb: self.oops(e)
        self.t.geometry('+-2000+-2000')
        self.t.deiconify()
        self.t.update()
        self.step = self.step_walk(l + 220)
        self.draw()
        self.r.after(60, self.tick)
        self.r.after(2600, lambda: self.happens('start'))

    def window(self):
        """A window without a frame that stays on top."""
        t = self.tk.Toplevel(self.r)
        t.withdraw()
        t.overrideredirect(True)
        try:
            t.attributes('-topmost', True)
            if sys.platform.startswith('win'):
                t.attributes('-transparentcolor', self.clear)
        except self.tk.TclError:
            pass
        t.config(bg=self.clear)
        return t

    def measure(self):
        """How tall and wide it is, from the drawing look_c.png."""
        try:
            _, rects, w, h = self.pics.get('look_c', False)
            self.tall = h - FEET * settings.SIZE - min(r[1] for r in rects)
            self.half = max(20, (max(r[0] + r[2] for r in rects) - min(r[0] for r in rects)) // 2)
        except Exception as e:
            print('faces/look_c.png:', e)
            self.tall, self.half = 118, 46

    # ---- your functions, with a safety net
    def oops(self, e):
        traceback.print_exception(type(e), e, e.__traceback__)
        self.note(rules.where(e), 14)

    def happens(self, what):
        try:
            self.ghost._happens(what)
        except Exception as e:
            self.oops(e)

    def start(self, f, asked=True):
        """Starts a function from life.py. With yield in it, it goes on step by step."""
        self.stop()
        try:
            s = f(self.ghost)
            if inspect.isgenerator(s):
                self.script, self.asked = s, asked
        except Exception as e:
            self.oops(e)

    def stop(self):
        if self.script:
            self.script.close()
        self.script = self.step = None
        self.asked = False
        if self.mode == 'free':
            self.anim = 'look'

    def play_script(self, now):
        for _ in range(6):
            if self.step is not None:
                if not self.step(now):
                    return
                self.step = None
            if not self.script:
                return
            try:
                s = next(self.script)
            except StopIteration:
                self.script, self.asked, self.rest = None, False, now + random.uniform(.5, 3)
                return
            except Exception as e:
                self.script, self.asked, self.rest = None, False, now + 5
                self.oops(e)
                return
            self.step = s if callable(s) else (lambda end: lambda now: now > end)(now + (s or 0))

    # ---- the steps you can yield. Each one starts something and returns a function that says if it is done.
    def step_walk(self, x):
        lo, hi = self.room()
        goal = max(lo, min(hi, x))
        self.left, self.anim = goal < self.x, 'walk'

        def done(now):
            if self.mode != 'free':
                return True
            step = settings.WALK_SPEED * self.dt
            if abs(goal - self.x) > step:
                self.x += -step if self.left else step
                return False
            self.x, self.anim = float(goal), 'look'
            return True
        return done

    def step_play(self, name, seconds):
        self.anim, end = name, time.time() + seconds

        def done(now):
            if now < end and self.mode == 'free':
                return False
            self.anim = 'look'
            return True
        return done

    def step_hop(self):
        return self._crouch(lambda: self.jump(self.x, self.y, self.on))

    def step_jump(self, window):
        w, x, y = window
        return self._crouch(lambda: self.jump(x, y, w))

    def step_down(self):
        l, t, r, b = self.area
        x = self.x + random.choice((-1, 1)) * random.uniform(60, 200)
        return self._crouch(lambda: self.jump(max(l + self.half, min(r - self.half, x)), b, None))

    def _crouch(self, leave):
        self.anim, end, gone = 'crouch', time.time() + .28, []

        def done(now):
            if not gone:
                if now > end:
                    gone.append(1)
                    self.anim = 'look'
                    leave()
                return False
            return self.mode == 'free'
        return done

    def step_sleep(self):
        if self.box_open:
            self.close_box()
        self.bubble.hide()
        self.mode, self.slept, self.told = 'sleep', time.time(), self.asked
        if self.brain.changed:
            self.brain.save()
        return lambda now: self.mode != 'sleep'

    def wake(self):
        if self.mode == 'sleep':
            self.mode, self.anim = 'free', 'look'
            self.stop()
            self.rest = time.time() + 6
            self.next_talk = max(self.next_talk, time.time() + 240)
            if self.quiet_until < time.time():
                self.r.after(900, lambda: self.happens('woke up'))

    # ---- where it can stand
    def ledges(self):
        """All the window tops it could stand on right now: (window, from x, to x, y)."""
        l, t, r, b = self.area
        out = []
        for i, (w, x, y, ww, hh, full) in enumerate(self.wins):
            if full or y < t + self.tall - 14 or y > b - 40:
                continue
            free = [(max(x, l) + 26, min(x + ww, r) - 26)]
            for (_, ox, oy, ow, oh, _) in self.wins[:i]:            # hidden behind another window?
                if oy < y < oy + oh:
                    free = [p for a, c in free for p in ((a, min(c, ox - 26)), (max(a, ox + ow + 26), c)) if p[1] - p[0] > 0]
            out += [(w, a, c, y) for a, c in free if c - a > 50]
        return out

    def room(self):
        """How far it can walk where it stands."""
        l, t, r, b = self.area
        for w, a, c, y in self.ledges():
            if w == self.on and a - 9 <= self.x <= c + 9:
                return a, c
        return l + self.half, r - self.half

    def near(self):
        self.wins, out = self.screen.windows(), []
        for w, a, c, y in self.ledges():
            x = max(a, min(c, self.x + random.uniform(-160, 160)))
            if w != self.on and abs(x - self.x) < 420 and abs(y - self.y) < 520:
                out.append((w, x, y))
        return out

    # ---- in the air
    def jump(self, x, y, w):
        """Works out how to jump so that it lands exactly there."""
        g = settings.GRAVITY
        top = min(self.y, y) - random.uniform(36, 60)
        self.vy = -math.sqrt(2 * g * (self.y - top))
        T = -self.vy / g + math.sqrt(2 * (y - top) / g)
        self.vx, self.jump_to = (x - self.x) / T, (w, time.time() + T, x)
        if abs(self.vx) > 5:
            self.left = self.vx < 0
        self.mode, self.on, self.thrown = 'jump', None, False

    def fly(self, now):
        l, t, r, b = self.area
        old = self.y
        self.vy = min(2200, self.vy + settings.GRAVITY * self.dt)
        self.x += self.vx * self.dt
        self.y += self.vy * self.dt
        if self.x < l + self.half or self.x > r - self.half:
            self.x = max(l + self.half, min(r - self.half, self.x))
            self.vx *= -settings.BOUNCE
        if self.mode == 'jump' and now >= self.jump_to[1]:
            w, _, x = self.jump_to
            self.x = float(x)
            if w is None:
                return self.land(None, b)
            for led in self.ledges():
                if led[0] == w and led[1] - 9 <= x <= led[2] + 9:
                    return self.land(w, led[3])
            self.mode = 'fall'
        if self.vy > 0 and self.mode == 'fall':
            for w, a, c, y in sorted(self.ledges(), key=lambda q: q[3]):
                if old - 2 <= y <= self.y and a - 16 <= self.x <= c + 16:
                    return self.land(w, y)
        if self.y >= b:
            self.land(None, b)

    def land(self, on, y):
        self.hard, self.y, self.on, self.vx, self.vy, self.jump_to = self.vy > 700, float(y), on, 0., 0., None
        for w, x, wy, ww, hh, f in self.wins:
            if w == on:
                self.on_at = (x, wy)
        self.mode, self.t0 = 'land', time.time()
        if self.thrown:
            self.r.after(500, lambda: self.happens('thrown'))
        self.thrown = False

    def stick(self):
        """Keeps its feet on whatever it stands on, also when you move the window."""
        if self.on is None:
            self.y = float(self.area[3])
            return
        for w, x, y, ww, hh, f in self.wins:
            if w == self.on:
                self.x, self.y, self.on_at = self.x + x - self.on_at[0], float(y), (x, y)
                if any(a[0] == w and a[1] - 22 <= self.x <= a[2] + 22 for a in self.ledges()):
                    return
                break
        else:
            self.r.after(1300, lambda: self.happens('window closed'))
        self.stop()
        self.on, self.vx, self.vy, self.thrown = None, 0., 0., False
        self.mode = 'fall' if self.mode != 'read' else 'read'

    # ---- your hands
    def press(self, e):
        self.grab = [e.x_root, e.y_root, False, [(time.time(), e.x_root, e.y_root)]]

    def drag(self, e):
        g = self.grab
        if not g:
            return
        if not g[2] and abs(e.x_root - g[0]) + abs(e.y_root - g[1]) > 6:
            g[2] = True
            self.stop()
            if self.mode != 'read':
                self.mode = 'held'
            self.on = None
            self.bubble.hide()
            self.close_box()
            self.happens('picked up')
        if g[2]:
            g[3] = [p for p in g[3] if time.time() - p[0] < .12] + [(time.time(), e.x_root, e.y_root)]
            self.x, self.y = float(e.x_root), float(e.y_root + self.tall - 18)
            self.draw()

    def release(self, e):
        g, self.grab = self.grab, None
        if not g:
            return
        if not g[2]:
            self.close_box() if self.box_open else self.open_box()
            return
        a, b, top = g[3][0], (time.time(), e.x_root, e.y_root), settings.THROW_LIMIT
        dt = max(.03, b[0] - a[0])
        self.vx, self.vy = [max(-top, min(top, (b[i] - a[i]) / dt)) for i in (1, 2)]
        self.thrown = abs(self.vx) + abs(self.vy) > 700
        if self.mode == 'held':
            self.mode = 'fall'

    def right(self, e):
        m = self.tk.Menu(self.r, tearoff=0)
        for label, line, f in rules.MENU:
            m.add_command(label=label(self.ghost) if callable(label) else label, command=lambda f=f: self.start(f))
            if line:
                m.add_separator()
        try:
            m.tk_popup(e.x_root, e.y_root)
        finally:
            m.grab_release()

    # ---- talking
    def speak(self, text):
        if text and not self.hidden:
            self.bubble.show(text)
            self.talk_until, self.happy_until = time.time() + min(2.2, .3 + len(text) * .045), 0

    def note(self, text, secs=5):
        """A message from the program, not something the ghost says. It looks different on purpose."""
        print(text)
        if not self.hidden:
            self.bubble.show(text, secs, note=True)

    def judged(self, good):
        """You clicked or right clicked the speech bubble."""
        if not self.bubble.is_note:
            self.brain.good() if good else self.brain.not_good()
            self.happens('good' if good else 'bad')
        self.bubble.hide()

    def _box(self):
        """The little text box."""
        self.box = self.window()
        self.box.config(bg=settings.INK)
        self.entry = self.tk.Text(self.box, height=1, width=32, font=self.font, fg=settings.INK, bg=settings.PAPER, bd=0, padx=9, pady=7,
                                  insertbackground=settings.INK, wrap='word', highlightthickness=0, undo=True)
        self.entry.pack(padx=2, pady=2)
        for k in ('<Return>', '<KP_Enter>'):
            self.entry.bind(k, self.send)
        self.entry.bind('<Escape>', lambda e: self.close_box())
        self.entry.bind('<KeyRelease>', self.grow)
        self.entry.bind('<<Paste>>', lambda e: self.r.after(30, self.grow))
        self.box_open, self.typed = False, 0

    def grow(self, e=None):
        n = min(5, max(1, len(self.entry.get('1.0', 'end-1c')) // 30 + 1))
        if n != int(self.entry['height']):
            self.entry.config(height=n)
        self.typed = time.time()

    def open_box(self):
        self.wake()
        self.stop()
        self.box_open, self.typed = True, time.time()
        self.place_box()
        self.box.deiconify()
        self.box.lift()
        self.box.update_idletasks()
        self.entry.focus_force()
        self.screen.focus(self.box)

    def place_box(self):
        l, t, r, b = self.area
        w, h, gap = self.box.winfo_reqwidth(), self.box.winfo_reqheight(), self.half + 16
        x = self.x + gap if self.x + gap + w < r else self.x - gap - w
        self.box.geometry('+%d+%d' % (max(l + 2, min(r - w - 2, x)), max(t + 2, min(b - h - 4, self.y - h - 16))))

    def close_box(self):
        self.box.withdraw()
        self.box_open, self.rest = False, time.time() + 3

    def send(self, e=None):
        if e is not None and e.state & 1:               # shift + enter = new line
            return None
        text = self.entry.get('1.0', 'end').strip()
        self.entry.delete('1.0', 'end')
        self.entry.config(height=1)
        if not text:
            self.close_box()
        elif len(text) > 400 or text.count('\n') > 3:
            self.read(text)
        else:
            try:
                self.bubble.hide()
                self.speak(self.brain.answer(text))
            except Exception as err:
                self.oops(err)
        return 'break'

    # ---- reading
    def read(self, text):
        """Bit by bit, so that a whole book doesn't freeze the computer."""
        if not text.strip():
            return self.note('there is no text in there')
        self.close_box()
        self.stop()
        self.bubble.hide()
        self.book, self.mode = [self.brain.show(text), len(self.brain.lines), time.time()], 'read'

    def read_on(self, now):
        page, before, t0 = self.book
        end = time.perf_counter() + .06
        while page and time.perf_counter() < end:
            try:
                next(page)
            except StopIteration:
                page = self.book[0] = None
        if not page and now - t0 > 1.5:
            self.book, self.mode, self.rest = None, 'free', now + 12
            self.note('learned %d new lines' % (len(self.brain.lines) - before))

    def choose_file(self):
        from tkinter import filedialog
        p = filedialog.askopenfilename(parent=self.r, title='Show it a file', filetypes=[
            ('Text', '*.txt *.md *.rtf *.docx *.odt *.csv *.log *.py *.html'), ('Everything', '*')])
        if p:
            self.read(read_file(p) or '')

    def clipboard(self):
        try:
            return self.r.clipboard_get()
        except self.tk.TclError:
            return ''

    def copy(self):
        from tkinter import filedialog
        p = filedialog.asksaveasfilename(parent=self.r, title='Save a copy of its memory', defaultextension='.shot',
                                         initialfile=time.strftime('smallshot-%Y-%m-%d.shot'))
        if p:
            import shutil
            self.brain.save()
            shutil.copy(self.brain.path, p)
            self.note('saved')

    def memories(self):
        from .memories import open_memories
        open_memories(self)

    # ---- the heartbeat
    def tick(self):
        now = time.time()
        self.dt, self.last = min(.12, now - self.last), now
        try:
            wait = self.beat(now)
        except self.tk.TclError as e:
            if 'application has been destroyed' in str(e):
                return
            self.oops(e)
            wait = 1000
        except Exception as e:                          # a bug. show it and keep going
            self.oops(e)
            wait = 1000
        self.r.after(wait, self.tick)

    def beat(self, now):
        p = self.r.winfo_pointerxy()
        if p != self.pointer:
            self.pointer, self.moved = p, now
        away = self.screen.idle()
        away = now - self.moved if away is None else away
        still = self.on is None and self.mode in ('free', 'land') and self.anim == 'look'
        if now - self.last_look > (1.5 if self.mode == 'sleep' or still else .35):
            self.last_look = now
            self.look_around()
        if now - self.last_files > 2:
            self.last_files = now
            self.check_files()
        if self.brain.changed and now - self.last_save > 180 and self.mode != 'held':
            self.last_save = now
            self.brain.save()
        if self.hidden:
            return 700
        if self.bubble.up and now > self.bubble.until:
            self.bubble.hide()
        if self.box_open and now - self.typed > 60 and not self.entry.get('1.0', 'end').strip():
            self.close_box()

        if self.mode in ('fall', 'jump'):
            self.fly(now)
        elif self.mode != 'held':
            self.stick()
        if self.mode == 'read':
            self.read_on(now)
        elif self.mode == 'land' and now - self.t0 > (.42 if self.hard else .16):
            self.mode, self.rest = 'free', now + random.uniform(1, 4)
        elif self.mode == 'sleep':
            if away < 2 and not self.told:
                self.wake()
            elif away > 60:
                self.brain.dream(.12)                   # this is where the slow part learns
        calm = self.mode == 'free' and self.anim in ('look', 'sit') and not self.asked and not self.box_open and not self.bubble.up
        if calm and away > settings.SLEEPY_AFTER:
            self.stop()
            self.step = self.step_sleep()
        elif calm and now > self.next_talk and now > self.quiet_until and 12 < away < 240:
            self.next_talk = now + random.uniform(*settings.TALKS_EVERY)
            self.speak(self.brain.think())
        elif self.mode in ('free', 'jump', 'land', 'sleep') and (self.step or self.script):
            if self.asked or not self.box_open:
                self.play_script(now)
        elif calm and now > self.rest:
            self.next_idea()
        self.draw()
        if self.bubble.up:
            self.bubble.place()
        if self.box_open:
            self.place_box()
        return self.pace(now)

    def next_idea(self):
        """Picks one of your @sometimes functions."""
        can = [(n, f) for n, when, f in rules.IDEAS if n > 0 and (when is None or when(self.ghost))]
        if can:
            self.start(random.choices(can, [n for n, _ in can])[0][1], asked=False)
        else:
            self.rest = time.time() + 5

    def pace(self, now):
        """How long to sleep until the next beat, in thousandths of a second. Doing nothing should cost nothing."""
        if self.mode in ('fall', 'jump'):
            return 33
        if self.mode == 'held':
            return 40
        if self.mode in ('land', 'read', 'sleep'):
            return {'land': 50, 'read': 120, 'sleep': 380}[self.mode]
        if self.anim == 'walk':
            return 50
        if self.anim == 'crouch':
            return 60
        if self.anim not in ('look', 'sit'):
            return int(max(40, min(200, 700 / settings.SPEED.get(self.anim, 6))))
        if now < max(self.talk_until, self.happy_until) or now > self.blink:
            return 80
        return 130 if now - self.moved < 1 else int(max(20, min(400, (self.blink - now) * 1000 + 5)))

    def look_around(self):
        self.wins, self.area = self.screen.windows(), self.screen.area(self.r)
        sw, sh, top = self.r.winfo_screenwidth(), self.r.winfo_screenheight(), self.wins[0] if self.wins else None
        movie = bool(top) and (top[5] or (top[3] >= sw and top[4] >= sh and top[2] <= 0))
        if movie != self.hidden:                        # you're watching something, so it gets out of the way
            self.hidden = movie
            if movie:
                self.bubble.hide()
                self.t.withdraw()
            else:
                self.t.deiconify()
                self.shown = None
        elif not movie:
            self.t.lift()
            if self.bubble.up:
                self.bubble.t.lift()
            if self.box_open:
                self.box.lift()

    def check_files(self):
        """You saved something? Use it right away."""
        size = settings.SIZE
        r = self.files.look()
        if r and r[0] == 'ok':
            self.stop()
            self.font.configure(size=settings.FONT_SIZE)
            if 'brain' in r[1]:                         # same memory, new way of thinking
                import brain
                self.brain.save()
                self.brain = self.ghost._brain = brain.Brain(self.brain.path)
            self.note('loaded ' + ' and '.join(n + '.py' for n in r[1]))
        elif r:
            self.note(r[1], 14)
        if self.pics.look() or size != settings.SIZE:
            if size != settings.SIZE:
                self.pics.ready.clear()
            self.shown = None
            self.measure()
        self.pics.save()

    # ---- which picture fits right now
    def pose(self, now):
        m, a = self.mode, self.anim
        if m == 'land':
            t = now - self.t0
            return ('land0' if t < .17 else 'land1' if t < .3 else 'land2') if self.hard else ('land1' if t < .08 else 'land2')
        if m == 'jump':
            a = 'jump'
        elif m != 'free':
            a = m
        elif now < self.talk_until and a in ('look', 'sit'):
            a = 'sittalk' if a == 'sit' else 'talk'
        elif a == 'look' and now < self.happy_until:
            a = 'happy'
        elif a == 'sit':
            a = 'sitdown' if int(now / 7) % 3 else 'sit'
            if now % 24 > 9:
                return a + '0'                          # swings its legs only now and then
        if a != 'look':
            n = self.pics.frames(a)
            return a + str(int(now * settings.SPEED.get(a, 6)) % n) if n else a
        if now > self.blink:
            k = int((now - self.blink) / .08)
            if k < 3:
                return ('blink1', 'blink2', 'blink1')[k]
            self.blink = now + random.uniform(2, 7)
        dx, dy = self.pointer[0] - self.x, self.pointer[1] - (self.y - self.tall * .7)     # the eyes follow your mouse
        if math.hypot(dx, dy) < 40 or math.hypot(dx, dy) > 700 or now - self.moved > 9:
            return 'look_c'
        eye = EYES[int(round(math.atan2(dy, dx) / (math.pi / 4))) % 8]
        return 'look_' + (eye.translate(str.maketrans('lr', 'rl')) if self.left else eye)  # the face is mirrored, the eyes shouldn't be

    def draw(self):
        now = time.time()
        name = self.pose(now)
        if self.mode != 'free' or self.anim != 'look':
            if now > self.blink:
                self.blink = now + random.uniform(2, 7)
        if name not in self.pics.files:                 # you didn't draw that one
            name = 'look_c'
        k = (name, self.left)
        try:
            img, rects, w, h = self.pics.get(*k)
        except Exception as e:
            if self.shown != k:
                self.shown = k
                self.note('faces/%s.png: %s' % (name, e), 10)
            return
        drop = 13 if self.mode == 'free' and self.anim == 'sit' else 0
        pos = '+%d+%d' % (self.x - w / 2, self.y - h + (FEET + drop) * settings.SIZE)
        if k != self.shown:
            self.label.config(image=img)
            self.t.geometry(pos)
            self.t.update_idletasks()
            self.screen.shape(self.t, rects)
        elif pos != self.pos:
            self.t.geometry(pos)
        self.shown, self.pos = k, pos

    def close(self):
        self.brain.save()
        self.pics.save()
        try:
            self.r.destroy()
        except self.tk.TclError:
            pass
