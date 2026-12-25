#!/usr/bin/env python3
"""
MEH CHAT. A very old laptop with a very small brain and a very big ego.

    python3 mehchat.py              open the window
    python3 mehchat.py --install    put it on the desktop and in the menu
    python3 mehchat.py --remove     take it off the desktop and the menu again
    python3 mehchat.py --terminal   talk to him without a window
    python3 mehchat.py --speed      how fast is he on this pc

YOUR FILES
    settings.py    colors, sizes, how crazy he is
    facts.py       the things that must be true: battery, time, sums, opening programs
    lines/         everything he was taught
    brain.c        the engine (made for a processor from 2008)
    school/        how he learned, start the School workflow after adding lines
    model.meh      his brain
    chat.json      your chat. It never leaves this pc. New clears it

Nothing here uses the internet. Close the window and he uses no memory at all.
"""
import json
import os
import queue
import random
import re
import socket
import subprocess
import sys
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
import facts            # noqa: E402
import settings as S    # noqa: E402

MODEL = os.path.join(HERE, S.MODEL)
BRAIN = os.path.join(HERE, 'brain')
CHAT = os.path.join(HERE, 'chat.json')
DOOR = '\0mehchat-%d' % os.getuid() if hasattr(os, 'getuid') else None


class Brain:
    """Talks to the engine. Every piece of a word goes into self.news as (kind, text)."""

    def __init__(self):
        self.news = queue.Queue()
        self.p = None
        self.busy = False

    def start(self):
        if self.p and self.p.poll() is None:
            return
        self.p = subprocess.Popen([BRAIN, MODEL], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, cwd=HERE)
        threading.Thread(target=self._listen, args=(self.p,), daemon=True).start()
        self.tell('heat %s' % S.HEAT)

    def _listen(self, p):
        for raw in p.stdout:
            kind, _, text = raw.decode('utf-8', 'surrogateescape').rstrip('\n').partition(' ')
            self.news.put((kind, text))
        self.news.put(('gone', p.stderr.read().decode('utf-8', 'replace').strip()))

    def tell(self, line):
        try:
            self.p.stdin.write((line + '\n').encode('utf-8', 'surrogateescape'))
            self.p.stdin.flush()
        except (OSError, ValueError):
            pass

    def say(self, text):
        self.busy = True
        self.tell('say ' + text.replace('\\', '\\\\').replace('\n', '\\n'))

    def past(self, you, him):
        safe = lambda t: t.replace('\\', '\\\\').replace('\n', '\\n').replace('\t', ' ')
        self.tell('past %s\t%s' % (safe(you), safe(him)))

    def stop(self):
        self.tell('stop')

    def memory(self):
        try:
            return int(facts.read('/proc/%d/statm' % self.p.pid).split()[1]) * 4096 // 1000000
        except (AttributeError, IndexError, ValueError):
            return 0

    def close(self):
        if self.p and self.p.poll() is None:
            self.tell('bye')
            try:
                self.p.wait(1)
            except subprocess.TimeoutExpired:
                self.p.kill()


def unescape(t):
    return re.sub(r'\\(.)', lambda m: '\n' if m.group(1) == 'n' else m.group(1), t)


def join(pieces):
    """One letter like an accented e can come in two pieces, so they are put together as bytes."""
    return ''.join(pieces).encode('utf-8', 'surrogateescape').decode('utf-8', 'ignore')


def load_chat():
    """[[you, him], ...]"""
    try:
        with open(CHAT) as f:
            return [[str(a), str(b)] for a, b in json.load(f)] if S.REMEMBER else []
    except (OSError, ValueError, TypeError):
        return []


def save_chat(chat):
    if S.REMEMBER:
        with open(CHAT + '.new', 'w') as f:
            json.dump(chat[-300:], f)
        os.replace(CHAT + '.new', CHAT)         # so a power cut can't break it


def remind(brain, chat):
    for you, him in chat[-S.LOOK_BACK:] if S.LOOK_BACK else []:
        if len(you) + len(him) < 600:
            brain.past(you, him)


class Talk:
    """One question and its answer. Checks that the true things are true."""

    def __init__(self, brain, text):
        self.brain, self.text = brain, text
        self.send, self.must, self.sure = facts.look(text)
        self.pieces, self.tries, self.speed = [], 0, None

    def begin(self):
        """False = the answer is ready, the brain isn't needed"""
        if self.send is None:
            return False
        self.brain.say(self.send)
        return True

    def right(self):
        t = join(self.pieces)
        if not t.strip():
            return False
        return not self.must or re.search(r'(?<![\d.])' + re.escape(self.must.lower()) + r'(?![\d])', t.lower()) is not None


# ---------------------------------------------------------------- the window

class Face:
    """The little laptop at the top. looks: calm, think, talk, sleep, proud"""

    def __init__(self, canvas):
        self.c, self.look, self.blink, self.open = canvas, 'calm', False, False
        self.draw()

    def draw(self):
        c, o, d = self.c, S.TEXT, S.BACK
        c.delete('all')
        c.create_rectangle(9, 12, 55, 42, fill=d, outline=o, width=2)                       # screen
        c.create_polygon(5, 44, 59, 44, 63, 51, 1, 51, fill=o, outline=o)                   # keyboard half
        c.create_polygon(21, 11, 19, 1, 26, 6, 32, 0, 38, 6, 45, 1, 43, 11, fill=S.LIGHT, outline=S.LIGHT)   # crown
        up = -3 if self.look == 'think' else 0
        for x in (23, 41):
            if self.look == 'sleep' or self.blink:
                c.create_line(x - 4, 26, x + 4, 26, fill=o, width=2)
            elif self.look == 'proud':
                c.create_line(x - 4, 27, x, 22, x + 4, 27, fill=o, width=2)
            else:
                c.create_oval(x - 3, 21 + up, x + 3, 29 + up, fill=o, outline=o)
        if self.look == 'talk' and self.open:
            c.create_oval(28, 32, 36, 39, fill=S.LIGHT, outline=S.LIGHT)
        elif self.look == 'think':
            c.create_line(29, 36, 36, 35, fill=o, width=2)
        else:
            c.create_line(27, 34, 30, 37, 34, 37, 37, 34, fill=o, width=2, smooth=True)


class Chat:
    """The bubbles. Yours on the right, his on the left."""
    GAP, PAD = 7, 9

    def __init__(self, tk, where, font, small):
        self.font, self.small, self.all, self.y = font, small, [], 6
        self.c = tk.Canvas(where, bg=S.BACK, highlightthickness=0, bd=0)
        bar = tk.Scrollbar(where, width=9, bg=S.HIS, troughcolor=S.BACK, activebackground=S.QUIET, relief='flat', bd=0, highlightthickness=0, elementborderwidth=0, command=self.c.yview)
        self.c.config(yscrollcommand=bar.set, yscrollincrement=1)
        bar.pack(side='right', fill='y')
        self.c.pack(side='left', fill='both', expand=True)
        self.wide = 0
        self.c.bind('<Configure>', self.again)
        for key, step in (('<Button-4>', -45), ('<Button-5>', 45)):
            self.c.bind_all(key, lambda e, s=step: self.c.yview_scroll(s, 'units'))
        self.c.bind_all('<MouseWheel>', lambda e: self.c.yview_scroll(-45 if e.delta > 0 else 45, 'units'))

    def add(self, who, text):
        self.all.append([who, text, None, None, self.y])
        self.place(self.all[-1])
        self.bottom()

    def change(self, text):
        self.all[-1][1] = text
        self.place(self.all[-1])
        self.bottom()

    def place(self, m):
        who, text, item, back, y = m
        c, wide, p = self.c, max(200, self.c.winfo_width()), self.PAD
        fits = wide - 70 if who != 'note' else wide - 20
        if item is None:
            m[2] = item = c.create_text(0, 0, anchor='nw', font=self.small if who == 'note' else self.font, fill=S.QUIET if who == 'note' else S.TEXT)
        c.itemconfig(item, text=text, width=fits - 2 * p)
        c.coords(item, 0, 0)
        a, _, b, h = c.bbox(item) or (0, 0, 10, 16)
        w = b - a + 2 * p
        x = wide - w - 4 if who == 'me' else 2 if who == 'him' else (wide - w) // 2
        c.coords(item, x + p, y + p - 2)
        end = y + h + 2 * p - 4
        if who != 'note':
            r, X, Y = 9, x + w, end
            shape = (x + r, y, x + r, y, X - r, y, X - r, y, X, y, X, y + r, X, y + r, X, Y - r, X, Y - r, X, Y, X - r, Y, X - r, Y, x + r, Y, x + r, Y, x, Y, x, Y - r, x, Y - r, x, y + r, x, y + r, x, y)
            if back is None:
                m[3] = back = c.create_polygon(shape, smooth=True, fill=S.MINE if who == 'me' else S.HIS)
                c.tag_lower(back, item)
            else:
                c.coords(back, *shape)
        self.y = end + self.GAP

    def bottom(self):
        self.c.config(scrollregion=(0, 0, 1, max(self.y, self.c.winfo_height())))
        self.c.yview_moveto(1)

    def again(self, e=None):
        if self.wide != self.c.winfo_width():
            self.wide = self.c.winfo_width()
            self.y = 6
            for m in self.all:
                m[4] = self.y
                self.place(m)
        self.bottom()

    def empty(self):
        self.c.delete('all')
        self.all, self.y = [], 6
        self.bottom()


class Window:
    def __init__(self):
        import tkinter as tk
        self.tk = tk
        r = self.r = tk.Tk(className='Mehchat')
        r.title('Meh Chat')
        r.configure(bg=S.BACK)
        h = min(S.HEIGHT, r.winfo_screenheight() - 70)
        r.geometry('%dx%d+%d+%d' % (S.WIDTH, h, max(0, r.winfo_screenwidth() - S.WIDTH - 60), max(0, (r.winfo_screenheight() - h) // 2 - 20)))
        r.minsize(300, 300)
        font, small = (S.FONT, S.FONT_SIZE), (S.FONT, max(7, S.FONT_SIZE - 2))

        top = tk.Frame(r, bg=S.BACK)
        top.pack(fill='x', padx=12, pady=(10, 6))
        c = tk.Canvas(top, width=64, height=52, bg=S.BACK, highlightthickness=0)
        c.pack(side='left')
        self.face = Face(c)
        names = tk.Frame(top, bg=S.BACK)
        names.pack(side='left', padx=10)
        tk.Label(names, text=S.NAME, bg=S.BACK, fg=S.TEXT, font=(S.FONT, S.FONT_SIZE + 6, 'bold')).pack(anchor='w')
        self.mood = tk.Label(names, text='waking up', bg=S.BACK, fg=S.QUIET, font=small)
        self.mood.pack(anchor='w')
        self.button(top, 'New', self.fresh, small).pack(side='right')

        low = tk.Frame(r, bg=S.BACK)
        low.pack(side='bottom', fill='x', padx=12, pady=(4, 8))
        self.info = tk.Label(low, text='', bg=S.BACK, fg=S.QUIET, font=small)
        self.info.pack(side='bottom', anchor='w', pady=(5, 0))
        box = tk.Frame(low, bg=S.BOX)
        box.pack(fill='x')
        self.go = self.button(box, 'Send', self.send, font)
        self.go.pack(side='right', padx=5, pady=5)
        self.entry = tk.Entry(box, bg=S.BOX, fg=S.TEXT, insertbackground=S.LIGHT, relief='flat', font=font, highlightthickness=0, disabledbackground=S.BOX)
        self.entry.pack(side='left', fill='x', expand=True, padx=10, ipady=7)

        mid = tk.Frame(r, bg=S.BACK)
        mid.pack(fill='both', expand=True, padx=(12, 4))
        self.chat = Chat(tk, mid, font, small)

        r.bind('<Return>', lambda e: self.send())
        r.bind('<Escape>', lambda e: self.close())
        r.bind('<Control-n>', lambda e: self.fresh())
        r.protocol('WM_DELETE_WINDOW', self.close)
        self.brain, self.now, self.last = Brain(), None, time.time()
        self.talking = self.ready = False
        self.past = load_chat()
        for you, him in self.past[-30:]:
            self.chat.add('me', you)
            self.chat.add('him', him)
        self.speed = ''
        self.entry.focus_set()
        r.after(60, self.wake)
        r.after(300, self.blink)

    def button(self, where, text, do, font):
        b = self.tk.Label(where, text=text, bg=S.HIS, fg=S.TEXT, font=font, padx=10, pady=4, cursor='hand2')
        b.bind('<Button-1>', lambda e: do())
        b.bind('<Enter>', lambda e: b.config(bg=S.MINE))
        b.bind('<Leave>', lambda e: b.config(bg=S.HIS))
        return b

    def look(self, name, mood):
        self.face.look = name
        self.mood.config(text=mood)
        self.face.draw()

    def blink(self):
        f = self.face
        if f.look != 'talk':
            f.blink = True
            f.draw()
            self.r.after(140, lambda: (setattr(f, 'blink', False), f.draw()))
        if not self.talking and time.time() - self.last > 240 and f.look != 'sleep':
            self.look('sleep', 'pretending to sleep')
        self.r.after(int(1000 * random.uniform(*S.BLINK_EVERY)), self.blink)

    # ------------------------------------------------ talking
    def wake(self):
        if not os.path.exists(MODEL):
            self.chat.add('him', 'I Have No Brain Yet. It Is Called model.meh And It Belongs Next To Me.')
            self.look('sleep', 'no brain found')
        else:
            try:
                self.brain.start()
                remind(self.brain, self.past)
            except OSError as e:
                self.chat.add('note', 'The engine does not start: %s' % e)
        self.listen()

    def send(self):
        if self.talking:
            return self.quiet()
        text = self.entry.get().strip()
        if not text or not (self.ready or not os.path.exists(MODEL)):
            return
        self.last = time.time()
        self.entry.delete(0, 'end')
        self.chat.add('me', text)
        self.now = Talk(self.brain, text)
        self.talking, self.shown = True, 0
        self.go.config(text='Stop')
        self.look('think', 'thinking very hard')
        if not self.ready or not self.now.begin():
            self.finish(self.now.sure or 'I Have No Brain Yet. Bring Me model.meh.')

    def quiet(self):
        if self.now:
            self.now.must = None
        self.brain.stop()

    def fresh(self):
        if self.talking:
            self.quiet()
            return self.r.after(200, self.fresh)
        self.brain.tell('new')
        self.chat.empty()
        self.past = []
        save_chat(self.past)
        self.look('calm', 'remembers nothing')

    def show(self, whole):
        """A question with a true number waits until the answer is checked. Everything else comes word by word."""
        text = whole.lstrip()
        if len(text) > self.shown:
            if not self.shown:
                self.look('talk', 'talking')
                self.chat.add('him', text)
            else:
                self.chat.change(text)
            self.shown = len(text)
            self.face.open = not self.face.open
            self.face.draw()

    def finish(self, instead=None):
        if instead:
            self.show(instead)
        if self.now and self.shown and self.chat.all[-1][0] == 'him':
            self.past.append([self.now.text, self.chat.all[-1][1].strip()])
            save_chat(self.past)
        self.talking = False
        self.now = None
        self.last = time.time()
        self.go.config(text='Send')
        self.look('proud', 'very pleased with that')
        self.r.after(3500, lambda: self.talking or self.look('calm', 'listening'))
        self.status()

    def status(self):
        bits = [self.speed, '%d MB' % self.brain.memory() if self.brain.memory() else '', 'offline']
        self.info.config(text='   '.join(b for b in bits if b))

    def listen(self):
        try:
            while True:
                kind, text = self.brain.news.get_nowait()
                n = self.now
                if kind == 'ready':
                    self.ready = True
                    self.look('calm', 'listening')
                    self.status()
                elif kind == 'w' and n:
                    n.pieces.append(unescape(text))
                    if not n.must:
                        self.show(join(n.pieces))
                elif kind == 'end' and n:
                    words, _, sec = (text.split() + ['0'] * 3)[:3]
                    if float(sec) > 0.05 and int(words) > 2:
                        self.speed = '%.1f words a second' % (len(join(n.pieces).split()) / float(sec))
                    n.tries += 1
                    if n.must and n.right():
                        self.finish(join(n.pieces).strip())
                    elif n.must and n.tries < S.ANSWER_TRIES:
                        n.pieces = []
                        self.brain.say(n.send)
                    elif n.must:
                        self.finish(n.sure)
                    else:
                        self.finish(None if self.shown else '...')
                elif kind == 'gone':
                    self.ready = False
                    if n:
                        self.finish(n.sure or 'I Fell Over. Say It Again.')
                    if text:
                        self.chat.add('note', text)
                    self.look('sleep', 'fell over')
                    if time.time() - getattr(self, 'fell', 0) > 20:
                        self.fell = time.time()
                        self.brain.start()
        except queue.Empty:
            pass
        self.r.after(40, self.listen)

    def raise_(self):
        self.r.deiconify()
        self.r.lift()
        self.r.focus_force()
        self.entry.focus_set()

    def close(self):
        self.r.withdraw()
        self.brain.close()
        self.r.destroy()


# ---------------------------------------------------------------- without a window

def terminal():
    b = Brain()
    b.start()
    print('Meh is waking up. An empty line ends it.')
    while b.news.get()[0] != 'ready':
        pass
    while True:
        try:
            text = input('\nyou: ').strip()
        except (EOFError, KeyboardInterrupt):
            break
        if not text:
            break
        t = Talk(b, text)
        print('meh: ', end='', flush=True)
        if not t.begin():
            print(t.sure)
            continue
        shown = 0
        while True:
            kind, piece = b.news.get()
            if kind == 'w':
                t.pieces.append(unescape(piece))
                if not t.must:
                    now = join(t.pieces).lstrip()
                    print(now[shown:], end='', flush=True)
                    shown = len(now)
            elif kind == 'end':
                t.tries += 1
                if t.must and not t.right() and t.tries < S.ANSWER_TRIES:
                    t.pieces = []
                    b.say(t.send)
                    continue
                print((join(t.pieces).strip() if t.right() else t.sure) if t.must else '')
                break
            elif kind == 'gone':
                print(t.sure or '(he fell over) ' + piece)
                return
    b.close()


# ---------------------------------------------------------------- desktop and menu

def desktop_folder():
    try:
        d = subprocess.run(['xdg-user-dir', 'DESKTOP'], capture_output=True, text=True, timeout=5).stdout.strip()
        if d and os.path.isdir(d) and os.path.realpath(d) != os.path.realpath(os.path.expanduser('~')):
            return d
    except (OSError, subprocess.TimeoutExpired):
        pass
    return os.path.expanduser('~/Desktop')


def places():
    return [os.path.join(os.path.expanduser('~/.local/share/applications'), 'mehchat.desktop'), os.path.join(desktop_folder(), 'mehchat.desktop')]


def install():
    text = '\n'.join(['[Desktop Entry]', 'Type=Application', 'Name=Meh Chat', 'Comment=An old laptop with a big ego',
                      'Exec=%s "%s"' % (sys.executable or 'python3', os.path.abspath(__file__)), 'Icon=' + os.path.join(HERE, 'icon.png'),
                      'Path=' + HERE, 'Terminal=false', 'Categories=Utility;', 'StartupWMClass=Mehchat', ''])
    for p in places():
        os.makedirs(os.path.dirname(p), exist_ok=True)
        with open(p, 'w') as f:
            f.write(text)
        os.chmod(p, 0o755)
    for c in (['desktop-menu', '--write-out'], ['update-desktop-database', os.path.dirname(places()[0])]):
        try:
            subprocess.run(c, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=60)
        except (OSError, subprocess.TimeoutExpired):
            pass
    print('Done. Meh Chat is on the desktop and in the menu.')


def remove():
    for p in places():
        if os.path.exists(p):
            os.remove(p)
    print('Gone from the desktop and the menu. The folder is still here.')


def main():
    if '--install' in sys.argv:
        return install()
    if '--remove' in sys.argv:
        return remove()
    if '--speed' in sys.argv:
        return subprocess.call([BRAIN, MODEL, '--bench'])
    if '--terminal' in sys.argv:
        return terminal()
    # one Meh is enough: a second click only brings the window to the front
    door = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)
    try:
        door.bind(DOOR)
    except OSError:
        door.sendto(b'show', DOOR)
        return
    door.setblocking(False)
    w = Window()

    def knock():
        try:
            door.recv(16)
            w.raise_()
        except (BlockingIOError, OSError):
            pass
        w.r.after(400, knock)
    knock()
    w.r.mainloop()


if __name__ == '__main__':
    main()
