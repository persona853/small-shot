"""The window behind 'What it learned'."""

import settings


def open_memories(body):
    tk, w = body.tk, body.tk.Toplevel(body.r)
    ink, paper = settings.INK, settings.PAPER
    w.title('What it learned')
    w.config(bg=paper, padx=14, pady=12)
    head = tk.Label(w, bg=paper, fg=ink, font=body.font, anchor='w')
    head.pack(fill='x')
    find = tk.Entry(w, bg=paper, fg=ink, insertbackground=ink, relief='solid', bd=1, font=body.font)
    find.pack(fill='x', pady=(10, 0), ipady=4)
    f = tk.Frame(w, bg=paper)
    f.pack(fill='both', expand=True, pady=10)
    bar = tk.Scrollbar(f)
    bar.pack(side='right', fill='y')
    lb = tk.Listbox(f, width=66, height=13, bd=1, relief='solid', highlightthickness=0, bg=paper, fg=ink, selectmode='extended',
                    selectbackground=ink, selectforeground=paper, yscrollcommand=bar.set, activestyle='none')
    lb.pack(fill='both', expand=True)
    bar.config(command=lb.yview)
    shown = []

    def fill(e=None):
        b, q = body.brain, find.get().lower().strip()
        shown[:] = [n for n in range(len(b.lines) - 1, -1, -1) if q in b.lines[n] or q in b.before[n]][:3000]
        lb.delete(0, 'end')
        for n in shown:
            lb.insert('end', ' ' + (b.before[n][-40:] + '  >  ' if b.before[n] else '') + b.lines[n])
        d = body.ghost.days
        head.config(text='%d words, %d lines, %s old. Newest on top, type to search.' % (
            b.how_many_words(), len(b.lines), 'less than a day' if d < 1 else '1 day' if d == 1 else '%d days' % d))

    def forget():
        gone = [shown[i] for i in lb.curselection()]
        if gone:
            body.brain.forget(gone)
            fill()
    find.bind('<KeyRelease>', fill)
    for text, what, side in (('Forget these', forget, 'left'), ('Close', w.destroy, 'right')):
        tk.Button(w, text=text, command=what, bg=paper, fg=ink, relief='solid', bd=1, padx=10, pady=4).pack(side=side)
    fill()
    find.focus_set()
