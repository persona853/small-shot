"""Collects everything you write in life.py, and loads it again when you save."""
import importlib
import inspect
import os
import sys
import traceback

HERE = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
YOURS = ('settings', 'brain', 'life')          # in this order, because the last ones use the first one

IDEAS, EVENTS, MENU = [], [], []
ALL = (IDEAS, EVENTS, MENU)


def sometimes(often=1, when=None):
    return lambda f: IDEAS.append((often, when, f)) or f


def happens(what):
    return lambda f: EVENTS.append((what, f)) or f


def menu(label, line=False):
    return lambda f: MENU.append((label, line, f)) or f


def owner(entry):
    f = next(x for x in entry if inspect.isfunction(x) and x.__name__ != '<lambda>')
    return f.__module__


def where(e):
    """'life.py line 42: name dance is not defined'"""
    if isinstance(e, SyntaxError):
        return '%s line %s: %s' % (os.path.basename(e.filename or '?'), e.lineno, e.msg)
    at = [f for f in traceback.extract_tb(e.__traceback__) if os.path.basename(f.filename)[:-3] in YOURS]
    place = '%s line %d: ' % (os.path.basename(at[-1].filename), at[-1].lineno) if at else ''
    return place + ('%s: ' % type(e).__name__ if not isinstance(e, NameError) else '') + str(e)


class Watcher:
    """Notices when you save one of your files."""

    def __init__(self):
        self.seen = {n: self.time(n) for n in YOURS}

    def time(self, name):
        try:
            return os.stat(os.path.join(HERE, name + '.py')).st_mtime_ns
        except OSError:
            return 0

    def look(self):
        """Returns None, ('ok', names) or ('error', text)."""
        new = [n for n in YOURS if self.time(n) != self.seen[n]]
        if not new:
            return None
        for n in new:
            self.seen[n] = self.time(n)
        # the ones after a changed file may use it, so they are loaded again too
        return load([n for n in YOURS[YOURS.index(new[0]):] if n != 'brain' or n in new], new)


def load(names=YOURS, changed=()):
    before = [list(l) for l in ALL]
    try:
        for n in names:
            for l in ALL:
                l[:] = [e for e in l if owner(e) != n]
            if n in sys.modules:
                old = dict(vars(sys.modules[n]))
                try:
                    importlib.reload(sys.modules[n])
                except BaseException:
                    vars(sys.modules[n]).clear()
                    vars(sys.modules[n]).update(old)
                    raise
            else:
                importlib.import_module(n)
        return 'ok', list(changed)
    except Exception as e:
        for l, b in zip(ALL, before):
            l[:] = b
        return 'error', where(e)
