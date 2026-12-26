# MehBrowse and MehLaunch

a web browser and an app launcher for very old computers. made for Meh, a 2008 Eee PC with a 900 MHz Celeron and 1 GB of RAM.

install or update both, no sudo needed:

    wget -qO- https://github.com/persona853/small-shot/raw/browse/i | sh

they go to `~/.local/bin`, with icons in the menu and on the desktop.

## MehLaunch

paste any link and the site becomes an app:

- it gets a tile with the site's own icon and name
- it opens in its own window, without tabs and address bar
- ads, trackers and cookie banners are blocked
- it has its own cookies, so what you do in one app doesn't follow you into the others
- ☆ bookmarks a page, you find it in the app's menu and in MehLaunch
- right click a tile (or its ⋯) to put it on the desktop, rename, move or remove it

you can paste several links at once, or a whole list. in MehBrowse, the menu has "Add it to MehLaunch as an app".

## MehBrowse

- runs modern JavaScript (QuickJS), with an on/off button for each site
- tabs, bookmarks, forms, ad blocking
- pages you've visited show up right away, while the fresh version loads behind them
- Back and Forward are instant
- youtube links open in MehTube
- works on 32-bit CPUs with SSE2, no SSE3 needed

keys: Ctrl+L address, Ctrl+T new tab, Ctrl+W close tab, Ctrl+D bookmark, Alt+Left back, F5 reload, F11 full screen, Esc stops a stuck script.

## not there yet

video and sound inside pages, live chats, canvas drawings, and very heavy sites like Discord or WhatsApp. sites that check for a known browser can refuse to open. the menu can open a page in Firefox for those.

## what is kept

pictures of visited pages are kept in `~/.cache/mehbrowse`, but not of pages with a password box, pages that say they're private, and forms you sent. "Forget cookies and history" in the menu deletes them all.

to remove everything: delete `~/.local/bin/mehbrowse`, `~/.local/bin/mehlaunch`, `~/.cache/mehbrowse`, `~/.local/share/mehbrowse` and the icons.
