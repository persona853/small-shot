"""
How it thinks. There is not a single ready made answer in here: it starts with zero words,
and everything it says is put together from things you typed or showed it.

LEARNING. Every sentence is kept together with what was said right before it:

        before: "i'm so hungry"      line: "eat something then"

ANSWERING, in four steps (each one is a function below, in this order):

    1. feel_out()   Which of all those lines fit now? A line fits when you say something like
                    what came BEFORE it (then it was an answer to that), or when it is about
                    the same thing.
    2. build()      Writes a sentence word by word. To find the next word it looks at every
                    place where it heard the last word, and at what came after it there.
                    Places count more when more of the words before match, and when the line
                    fits. So it mixes lines you said into new ones.
    3. judge()      It writes a few of these and keeps the best one.
    4. you          Click the speech bubble = good, right click = bad. It remembers both.

DREAMING. While you're away it trains a tiny neural network that finds out which words belong
together, only from seeing them used. Then "laptop" also reminds it of lines about "pc".

It has no idea what a language is, so it works in any language.
Try it without the ghost:  python3 smallshot.py --chat
"""
import json
import math
import os
import random
import re
import time

import settings

WORD = re.compile(r"[^\W_]+(?:['’][^\W_]+)*|[.,!?]+|[^\w\s.,!?]{2,}")


def split(text):
    """'YO, whats pizza??' -> ['yo', ',', 'whats', 'pizza', '?']"""
    out = []
    for w in WORD.findall(text.lower().replace('’', "'")):
        if w[0] in '.,!?':
            w = '?' if '?' in w else w[0]
            if not out or out[-1] in '.,!?':
                continue
        out.append(w)
    while out and out[-1] in ('.', ','):
        out.pop()
    return out


def join(words):
    return re.sub(r' ([.,!?])', r'\1', ' '.join(words))


def is_word(w):
    return w[0] not in '.,!?<>'


class Brain:
    KEEP = ('born', 'last_seen', 'lines', 'before', 'weight', 'firsts', 'bad', 'vectors', 'dreams', 'memory')

    def __init__(self, path=None):
        self.path = path
        self.born = self.last_seen = time.time()
        self.lines = []         # every sentence it heard, as text
        self.before = []        # what was said right before each of them
        self.weight = []        # how much each of them counts. 1 is normal, you change it with your clicks
        self.firsts = []        # what you say when you start talking. That is how it says hello.
        self.bad = []           # things it said that you didn't like
        self.vectors = {}       # what it dreamt: a short list of numbers for every word
        self.dreams = 0
        self.memory = {}        # yours, see ghost.memory in life.py
        # ---- from here on: only while it runs, worked out from the lines above
        self.words = []         # all lines behind each other: < yo > < whats up >
        self.line_of = []       # which line each of these words belongs to
        self.places = {}        # word -> all the places where it was heard
        self.in_line, self.in_before = {}, {}       # word -> lines that have it, lines that came after it
        self.said, self.said_at, self.heard, self.recent = '', 0, '', []
        self.event, self.event_at, self.sure = '', 0, 0
        self.changed = self.started = False
        self._todo, self._near, self._mid = [], {}, None
        if path:
            self.load()

    # ------------------------------------------------------------- learning --
    def learn(self, text, before='', weight=1.):
        """Learns a text, sentence by sentence. Each sentence is what came before the next one."""
        n = 0
        for raw in re.split(r'(?<=[.!?…])\s+|\n+', text):
            ws = split(raw)[:60]
            if not any(is_word(w) for w in ws) or len(self.lines) >= settings.MAX_LINES:
                continue
            line = ' '.join(ws)
            self.lines.append(line)
            self.before.append(before)
            self.weight.append(weight)
            self._index(len(self.lines) - 1)
            before = line
            n += 1
        self.changed = True
        return n

    def _index(self, n):
        ws = self.lines[n].split()
        for w in ['<'] + ws + ['>']:
            self.places.setdefault(w, []).append(len(self.words))
            self.words.append(w)
            self.line_of.append(n)
        for w in set(ws):
            self.in_line.setdefault(w, []).append(n)
        for w in set(self.before[n].split()):
            self.in_before.setdefault(w, []).append(n)

    def rare(self, w):
        """Rare words say more than common ones. Nobody tells it that 'the' is boring, it counts."""
        return math.log((len(self.lines) + 2) / (len(self.in_line.get(w, ())) + .7)) ** 1.5

    def show(self, text):
        """Learns from a page or a chat. In a chat every message is the answer to the one before.
        It has a yield in it, so a whole book can be learned bit by bit: for _ in brain.show(text): pass"""
        turns, last = chat_turns(text), ''
        for said in turns or text.split('\n'):
            self.learn(said, before=last, weight=1. if turns else .7)       # talking counts more than reading
            last = ' '.join(split(said))[-300:]
            yield

    # ------------------------------------------------------------ answering --
    def answer(self, text):
        """You typed something. Returns what it says, or '' when it has no words yet."""
        text = text.strip()
        if SERIOUS.search(text):
            return SERIOUS_ANSWER
        if ' > ' in text:                           # "how are you > meh" teaches it an answer
            a, b = text.split(' > ', 1)
            self.learn(b, before=' '.join(split(a)), weight=4.)
            return self.say(join(split(b)))
        talking = time.time() - self.said_at < 900
        now = ' '.join(split(text))
        if not now:
            return ''
        reply = self.speak(now, self.heard if talking else '')
        if self.sure < settings.PARROT and is_word((now or '.')[0]):
            reply = self.parrot(now) or reply
        before = self.event if time.time() - self.event_at < 60 else ' '.join(split(self.said)) if talking else ''
        self.event_at = 0
        self.learn(text, before)                    # what you say now is an answer to what it said, or to what happened
        if not self.started:
            self.started = True
            self.firsts = (self.firsts + [now])[-40:]
        self.heard = now
        return self.say(reply)

    def say(self, text):
        self.said, self.said_at = text, time.time()
        self.recent = (self.recent + [text])[-12:]
        self.last_seen = time.time()
        return text

    def speak(self, now='', earlier=''):
        """Makes up a sentence that fits. Without `now` it is about whatever is on its mind."""
        self.sure = 0
        if not self.lines:
            return ''
        fits = self.feel_out(now, earlier)
        self.sure = max(fits.values()) if now and fits else 0
        best, top = '', -1e9
        for _ in range(settings.TRIES):
            ws, smooth = self.build(fits)
            if ws:
                points = self.judge(ws, smooth, now, fits)
                if points > top:
                    best, top = ws, points
        return join(best) if best else ''

    def parrot(self, now):
        """Nothing it knows fits. So it does what babies do: it repeats the most interesting bit."""
        ws = [w for w in now.split() if is_word(w)]
        i = max(range(len(ws)), key=lambda i: (self.rare(ws[i]), i))
        bits = [ws[i]] + [' '.join(ws[max(0, i - 1):i + 1]), ' '.join(ws[i:i + 2])]
        bits = [b for b in bits if b not in self.recent]
        return random.choice(bits) if bits else ''

    # 1 -------------------------------------------------------------------
    def feel_out(self, now, earlier=''):
        """Returns {line number: how well it fits}."""
        want = {}
        for text, much in ((earlier, .3), (now, 1.)):
            for w in set(filter(is_word, text.split())):
                if w not in self.in_line and w not in self.in_before:
                    want[w] = much                  # never heard that word, so it can't lead anywhere
                    continue
                want[w] = max(want.get(w, 0), much * self.rare(w))
                for other, close in self.near(w):
                    want[other] = max(want.get(other, 0), much * self.rare(w) * close * .6)
        total = sum(want.values()) or 1.
        fits = {}
        for w, points in want.items():
            for n in self.in_before.get(w, ())[-300:]:
                size = sum(self.rare(x) for x in set(self.before[n].split()) if is_word(x))
                fits[n] = fits.get(n, 0) + settings.ANSWERS * 2 * points / (total + size + .01)
            for n in self.in_line.get(w, ())[-300:]:
                fits[n] = fits.get(n, 0) + settings.STAYS_ON_TOPIC * 2 * points / (total + 3)
        if now:                                     # exactly this was said before? Then it knows the answer.
            for n in self.in_before.get(now.split()[0], ())[-300:]:
                if self.before[n] == now:
                    fits[n] = fits.get(n, 0) + settings.ANSWERS
        if not fits:                                # nothing fits: whatever it heard lately
            fits = {n: random.random() * .5 for n in range(max(0, len(self.lines) - 40), len(self.lines))}
        return {n: v * self.weight[n] for n, v in fits.items() if self.weight[n] > 0}

    # 2 -------------------------------------------------------------------
    def build(self, fits):
        """Writes one sentence. Returns the words, and how sure it was about them."""
        lines = list(fits)
        start = random.choices(lines, [fits[n] ** 3 + 1e-6 for n in lines])[0]
        ws, sure = ['<', self.lines[start].split()[0]], 0.
        while len(ws) < settings.LONGEST:
            places = self.places[ws[-1]]
            if len(places) > 250:
                places = random.sample(places, 250)
            votes = {}
            for p in places:
                same = 1                            # how many of the words before are the same there?
                while same < 5 and same < len(ws) and self.words[p - same] == ws[-1 - same]:
                    same += 1
                n = self.line_of[p]
                v = settings.COPIES ** same * (.03 + fits.get(n, 0) ** 2) * max(0, self.weight[n])
                w = self.words[p + 1]
                votes[w] = votes.get(w, 0) + v
            if not any(votes.values()):
                break
            w = random.choices(list(votes), list(votes.values()))[0]
            sure += votes[w] / sum(votes.values())
            if w == '>':
                break
            ws.append(w)
        return ws[1:], sure / len(ws)

    # 3 -------------------------------------------------------------------
    def judge(self, ws, smooth, now, fits):
        """Points for a sentence. Change these and it becomes another character."""
        text, mine = ' '.join(ws), set(filter(is_word, ws))
        points = smooth - .04 * max(0, len(ws) - 14)
        if mine:                                    # do its words come from lines that fit?
            points += 2 * sum(max([fits.get(n, 0) for n in self.in_line[w][-60:]] or [0]) for w in mine) / (len(mine) + 1)
        if text == now:
            points -= 3                             # only repeats you
        if join(ws) in self.recent:
            points -= 2                             # said that a minute ago
        if text in self.lines and text not in self.before:
            points -= settings.NEW_THINGS           # copied word for word
        for b in self.bad:                          # you didn't like something like this
            points -= 2.5 * same_words(ws, b.split())
        return points + random.random() * settings.SURPRISE

    # 4 -------------------------------------------------------------------
    def good(self):
        """You clicked the bubble. It learns its own sentence, as the answer to what you said."""
        if self.said:
            self.learn(self.said, before=self.heard, weight=2.5)

    def not_good(self):
        """You right clicked the bubble. It avoids sentences like that, and trusts the lines behind it less."""
        if self.said:
            text = ' '.join(split(self.said))
            self.bad = (self.bad + [text])[-200:]
            for n, l in enumerate(self.lines):
                if l == text and self.before[n]:
                    self.weight[n] *= .4
            self.changed = True

    # ------------------------------------------------------ without you typing --
    def hello(self):
        """Says what you usually say first."""
        return random.choice(self.firsts) if self.firsts else ''

    def react(self, event):
        """Something happened, like 'thrown'. What did you type the last times, right after that happened?"""
        event = '*%s*' % event.replace(' ', '')
        known = [n for n in self.in_before.get(event, ()) if self.weight[n] > 0]
        self.event, self.event_at = event, time.time()      # what you type in the next minute belongs to this
        return self.say(join(self.lines[random.choice(known)].split())) if known else ''

    def think(self):
        """Something on its mind: a line from lately, or an old one."""
        if len(self.lines) < 5:
            return ''
        n = random.choice(range(max(0, len(self.lines) - 60), len(self.lines)) if random.random() < .6 else range(len(self.lines)))
        text = self.speak(self.lines[n])
        return self.say(text) if text and text not in self.recent else ''

    # ------------------------------------------------------------- dreaming --
    def dream(self, seconds=.02):
        """Trains the little neural network (word2vec) for a moment. Every word gets SIZE numbers.
        Words that were used together are pulled together, random ones are pushed apart."""
        SIZE, end, steps = 16, time.perf_counter() + seconds, 0
        if len(self.words) < 80 or self.dreams > len(self.words) * 120:
            return 0                                # knows too little, or has thought about everything
        many = len(self.words)
        while time.perf_counter() < end:
            if not self._todo:
                self._todo = random.sample(range(len(self.lines)), min(200, len(self.lines)))
                self._bag = [w for w, p in self.places.items() if len(p) > 1 and is_word(w) for _ in range(int(len(p) ** .75) + 1)]
                if len(self._bag) < 5:
                    self._todo = []
                    return 0
            ws = [w for w in self.lines[self._todo.pop()].split() if is_word(w) and len(self.places[w]) > 1
                  and random.random() < 4 * many ** .5 / len(self.places[w])]
            for i, a in enumerate(ws):
                for b in ws[max(0, i - 4):i] + ws[i + 1:i + 5]:
                    va, pull = self._vector(a, 0), [0.] * SIZE
                    for t, yes in [(b, 1.)] + [(random.choice(self._bag), 0.) for _ in range(3)]:
                        if t == a or t == b and not yes:
                            continue
                        vt = self._vector(t, 1)
                        dot = sum(p * q for p, q in zip(va, vt))
                        g = .05 * (yes - 1 / (1 + math.exp(-max(-8., min(8., dot)))))
                        for k in range(SIZE):
                            pull[k] += g * vt[k]
                            vt[k] += g * va[k]
                    for k in range(SIZE):
                        va[k] += pull[k]
                    steps += 1
        self.dreams += steps
        self.changed, self._near, self._mid = True, {}, None
        return steps

    def _vector(self, w, side):
        if w not in self.vectors:
            self.vectors[w] = [[random.uniform(-.1, .1) for _ in range(16)], [0.] * 16]
        return self.vectors[w][side]

    def near(self, w, most=4):
        """The words that belong to this one, and how much (0 to 1)."""
        if w not in self.vectors or self.dreams < 3000 or len(self.places.get(w, ())) < 3:
            return []
        if w not in self._near:
            if self._mid is None:                   # what makes a word special is how it differs from the average
                vs = [v[0] for v in self.vectors.values()]
                self._mid = [sum(c) / len(vs) for c in zip(*vs)]
            def unit(v):
                v = [p - m for p, m in zip(v, self._mid)]
                n = math.sqrt(sum(p * p for p in v)) or 1.
                return [p / n for p in v]
            a, close = unit(self.vectors[w][0]), []
            for o, v in self.vectors.items():
                if o != w and len(self.places.get(o, ())) > 2:
                    c = sum(p * q for p, q in zip(a, unit(v[0])))
                    if c > .72:
                        close.append((o, c))
            self._near[w] = sorted(close, key=lambda x: -x[1])[:most]
        return self._near[w]

    # --------------------------------------------------------------- memory --
    def forget(self, which):
        """A line number, a list of them, or a word (then every line with it)."""
        gone = {which} if isinstance(which, int) else set(self.in_line.get(which.lower(), ())) if isinstance(which, str) else set(which)
        for name in ('lines', 'before', 'weight'):
            setattr(self, name, [x for n, x in enumerate(getattr(self, name)) if n not in gone])
        if isinstance(which, str):
            self.before = ['' if which.lower() in b.split() else b for b in self.before]
            self.firsts = [f for f in self.firsts if which.lower() not in f.split()]
            self.vectors.pop(which.lower(), None)
        self._reindex()
        self.changed = True
        return len(gone)

    def _reindex(self):
        self.words, self.line_of, self.places, self.in_line, self.in_before = [], [], {}, {}, {}
        self._todo, self._near, self._mid = [], {}, None
        for n in range(len(self.lines)):
            self._index(n)

    def how_many_words(self):
        return sum(1 for w in self.in_line if is_word(w))

    def load(self):
        for p in (self.path, self.path + '.old'):
            try:
                with open(p, encoding='utf-8') as f:
                    d = json.load(f)
            except FileNotFoundError:
                continue
            except (ValueError, OSError) as e:
                print('could not read', p, e)
                continue
            for k in self.KEEP:
                if k in d:
                    setattr(self, k, d[k])
            if 'pairs' in d and 'before' not in d:          # a memory from the first version
                answers = {b: a for a, b, _ in d['pairs']}
                self.before = [answers.get(l, '') for l in self.lines]
            for l, fill in ((self.before, ''), (self.weight, 1.)):
                l += [fill] * (len(self.lines) - len(l))
            break
        self._reindex()

    def save(self):
        if not self.path:
            return
        new = self.path + '.new'
        with open(new, 'w', encoding='utf-8') as f:
            json.dump({k: getattr(self, k) for k in self.KEEP}, f, ensure_ascii=False, separators=(',', ':'))
        if os.path.exists(self.path):
            os.replace(self.path, self.path + '.old')
        os.replace(new, self.path)
        self.changed = False


def same_words(a, b):
    """How much of b is in a, in the same order. 0 to 1."""
    best, row = 0, [0] * (len(b) + 1)
    for x in a:
        new = [0]
        for j, y in enumerate(b):
            new.append(row[j] + 1 if x == y else 0)
        best, row = max(best, max(new)), new
    return best / max(len(a), len(b), 1)


def chat_turns(text):
    """Finds out if a text is a chat, like an exported WhatsApp one. Returns the messages, without names and times."""
    lines = [l.strip('\u200e\u202a\u202c ') for l in text.replace('\r', '').split('\n') if l.strip()]
    stamp = re.compile(r'^\[?\d{1,4}[./-]\d{1,2}[./-]\d{1,4},? +\d{1,2}[:.]\d{2}(?:[:.]\d{2})?(?:\s?[AaPp]\.?[Mm]\.?)?\]?\s*(?:[-–]\s*)?')
    name = re.compile(r'^\*{0,2}([^:*\n]{1,30}?):\*{0,2}\s+(.*)$')
    times = sum(bool(stamp.match(l)) for l in lines) > len(lines) * .4
    found, names = [], {}
    for l in lines:
        s = stamp.match(l)
        m = name.match(l[s.end():] if s else l) if s or not times else None
        if m:
            found.append([m.group(1), m.group(2)])
            names[m.group(1)] = names.get(m.group(1), 0) + 1
        elif found and not s:
            found[-1][1] += '\n' + l                # a message with more than one line
    if len(found) < 4 or len(names) < 2 or not times and (len(names) > 8 or sum(names.values()) < len(lines) * .5 or min(sorted(names.values())[-2:]) < 2):
        return []
    turns, who = [], None
    for n, t in found:
        t = re.sub(r'https?://\S+|<[^>]{3,40}>', '', t).strip()
        if not t:
            continue
        if n == who:
            turns[-1] += '\n' + t
        else:
            turns.append(t)
        who = n
    return turns


# The one and only thing in here that nobody taught it. If someone types that they want to hurt
# themselves, made up ghost talk would be the wrong answer. It doesn't learn from it either.
SERIOUS = re.compile(r"\b(kill(ing)? my ?self|suicid\w*|end my life|want(ed)? to die|wanna die|hurt(ing)? my ?self|self ?harm|"
                     r"voglio morire|ammazzarmi|mi ammazzo|farla finita|farmi del male)\b", re.I)
SERIOUS_ANSWER = ('hey. that sounds serious, and im only a small ghost. please talk to someone real right now, '
                  'a friend or your family. if youre in danger call 112. will you do that?')
