//! The window: his face at the top, the bubbles, and the box you type in.
//! Talks straight to the X server. Every picture is painted in memory, then only the rows that
//! changed are sent.

use crate::facts::{own_memory, Facts, SERIOUS};
use crate::brain::Dice;
use crate::head::{self, News, To};
use crate::keys::{Key, Keys};
use crate::paint::Paint;
use crate::settings::Settings;
use crate::talk::{self, Next, Pairs, Talk};
use std::os::fd::AsRawFd;
use std::os::unix::net::UnixDatagram;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use x11rb::connection::Connection;
use x11rb::properties::{WmSizeHints};
use x11rb::protocol::{xproto::*, Event};
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

type Fail = Box<dyn std::error::Error>;

x11rb::atom_manager! {
    pub Names: NamesCookie {
        WM_PROTOCOLS, WM_DELETE_WINDOW, _NET_WM_NAME, _NET_WM_ICON, _NET_WM_PID, _NET_ACTIVE_WINDOW,
        UTF8_STRING, CLIPBOARD, TARGETS, MEH_PASTE,
    }
}

#[derive(PartialEq, Clone, Copy)]
enum Look {
    Calm,
    Think,
    Talk,
    Sleep,
    Proud,
}

#[derive(PartialEq, Clone, Copy)]
enum Who {
    Me,
    Him,
    Note,
}

struct Bubble {
    who: Who,
    text: String,
    lines: Vec<String>,
    w: i32,
    h: i32,
    /// the width of the window this was cut for
    cut: i32,
}

/// the sizes, all worked out from the size of the letters
struct Sizes {
    font: f32,
    small: f32,
    line: i32,
    small_line: i32,
    top: i32,
    boxh: i32,
    low: i32,
}

struct Window {
    s: Settings,
    z: Sizes,
    folder: PathBuf,
    p: Paint,
    shown: Vec<u32>,
    c: RustConnection,
    win: u32,
    gc: u32,
    depth: u8,
    n: Names,
    keys: Keys,
    to: Sender<To>,
    news: Receiver<News>,
    facts: Facts,
    dice: Dice,
    // the box
    typed: Vec<char>,
    at: usize,
    mark: Option<usize>,
    slide: f32,
    before: Vec<String>,
    look_up: usize,
    copied: String,
    // the chat
    chat: Vec<Bubble>,
    past: Pairs,
    scroll: i32,
    drag: Option<i32>,
    // him
    look: Look,
    mood: String,
    mouth: bool,
    eyes: bool,
    now: Option<Talk>,
    turn: u32,
    has_brain: bool,
    ready: bool,
    /// the next message is waiting in the box
    hurry: bool,
    speed: String,
    // clocks
    next_blink: Instant,
    calm_at: Option<Instant>,
    touched: Instant,
    caret: Instant,
    focus: bool,
    hot: u8,
    mouse: (i32, i32),
    dirty: bool,
    end: bool,
}

pub fn open(folder: PathBuf, model: PathBuf, door: UnixDatagram) -> Result<(), Fail> {
    let s = Settings::load(&folder);
    let (c, screen) = x11rb::connect(None)?;
    let n = Names::new(&c)?.reply()?;
    let sc = c.setup().roots[screen].clone();
    if sc.root_depth < 24 {
        return Err("the screen has to show 24 bit colors".into());
    }
    let (win, gc) = (c.generate_id()?, c.generate_id()?);
    let (sw, sh) = (sc.width_in_pixels as i32, sc.height_in_pixels as i32);
    let (w, h) = (s.width.min(sw), s.height.min(sh - 70));
    let (x, y) = ((sw - w - 60).max(0), ((sh - h) / 2 - 20).max(0));
    let events = EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY | EventMask::KEY_PRESS | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::LEAVE_WINDOW | EventMask::FOCUS_CHANGE;
    c.create_window(sc.root_depth, win, sc.root, x as i16, y as i16, w as u16, h as u16, 0, WindowClass::INPUT_OUTPUT, 0, &CreateWindowAux::new().event_mask(events).background_pixel(s.back))?;
    c.create_gc(gc, win, &CreateGCAux::new().graphics_exposures(0))?;
    c.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, b"Meh Chat")?;
    c.change_property8(PropMode::REPLACE, win, n._NET_WM_NAME, n.UTF8_STRING, b"Meh Chat")?;
    c.change_property8(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, b"mehchat\0Mehchat\0")?;
    c.change_property32(PropMode::REPLACE, win, n.WM_PROTOCOLS, AtomEnum::ATOM, &[n.WM_DELETE_WINDOW])?;
    c.change_property32(PropMode::REPLACE, win, n._NET_WM_PID, AtomEnum::CARDINAL, &[std::process::id()])?;
    let mut hints = WmSizeHints::new();
    hints.min_size = Some((300, 260));
    hints.position = Some((x11rb::properties::WmSizeHintsSpecification::ProgramSpecified, x, y));
    hints.set_normal_hints(&c, win)?;

    // two bells end the waiting: his head has news, or you started him a second time
    let mut pipe = [0i32; 2];
    unsafe { libc::pipe2(pipe.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) };
    let (to, from_window) = channel();
    let (to_window, news) = channel();
    let has_brain = model.exists();
    let heat = s.heat;
    let head = has_brain.then(|| std::thread::spawn(move || head::run(model, heat, from_window, to_window, || unsafe { libc::write(pipe[1], [1u8].as_ptr() as *const _, 1); })));

    let mut p = Paint::new();
    let font = s.font_size;
    let small = (font * 0.82).max(9.0);
    let line = (font * 1.24).ceil() as i32;
    let small_line = (small * 1.24).ceil() as i32;
    let boxh = line + 18;
    let z = Sizes { font, small, line, small_line, top: 68.max(line + small_line + 36), boxh, low: boxh + small_line + 21 };
    // his face is also the icon
    p.size(64, 64);
    p.px.fill(0);
    face(&mut p, 0, 6, &s, Look::Calm, false, false);
    let icon: Vec<u32> = [64, 64].into_iter().chain(p.px.iter().map(|&v| if v == 0 { 0 } else { v | 0xff00_0000 })).collect();
    c.change_property32(PropMode::REPLACE, win, n._NET_WM_ICON, AtomEnum::CARDINAL, &icon)?;
    p.size(w, h);
    c.map_window(win)?;

    let now = Instant::now();
    let mut me = Window {
        past: if s.remember { talk::load(&folder.join("chat.json")) } else { vec![] },
        facts: Facts::new(&folder),
        s, z, folder, p, shown: vec![], c, win, gc, depth: sc.root_depth, n, keys: Keys::new(), to, news,
        dice: Dice::new(), typed: vec![], at: 0, mark: None, slide: 0.0, before: vec![], look_up: 0, copied: String::new(),
        chat: vec![], scroll: 0, drag: None, look: Look::Think, mood: "waking up".into(), mouth: false, eyes: false,
        now: None, turn: 0, has_brain, ready: false, hurry: false, speed: String::new(), next_blink: now + Duration::from_secs(2), calm_at: None,
        touched: now, caret: now, focus: true, hot: 0, mouse: (-1, -1), dirty: true, end: false,
    };
    me.keys.load(&me.c);
    let from = me.past.len().saturating_sub(30);
    for (you, him) in me.past[from..].to_vec() {
        me.add(Who::Me, you);
        me.add(Who::Him, him);
    }
    if has_brain {
        let short: Pairs = me.past[me.past.len().saturating_sub(me.s.look_back)..].iter().filter(|p| p.0.len() + p.1.len() < 600).cloned().collect();
        if !short.is_empty() {
            let _ = me.to.send(To::Past(short));
        }
    } else {
        me.add(Who::Him, "I Have No Brain Yet. It Is Called model.meh And It Belongs Next To Me.".into());
        me.set(Look::Sleep, "no brain found");
    }
    door.set_nonblocking(true)?;
    me.run(pipe[0], &door)?;
    let _ = me.c.destroy_window(me.win);
    let _ = me.c.flush();
    let _ = me.to.send(To::Bye);
    drop(head); // he stops with the program, no need to wait for the end of his thought
    Ok(())
}

/// The little laptop with the crown
fn face(p: &mut Paint, x: i32, y: i32, s: &Settings, look: Look, blink: bool, mouth: bool) {
    let (x, y, o) = (x as f32, y as f32, s.text);
    let at = |a: f32, b: f32| (x + a, y + b);
    p.poly(&[at(21., 11.), at(19., 1.), at(26., 6.), at(32., 0.), at(38., 6.), at(45., 1.), at(43., 11.)], s.light);
    p.round(x as i32 + 8, y as i32 + 11, 48, 32, 4, o);
    p.round(x as i32 + 10, y as i32 + 13, 44, 28, 2, s.back);
    p.poly(&[at(5., 44.), at(59., 44.), at(63.5, 51.5), at(0.5, 51.5)], o);
    let up = if look == Look::Think { -3.0 } else { 0.0 };
    for e in [23.0, 41.0] {
        if look == Look::Sleep || blink {
            p.line(at(e - 4., 26.), at(e + 4., 26.), 2.0, o);
        } else if look == Look::Proud {
            p.line(at(e - 4., 27.), at(e, 22.), 2.0, o);
            p.line(at(e, 22.), at(e + 4., 27.), 2.0, o);
        } else {
            p.oval(x + e - 3., y + 21. + up, x + e + 3., y + 29. + up, o);
        }
    }
    if look == Look::Talk && mouth {
        p.oval(x + 28., y + 32., x + 36., y + 39., s.light);
    } else if look == Look::Think {
        p.line(at(29., 36.), at(36., 35.), 2.0, o);
    } else {
        for l in [[(27., 34.), (30., 36.5)], [(30., 36.5), (34., 36.5)], [(34., 36.5), (37., 34.)]] {
            p.line(at(l[0].0, l[0].1), at(l[1].0, l[1].1), 2.0, o);
        }
    }
}

impl Window {
    fn run(&mut self, bell: i32, door: &UnixDatagram) -> Result<(), Fail> {
        while !self.end {
            while let Some(e) = self.c.poll_for_event()? {
                self.event(e)?;
            }
            if self.end {
                break;
            }
            if door.recv(&mut [0; 16]).is_ok() {
                self.to_front()?;
            }
            while let Ok(n) = self.news.try_recv() {
                self.heard(n);
            }
            let wait = self.clocks();
            if self.dirty {
                self.dirty = false;
                self.draw();
                self.send()?;
            }
            self.c.flush()?;
            let mut fds = [self.c.stream().as_raw_fd(), bell, door.as_raw_fd()].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
            unsafe {
                libc::poll(fds.as_mut_ptr(), 3, wait.as_millis().clamp(1, 60_000) as i32);
                if fds[1].revents != 0 {
                    libc::read(bell, [0u8; 512].as_mut_ptr() as *mut _, 512);
                }
            }
        }
        Ok(())
    }

    /// Things that happen by themselves. Returns how long it is quiet until the next one
    fn clocks(&mut self) -> Duration {
        let t = Instant::now();
        if t >= self.next_blink {
            self.eyes = !self.eyes && self.look != Look::Talk;
            self.next_blink = t + if self.eyes { Duration::from_millis(140) } else { Duration::from_secs_f32(2.5 + 3.5 * self.dice.next()) };
            self.dirty = true;
        }
        if self.calm_at.map_or(false, |c| t >= c) {
            self.calm_at = None;
            if self.now.is_none() {
                self.set(Look::Calm, "listening");
            }
        }
        if self.now.is_none() && self.ready && self.look != Look::Sleep && t - self.touched > Duration::from_secs(240) {
            self.set(Look::Sleep, "pretending to sleep");
        }
        let mut next = self.next_blink;
        if let Some(c) = self.calm_at {
            next = next.min(c);
        }
        if self.caret_moves() {
            let half = self.caret.elapsed().as_millis() as u64 / 530;
            next = next.min(self.caret + Duration::from_millis((half + 1) * 530 + 5));
            self.dirty = true;
        }
        next.saturating_duration_since(Instant::now()) + Duration::from_millis(1)
    }

    /// the line in the box blinks for 15 seconds, then it stays
    fn caret_moves(&self) -> bool {
        self.focus && self.caret.elapsed() < Duration::from_secs(15)
    }

    fn set(&mut self, look: Look, mood: &str) {
        self.look = look;
        self.mood = mood.into();
        self.dirty = true;
    }

    // ------------------------------------------------------------ talking

    fn say(&mut self) {
        let text: String = self.typed.iter().collect::<String>().trim().to_string();
        if self.now.is_some() {
            // you interrupt him: he stops, then hears the new one
            self.hurry = !text.is_empty();
            return self.quiet();
        }
        if text.is_empty() {
            return;
        }
        self.turn += 1;
        self.typed.clear();
        (self.at, self.mark, self.slide, self.look_up) = (0, None, 0.0, 0);
        self.before.push(text.clone());
        self.touched = Instant::now();
        self.calm_at = None;
        self.add(Who::Me, text.clone());
        let t = Talk::new(&text, self.facts.look(&text));
        let ready_answer = if t.fact.send.is_none() { Some(t.fact.sure.clone()) } else if !self.has_brain { Some(if t.fact.sure.is_empty() { "I Have No Brain Yet. Bring Me model.meh.".into() } else { t.fact.sure.clone() }) } else { None };
        if let Some(s) = &t.fact.send {
            if ready_answer.is_none() {
                let _ = self.to.send(To::Say(self.turn, s.clone()));
            }
        }
        self.now = Some(t);
        match ready_answer {
            Some(a) => self.done(a),
            None => self.set(Look::Think, if self.ready { "thinking very hard" } else { "still waking up" }),
        }
    }

    fn quiet(&mut self) {
        if let Some(n) = &mut self.now {
            n.stopped = true;
            let _ = self.to.send(To::Stop);
        }
    }

    fn fresh(&mut self) {
        (self.now, self.hurry) = (None, false);
        let _ = self.to.send(To::New);
        self.chat.clear();
        self.past.clear();
        self.scroll = 0;
        self.keep();
        self.calm_at = None;
        self.set(Look::Calm, "remembers nothing");
    }

    fn keep(&self) {
        if self.s.remember {
            talk::save(&self.folder.join("chat.json"), &self.past);
        }
    }

    fn heard(&mut self, n: News) {
        self.dirty = true;
        match n {
            News::Ready => {
                self.ready = true;
                if self.now.is_some() {
                    self.set(Look::Think, "thinking very hard");
                } else {
                    self.set(Look::Calm, "listening");
                }
            }
            News::Word(n, _) | News::End { turn: n, .. } if n != self.turn => {}
            News::Word(_, w) => {
                let Some(t) = &mut self.now else { return };
                t.bytes.extend(w);
                if t.live() {
                    let text = t.text();
                    self.show(text);
                }
            }
            News::End { pieces, talking, .. } => {
                let Some(t) = &mut self.now else { return };
                let words = t.text().split_whitespace().count();
                if talking > 0.05 && pieces > 2 {
                    self.speed = format!("{:.1} words a second", words as f32 / talking);
                }
                match t.end() {
                    Next::Again => {
                        let _ = self.to.send(To::Again);
                    }
                    Next::Instead(s) => {
                        let _ = self.to.send(To::Instead(s.clone()));
                        self.done(s);
                    }
                    Next::Done(s) => self.done(s),
                }
            }
            News::Broken(why) => {
                (self.has_brain, self.ready, self.now) = (false, false, None);
                self.add(Who::Note, why);
                self.set(Look::Sleep, "fell over");
            }
        }
    }

    fn show(&mut self, text: String) {
        if text.is_empty() {
            return;
        }
        if self.look != Look::Talk {
            self.set(Look::Talk, "talking");
            self.add(Who::Him, text);
        } else if let Some(b) = self.chat.last_mut() {
            if b.text != text {
                b.text = text;
                b.cut = 0;
                self.mouth = !self.mouth;
            }
        }
        self.dirty = true;
    }

    fn done(&mut self, text: String) {
        let serious = text == SERIOUS;
        self.show(text.clone());
        if let Some(t) = self.now.take() {
            self.past.push((t.you, text));
            self.keep();
        }
        self.touched = Instant::now();
        if serious {
            self.set(Look::Calm, "here");
        } else {
            self.set(Look::Proud, "very pleased with that");
        }
        self.calm_at = Some(self.touched + Duration::from_millis(3500));
        if std::mem::take(&mut self.hurry) {
            self.say();
        }
    }

    fn add(&mut self, who: Who, text: String) {
        self.chat.push(Bubble { who, text, lines: vec![], w: 0, h: 0, cut: 0 });
        self.scroll = 0;
        self.dirty = true;
    }

    // ------------------------------------------------------------ painting

    fn button(&mut self, x1: i32, y: i32, h: i32, text: &str, size: f32, hot: bool) -> i32 {
        let w = self.p.wide(text, size, false).ceil() as i32 + 20;
        let c = if hot { self.s.mine } else { self.s.his };
        self.p.round(x1 - w, y, w, h, 6, c);
        let base = y + (h as f32 / 2.0 + size * 0.36).round() as i32;
        let end = self.p.w;
        self.p.text((x1 - w + 10) as f32, base, text, size, false, self.s.text, 0, end);
        w
    }

    /// where New and Send are: (left, top, right, bottom)
    fn places(&mut self) -> [(i32, i32, i32, i32); 2] {
        let (w, h, z) = (self.p.w, self.p.h, &self.z);
        let (small, font, boxh, low, sl) = (z.small, z.font, z.boxh, z.low, z.small_line);
        let a = self.p.wide("New", small, false).ceil() as i32 + 20;
        let word = if self.now.is_some() { "Stop" } else { "Send" };
        let b = self.p.wide(word, font, false).ceil() as i32 + 20;
        [(w - 12 - a, 14, w - 12, 14 + sl + 10), (w - 17 - b, h - low + 5, w - 17, h - low + boxh - 5)]
    }

    fn view(&self) -> (i32, i32) {
        (self.z.top, self.p.h - self.z.low - 6)
    }

    fn tall(&self) -> i32 {
        self.chat.iter().map(|b| b.h + 7).sum::<i32>() + 5
    }

    fn cut(&mut self) {
        let w = self.p.w;
        for i in 0..self.chat.len() {
            if self.chat[i].cut != w {
                let note = self.chat[i].who == Who::Note;
                let (size, line, fits) = if note { (self.z.small, self.z.small_line, w - 60) } else { (self.z.font, self.z.line, w - 104) };
                let lines = self.p.wrap(&self.chat[i].text, size, fits as f32);
                let wide = lines.iter().map(|l| self.p.wide(l.trim_end(), size, false)).fold(0.0, f32::max).ceil() as i32;
                let b = &mut self.chat[i];
                (b.w, b.h, b.cut) = (wide + 20, lines.len() as i32 * line + if note { 4 } else { 14 }, w);
                b.lines = lines;
            }
        }
    }

    fn draw(&mut self) {
        let (w, h) = (self.p.w, self.p.h);
        self.p.clip = (0, h);
        self.p.fill(0, 0, w, h, self.s.back);
        // the top
        let y = (self.z.top - 52) / 2;
        face(&mut self.p, 12, y, &self.s, self.look, self.eyes, self.mouth);
        let (big, small) = (self.z.font * 1.55, self.z.small);
        let name = self.s.name.clone();
        let mid = self.z.top / 2;
        self.p.text(88.0, mid + (big * 0.16) as i32, &name, big, true, self.s.text, 0, w - 70);
        let mood = self.mood.clone();
        self.p.text(88.0, mid + (big * 0.16 + small * 1.45) as i32, &mood, small, false, self.s.quiet, 0, w - 12);
        let [new, go] = self.places();
        self.button(new.2, new.1, new.3 - new.1, "New", small, self.hot == 1);
        // the bubbles, from the bottom up
        self.cut();
        let (top, bottom) = self.view();
        let tall = self.tall();
        self.scroll = self.scroll.clamp(0, (tall - (bottom - top)).max(0));
        self.p.clip = (top, bottom);
        let mut end = if tall < bottom - top { top + tall - 2 } else { bottom + self.scroll };
        for i in (0..self.chat.len()).rev() {
            let (who, bw, bh) = (self.chat[i].who, self.chat[i].w, self.chat[i].h);
            let y = end - bh;
            end = y - 7;
            if y > bottom {
                continue;
            }
            if y + bh < top {
                break;
            }
            let x = match who { Who::Me => w - 26 - bw, Who::Him => 12, Who::Note => (w - bw) / 2 };
            let (size, line, color) = if who == Who::Note { (small, self.z.small_line, self.s.quiet) } else { (self.z.font, self.z.line, self.s.text) };
            if who != Who::Note {
                self.p.round(x, y, bw, bh, 11, if who == Who::Me { self.s.mine } else { self.s.his });
            }
            let first = y + if who == Who::Note { 2 } else { 7 } + (line as f32 * 0.5 + size * 0.36).round() as i32;
            let lines = std::mem::take(&mut self.chat[i].lines);
            for (k, l) in lines.iter().enumerate() {
                self.p.text((x + 10) as f32, first + k as i32 * line, l, size, false, color, 0, w);
            }
            self.chat[i].lines = lines;
        }
        if let Some((y0, len)) = self.thumb() {
            self.p.round(w - 10, y0, 5, len, 2, if self.drag.is_some() { self.s.quiet } else { self.s.his });
        }
        self.p.clip = (0, h);
        // the box
        let yb = h - self.z.low;
        self.p.round(12, yb, w - 24, self.z.boxh, 9, self.s.field);
        let word = if self.now.is_some() { "Stop" } else { "Send" };
        self.button(go.2, go.1, go.3 - go.1, word, self.z.font, self.hot == 2);
        let (from, to) = (24, go.0 - 10);
        let size = self.z.font;
        let base = yb + (self.z.boxh as f32 / 2.0 + size * 0.36).round() as i32;
        let part = |me: &mut Self, n: usize| { let s: String = me.typed[..n].iter().collect(); me.p.wide(&s, size, false) };
        let caret = part(self, self.at);
        let room = (to - from) as f32;
        self.slide = self.slide.min(caret).max(caret - room + 2.0).max(0.0);
        let x0 = from as f32 - self.slide;
        if let Some((a, b)) = self.marked() {
            let (a, b) = (part(self, a), part(self, b));
            let (l, r) = (((x0 + a) as i32).max(from), ((x0 + b).ceil() as i32).min(to));
            self.p.fill(l, yb + 7, r - l, self.z.boxh - 14, self.s.mine);
        }
        let all: String = self.typed.iter().collect();
        self.p.text(x0, base, &all, size, false, self.s.text, from, to);
        if self.focus && (!self.caret_moves() || self.caret.elapsed().as_millis() / 530 % 2 == 0) {
            self.p.fill((x0 + caret).round() as i32, yb + 8, 2, self.z.boxh - 16, self.s.light);
        }
        // the last line
        let mb = own_memory();
        let info = [self.speed.clone(), if self.ready { format!("{mb} MB") } else { String::new() }, "offline".into()];
        let info = info.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join("   ");
        self.p.text(14.0, h - 10, &info, small, false, self.s.quiet, 0, w);
    }

    fn thumb(&self) -> Option<(i32, i32)> {
        let (top, bottom) = self.view();
        let (room, tall) = (bottom - top, self.tall());
        (tall > room).then(|| {
            let len = (room * room / tall).max(24);
            (top + (room - len) - (room - len) * self.scroll / (tall - room), len)
        })
    }

    /// Sends the rows that are different from what is on the screen
    fn send(&mut self) -> Result<(), Fail> {
        let w = self.p.w as usize;
        if self.shown.len() != self.p.px.len() {
            self.shown = vec![0x0100_0000; self.p.px.len()];
        }
        let most = 200_000 / (w * 4);
        let (mut y, h) = (0, self.p.h as usize);
        while y < h {
            let same = |y: usize| self.p.px[y * w..(y + 1) * w] == self.shown[y * w..(y + 1) * w];
            if same(y) {
                y += 1;
                continue;
            }
            let from = y;
            while y < h && y - from < most && !same(y) {
                y += 1;
            }
            let rows = &self.p.px[from * w..y * w];
            let bytes = unsafe { std::slice::from_raw_parts(rows.as_ptr() as *const u8, rows.len() * 4) };
            self.c.put_image(ImageFormat::Z_PIXMAP, self.win, self.gc, w as u16, (y - from) as u16, 0, from as i16, 0, self.depth, bytes)?;
        }
        self.shown.copy_from_slice(&self.p.px);
        Ok(())
    }

    // ------------------------------------------------------------ keys and mouse

    fn event(&mut self, e: Event) -> Result<(), Fail> {
        match e {
            Event::Expose(_) => {
                self.shown.clear();
                self.dirty = true;
            }
            Event::ConfigureNotify(e) if (e.width as i32, e.height as i32) != (self.p.w, self.p.h) => {
                self.p.size(e.width as i32, e.height as i32);
                self.dirty = true;
            }
            Event::MappingNotify(_) => self.keys.load(&self.c),
            Event::FocusIn(_) | Event::FocusOut(_) => {
                self.focus = matches!(e, Event::FocusIn(_));
                self.caret = Instant::now();
                self.dirty = true;
            }
            Event::ClientMessage(e) if e.data.as_data32()[0] == self.n.WM_DELETE_WINDOW => self.end = true,
            Event::KeyPress(e) => self.key(e.detail, u16::from(e.state), e.time)?,
            Event::ButtonPress(e) => self.click(e)?,
            Event::ButtonRelease(_) => {
                self.drag = None;
                self.dirty = true;
            }
            Event::MotionNotify(e) => self.moved(e.event_x as i32, e.event_y as i32),
            Event::LeaveNotify(_) => self.moved(-1, -1),
            Event::SelectionNotify(e) if e.property != x11rb::NONE => {
                let r = self.c.get_property(true, self.win, e.property, AtomEnum::ANY, 0, 20_000)?.reply()?;
                let t = String::from_utf8_lossy(&r.value).replace(['\n', '\r', '\t'], " ");
                self.write(&t.chars().filter(|c| !c.is_control()).take(1500).collect::<String>());
            }
            Event::SelectionRequest(e) => {
                let to = if e.property == x11rb::NONE { e.target } else { e.property };
                let mut ok = to;
                if e.target == self.n.TARGETS {
                    self.c.change_property32(PropMode::REPLACE, e.requestor, to, AtomEnum::ATOM, &[self.n.TARGETS, self.n.UTF8_STRING, AtomEnum::STRING.into()])?;
                } else if e.target == self.n.UTF8_STRING || e.target == u32::from(AtomEnum::STRING) {
                    self.c.change_property8(PropMode::REPLACE, e.requestor, to, e.target, self.copied.as_bytes())?;
                } else {
                    ok = x11rb::NONE;
                }
                let answer = SelectionNotifyEvent { response_type: SELECTION_NOTIFY_EVENT, sequence: 0, time: e.time, requestor: e.requestor, selection: e.selection, target: e.target, property: ok };
                self.c.send_event(false, e.requestor, EventMask::NO_EVENT, answer)?;
            }
            _ => {}
        }
        Ok(())
    }

    fn marked(&self) -> Option<(usize, usize)> {
        self.mark.filter(|&m| m != self.at).map(|m| (m.min(self.at), m.max(self.at)))
    }

    fn cut_marked(&mut self) -> bool {
        let m = self.marked();
        self.mark = None;
        if let Some((a, b)) = m {
            self.typed.drain(a..b);
            self.at = a;
        }
        m.is_some()
    }

    fn write(&mut self, t: &str) {
        self.cut_marked();
        for c in t.chars() {
            if self.typed.len() < 1500 {
                self.typed.insert(self.at, c);
                self.at += 1;
            }
        }
        self.changed();
    }

    /// He reads along
    fn changed(&mut self) {
        self.touched = Instant::now();
        self.caret = self.touched;
        self.dirty = true;
        if self.look == Look::Sleep && self.ready {
            self.set(Look::Calm, "listening");
        }
        if self.has_brain && self.now.is_none() {
            let _ = self.to.send(To::Typed(self.typed.iter().collect()));
        }
    }

    fn copy(&mut self, t: String, time: u32) -> Result<(), Fail> {
        self.copied = t;
        self.c.set_selection_owner(self.win, self.n.CLIPBOARD, time)?;
        Ok(())
    }

    fn key(&mut self, code: u8, state: u16, time: u32) -> Result<(), Fail> {
        let (shift, ctrl) = (state & 1 != 0, state & 4 != 0);
        let k = self.keys.key(code, state);
        self.caret = Instant::now();
        self.dirty = true;
        let word = |me: &Self, dir: i32| {
            let mut i = me.at as i32;
            let blank = |i: i32| me.typed.get(i as usize).map_or(true, |c| *c == ' ');
            if dir < 0 {
                while i > 0 && blank(i - 1) { i -= 1 }
                while i > 0 && !blank(i - 1) { i -= 1 }
            } else {
                while (i as usize) < me.typed.len() && blank(i) { i += 1 }
                while (i as usize) < me.typed.len() && !blank(i) { i += 1 }
            }
            i as usize
        };
        if let Key::Left | Key::Right | Key::Home | Key::End = k {
            let edge = self.marked();
            if shift {
                self.mark = self.mark.or(Some(self.at));
            } else {
                self.mark = None;
            }
            self.at = match (k, edge) {
                (Key::Home, _) => 0,
                (Key::End, _) => self.typed.len(),
                (Key::Left, Some((a, _))) if !shift => a,
                (Key::Right, Some((_, b))) if !shift => b,
                (Key::Left, _) if ctrl => word(self, -1),
                (Key::Right, _) if ctrl => word(self, 1),
                (Key::Left, _) => self.at.saturating_sub(1),
                _ => (self.at + 1).min(self.typed.len()),
            };
            return Ok(());
        }
        let (top, bottom) = self.view();
        match k {
            Key::Enter => self.say(),
            Key::Esc => self.end = true,
            Key::Back | Key::Delete => {
                if !self.cut_marked() {
                    let other = match (k == Key::Back, ctrl) {
                        (true, true) => word(self, -1),
                        (true, false) => self.at.saturating_sub(1),
                        (false, true) => word(self, 1),
                        _ => (self.at + 1).min(self.typed.len()),
                    };
                    let (a, b) = (self.at.min(other), self.at.max(other));
                    self.typed.drain(a..b);
                    self.at = a;
                }
                self.changed();
            }
            Key::PageUp => self.scroll += (bottom - top) * 3 / 4,
            Key::PageDown => self.scroll -= (bottom - top) * 3 / 4,
            Key::Up | Key::Down => {
                // the things you wrote before
                let n = self.before.len();
                self.look_up = if k == Key::Up { (self.look_up + 1).min(n) } else { self.look_up.saturating_sub(1) };
                self.typed = if self.look_up == 0 { vec![] } else { self.before[n - self.look_up].chars().collect() };
                (self.at, self.mark) = (self.typed.len(), None);
                self.changed();
            }
            Key::Char(c) if ctrl && state & 128 == 0 => match c.to_ascii_lowercase() {
                'a' => (self.mark, self.at) = (Some(0), self.typed.len()),
                'v' => {
                    self.c.convert_selection(self.win, self.n.CLIPBOARD, self.n.UTF8_STRING, self.n.MEH_PASTE, time)?;
                }
                'c' | 'x' => {
                    if let Some((a, b)) = self.marked() {
                        let t = self.typed[a..b].iter().collect();
                        self.copy(t, time)?;
                        if c.to_ascii_lowercase() == 'x' {
                            self.cut_marked();
                            self.changed();
                        }
                    }
                }
                'n' => self.fresh(),
                'q' | 'w' => self.end = true,
                _ => {}
            },
            Key::Char(c) if state & 8 == 0 => self.write(c.encode_utf8(&mut [0; 4])),
            _ => {}
        }
        Ok(())
    }

    fn moved(&mut self, x: i32, y: i32) {
        self.mouse = (x, y);
        if let Some(from) = self.drag {
            let (top, bottom) = self.view();
            let (room, tall) = (bottom - top, self.tall());
            let len = (room * room / tall.max(1)).max(24);
            self.scroll -= (y - from) * (tall - room) / (room - len).max(1);
            self.drag = Some(y);
            self.dirty = true;
            return;
        }
        let hot = self.places().iter().position(|r| x >= r.0 && x < r.2 && y >= r.1 && y < r.3).map_or(0, |i| i as u8 + 1);
        if hot != self.hot {
            self.hot = hot;
            self.dirty = true;
        }
    }

    fn click(&mut self, e: ButtonPressEvent) -> Result<(), Fail> {
        let (x, y) = (e.event_x as i32, e.event_y as i32);
        self.moved(x, y);
        self.dirty = true;
        let (top, bottom) = self.view();
        match e.detail {
            4 => self.scroll += 48,
            5 => self.scroll -= 48,
            1 if self.hot == 1 => self.fresh(),
            1 if self.hot == 2 && self.now.is_some() => self.quiet(),
            1 if self.hot == 2 => self.say(),
            1 if x > self.p.w - 16 && y >= top && y < bottom => self.drag = Some(y),
            1 if y > bottom => {
                // put the line where you clicked
                let want = x as f32 - 24.0 + self.slide;
                let mut run = 0.0;
                self.at = self.typed.len();
                for i in 0..self.typed.len() {
                    let w = self.p.wide(self.typed[i].encode_utf8(&mut [0; 4]), self.z.font, false);
                    if run + w / 2.0 > want {
                        self.at = i;
                        break;
                    }
                    run += w;
                }
                self.mark = None;
                self.caret = Instant::now();
            }
            2 => {
                self.c.convert_selection(self.win, AtomEnum::PRIMARY.into(), self.n.UTF8_STRING, self.n.MEH_PASTE, e.time)?;
            }
            3 if y >= top && y < bottom => {
                // right click on a bubble copies it
                let tall = self.tall();
                let mut end = if tall < bottom - top { top + tall - 2 } else { bottom + self.scroll };
                for i in (0..self.chat.len()).rev() {
                    if y <= end && y >= end - self.chat[i].h {
                        let t = self.chat[i].text.clone();
                        self.copy(t, e.time)?;
                        self.mood = "copied. you are welcome".into();
                        self.calm_at = Some(Instant::now() + Duration::from_secs(2));
                    }
                    end -= self.chat[i].h + 7;
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn to_front(&mut self) -> Result<(), Fail> {
        self.c.map_window(self.win)?;
        self.c.configure_window(self.win, &ConfigureWindowAux::new().stack_mode(StackMode::ABOVE))?;
        let root = self.c.query_tree(self.win)?.reply()?.root;
        let m = ClientMessageEvent::new(32, self.win, self.n._NET_ACTIVE_WINDOW, [2, x11rb::CURRENT_TIME, 0, 0, 0]);
        self.c.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, m)?;
        Ok(())
    }
}

/// true = there is a Meh already, he comes to the front
pub fn knock(name: &std::os::unix::net::SocketAddr) -> bool {
    UnixDatagram::unbound().map_or(false, |s| s.send_to_addr(b"show", name).is_ok())
}
