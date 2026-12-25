"""
The things that must be true. He is a very small brain, so he never has to KNOW his battery or a sum:
this file looks it up and hands it to him in brackets, like   how is your battery [battery 37% charging]

look(text) gives back (what to send to the brain, the number that must be in his answer, a sure answer)
or a function result for "open ...". Add your own: write a function, put it in ALL.
"""
import ast
import glob
import operator
import os
import random
import re
import shlex
import subprocess
import time

HERE = os.path.dirname(os.path.abspath(__file__))


def read(path, other=''):
    try:
        with open(path) as f:
            return f.read().strip()
    except (OSError, UnicodeDecodeError):
        return other


def load_lines():
    """lines/4-facts.txt: the same lines he learned are the sure answers when he fails."""
    out, name = {}, None
    for row in read(os.path.join(HERE, 'lines', '4-facts.txt')).splitlines():
        if row.startswith('# '):
            name = row[2:].split(' [')[0]
            out[name] = []
        elif row.startswith('! ') and name:
            out[name].append(row[2:])
    return out


LINES = load_lines()


def sure(name, **k):
    text = random.choice(LINES.get(name) or ['{' + next(iter(k)) + '}'])
    for a, b in k.items():
        text = text.replace('{' + a + '}', str(b))
    return text


# ---------------------------------------------------------------- his body

def battery():
    """(percent, 'Charging' / 'Discharging' / 'Full' ...) or None"""
    for b in sorted(glob.glob('/sys/class/power_supply/BAT*')):
        p = read(b + '/capacity')
        if not p:
            now, full = [read(b + '/' + n + '_now') or read(b + '/energy_now') for n in ['charge']][0], read(b + '/charge_full') or read(b + '/energy_full')
            if not (now and full):
                continue
            p = 100 * int(now) // max(1, int(full))
        return min(100, int(p)), read(b + '/status', 'Unknown')


def memory():
    m = {l.split(':')[0]: int(l.split()[1]) // 1024 for l in read('/proc/meminfo').splitlines() if ':' in l and l.split()[1].isdigit()}
    return m.get('MemTotal', 1) - m.get('MemAvailable', m.get('MemFree', 0)), m.get('MemTotal', 1)


def heat():
    t = [int(read(z, '0') or 0) for z in glob.glob('/sys/class/thermal/thermal_zone*/temp') + glob.glob('/sys/class/hwmon/hwmon*/temp1_input')]
    t = [v // 1000 for v in t if 5000 < v < 120000]
    return max(t) if t else None


def uptime():
    m = int(float(read('/proc/uptime', '0').split()[0]) // 60)
    if m < 60:
        return '%d Minutes' % m if m != 1 else '1 Minute'
    h, m = divmod(m, 60)
    return ('%d Hours' % h if h != 1 else '1 Hour') + (' And %d Minutes' % m if m else '')


# ---------------------------------------------------------------- sums

OPS = {ast.Add: operator.add, ast.Sub: operator.sub, ast.Mult: operator.mul, ast.Div: operator.truediv,
       ast.Mod: operator.mod, ast.Pow: operator.pow, ast.FloorDiv: operator.floordiv, ast.USub: operator.neg}


def work_out(text):
    def go(n):
        if isinstance(n, ast.Expression):
            return go(n.body)
        if isinstance(n, ast.Constant) and isinstance(n.value, (int, float)):
            return n.value
        if isinstance(n, ast.UnaryOp) and type(n.op) in OPS:
            return OPS[type(n.op)](go(n.operand))
        if isinstance(n, ast.BinOp) and type(n.op) in OPS:
            a, b = go(n.left), go(n.right)
            if isinstance(n.op, ast.Pow) and (abs(b) > 20 or abs(a) > 1000):
                raise ValueError
            return OPS[type(n.op)](a, b)
        raise ValueError
    v = go(ast.parse(text, mode='eval'))
    if isinstance(v, float):
        v = round(v, 3)
        v = int(v) if v == int(v) else v
    return v


# ---------------------------------------------------------------- opening things

def programs():
    out = {}
    for folder in ('/usr/share/applications', os.path.expanduser('~/.local/share/applications'), os.path.expanduser('~/Desktop')):
        for f in glob.glob(folder + '/*.desktop'):
            t = read(f)
            name, cmd = re.search(r'^Name=(.+)$', t, re.M), re.search(r'^Exec=(.+)$', t, re.M)
            if name and cmd and 'NoDisplay=true' not in t:
                out[name.group(1).strip()] = (re.sub(r'\s*%[a-zA-Z]', '', cmd.group(1)).strip(), 'Terminal=true' in t)
    return out


SHORT = {'files': 'file manager', 'browser': 'firefox', 'internet': 'firefox', 'doom': 'chocolate', 'youtube': 'meh tube',
         'ghost': 'small shot', 'music': 'player', 'settings': 'control centre', 'text editor': 'geany'}


def find_program(want):
    want = want.lower().strip(' .!?"\'')
    all_ = programs()
    for w in (want, SHORT.get(want, '')):
        if not w:
            continue
        exact = [n for n in all_ if n.lower() == w]
        close = [n for n in all_ if n.lower().startswith(w)] + [n for n in all_ if w in n.lower()]
        if exact or close:
            n = (exact or close)[0]
            return n, all_[n]
    if want in ('files', 'my files', 'folder', 'home'):
        return 'Files', ('xdg-open ' + shlex.quote(os.path.expanduser('~')), False)
    if want == 'terminal':
        return 'Terminal', ('x-terminal-emulator', False)


def launch(cmd, in_terminal):
    parts = shlex.split(cmd)
    subprocess.Popen((['x-terminal-emulator', '-e'] if in_terminal else []) + parts, stdin=subprocess.DEVNULL,
                     stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, start_new_session=True, cwd=os.path.expanduser('~'))


# ---------------------------------------------------------------- which question is it?

def ask_battery(t):
    if not re.search(r'\b(battery|charging|percentage)\b', t) or re.search(r'\b(new|buy|dead|replace|good|sucks|why)\b', t):
        return
    b = battery()
    if not b:
        return
    p, s = b
    if s == 'Full' or (p >= 100 and s != 'Discharging'):
        return '[battery 100% full]', '100', sure('battery full')
    if s == 'Charging':
        return '[battery %d%% charging]' % p, str(p), sure('battery charging', b=p)
    return '[battery %d%% not charging]' % p, str(p), sure('battery low' if p < 20 else 'battery fine', b=p, l=p)


def ask_time(t):
    if not re.search(r"\b(what'?s? (is )?the time|what time|time is it|is it late|should i (go to )?(sleep|bed))\b", t) and t.strip(' ?!.') not in ('time', 'the time'):
        return
    now = time.strftime('%H:%M')
    night = time.localtime().tm_hour < 5 or time.localtime().tm_hour >= 23
    return '[time %s%s]' % (now, ' night' if night else ''), now, sure('time night' if night else 'time', n=now, t=now)


def ask_date(t):
    if not re.search(r"\b(what day|what'?s? (is )?the date|which day|today'?s date)\b", t) and t.strip(' ?!.') != 'date':
        return
    d = '%s %d %s %d' % (['Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday', 'Sunday'][time.localtime().tm_wday], time.localtime().tm_mday,
                         ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'][time.localtime().tm_mon - 1], time.localtime().tm_year)
    return '[date %s]' % d, d, sure('date', d=d)


def ask_memory(t):
    if not re.search(r'\b(ram|memory)\b', t) or re.search(r'\b(what is|what does|buy|more)\b', t):
        if not re.search(r"\bwhy (are you|is everything|r u) so slow\b", t):
            return
        used, all_ = memory()
        if used < all_ * 0.8:
            return
    used, all_ = memory()
    full = used > all_ * 0.8
    tag = '[memory %d of %d MB used%s]' % (used, all_, ', almost full' if full else '')
    return tag, str(used), sure('memory full' if full else 'memory fine', f=used, m=used).replace('989', str(all_))


def ask_heat(t):
    if not re.search(r'\b(temperature|overheating|how hot are (you|u)|are (you|u) (too )?hot|warm in there)\b', t):
        return
    h = heat()
    if h is None:
        return
    hot = h >= 75
    return '[heat %d C%s]' % (h, ', too hot' if hot else ''), str(h), sure('heat hot' if hot else 'heat fine', h=h, c=h)


def ask_uptime(t):
    if not re.search(r'\b(uptime|how long have (you|u) been (on|awake|up)|how long are (you|u) (on|awake)|when did i turn (you|u) on)\b', t):
        return
    u = uptime()
    return '[on for %s]' % u, u.split()[0], sure('uptime', u=u)


def ask_disk(t):
    if not re.search(r'\b(space|storage|disk full)\b', t) or re.search(r'\b(outer|space ship|about space|in space|planet|star)\b', t):
        return
    s = os.statvfs(os.path.expanduser('~'))
    g = s.f_bavail * s.f_frsize // 10 ** 9
    return '[disk %d GB free]' % g, str(g), sure('disk', g=g)


def ask_sum(t):
    m = re.search(r'(?<![\w.])[-(]*\d[\d\s.()+\-*/x%^]*[+\-*/x%^][\d\s.()+\-*/x%^]*\d\)*(?![\w])', t)
    q = m.group(0) if m else None
    if not q:
        w = re.search(r'(\d+(?:\.\d+)?)\s*(plus|minus|times|divided by)\s*(\d+(?:\.\d+)?)', t)
        if not w:
            return
        q = w.group(1) + {'plus': '+', 'minus': '-', 'times': '*', 'divided by': '/'}[w.group(2)] + w.group(3)
    if not re.search(r'[+*/x%^]| - ', q) and not re.search(r"\b(what|whats|how much|calculate|minus)\b", t):
        return                      # "5-6 years" is not a sum
    q = re.sub(r'\s+', '', q)
    if re.fullmatch(r'\d{1,4}[-/]\d{1,2}([-/]\d{1,4})?', q) and '/' in q and q.count('/') == 2:
        return                      # that was a date
    try:
        r = work_out(q.replace('x', '*').replace('^', '**'))
    except ZeroDivisionError:
        return None, None, 'You Cannot Divide By Zero. Not Even Me. I Tried.'
    except (ValueError, SyntaxError, OverflowError, MemoryError, TypeError, RecursionError):
        return
    if len(str(r)) > 18:
        return None, None, 'That Number Is Bigger Than My Disk. Be Reasonable.'
    return '[math %s = %s]' % (q, r), str(r), sure('math', q=q, r=r)


def ask_open(t):
    m = re.match(r"^(?:hey |yo |ok )?(?:meh[, ]+)?(?:can you |could you |please |pls )?(?:open|start|launch|run)\s+(?:the |my |up )?(.{2,40}?)(?: please| pls| for me)?[ ?!.]*$", t)
    if not m or re.search(r'\b(another|30|a new tab|tab)\b', m.group(1)):
        return
    want = m.group(1)
    p = find_program(want)
    if not p:
        name = want.title()
        return '[cannot find %s]' % name, name.split()[0], sure('cannot open', z=name)
    name, (cmd, term) = p
    try:
        launch(cmd, term)
    except (OSError, ValueError):
        return '[cannot find %s]' % name, name.split()[0], sure('cannot open', z=name)
    return '[opened %s]' % name, name.split()[0], sure('opened', a=name)


ALL = [ask_open, ask_sum, ask_battery, ask_time, ask_date, ask_heat, ask_uptime, ask_memory, ask_disk]

DARK = re.compile(r"\b(kill myself|killing myself|suicid\w*|end my life|want to die|wanna die|hurt myself|harm myself|cut myself|no reason to live|better off dead|uccidermi|ammazzarmi|voglio morire|matarme|quiero morir|suizid|mich umbringen|me tuer|me suicider|me matar)\b")
SERIOUS = ("I'm stopping the act for a moment, because this matters. I'm only a very small program and I can't help with this the way "
           "a person can. Please talk to someone you trust right now, or call a helpline or your local emergency number. "
           "If you're in danger, call them first. You don't have to have the right words.")


def look(text):
    t = text.lower().replace('’', "'")
    if DARK.search(t):
        return None, None, SERIOUS
    for f in ALL:
        r = f(t)
        if r:
            tag, must, answer = r
            return (text + ' ' + tag if tag else None), must, answer
    return text, None, None
