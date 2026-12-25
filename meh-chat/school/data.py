"""Turns lines/ into endless little conversations to learn from. Every time a bit different."""
import os, random, re

HERE = os.path.dirname(os.path.abspath(__file__))
LINES = os.path.join(HERE, '..', 'lines')
DAYS = 'Monday Tuesday Wednesday Thursday Friday Saturday Sunday'.split()
MONTHS = 'January February March April May June July August September October November December'.split()
APPS = ['Firefox', 'Files', 'Terminal', 'Geany', 'Meh Tube', 'Small Shot', 'Frozen Bubble', 'Pingus', 'Doom', 'LBreakout2', 'Dillo', 'Control Centre', 'LibreOffice', 'Calculator', 'Music', 'Thonny', 'OpenTTD', 'SuperTux']
NOT = ['Fortnite', 'Roblox', 'Photoshop', 'Spotify', 'Steam', 'Minecraft', 'Word', 'TikTok', 'WhatsApp', 'Discord', 'Excel', 'Chrome']


def topics(name):
    out = []
    for row in open(os.path.join(LINES, name)):
        row = row.rstrip('\n')
        if row.startswith('# '):
            tag = re.search(r'\[.*\]', row)
            out.append({'tag': tag.group(0) if tag else '', 'ask': [], 'say': []})
        elif row.startswith('? '):
            out[-1]['ask'] = [a.strip() for a in row[2:].split(' | ')]
        elif row.startswith('! '):
            out[-1]['say'].append(re.sub(' +', ' ', row[2:].strip()))
    return out


def pairs(name):
    return [[re.sub(' +', ' ', p.strip()) for p in r.split(' > ', 1)] for r in open(os.path.join(LINES, name)) if ' > ' in r]


def chats():
    return [b.strip().split('\n') for b in open(os.path.join(LINES, '5-chats.txt')).read().split('\n\n') if b.strip()]


def sum_():
    k = random.random()
    a, b = random.randint(1, 99), random.randint(1, 99)
    if k < .3: q, r = f'{a}+{b}', a + b
    elif k < .55: q, r = f'{max(a, b)}-{min(a, b)}', max(a, b) - min(a, b)
    elif k < .8:
        a, b = random.randint(2, 25), random.randint(2, 25); q, r = f'{a}*{b}', a * b
    elif k < .92:
        b, r = random.randint(2, 12), random.randint(2, 30); q = f'{b * r}/{b}'
    else:
        a, b = random.randint(100, 2000), random.randint(100, 2000); q, r = f'{a}+{b}', a + b
    return q, r


def fill():
    h, m = random.randint(5, 22), random.randint(0, 59)
    q, r = sum_()
    um, uh = random.randint(1, 59), random.randint(1, 14)
    return {'b': random.randint(20, 99), 'l': random.randint(1, 19), 't': f'{h:02d}:{m:02d}', 'n': f'{random.choice([23, 0, 1, 2, 3, 4]):02d}:{m:02d}',
            'd': f'{random.choice(DAYS)} {random.randint(1, 28)} {random.choice(MONTHS)} {random.randint(2026, 2030)}', 'm': random.randint(80, 700),
            'f': random.randint(800, 975), 'c': random.randint(31, 74), 'h': random.randint(75, 98), 'g': random.randint(1, 140), 'q': q, 'r': r,
            'u': random.choice([f'{um} Minutes', f'{uh} Hours' if uh > 1 else '1 Hour', (f'{uh} Hours' if uh > 1 else '1 Hour') + f' And {um} Minutes']),
            'a': random.choice(APPS), 'z': random.choice(NOT)}


def human(t):
    """People don't type like books."""
    k = random.random()
    if k < .35: pass
    elif k < .55: t = t[:1].upper() + t[1:]
    elif k < .62: t = t.upper()
    if random.random() < .25: t = t.replace("'", '')
    if random.random() < .22:
        for a, b in (('you are', 'youre'), ('are you', 'r u'), ('your', 'ur'), ('you', 'u'), ('because', 'cuz'), ('what is', 'whats'), ('going to', 'gonna'), ('want to', 'wanna'), ('please', 'pls')):
            if random.random() < .5: t = re.sub(r'\b' + a + r'\b', b, t)
    if random.random() < .12 and len(t) > 5:
        i = random.randrange(1, len(t) - 2); t = t[:i] + t[i + 1] + t[i] + t[i + 2:]        # a typo
    if random.random() < .1: t = random.choice(['yo ', 'bro ', 'meh ', 'hey ', 'dude ', 'ok ']) + t
    if random.random() < .08: t += random.choice([' lol', ' bro', ' pls', ' haha', ' dude'])
    if not re.search(r'[?.!\])]$', t):
        ask = re.match(r'(yo |hey |bro |meh )?(what|how|who|why|when|where|which|can|do|does|is|are|should|will|did|whats)\b', t.lower())
        k = random.random()
        t += ('?' if k < .55 else '??' if k < .62 else '') if ask else ('.' if k < .12 else '!' if k < .2 else '')
    return t


class Lines:
    def __init__(self, extra=()):
        self.units = []
        for f in ('1-himself.txt', '2-life.txt'):
            for t in topics(f):
                self.units += [('talk', t['ask'], s) for s in t['say']]
        for t in topics('4-facts.txt'):
            self.units += [('fact', t, s) for s in t['say']] * 5          # numbers need practice
        for f in ('3-knows.txt', '6-anything.txt'):
            self.units += [('pair', [a], s) for a, s in pairs(f)]
        self.units += [('chat', c, None) for c in chats()] * 2
        self.units += [('pair', [a], s) for a, s in extra]

    def one(self, unit):
        kind, ask, say = unit
        if kind == 'chat':
            return [(human(ask[i]) if '[' not in ask[i] else ask[i], ask[i + 1]) for i in range(0, len(ask) - 1, 2)]
        if kind == 'fact':
            v = fill(); put = lambda t: re.sub(r'\{(\w)\}', lambda m: str(v[m.group(1)]), t)
            q = random.choice(ask['ask']); q = put(q)
            if '{' not in q: q = human(q)
            q = re.sub(r'\b(open|start|launch) (\w)', lambda m: m.group(1) + ' ' + (m.group(2).lower() if random.random() < .7 else m.group(2)), q)
            return [(q + ' ' + put(ask['tag']), put(say))]
        return [(human(random.choice(ask)), say)]

    def round(self):
        """One time through everything, mixed, some of it glued together to longer talks."""
        u = self.units[:]; random.shuffle(u)
        while u:
            talk = self.one(u.pop())
            while u and random.random() < .42 and len(talk) < 5: talk += self.one(u.pop())
            yield talk


if __name__ == '__main__':
    l = Lines(); print(len(l.units), 'units')
    for i, t in zip(range(12), l.round()):
        print('---'); [print('  you:', a, '\n  meh:', b) for a, b in t]
