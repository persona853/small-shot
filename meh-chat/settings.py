"""Everything you may want to change. Save and start Meh Chat again."""

NAME = 'meh'
MODEL = 'model.meh'

HEAT = 0.7              # 0 = always the same answer, 0.7 = normal, 1.1 = a bit drunk
ANSWER_TRIES = 2        # when a number must be right (battery, time...) and he gets it wrong

REMEMBER = True         # keep the chat for next time (only on this pc, in chat.json)
LOOK_BACK = 2           # how many of the last answers he reads again when he wakes up. More = slower start

# ---- the window
WIDTH, HEIGHT = 440, 500
FONT = 'DejaVu Sans'
FONT_SIZE = 10
BACK = '#15171c'
BOX = '#1f232b'
MINE = '#2b3a55'        # your bubbles
HIS = '#262a33'         # his bubbles
TEXT = '#eceff4'
QUIET = '#8a93a3'
LIGHT = '#ff9f43'       # orange, like the charging light
BLINK_EVERY = (2.5, 6)  # seconds
