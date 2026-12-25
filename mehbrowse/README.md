# MehBrowse

a web browser for very old computers. made for Meh, a 2008 Eee PC with a 900 MHz Celeron and 1 GB of RAM.

install or update, no sudo needed:

    wget -qO- https://github.com/persona853/small-shot/raw/browse/i | sh

it goes to `~/.local/bin/mehbrowse`, and puts an icon in the menu and on the desktop.

- runs modern JavaScript (QuickJS), with an on/off button for each site
- tabs, bookmarks, forms, ad blocking
- pages you've visited show up right away, while the fresh version loads behind them
- Back and Forward are instant
- youtube links open in MehTube
- works on 32-bit CPUs with SSE2, no SSE3 needed

not there yet: video and sound inside pages, live chats, canvas drawings, and very heavy sites like Discord.
the menu can open a page in Firefox for those.

keys: Ctrl+L address, Ctrl+T new tab, Ctrl+W close tab, Alt+Left back, F5 reload, F11 full screen, Esc stops a stuck script.

pictures of visited pages are kept in `~/.cache/mehbrowse`, but not of pages with a password box, pages that say they're private, and forms you sent. "Forget cookies and history" in the menu deletes them all.

to remove it: delete `~/.local/bin/mehbrowse`, `~/.cache/mehbrowse`, `~/.local/share/mehbrowse` and the MehBrowse icons.
