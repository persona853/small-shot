"""Reads the PNG files in faces/ and finds their outline, so clicks next to the ghost go through."""
import base64
import marshal
import os
import struct
import zlib

import settings

FACES = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), 'faces')
FEET = 12                       # the feet are this many pixels above the bottom of each picture


def read_png(data):
    """A small PNG reader. Returns width, height and rows of (r, g, b, a) bytes."""
    if data[:8] != b'\x89PNG\r\n\x1a\n':
        raise ValueError('not a PNG file')
    pos, body, pal, clear = 8, b'', b'', b''
    while pos < len(data):
        n, kind = struct.unpack('>I4s', data[pos:pos + 8])
        part = data[pos + 8:pos + 8 + n]
        if kind == b'IHDR':
            w, h, bits, colour, _, _, woven = struct.unpack('>IIBBBBB', part)
        elif kind == b'PLTE':
            pal = part
        elif kind == b'tRNS':
            clear = part
        elif kind == b'IDAT':
            body += part
        pos += n + 12
    if woven or bits == 16:
        raise ValueError('save it as a normal 8 bit PNG, not interlaced')
    many = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[colour]
    size, step = (w * many * bits + 7) // 8, max(1, many * bits // 8)
    raw, rows, old = zlib.decompress(body), [], bytearray(size)
    for y in range(h):
        kind, row = raw[y * (size + 1)], bytearray(raw[y * (size + 1) + 1:(y + 1) * (size + 1)])
        if kind == 1:
            for i in range(step, size):
                row[i] = (row[i] + row[i - step]) & 255
        elif kind == 2:
            for i in range(size):
                row[i] = (row[i] + old[i]) & 255
        elif kind == 3:
            for i in range(size):
                row[i] = (row[i] + ((row[i - step] if i >= step else 0) + old[i]) // 2) & 255
        elif kind == 4:
            for i in range(size):
                a, b, c = row[i - step] if i >= step else 0, old[i], old[i - step] if i >= step else 0
                p, q, r = abs(b - c), abs(a - c), abs(a + b - 2 * c)
                row[i] = (row[i] + (a if p <= q and p <= r else b if q <= r else c)) & 255
        old = row
        if bits < 8:
            mask = (1 << bits) - 1
            row = bytes((row[i * bits // 8] >> (8 - bits - i * bits % 8)) & mask for i in range(w * many))
            if colour == 0:
                row = bytes(v * 255 // mask for v in row)
        rows.append(bytes(row))
    out = []
    if colour == 3:
        clear = clear + b'\xff' * (len(pal) // 3 - len(clear))
        table = [pal[i * 3:i * 3 + 3] + clear[i:i + 1] for i in range(len(pal) // 3)]
        out = [b''.join([table[v] for v in r]) for r in rows]
    else:
        for r in rows:
            q = bytearray(b'\xff' * (w * 4))
            for i in range(3):
                q[i::4] = r[(i if many > 2 else 0)::many]
            if many in (2, 4):
                q[3::4] = r[many - 1::many]
            out.append(bytes(q))
    return w, h, out


def write_png(w, h, rows):
    def part(t, d):
        return struct.pack('>I', len(d)) + t + d + struct.pack('>I', zlib.crc32(t + d))
    return (b'\x89PNG\r\n\x1a\n' + part(b'IHDR', struct.pack('>IIBBBBB', w, h, 8, 6, 0, 0, 0)) +
            part(b'IDAT', zlib.compress(b''.join(b'\0' + r for r in rows), 1)) + part(b'IEND', b''))


class Pictures:
    HARD = bytes(0 if v < 110 else 1 for v in range(256))

    def __init__(self, tk):
        self.tk, self.ready, self.files, self.count = tk, {}, {}, {}
        self.store = os.path.join(FACES, '.ready')          # finished work from last time, so it starts faster
        try:
            with open(self.store, 'rb') as f:
                self.old = marshal.load(f)
        except (OSError, ValueError, EOFError, TypeError):
            self.old = {}
        self.new = False
        self.look()

    def look(self):
        """Which drawings are there? Returns True if you changed some."""
        now = {}
        try:
            for f in os.scandir(FACES):
                if f.name.lower().endswith('.png'):
                    s = f.stat()
                    now[f.name[:-4]] = (s.st_mtime_ns, s.st_size)
        except OSError:
            pass
        if now == self.files:
            return False
        for n in self.files:
            if now.get(n) != self.files[n]:
                for left in (False, True):
                    self.ready.pop((n, left), None)
        self.files, self.count = now, {}
        return True

    def frames(self, name):
        """How many pictures an animation has: walk0, walk1, walk2 ..."""
        if name not in self.count:
            n = 0
            while name + str(n) in self.files:
                n += 1
            self.count[name] = n
        return self.count[name]

    def _work(self, name):
        """Hard edges and the outline as rectangles. The result is kept in faces/.ready"""
        k = self.old.get(name)
        if k and k[0] == self.files[name]:
            return k
        with open(os.path.join(FACES, name + '.png'), 'rb') as f:
            w, h, rows = read_png(f.read())
        out, rects, prev = [], [], None
        for y, r in enumerate(rows):
            m = r[3::4].translate(self.HARD)
            q = bytearray(r)
            q[3::4] = m.translate(bytes([0] + [255] * 255))
            out.append(bytes(q))
            runs, x = [], m.find(1)
            while x >= 0:
                e = m.find(0, x)
                e = w if e < 0 else e
                runs.append((x, e - x))
                x = m.find(1, e)
            if runs and runs == prev:
                rects[-len(runs):] = [(a, b, c, d + 1) for a, b, c, d in rects[-len(runs):]]
            else:
                rects += [(x, y, n, 1) for x, n in runs]
            prev = runs
        self.old[name] = k = (self.files[name], w, h, write_png(w, h, out), rects)
        self.new = True
        return k

    def get(self, name, left):
        """(picture, outline, width, height), ready for the screen."""
        k = (name, left)
        if k not in self.ready:
            _, w, h, png, rects = self._work(name)
            img, z = self.tk.PhotoImage(data=base64.b64encode(png)), settings.SIZE
            if left:
                flip = self.tk.PhotoImage(width=w, height=h)
                flip.tk.call(flip, 'copy', img, '-subsample', -1, 1)
                img, rects = flip, [(w - x - n, y, n, t) for x, y, n, t in rects]
            if z > 1:
                img, rects = img.zoom(z), [(x * z, y * z, n * z, t * z) for x, y, n, t in rects]
            self.ready[k] = img, rects, w * z, h * z
        return self.ready[k]

    def save(self):
        if self.new:
            self.new = False
            try:
                with open(self.store, 'wb') as f:
                    marshal.dump({n: v for n, v in self.old.items() if n in self.files}, f)
            except OSError:
                pass
