"""
What it does all day.

A thing to do is a function with yield in it. Each yield waits until that step is done:

    @sometimes(2)                       2 = how often, compared to the others
    def dance(ghost):
        yield ghost.play("dance", 3)    plays faces/dance0.png, dance1.png ... for 3 seconds
        yield ghost.walk(200)           walks 200 pixels to the right (-200 = left)
        yield 1.5                       does nothing for 1.5 seconds
        yield ghost.hop()

Steps you can yield:
    ghost.walk(pixels)      ghost.walk_to(x)        ghost.hop()
    ghost.stand(seconds)    ghost.sit(seconds)      ghost.play(name, seconds)
    ghost.jump_on(window)   ghost.jump_down()       ghost.sleep()

Talking:
    ghost.talk("pizza")     makes up a sentence about pizza, from what it learned
    ghost.react("thrown")   says what you taught it for that moment
    ghost.say("hi")         says exactly this. It didn't learn it, so that's cheating.
    ghost.memory            a normal dict that is saved forever. Put anything in it.

Things you can look at:
    ghost.x, ghost.y        where its feet are
    ghost.on_window         True if it stands on one of your windows
    ghost.near_windows      windows it could jump on right now
    ghost.screen            (left, top, right, bottom)
    ghost.mouse             (x, y)
    ghost.hour              0 to 23
    ghost.words, .days      how many words it knows, how old it is

If you grab it, or the window under it disappears, it stops what it was doing.
"""
import random

from engine import happens, menu, sometimes

pick = random.choice


# ------------------------------------------------- what it feels like doing --
@sometimes(3)
def look_around(ghost):
    yield ghost.stand(random.uniform(8, 40))


@sometimes(3)
def wander(ghost):
    yield ghost.walk(pick([-1, 1]) * random.randint(60, 420))
    yield ghost.stand(random.uniform(4, 16))


@sometimes(8, when=lambda ghost: ghost.on_window)
def sit_on_the_edge(ghost):
    yield ghost.sit(random.uniform(25, 120))


@sometimes(5, when=lambda ghost: ghost.near_windows)
def climb(ghost):
    yield ghost.jump_on(pick(ghost.near_windows))
    yield ghost.stand(random.uniform(2, 7))


@sometimes(1, when=lambda ghost: ghost.on_window)
def go_down(ghost):
    yield ghost.jump_down()
    yield ghost.stand(3)


# --------------------------------- things it only does when something asks it to --
def hop(ghost):
    yield 0.4
    yield ghost.hop()


def come_here(ghost):
    yield ghost.walk_to(ghost.mouse[0])


def lie_down(ghost):
    yield 2.5
    yield ghost.sleep()


# ----------------------------------------------------- when something happens --
# react() has no words of its own. The first time it says nothing. Type something within
# a minute after it happened, and next time it knows what to say.
@happens("start")
def start(ghost):
    ghost.greet()                   # says what you usually say first


@happens("thrown")
def thrown(ghost):
    ghost.react("thrown")


@happens("window closed")
def window_closed(ghost):
    ghost.react("window closed")


@happens("woke up")
def woke_up(ghost):
    if ghost.slept_minutes > 15:
        ghost.react("woke up")


@happens("picked up")
def picked_up(ghost):
    pass                            # your turn


@happens("good")                    # you clicked its speech bubble
def good(ghost):
    ghost.look_happy(2)


@happens("bad")                     # you right clicked its speech bubble
def bad(ghost):
    ghost.do(shrink)


def shrink(ghost):
    yield ghost.play("land", 1.2)


# ---------------------------------------------------------- right click menu --
@menu("Talk")
def talk(ghost):
    ghost.open_box()


@menu("Say something")
def say_something(ghost):
    ghost.talk()


@menu("Show it a file...")
def show_file(ghost):
    ghost.choose_file()


@menu("Read what I copied")
def read_copied(ghost):
    ghost.read(ghost.clipboard)


@menu("What it learned...")
def memories(ghost):
    ghost.open_memories()


@menu(lambda ghost: "You can talk again" if ghost.is_quiet else "Quiet for an hour", line=True)
def hush(ghost):
    ghost.quiet(0 if ghost.is_quiet else 60)


@menu(lambda ghost: "Wake up" if ghost.asleep else "Go to sleep")
def bed(ghost):
    ghost.wake() if ghost.asleep else ghost.do(lie_down)


@menu("Save a copy of its memory...", line=True)
def copy(ghost):
    ghost.save_copy()


@menu("Close")
def close(ghost):
    ghost.close()
