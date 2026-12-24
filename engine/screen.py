"""Everything that is different on Linux and Windows."""
import sys


class Screen:
    """Asks the system where your windows are. It needs that to walk on them.
    It only reads their position and size, never what is inside."""

    def __init__(self):
        self.kind = None
        try:
            if sys.platform.startswith('win'):
                self._windows()
            elif sys.platform != 'darwin':
                self._x11()
        except Exception as e:                      # then it just stays on the floor
            print('no window positions:', e)

    # ---- Linux
    def _x11(self):
        import ctypes as C
        import ctypes.util as U
        self.C = C
        X = self.X = C.CDLL(U.find_library('X11') or 'libX11.so.6')
        P, L, I = C.c_void_p, C.c_ulong, C.c_int
        X.XOpenDisplay.restype, X.XOpenDisplay.argtypes = P, [C.c_char_p]
        X.XDefaultRootWindow.restype, X.XDefaultRootWindow.argtypes = L, [P]
        X.XInternAtom.restype, X.XInternAtom.argtypes = L, [P, C.c_char_p, I]
        X.XGetWindowProperty.argtypes = [P, L, L, C.c_long, C.c_long, I, L, C.POINTER(L), C.POINTER(I),
                                         C.POINTER(L), C.POINTER(L), C.POINTER(P)]
        X.XGetGeometry.argtypes = [P, L, C.POINTER(L)] + [C.POINTER(I)] * 2 + [C.POINTER(C.c_uint)] * 4
        X.XTranslateCoordinates.argtypes = [P, L, L, I, I, C.POINTER(I), C.POINTER(I), C.POINTER(L)]
        X.XQueryTree.argtypes = [P, L, C.POINTER(L), C.POINTER(L), C.POINTER(P), C.POINTER(C.c_uint)]
        X.XSetInputFocus.argtypes = [P, L, I, L]
        X.XFree.argtypes = [P]
        X.XSync.argtypes = [P, I]
        self.d = X.XOpenDisplay(None)
        if not self.d:
            raise RuntimeError('no display')
        # a window can vanish while we ask about it. that is fine, don't crash.
        self._quiet = C.CFUNCTYPE(I, P, P)(lambda d, e: 0)
        X.XSetErrorHandler(self._quiet)
        self.root = X.XDefaultRootWindow(self.d)
        self.atoms = {}

        class Rect(C.Structure):
            _fields_ = [('x', C.c_short), ('y', C.c_short), ('w', C.c_ushort), ('h', C.c_ushort)]
        self.Rect = Rect
        E = self.E = C.CDLL(U.find_library('Xext') or 'libXext.so.6')
        E.XShapeCombineRectangles.argtypes = [P, L, I, I, I, C.POINTER(Rect), I, I, I]
        self.kind = 'x11'
        try:
            S = C.CDLL(U.find_library('Xss') or 'libXss.so.1')

            class Info(C.Structure):
                _fields_ = [('window', L), ('state', I), ('kind', I), ('til', L), ('idle', L), ('mask', L)]
            S.XScreenSaverAllocInfo.restype = C.POINTER(Info)
            S.XScreenSaverQueryInfo.argtypes = [P, L, C.POINTER(Info)]
            self.S, self.info = S, S.XScreenSaverAllocInfo()
        except OSError:
            self.S = None

    def _atom(self, name):
        if name not in self.atoms:
            self.atoms[name] = self.X.XInternAtom(self.d, name.encode(), 0)
        return self.atoms[name]

    def _prop(self, w, name, most=512):
        C = self.C
        t, f, n, rest, p = C.c_ulong(), C.c_int(), C.c_ulong(), C.c_ulong(), C.c_void_p()
        if self.X.XGetWindowProperty(self.d, w, self._atom(name), 0, most, 0, 0, C.byref(t), C.byref(f), C.byref(n),
                                     C.byref(rest), C.byref(p)) or not p:
            return []
        out = list(C.cast(p, C.POINTER(C.c_ulong))[:n.value]) if f.value == 32 else []
        self.X.XFree(p)
        return out

    def _outside(self, w):
        """tkinter puts a second window around each window, and both need the same outline."""
        C, out = self.C, []
        while w and w != self.root and len(out) < 5:
            out.append(w)
            r, p, kids, n = C.c_ulong(), C.c_ulong(), C.c_void_p(), C.c_uint()
            if not self.X.XQueryTree(self.d, w, C.byref(r), C.byref(p), C.byref(kids), C.byref(n)):
                break
            if kids:
                self.X.XFree(kids)
            w = p.value
        return out

    def shape(self, top, rects):
        """Cuts a window into the outline of the ghost, so you can click right next to it."""
        if self.kind != 'x11':
            return
        a = (self.Rect * len(rects))(*rects)
        for w in self._outside(top.winfo_id()):
            self.E.XShapeCombineRectangles(self.d, w, 0, 0, 0, a, len(rects), 0, 0)
        self.X.XSync(self.d, 0)

    def focus(self, top):
        """Makes your typing go to its text box. tkinter refuses to do that for windows without a frame."""
        if self.kind == 'x11':
            w = self._outside(top.winfo_id())[-1]
            self.X.XSetInputFocus(self.d, w, 2, 0)
            self.X.XSync(self.d, 0)

    # ---- Windows
    def _windows(self):
        import ctypes as C
        from ctypes import wintypes as W
        self.C, self.W, self.u = C, W, C.windll.user32
        self.kind = 'win'

    # ---- both
    def windows(self):
        """[(id, x, y, width, height, fullscreen)], the one in front comes first."""
        try:
            return self._list_x11() if self.kind == 'x11' else self._list_win() if self.kind == 'win' else []
        except Exception:
            return []

    def _list_x11(self):
        C, X, out = self.C, self.X, []
        desk = (self._prop(self.root, '_NET_CURRENT_DESKTOP') or [0])[0]
        for w in reversed(self._prop(self.root, '_NET_CLIENT_LIST_STACKING') or self._prop(self.root, '_NET_CLIENT_LIST')):
            st = self._prop(w, '_NET_WM_STATE')
            kind = self._prop(w, '_NET_WM_WINDOW_TYPE')
            if self._atom('_NET_WM_STATE_HIDDEN') in st or any(self._atom('_NET_WM_WINDOW_TYPE_' + k) in kind for k in ('DOCK', 'DESKTOP')):
                continue
            on = (self._prop(w, '_NET_WM_DESKTOP') or [desk])[0]
            if on != desk and on & 0xffffffff != 0xffffffff:
                continue
            r, c = C.c_ulong(), C.c_ulong()
            x, y, ax, ay = C.c_int(), C.c_int(), C.c_int(), C.c_int()
            ww, hh, bw, dp = C.c_uint(), C.c_uint(), C.c_uint(), C.c_uint()
            if not X.XGetGeometry(self.d, w, *map(C.byref, (r, x, y, ww, hh, bw, dp))):
                continue
            X.XTranslateCoordinates(self.d, w, self.root, 0, 0, C.byref(ax), C.byref(ay), C.byref(c))
            f = (self._prop(w, '_NET_FRAME_EXTENTS') + [0] * 4)[:4]
            out.append((w, ax.value - f[0], ay.value - f[2], ww.value + f[0] + f[1], hh.value + f[2] + f[3],
                        self._atom('_NET_WM_STATE_FULLSCREEN') in st))
        return out

    def _list_win(self):
        C, W, u, out = self.C, self.W, self.u, []

        def one(h, _):
            if u.IsWindowVisible(h) and not u.IsIconic(h) and u.GetWindowTextLengthW(h):
                name = C.create_unicode_buffer(64)
                u.GetClassNameW(h, name, 64)
                hid = C.c_int(0)
                C.windll.dwmapi.DwmGetWindowAttribute(W.HWND(h), 14, C.byref(hid), 4)
                if name.value not in ('Progman', 'WorkerW', 'Shell_TrayWnd', 'TkTopLevel') and not hid.value:
                    r = W.RECT()
                    u.GetWindowRect(W.HWND(h), C.byref(r))
                    big = r.left <= 0 and r.top <= 0 and r.right >= u.GetSystemMetrics(0) and r.bottom >= u.GetSystemMetrics(1)
                    zoomed = u.IsZoomed(h)
                    out.append((h, r.left + 7, r.top, r.right - r.left - 14, r.bottom - r.top, big and not zoomed))
            return True
        cb = C.WINFUNCTYPE(C.c_bool, W.HWND, W.LPARAM)(one)
        u.EnumWindows(cb, 0)
        return out

    def area(self, root):
        """The part of the screen without the taskbar: left, top, right, bottom."""
        w, h = root.winfo_screenwidth(), root.winfo_screenheight()
        try:
            if self.kind == 'x11':
                a = self._prop(self.root, '_NET_WORKAREA')[:4]
                if len(a) == 4 and a[2] > 200 and a[3] > 200:
                    return a[0], a[1], a[0] + a[2], a[1] + a[3]
            if self.kind == 'win':
                r = self.W.RECT()
                self.u.SystemParametersInfoW(0x30, 0, self.C.byref(r), 0)
                return r.left, r.top, r.right, r.bottom
        except Exception:
            pass
        return 0, 0, w, h

    def idle(self):
        """Seconds since you last touched the mouse or the keyboard. None = no idea."""
        if self.kind == 'x11' and self.S:
            self.S.XScreenSaverQueryInfo(self.d, self.root, self.info)
            return self.info.contents.idle / 1000
        if self.kind == 'win':
            class Last(self.C.Structure):
                _fields_ = [('size', self.C.c_uint), ('time', self.C.c_uint)]
            l = Last(8, 0)
            self.u.GetLastInputInfo(self.C.byref(l))
            return ((self.C.windll.kernel32.GetTickCount() - l.time) & 0xffffffff) / 1000
        return None
