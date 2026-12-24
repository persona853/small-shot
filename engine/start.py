"""Starts everything."""
import os
import sys

from . import rules

HERE = rules.HERE
MEMORY = os.path.join(HERE, 'smallshot.shot')


def chat(brain):
    """Only the brain, in the terminal."""
    from .ghost import Ghost
    Ghost(brain)._happens('start')
    try:
        while True:
            t = input('you: ')
            if t.strip().lower() in ('/bye', '/exit', '/quit'):
                break
            print('small shot:', brain.answer(t))
            brain.dream(.05)
    except (EOFError, KeyboardInterrupt):
        print()
    brain.save()


def install():
    """Puts it in the menu and on the desktop (Linux)."""
    text = ('[Desktop Entry]\nType=Application\nName=Small Shot\nComment=A little ghost for your desktop\n'
            'Exec=%s "%s"\nIcon=%s\nTerminal=false\nCategories=Amusement;\n' % (
                sys.executable, os.path.join(HERE, 'smallshot.py'), os.path.join(HERE, 'faces', 'look_c.png')))
    home = os.path.expanduser('~')
    menu = os.path.join(home, '.local/share/applications')
    os.makedirs(menu, exist_ok=True)
    for d in (menu, os.path.join(home, 'Desktop'), os.path.join(home, 'Scrivania')):
        if os.path.isdir(d):
            p = os.path.join(d, 'smallshot.desktop')
            with open(p, 'w', encoding='utf-8') as f:
                f.write(text)
            os.chmod(p, 0o755)
            print('wrote', p)


def alone():
    """Only one at a time, or they would fight over the memory file."""
    try:
        import fcntl
        f = open(os.path.join(HERE, '.lock'), 'w')
        fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
        return f
    except ImportError:
        return True
    except OSError:
        return None


def main():
    if '--install' in sys.argv:
        return install()
    lock = alone()
    if not lock:
        return print('it is already running')
    r = rules.load()
    if r[0] == 'error':
        return print('Fix this first:', r[1])
    import brain as thinking
    brain = thinking.Brain(MEMORY)
    if '--chat' in sys.argv:
        return chat(brain)
    try:
        import tkinter  # noqa: F401
    except ImportError:
        return print('It needs tkinter. On Linux:  sudo apt install python3-tk')
    import signal
    from .body import Body
    b = Body(brain)
    signal.signal(signal.SIGTERM, lambda *a: b.close())
    try:
        b.r.mainloop()
    except KeyboardInterrupt:
        pass
    b.brain.save()
