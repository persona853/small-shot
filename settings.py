"""All the numbers. Change one, save, and look at the screen."""

# ---- body
SIZE = 1                # 1 = normal, 2 = double, 3 = way too big
WALK_SPEED = 62         # pixels a second
GRAVITY = 1900          # try 300 for the moon
BOUNCE = 0.45           # how much it bounces off the sides of the screen, 0 to 1
THROW_LIMIT = 1500      # the fastest you can throw it

# ---- how fast each animation plays, in pictures a second.
# An animation is a name plus numbers in faces/: walk0.png, walk1.png, walk2.png ...
# Add your own files there and give them a speed here (or don't, then it's 6).
SPEED = {
    'walk': 11, 'held': 6, 'fall': 12, 'sleep': 1.3, 'read': 1.6, 'talk': 9,
    'sit': 2.5, 'sitdown': 2.5, 'sittalk': 7, 'happy': 5,
}

# ---- time, in seconds
SLEEPY_AFTER = 300              # nobody touched the mouse for this long: it lies down
TALKS_EVERY = (420, 1300)       # says something on its own, somewhere between these two
BUBBLE_TIME = 2.4               # the shortest time a speech bubble stays

# ---- how it talks (see brain.py)
ANSWERS = 1.0           # how much it looks for what people answered to something like this
STAYS_ON_TOPIC = 0.7    # how much it looks for lines about the same thing
COPIES = 6              # 2 = mixes everything into nonsense, 20 = mostly repeats whole lines
NEW_THINGS = 0.25       # minus points for a line it copied word for word
SURPRISE = 0.3          # 0 = always the best answer, 1 = a bit crazy
PARROT = 0.25           # when nothing it knows fits this well, it repeats a bit of what you said
TRIES = 24              # how many sentences it writes before it picks one
LONGEST = 24            # words
MAX_LINES = 60000       # how many lines it can remember

# ---- looks
INK = '#202343'
PAPER = '#ffffff'
FONT_SIZE = 11          # the box you type in
