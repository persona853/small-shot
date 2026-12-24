"""The ghost you get in your functions. This is the list of everything it can do."""
import time

from . import rules


class Ghost:
    def __init__(self, brain, body=None):
        self._brain, self._body = brain, body

    # ---- talking
    def say(self, text):
        """Shows a speech bubble with exactly this."""
        if text:
            self._brain.say(str(text))
            self._body.speak(str(text)) if self._body else print('small shot:', text)

    def talk(self, about=''):
        """Makes up a sentence, from what it learned."""
        text = self._brain.speak(about.lower()) if about else self._brain.think() or self._brain.think()
        self.say(text)
        return text

    def react(self, event):
        """Says what you taught it for this moment, or nothing."""
        text = self._brain.react(event)
        if not self.is_quiet:
            self.say(text)
        return text

    def greet(self):
        self.say(self._brain.hello())

    def quiet(self, minutes):
        """It still answers, but says nothing on its own. 0 = it can talk again."""
        if self._body:
            self._body.quiet_until = time.time() + minutes * 60

    def look_happy(self, seconds):
        if self._body:
            self._body.happy_until, self._body.talk_until = time.time() + seconds, 0

    @property
    def heard(self):
        """What you typed last."""
        return self._brain.heard

    @property
    def said(self):
        return self._brain.said

    @property
    def is_quiet(self):
        return bool(self._body) and self._body.quiet_until > time.time()

    # ---- what it knows
    @property
    def memory(self):
        self._brain.changed = True
        return self._brain.memory

    @property
    def words(self):
        return self._brain.how_many_words()

    @property
    def days(self):
        return int((time.time() - self._brain.born) / 86400)

    @property
    def away_days(self):
        return (time.time() - self._brain.last_seen) / 86400

    def learn(self, text, after=''):
        """Teaches it a line, as the answer to `after`."""
        self._brain.learn(text, after.lower())

    def forget(self, word):
        """Forgets every line with that word."""
        return self._brain.forget(word)

    # ---- what it does. Inside life.py, yield these.
    def do(self, thing):
        """Starts a function from life.py right now."""
        if self._body:
            self._body.start(thing)

    def _step(self, name, *a):
        return getattr(self._body, 'step_' + name)(*a) if self._body else 0

    def walk(self, pixels):
        return self._step('walk', self.x + pixels)

    def walk_to(self, x):
        return self._step('walk', x)

    def stand(self, seconds):
        return self._step('play', 'look', seconds)

    def sit(self, seconds):
        return self._step('play', 'sit', seconds)

    def play(self, name, seconds):
        return self._step('play', name, seconds)

    def hop(self):
        return self._step('hop')

    def jump_on(self, window):
        return self._step('jump', window)

    def jump_down(self):
        return self._step('down')

    def sleep(self):
        return self._step('sleep')

    def wake(self):
        if self._body:
            self._body.wake()

    # ---- what it sees
    @property
    def x(self):
        return self._body.x if self._body else 0

    @property
    def y(self):
        return self._body.y if self._body else 0

    @property
    def screen(self):
        return self._body.area if self._body else (0, 0, 1024, 600)

    @property
    def mouse(self):
        return self._body.pointer if self._body else (0, 0)

    @property
    def on_window(self):
        return bool(self._body) and self._body.on is not None

    @property
    def near_windows(self):
        return self._body.near() if self._body else []

    @property
    def asleep(self):
        return bool(self._body) and self._body.mode == 'sleep'

    @property
    def slept_minutes(self):
        return (time.time() - self._body.slept) / 60 if self._body else 0

    @property
    def hour(self):
        return time.localtime().tm_hour

    # ---- windows and files
    @property
    def clipboard(self):
        return self._body.clipboard() if self._body else ''

    def read(self, text):
        """Shows it a text to learn from."""
        if self._body:
            self._body.read(text)
        else:
            for _ in self._brain.show(text):
                pass

    def open_box(self):
        self._body and self._body.open_box()

    def choose_file(self):
        self._body and self._body.choose_file()

    def open_memories(self):
        self._body and self._body.memories()

    def save_copy(self):
        self._body and self._body.copy()

    def close(self):
        self._body and self._body.close()

    # ---- used by the engine
    def _happens(self, what):
        """Runs your @happens functions."""
        for name, f in list(rules.EVENTS):
            if name == what:
                f(self)
