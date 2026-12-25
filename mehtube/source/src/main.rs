//! MehTube 2 - YouTube for very old computers, in one small program.
mod gfx;
mod net;
mod play;
mod video;
mod yt;

use gfx::{rect, Face, Gfx, Rect, TH, TW};
use play::{small_thread, Player};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::fd::AsRawFd;
use std::sync::atomic::Ordering::Relaxed;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};
use video::Shm;
use x11rb::connection::Connection;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use yt::{clock, Cue, Links, Track, Video, YouTube};

const BG: u32 = 0xff201b29;
const PANEL: u32 = 0xff2c2538;
const FIELD: u32 = 0xff3a3149;
const TEXT: u32 = 0xfff1ecf6;
const SOFT: u32 = 0xffb0a5c0;
const MUSTARD: u32 = 0xfff2b632;
const INK: u32 = 0xff201b29;
const TITLE: Face = Face(true, 13);
const SMALL: Face = Face(false, 12);
const UI: Face = Face(false, 14);
const LOGO: Face = Face(true, 18);
const SUBS: Face = Face(false, 17);
const SUBS_SMALL: Face = Face(false, 14);

const TOP: i32 = 38;
const FOOT: i32 = 24;
const BAR: i32 = 46;
const ROW: i32 = TH + 72;
const SUB: i32 = 54; // the strip for subtitles, under the video so nothing flickers
const QUALITIES: [u32; 4] = [144, 240, 360, 480];
const HINT: &str = "Enter plays  ·  A sound only  ·  S saves  ·  / searches  ·  Space pauses  ·  F full screen  ·  Esc stops";

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        WM_PROTOCOLS, WM_DELETE_WINDOW, _NET_WM_NAME, UTF8_STRING, _NET_WM_STATE,
        _NET_WM_STATE_FULLSCREEN, CLIPBOARD, TARGETS, MEHTUBE_PASTE,
    }
}

// ---------------------------------------------------------------- background work

enum Job {
    Search(u32, String, Option<String>),
    Peek(String),
    Play(u32, String),
    Subs(u32, Track),
    Reload,
}

enum Msg {
    Results(u32, Vec<Video>, Option<String>, bool),
    Links(u32, Links),
    NoLinks(u32, String, bool),
    NoSearch(u32, String),
    Thumb(String, Vec<u16>),
    Subs(u32, Result<Vec<Cue>, String>),
    Say(String, bool),
}

struct Queue<T>(Mutex<VecDeque<T>>, Condvar);
impl<T> Queue<T> {
    fn new() -> Arc<Self> {
        Arc::new(Queue(Mutex::new(VecDeque::new()), Condvar::new()))
    }
    fn push(&self, t: T, first: bool) {
        let mut q = self.0.lock().unwrap();
        if first { q.push_front(t) } else { q.push_back(t) }
        self.1.notify_one();
    }
    fn pop(&self) -> T {
        let mut q = self.0.lock().unwrap();
        loop {
            match q.pop_front() {
                Some(t) => return t,
                None => q = self.1.wait(q).unwrap(),
            }
        }
    }
}

#[derive(Clone)]
struct Post(Sender<Msg>, i32);
impl Post {
    fn send(&self, m: Msg) {
        let _ = self.0.send(m);
        unsafe { libc::write(self.1, [1u64].as_ptr() as *const _, 8) };
    }
}

fn youtube_thread(jobs: Arc<Queue<Job>>, out: Post) {
    let mut yt = YouTube::new();
    loop {
        match jobs.pop() {
            Job::Search(n, q, token) => match yt.search(&q, token.as_deref()) {
                Ok((v, more)) => out.send(Msg::Results(n, v, more, token.is_some())),
                Err(e) => out.send(Msg::NoSearch(n, e)),
            },
            Job::Peek(id) => {
                let _ = yt.links(&id);
            }
            Job::Play(n, id) => match yt.links(&id) {
                Ok(l) => out.send(Msg::Links(n, l)),
                Err(e) => out.send(Msg::NoLinks(n, e, false)),
            },
            Job::Subs(n, t) => out.send(Msg::Subs(n, yt.cues(&t))),
            Job::Reload => yt = YouTube::new(),
        }
        unsafe { libc::malloc_trim(0) }; // YouTube's answers are big, give that memory back
    }
}

fn thumb_thread(jobs: Arc<Queue<String>>, out: Post) {
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as u32;
        libc::setpriority(libc::PRIO_PROCESS, tid as _, 8);
    }
    let dir = yt::cache_dir().join("thumbs2");
    let _ = std::fs::create_dir_all(&dir);
    let mut http = net::Client::default();
    loop {
        let id = jobs.pop();
        let path = dir.join(format!("{id}.jpg"));
        let mut jpg = std::fs::read(&path).unwrap_or_default();
        if jpg.is_empty() {
            let url = format!("https://i.ytimg.com/vi/{id}/mqdefault.jpg");
            if let Ok((200, b)) = http.fetch("GET", &url, &[], b"") {
                let _ = std::fs::write(&path, &b);
                jpg = b;
            }
        }
        if let Some(t) = gfx::decode_thumb(&jpg) {
            out.send(Msg::Thumb(id, t));
        }
    }
}

fn trim_thumbs() {
    let Ok(d) = std::fs::read_dir(yt::cache_dir().join("thumbs2")) else { return };
    let mut f: Vec<_> = d.flatten().filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path()))).collect();
    if f.len() > 400 {
        f.sort();
        for (_, p) in &f[..f.len() - 300] {
            let _ = std::fs::remove_file(p);
        }
    }
}

/// Memory of this program and its sound helper, in MB, shared parts split fairly.
fn memory(player: Option<u32>) -> Option<u32> {
    let one = |p: String| -> Option<u32> {
        let s = std::fs::read_to_string(format!("/proc/{p}/smaps_rollup")).ok()?;
        s.lines().find_map(|l| l.strip_prefix("Pss:"))?.trim().split(' ').next()?.parse().ok()
    };
    let kb = one("self".into())? + player.and_then(|p| one(p.to_string())).unwrap_or(0);
    Some(kb.div_ceil(1024))
}

// ---------------------------------------------------------------- window

#[derive(Clone, PartialEq, Debug)]
enum Act {
    Field,
    Search,
    Tab(usize),
    QualityMenu,
    Quality(u32),
    Sound,
    Full,
    More,
    Card(usize),
    Play(usize, bool),
    Save(usize),
    Channel(usize),
    Copy(usize),
    Pause,
    Skip(i32),
    Stop,
    SeekBar,
    SubsMenu,
    Track(Option<usize>),
    Scroll,
    Update,
    Icon,
    Quit,
}

struct Menu {
    x: i32,
    y: i32,
    items: Vec<(String, Act)>,
}

struct Now {
    v: Video,
    sound: bool,
    backup: bool,
    asked: Instant,
    started: Option<f32>,
    at: Option<u32>, // continue exactly here, after changing the quality
}

struct App {
    c: RustConnection,
    a: Atoms,
    win: u32,
    vid: u32,
    root: u32,
    gc: u32,
    depth: u8,
    shm: Option<Shm>,
    g: Gfx,
    w: i32,
    h: i32,
    full_win: bool,
    keys: GetKeyboardMappingReply,
    min_key: u8,

    saved: Vec<Video>,
    history: Vec<Video>,
    results: Vec<Video>,
    quality: u32,
    sound: bool,
    full: bool,
    tab: usize,
    more: Option<String>,
    loading_more: bool,
    searched: bool,
    search_n: u32,
    play_n: u32,

    field: String,
    caret: usize,
    all: bool,
    typing: bool,
    clip: String,

    scroll: i32,
    sel: Option<usize>,
    menu: Option<Menu>,
    hits: Vec<(Rect, Act)>,
    hover: Option<Act>,
    mouse: (i32, i32),
    mouse_at: Instant,
    drag: bool,
    dirty: bool,
    status: (String, bool),
    peek: Option<(Instant, String)>,

    thumbs: HashMap<String, Vec<u16>>,
    asked: HashSet<String>,
    player: Option<Player>,
    now: Option<Now>,
    vid_box: Rect,
    tracks: Vec<Track>,
    track: Option<usize>,
    subs: String, // the language to turn on by itself, empty for none
    cues: Vec<Cue>,
    cue: Vec<String>, // what is on the screen now
    subs_n: u32,
    hole: Rect, // the part of our picture given back while a video covers it
    tick: Instant,
    mem: (Instant, Option<u32>),
    warned: bool,
    jobs: Arc<Queue<Job>>,
    pics: Arc<Queue<String>>,
    post: Post,
    quit: bool,
}

type R<T> = Result<T, Box<dyn std::error::Error>>;

impl App {
    fn new(post: Post) -> R<App> {
        let (c, n) = x11rb::connect(None)?;
        let a = Atoms::new(&c)?.reply()?;
        let s = &c.setup().roots[n];
        let (root, depth) = (s.root, s.root_depth);
        let (sw, sh) = (s.width_in_pixels as i32, s.height_in_pixels as i32);
        if depth != 24 && depth != 32 {
            return Err("MehTube needs a 24-bit colour screen".into());
        }
        c.shm_query_version()?.reply()?;
        let (win, vid, gc) = (c.generate_id()?, c.generate_id()?, c.generate_id()?);
        let (w, h) = (sw.min(1100), (sh - 50).clamp(360, 760));
        let ev = EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY | EventMask::KEY_PRESS
            | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION;
        c.create_window(depth, win, root, 0, 0, w as u16, h as u16, 0, WindowClass::INPUT_OUTPUT, 0,
            &CreateWindowAux::new().background_pixmap(0u32).event_mask(ev))?;
        c.create_window(depth, vid, win, 0, 0, 16, 16, 0, WindowClass::INPUT_OUTPUT, 0,
            &CreateWindowAux::new().background_pixel(0).event_mask(EventMask::EXPOSURE))?;
        c.create_gc(gc, win, &CreateGCAux::new().graphics_exposures(0))?;
        c.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, b"MehTube")?;
        c.change_property8(PropMode::REPLACE, win, a._NET_WM_NAME, a.UTF8_STRING, b"MehTube")?;
        c.change_property8(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, b"mehtube\0MehTube\0")?;
        c.change_property32(PropMode::REPLACE, win, a.WM_PROTOCOLS, AtomEnum::ATOM, &[a.WM_DELETE_WINDOW])?;
        let mut hints = x11rb::properties::WmSizeHints::new();
        hints.min_size = Some((760, 360));
        hints.set_normal_hints(&c, win)?;
        c.map_window(win)?;
        let (min_key, max_key) = (c.setup().min_keycode, c.setup().max_keycode);
        let keys = c.get_keyboard_mapping(min_key, max_key - min_key + 1)?.reply()?;
        c.flush()?;

        let lib: Value = std::fs::read(yt::data_dir().join("library.json")).ok()
            .and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        let list = |k: &str| -> Vec<Video> {
            lib[k].as_array().into_iter().flatten().map(Video::from_json).filter(|v| yt::ok_id(&v.id)).collect()
        };
        let q = lib["quality"].as_u64().unwrap_or(360) as u32;
        let (jobs, pics) = (Queue::new(), Queue::new());
        let (j, p) = (jobs.clone(), post.clone());
        small_thread("youtube", move || youtube_thread(j, p));
        let (j, p) = (pics.clone(), post.clone());
        small_thread("thumbs", move || thumb_thread(j, p));
        let (saved, history) = (list("saved"), list("history"));
        let tab = if !saved.is_empty() { 1 } else if !history.is_empty() { 2 } else { 0 };
        let t = Instant::now();
        let mut app = App {
            c, a, win, vid, root, gc, depth, shm: None, g: Gfx::new(), w: 0, h: 0, full_win: false, keys, min_key,
            saved, history, results: vec![], quality: if QUALITIES.contains(&q) { q } else { 360 },
            sound: lib["sound"].as_bool().unwrap_or(false), full: lib["full"].as_bool().unwrap_or(false),
            tab, more: None, loading_more: false, searched: false, search_n: 0, play_n: 0,
            field: String::new(), caret: 0, all: false, typing: true, clip: String::new(),
            scroll: 0, sel: None, menu: None, hits: vec![], hover: None, mouse: (-1, -1), mouse_at: t,
            drag: false, dirty: true, status: (String::new(), false), peek: None,
            thumbs: HashMap::new(), asked: HashSet::new(), player: None, now: None, vid_box: Rect::default(), hole: Rect::default(),
            tracks: vec![], track: None, subs: lib["subs"].as_str().unwrap_or("").into(), cues: vec![], cue: vec![], subs_n: 0,
            tick: t, mem: (t, None), warned: false, jobs, pics, post, quit: false,
        };
        app.resize(w, h)?;
        Ok(app)
    }

    fn resize(&mut self, w: i32, h: i32) -> R<()> {
        if (w, h) == (self.w, self.h) {
            return Ok(());
        }
        self.c.get_input_focus()?.reply()?; // nothing of the old picture is still being sent
        if let Some(s) = self.shm.take() {
            s.free(&self.c);
        }
        let s = Shm::new(&self.c, (w * h * 4) as usize)?;
        (self.g.px, self.g.w, self.g.h) = (s.ptr as *mut u32, w, h);
        self.shm = Some(s);
        (self.w, self.h) = (w, h);
        self.dirty = true;
        self.place_video();
        self.want_thumbs();
        Ok(())
    }

    // ---- lists

    fn items(&self) -> &Vec<Video> {
        [&self.results, &self.saved, &self.history][self.tab]
    }

    fn watching(&self) -> bool {
        self.player.is_some() && self.now.as_ref().is_some_and(|n| !n.sound)
    }

    /// The part of the window for the grid or the video.
    fn body(&self) -> Rect {
        let bar = if self.bar_shown() { BAR } else { 0 } + if self.track.is_some() { SUB } else { 0 };
        if self.full_win {
            return rect(0, 0, self.w, self.h - bar);
        }
        rect(0, TOP, self.w, self.h - TOP - FOOT - bar)
    }

    fn bar_shown(&self) -> bool {
        let Some(p) = &self.player else { return false };
        !self.full_win || p.s.paused.load(Relaxed) || self.mouse_at.elapsed() < Duration::from_secs(3)
    }

    fn cols(&self) -> i32 {
        ((self.w - 12) / (TW + 11)).max(1)
    }

    fn cell(&self, i: usize) -> (i32, i32) {
        let (cols, i) = (self.cols(), i as i32);
        let pitch = (self.w - 12) / cols;
        (i % cols * pitch + (pitch - TW) / 2, i / cols * ROW + 10 + TOP - self.scroll)
    }

    fn max_scroll(&self) -> i32 {
        let rows = (self.items().len() as i32 + self.cols() - 1) / self.cols();
        (rows * ROW + 10 - self.body().h).max(0)
    }

    fn scroll_to(&mut self, y: i32) {
        let max = self.max_scroll();
        let y = y.clamp(0, max);
        if y != self.scroll {
            self.scroll = y;
            self.dirty = true;
            self.want_thumbs();
        }
        if self.tab == 0 && !self.loading_more && y > max - ROW && self.results.len() < 200 && !self.watching() {
            if let Some(t) = self.more.clone() {
                self.loading_more = true;
                self.jobs.push(Job::Search(self.search_n, String::new(), Some(t)), false);
            }
        }
    }

    /// Keep pictures only for what is on or near the screen.
    fn want_thumbs(&mut self) {
        if self.watching() {
            self.thumbs = HashMap::new();
            self.asked.clear();
            return;
        }
        let h = self.body().h;
        let near: Vec<String> = (0..self.items().len())
            .filter(|&i| { let y = self.cell(i).1; y + TH > TOP - h / 2 && y < TOP + h + h / 2 })
            .map(|i| self.items()[i].id.clone()).collect();
        self.thumbs.retain(|k, _| near.contains(k));
        self.asked.retain(|k| near.contains(k));
        {
            self.pics.0.lock().unwrap().retain(|k| near.contains(k));
        }
        for id in near {
            if !self.thumbs.contains_key(&id) && self.asked.insert(id.clone()) {
                self.pics.push(id, false);
            }
        }
    }

    fn show_tab(&mut self, t: usize) {
        (self.tab, self.scroll, self.sel, self.typing) = (t, 0, None, false);
        self.asked.clear();
        self.want_thumbs();
        self.dirty = true;
    }

    fn say(&mut self, s: &str, bad: bool) {
        self.status = (s.into(), bad);
        self.dirty = true;
    }

    fn search(&mut self, q: String) {
        let q = q.trim().to_string();
        if q.is_empty() {
            return;
        }
        if let Some(id) = yt::video_id(&q) {
            return self.play(Video { id, ..Default::default() }, self.sound);
        }
        self.stop();
        self.search_n += 1;
        self.results.clear();
        (self.more, self.loading_more, self.searched) = (None, false, true);
        self.show_tab(0);
        self.say("Searching…", false);
        self.jobs.push(Job::Search(self.search_n, q, None), true);
    }

    fn store(&self) {
        let l = |v: &Vec<Video>| v.iter().map(Video::to_json).collect::<Vec<_>>();
        let j = json!({"saved": l(&self.saved), "history": l(&self.history), "quality": self.quality,
                       "sound": self.sound, "full": self.full, "subs": self.subs});
        let dir = yt::data_dir();
        let _ = std::fs::create_dir_all(&dir);
        if std::fs::write(dir.join("library.json.new"), j.to_string()).is_ok() {
            let _ = std::fs::rename(dir.join("library.json.new"), dir.join("library.json"));
        }
    }

    fn select(&mut self, i: usize, follow: bool) {
        if self.sel == Some(i) || i >= self.items().len() {
            return;
        }
        self.sel = Some(i);
        self.dirty = true;
        if follow {
            let (y, b) = (self.cell(i).1, self.body());
            if y - 10 < TOP {
                self.scroll_to(self.scroll + y - 10 - TOP);
            } else if y + ROW - 10 > b.y + b.h {
                self.scroll_to(self.scroll + y + ROW - 10 - b.y - b.h);
            }
        }
        // Get the links while the person is still deciding, so playing is quick.
        self.peek = Some((Instant::now() + Duration::from_millis(350), self.items()[i].id.clone()));
    }

    // ---- playing

    fn play(&mut self, v: Video, sound: bool) {
        self.stop();
        self.play_n += 1;
        let name = if v.title.is_empty() { "the video".to_string() } else { v.title.clone() };
        let name = self.g.fit(SMALL, &name, 480, 1).join("");
        self.jobs.push(Job::Play(self.play_n, v.id.clone()), true);
        self.now = Some(Now { v, sound, backup: false, asked: Instant::now(), started: None, at: None });
        self.say(&format!("Opening {name}"), false);
    }

    fn links(&mut self, l: Links) {
        let Some(now) = self.now.as_mut() else { return };
        now.backup |= l.backup;
        let v = &mut now.v;
        if v.title.is_empty() {
            (v.title, v.channel, v.len) = (l.title.clone(), l.channel.clone(), clock(l.dur));
        }
        let old = self.history.iter().find(|h| h.id == v.id).map_or(0, |h| h.pos);
        v.pos = now.at.unwrap_or(if old > 30 && old + 30 < l.dur { old } else { 0 });
        let (video, audio) = yt::pick(&l.formats, self.quality);
        let video = if now.sound { None } else { video.map(|f| f.url.clone()) };
        let (from, v) = (v.pos, v.clone());
        self.history.retain(|h| h.id != v.id);
        self.history.insert(0, v);
        self.history.truncate(60);
        let p = Player::start(video, audio.map(|f| f.url.clone()), &l.ua, from as f64, self.vid, 16, 16);
        self.player = Some(p);
        self.tracks = l.tracks;
        let same = |t: &Track, exact: bool| t.key == self.subs
            || !exact && t.key.split('-').next() == self.subs.trim_start_matches("t:").split('-').next();
        if !self.subs.is_empty() {
            let i = self.tracks.iter().position(|t| same(t, true)).or(self.tracks.iter().position(|t| same(t, false)));
            self.set_track(i);
        }
        (self.warned, self.mem, self.tick) = (false, (Instant::now(), None), Instant::now());
        self.menu = None;
        self.typing = false;
        if self.watching() {
            self.want_thumbs();
            self.g.rest();
            unsafe { libc::malloc_trim(0) };
            self.hits.clear();
            let _ = self.c.map_window(self.vid);
            if self.full && !self.full_win {
                self.set_full(true);
            }
        }
        self.place_video();
        self.store();
        self.dirty = true;
    }

    fn place_video(&mut self) {
        if !self.watching() {
            return;
        }
        let b = self.body();
        if b == self.vid_box {
            return;
        }
        self.vid_box = b;
        let _ = self.c.configure_window(self.vid, &ConfigureWindowAux::new().x(b.x).y(b.y).width(b.w as u32).height(b.h as u32));
        let _ = self.c.get_input_focus().map(|k| k.reply()); // in place before the player uses it
        if let Some(p) = &self.player {
            p.s.width.store(b.w, Relaxed);
            p.s.height.store(b.h, Relaxed);
            p.s.redraw.store(true, Relaxed);
        }
        self.dirty = true;
    }

    fn stop(&mut self) {
        self.play_n += 1;
        self.now = None;
        if let Some(p) = self.player.take() {
            drop(p);
            let _ = self.c.unmap_window(self.vid);
            self.vid_box = Rect::default();
            self.tracks.clear();
            self.set_track(None);
            if self.full_win {
                self.set_full(false);
            }
            unsafe { libc::malloc_trim(0) };
            self.want_thumbs();
            self.store();
        }
        self.say("", false);
    }

    fn set_track(&mut self, i: Option<usize>) {
        self.track = i;
        self.subs_n += 1;
        (self.cues, self.cue) = (vec![], vec![]);
        if let Some(t) = i.and_then(|i| self.tracks.get(i)) {
            self.jobs.push(Job::Subs(self.subs_n, t.clone()), true);
        }
        self.place_video();
        self.dirty = true;
    }

    /// Put up the right subtitle. Returns how long until the next change.
    fn check_subs(&mut self) -> Option<Duration> {
        let p = self.player.as_ref()?;
        if self.cues.is_empty() {
            return None;
        }
        let now = (p.s.now().max(0.0) * 1000.0) as u32;
        let next = self.cues.partition_point(|c| c.from <= now);
        let on: Vec<&Cue> = self.cues[next.saturating_sub(4)..next].iter().filter(|c| c.to > now).collect();
        let text: Vec<String> = on[on.len().saturating_sub(2)..].iter()
            .flat_map(|c| c.text.lines()).map(|l| l.trim().to_string()).filter(|l| !l.is_empty()).collect();
        let change = on.iter().map(|c| c.to).chain(self.cues.get(next).map(|c| c.from)).min();
        if text != self.cue {
            self.cue = text;
            self.dirty = true;
        }
        if p.s.paused.load(Relaxed) {
            return None;
        }
        change.map(|c| Duration::from_millis((c.saturating_sub(now) as u64).max(15)))
    }

    fn draw_subs(&mut self) {
        let b = self.body();
        let y = b.y + b.h;
        self.g.fill(rect(0, y, self.w, SUB), 0xff000000);
        if self.cue.is_empty() {
            return;
        }
        let (w, cue) = (self.w - 40, self.cue.clone());
        let fits = cue.len() <= 2 && cue.iter().all(|l| self.g.width(SUBS, l) <= w);
        let (mut face, mut lines) = (SUBS, if fits { cue.clone() } else { self.g.fit(SUBS, &cue.join(" "), w, 2) });
        if !fits && lines.last().is_some_and(|l| l.ends_with('…')) {
            face = SUBS_SMALL;
            lines = self.g.fit(face, &cue.join(" "), w, 3);
        }
        let step = if face == SUBS { 23 } else { 17 };
        let mut at = y + (SUB - lines.len() as i32 * step) / 2;
        for l in lines {
            let x = (self.w - self.g.width(face, &l)) / 2;
            self.g.text(face, x, at, &l, 0xffffffff);
            at += step;
        }
    }

    fn set_full(&mut self, on: bool) {
        self.full_win = on;
        let a = &self.a;
        let e = ClientMessageEvent::new(32, self.win, a._NET_WM_STATE, [on as u32, a._NET_WM_STATE_FULLSCREEN, 0, 1, 0]);
        let _ = self.c.send_event(false, self.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, e);
        self.mouse_at = Instant::now();
        self.place_video();
        self.dirty = true;
    }

    fn try_backup(&mut self) -> bool {
        match self.now.as_mut() {
            Some(n) if !n.backup => {
                n.backup = true;
                let (num, id, post) = (self.play_n, n.v.id.clone(), self.post.clone());
                self.say("Trying the backup, this can take a minute…", false);
                small_thread("backup", move || {
                    post.send(match YouTube::new().links_backup(&id) {
                        Ok(l) => Msg::Links(num, l),
                        Err(e) => Msg::NoLinks(num, e, true),
                    })
                });
                true
            }
            _ => false,
        }
    }

    /// Called a few times a second while something plays.
    fn check_player(&mut self) {
        let Some(p) = &self.player else { return };
        let s = p.s.clone();
        let error = s.error.lock().unwrap().clone();
        if let Some(e) = error {
            let started = self.now.as_ref().is_some_and(|n| n.started.is_some());
            let keep = self.now.take();
            self.stop();
            self.now = keep;
            if !started && self.try_backup() {
                return;
            }
            self.now = None;
            return self.say(&e, true);
        }
        if p.finished() {
            if let Some(h) = self.history.first_mut() {
                h.pos = 0;
            }
            return self.stop();
        }
        let pos = s.now().max(0.0);
        let Some(now) = self.now.as_mut() else { return };
        if s.started.load(Relaxed) {
            if now.started.is_none() {
                now.started = Some(now.asked.elapsed().as_secs_f32());
            }
            if let Some(h) = self.history.first_mut() {
                h.pos = pos as u32;
            }
        }
        if self.mem.0 <= Instant::now() {
            let m = memory(p.aplay_pid());
            self.mem = (Instant::now() + Duration::from_secs(5), m);
            let _ = self.c.force_screen_saver(ScreenSaver::RESET);
        }
        let (shown, lost) = (s.shown.load(Relaxed), s.dropped.load(Relaxed));
        if !self.warned && shown + lost > 450 && lost * 8 > shown + lost && self.quality > 144 && !now.sound {
            self.warned = true;
            let q = QUALITIES[QUALITIES.iter().position(|&q| q == self.quality).unwrap_or(1).max(1) - 1];
            self.status = (format!("Too heavy for this computer. Pick {q}p and play it again."), true);
        }
        if !self.full_win {
            self.dirty = true;
        }
        self.place_video();
    }

    fn stats(&self) -> String {
        let (Some(p), Some(n)) = (&self.player, &self.now) else { return HINT.into() };
        let Some(t) = n.started else { return "Loading…".into() };
        let mut s = format!("Started in {t:.1} s");
        if !n.sound {
            let lost = p.s.dropped.load(Relaxed);
            s += &format!("  ·  {}p, {}  ·  {} of {} pictures skipped", self.quality, p.s.how.lock().unwrap(),
                lost, lost + p.s.shown.load(Relaxed));
        }
        if let Some(m) = self.mem.1 {
            s += &format!("  ·  using {m} MB");
        }
        if p.s.no_sound.load(Relaxed) {
            s += "  ·  no sound, is the sound card busy?";
        }
        s
    }

    // ---- drawing

    fn button(&mut self, x: i32, y: i32, h: i32, s: &str, act: Act, col: u32) -> i32 {
        let w = self.g.width(UI, s) + 18;
        let r = rect(x, y, w, h);
        if self.hover.as_ref() == Some(&act) {
            self.g.fill(r, FIELD);
        }
        self.g.text(UI, x + 9, y + h / 2 - 9, s, col);
        self.hits.push((r, act));
        w
    }

    fn check(&mut self, x: i32, s: &str, on: bool, act: Act) -> i32 {
        let w = self.g.width(SMALL, s) + 28;
        let hot = self.hover.as_ref() == Some(&act);
        self.g.frame(rect(x + 4, 12, 13, 13), 1, if hot { MUSTARD } else { SOFT });
        if on {
            self.g.fill(rect(x + 7, 15, 7, 7), MUSTARD);
        }
        self.g.text(SMALL, x + 22, 11, s, TEXT);
        self.hits.push((rect(x, 0, w, TOP), act));
        w
    }

    fn draw(&mut self) {
        self.dirty = false;
        self.hits.clear();
        self.g.clip = rect(0, 0, self.w, self.h);
        if !self.full_win {
            if !self.watching() {
                self.g.fill(self.body(), BG);
                self.draw_grid();
            }
            self.g.clip = rect(0, 0, self.w, self.h);
            self.draw_top();
            let y = self.h - FOOT;
            self.g.fill(rect(0, y, self.w, FOOT), BG);
            let (s, bad) = self.status.clone();
            let s = if s.is_empty() { self.stats() } else { s };
            self.g.text(SMALL, 12, y + 5, &s, if bad { MUSTARD } else { SOFT });
        }
        if self.track.is_some() {
            self.draw_subs();
        }
        if self.bar_shown() {
            self.draw_bar();
        }
        if let Some(m) = self.menu.take() {
            self.draw_menu(&m);
            self.menu = Some(m);
        }
        let seg = self.shm.as_ref().map_or(0, |s| s.seg);
        // While a video plays only the edges change, so don't send the middle.
        let b = if self.watching() && self.menu.is_none() { self.body() } else { rect(0, 0, 0, 0) };
        for (y, h) in [(0, b.y), (b.y + b.h, self.h - b.y - b.h)] {
            if h > 0 {
                let _ = self.c.shm_put_image(self.win, self.gc, self.w as u16, self.h as u16, 0, y as u16,
                    self.w as u16, h as u16, 0, y as i16, self.depth, ImageFormat::Z_PIXMAP.into(), false, seg, 0);
            }
        }
        // Wait until the server has copied it before drawing the next one.
        let _ = self.c.get_input_focus().map(|k| k.reply());
        if b != self.hole {
            self.hole = b;
            self.g.forget(b.y, b.h);
        }
    }

    fn draw_top(&mut self) {
        self.g.fill(rect(0, 0, self.w, TOP), PANEL);
        self.g.fill(rect(0, 0, 36, TOP), MUSTARD);
        self.g.text(LOGO, 11, 8, ":|", INK);
        let mut r = self.w - 4;
        for (s, act) in [("More", Act::More)] {
            r -= self.g.width(UI, s) + 18;
            self.button(r, 3, TOP - 6, s, act, TEXT);
        }
        r -= self.g.width(SMALL, "Full screen") + 28;
        self.check(r, "Full screen", self.full, Act::Full);
        r -= self.g.width(SMALL, "Sound only") + 28;
        self.check(r, "Sound only", self.sound, Act::Sound);
        let q = format!("{}p ▾", self.quality);
        r -= self.g.width(UI, &q) + 22;
        self.button(r, 3, TOP - 6, &q, Act::QualityMenu, TEXT);
        for (i, s) in ["Results", "Saved", "History"].into_iter().enumerate().rev() {
            r -= self.g.width(UI, s) + 18;
            let col = if self.tab == i && !self.watching() { MUSTARD } else { TEXT };
            self.button(r, 3, TOP - 6, s, Act::Tab(i), col);
        }
        r -= self.g.width(UI, "Search") + 26;
        self.button(r, 3, TOP - 6, "Search", Act::Search, TEXT);
        let f = rect(44, 5, r - 50, TOP - 10);
        self.g.fill(f, FIELD);
        if self.typing {
            self.g.frame(f, 1, MUSTARD);
        }
        self.hits.push((f, Act::Field));
        self.g.clip = rect(f.x + 4, f.y, f.w - 8, f.h);
        let before = self.g.width(UI, &self.field[..self.caret]);
        let x = f.x + 8 - (before - f.w + 24).max(0);
        if self.field.is_empty() && !self.typing {
            self.g.text(UI, x, f.y + 5, "Search or paste a link", SOFT);
        }
        let field = self.field.clone();
        if self.all && !field.is_empty() {
            let w = self.g.width(UI, &field);
            self.g.fill(rect(x - 1, f.y + 4, w + 2, f.h - 8), MUSTARD);
        }
        self.g.text(UI, x, f.y + 5, &field, if self.all { INK } else { TEXT });
        if self.typing && !self.all {
            self.g.fill(rect(x + before, f.y + 5, 1, f.h - 10), TEXT);
        }
        self.g.clip = rect(0, 0, self.w, self.h);
    }

    fn draw_grid(&mut self) {
        let b = self.body();
        self.g.clip = b;
        if self.items().is_empty() {
            let s = match (self.tab, self.searched) {
                (1, _) => "Nothing saved yet. Pick a video and press S to keep it here.",
                (2, _) => "Videos you play will show up here.",
                (_, false) => "Search for something, or paste a YouTube link.",
                _ => "",
            };
            let w = self.g.width(UI, s);
            self.g.text(UI, (self.w - w) / 2, b.y + 120, s, SOFT);
        }
        for i in 0..self.items().len() {
            let (x, y) = self.cell(i);
            if y + ROW < b.y || y > b.y + b.h {
                continue;
            }
            let v = self.items()[i].clone();
            if self.sel == Some(i) {
                self.g.fill(rect(x - 3, y - 3, TW + 6, TH + 6), MUSTARD);
            }
            match self.thumbs.get(&v.id) {
                Some(t) => self.g.thumb(x, y, t),
                None => self.g.fill(rect(x, y, TW, TH), PANEL),
            }
            if !v.len.is_empty() {
                let w = self.g.width(SMALL, &v.len) + 10;
                self.g.fill(rect(x + TW - w, y + TH - 19, w, 19), INK);
                self.g.text(SMALL, x + TW - w + 5, y + TH - 16, &v.len, TEXT);
            }
            for (n, l) in self.g.fit(TITLE, &v.title, TW, 2).iter().enumerate() {
                self.g.text(TITLE, x, y + TH + 5 + n as i32 * 17, l, TEXT);
            }
            let saved = self.saved.iter().any(|s| s.id == v.id);
            let mut info = if saved { "Saved  ·  ".to_string() } else { String::new() };
            info += &v.channel;
            if !v.info.is_empty() {
                info += &format!("  ·  {}", v.info);
            }
            let info = self.g.fit(SMALL, &info, TW, 1).join("");
            self.g.text(SMALL, x, y + TH + 41, &info, if saved { MUSTARD } else { SOFT });
            let r = rect(x, y.max(b.y), TW, ROW - 12);
            self.hits.push((rect(r.x, r.y, r.w, (y + ROW - 12).min(b.y + b.h) - r.y), Act::Card(i)));
        }
        let max = self.max_scroll();
        if max > 0 {
            let track = rect(self.w - 12, b.y, 12, b.h);
            let th = (b.h * b.h / (max + b.h)).max(30);
            let hot = self.drag || self.hover == Some(Act::Scroll);
            self.g.fill(rect(track.x + 2, b.y + (b.h - th) * self.scroll / max, 8, th), if hot { MUSTARD } else { FIELD });
            self.hits.push((track, Act::Scroll));
        }
    }

    fn draw_bar(&mut self) {
        let y = self.h - BAR - if self.full_win { 0 } else { FOOT };
        self.g.fill(rect(0, y, self.w, BAR), PANEL);
        let Some(p) = &self.player else { return };
        let (pos, len) = (p.s.now().max(0.0), *p.s.duration.lock().unwrap());
        let paused = p.s.paused.load(Relaxed);
        self.g.fill(rect(0, y, self.w, 6), FIELD);
        if len > 0.0 {
            self.g.fill(rect(0, y, (self.w as f64 * (pos / len).min(1.0)) as i32, 6), MUSTARD);
        }
        self.hits.push((rect(0, y - 3, self.w, 13), Act::SeekBar));
        let mut r = self.w - 6;
        let video = self.watching();
        let full = if self.full_win { "Exit full screen" } else { "Full screen" };
        let mut b = vec![("Stop", Act::Stop)];
        if video {
            b.push((full, Act::Full));
        }
        b.extend([("+30 s", Act::Skip(30)), (if paused { "Play" } else { "Pause" }, Act::Pause), ("−10 s", Act::Skip(-10))]);
        let subs = !self.tracks.is_empty();
        if subs {
            b.push(("Subtitles", Act::SubsMenu));
        }
        for (s, act) in b {
            r -= self.g.width(UI, s) + 20;
            let on = act == Act::SubsMenu && self.track.is_some();
            self.button(r, y + 10, BAR - 14, s, act, if on { MUSTARD } else { TEXT });
        }
        let t = format!("{} / {}", clock(pos as u32), clock(len as u32));
        r -= self.g.width(SMALL, &t) + 14;
        self.g.text(SMALL, r, y + 19, &t, SOFT);
        let title = self.now.as_ref().map_or(String::new(), |n| n.v.title.clone());
        let title = self.g.fit(TITLE, &title, r - 24, 1).join("");
        self.g.text(TITLE, 12, y + 18, &title, TEXT);
    }

    fn draw_menu(&mut self, m: &Menu) {
        let w = m.items.iter().map(|i| self.g.width(UI, &i.0)).max().unwrap_or(0) + 28;
        let h = m.items.len() as i32 * 30 + 8;
        let (x, y) = (m.x.min(self.w - w - 2).max(0), m.y.min(self.h - h - 2).max(0));
        self.hits.push((rect(0, 0, 0, 0), Act::More));
        self.g.fill(rect(x, y, w, h), FIELD);
        self.g.frame(rect(x, y, w, h), 1, SOFT);
        for (i, (s, act)) in m.items.iter().enumerate() {
            let r = rect(x + 1, y + 4 + i as i32 * 30, w - 2, 30);
            let hot = r.has(self.mouse.0, self.mouse.1);
            if hot {
                self.g.fill(r, MUSTARD);
            }
            self.g.text(UI, x + 14, r.y + 6, s, if hot { INK } else { TEXT });
            self.hits.push((r, act.clone()));
        }
    }

    // ---- input

    fn hit(&self, x: i32, y: i32) -> Option<Act> {
        self.hits.iter().rev().find(|h| h.0.has(x, y)).map(|h| h.1.clone())
    }

    fn open_menu(&mut self, x: i32, y: i32, items: Vec<(&str, Act)>) {
        self.menu = Some(Menu { x, y, items: items.into_iter().map(|(s, a)| (s.to_string(), a)).collect() });
        // The video would cover the menu, so step aside while it is open.
        if self.watching() {
            let _ = self.c.unmap_window(self.vid);
            self.g.fill(self.body(), BG);
        }
        self.dirty = true;
    }

    fn close_menu(&mut self) {
        if self.menu.take().is_some() && self.watching() {
            let _ = self.c.map_window(self.vid);
        }
        self.dirty = true;
    }

    fn act(&mut self, a: Act, x: i32) {
        match a {
            Act::Field => (self.typing, self.all) = (true, false),
            Act::Search => self.search(self.field.clone()),
            Act::Tab(t) => {
                if self.watching() {
                    self.stop();
                }
                self.show_tab(t)
            }
            Act::QualityMenu => {
                let l = [("144p, lightest", 144), ("240p", 240), ("360p", 360), ("480p, heaviest", 480)];
                self.open_menu(x - 30, TOP, l.iter().map(|(s, q)| (*s, Act::Quality(*q))).collect());
            }
            Act::Quality(q) => {
                self.quality = q;
                self.store();
                // switch the video that is playing, from the same spot
                if let (Some(n), Some(p)) = (&self.now, &self.player) {
                    if !n.sound {
                        let (v, at) = (n.v.clone(), p.s.now() as u32);
                        self.play(v, false);
                        if let Some(n) = self.now.as_mut() {
                            n.at = Some(at);
                        }
                    }
                }
            }
            Act::Sound => {
                self.sound = !self.sound;
                self.store()
            }
            Act::Full => {
                if self.watching() {
                    self.set_full(!self.full_win)
                } else {
                    self.full = !self.full;
                    self.store()
                }
            }
            Act::More => self.open_menu(x, TOP, vec![
                (if yt::data_dir().join("yt-dlp").exists() { "Update, if videos stop working" } else { "Get the backup, for stubborn videos" }, Act::Update),
                ("Put an icon on the desktop", Act::Icon), ("Quit", Act::Quit)]),
            Act::Card(i) => self.act(Act::Play(i, self.sound), x),
            Act::Play(i, sound) => {
                if let Some(v) = self.items().get(i).cloned() {
                    self.play(v, sound)
                }
            }
            Act::Save(i) => {
                let Some(v) = self.items().get(i).cloned() else { return };
                let n = self.saved.len();
                self.saved.retain(|s| s.id != v.id);
                let removed = self.saved.len() < n;
                if !removed {
                    self.saved.insert(0, v);
                }
                self.say(if removed { "Removed from Saved" } else { "Saved" }, false);
                self.store();
                self.scroll_to(self.scroll);
                self.want_thumbs();
            }
            Act::Channel(i) => {
                if let Some(v) = self.items().get(i) {
                    let c = v.channel.clone();
                    (self.field, self.caret) = (c.clone(), c.len());
                    self.search(c)
                }
            }
            Act::Copy(i) => {
                if let Some(v) = self.items().get(i) {
                    self.clip = format!("https://youtu.be/{}", v.id);
                    let _ = self.c.set_selection_owner(self.win, self.a.CLIPBOARD, 0u32);
                    self.say("Link copied", false);
                }
            }
            Act::Pause => {
                if let Some(p) = &self.player {
                    p.pause()
                }
            }
            Act::Skip(s) => {
                if let Some(p) = &self.player {
                    p.seek(p.s.now() + s as f64)
                }
            }
            Act::SeekBar => {
                if let Some(p) = &self.player {
                    let len = *p.s.duration.lock().unwrap();
                    p.seek(len * x as f64 / self.w as f64)
                }
            }
            Act::SubsMenu => {
                let names: Vec<String> = self.tracks.iter().take(12).enumerate().map(|(i, t)| {
                    let auto = t.auto && !t.key.starts_with("t:") && !t.name.contains("auto");
                    format!("{}{}{}", if self.track == Some(i) { "• " } else { "" }, t.name, if auto { " (automatic)" } else { "" })
                }).collect();
                let mut l = vec![("Off", Act::Track(None))];
                l.extend(names.iter().enumerate().map(|(i, n)| (n.as_str(), Act::Track(Some(i)))));
                let y = self.h - BAR - FOOT - l.len() as i32 * 30 - 12;
                self.open_menu(x - 40, y.max(0), l);
            }
            Act::Track(i) => {
                self.subs = i.and_then(|i| self.tracks.get(i)).map_or(String::new(), |t| t.key.clone());
                self.say("", false);
                self.set_track(i);
                self.store();
            }
            Act::Stop => self.stop(),
            Act::Scroll => self.drag = true,
            Act::Update => {
                let (post, jobs) = (self.post.clone(), self.jobs.clone());
                self.say("Downloading the backup, this can take a few minutes…", false);
                small_thread("update", move || {
                    match YouTube::new().update() {
                        Ok(s) => post.send(Msg::Say(s, false)),
                        Err(e) => post.send(Msg::Say(e, true)),
                    }
                    jobs.push(Job::Reload, true);
                });
            }
            Act::Icon => {
                let r = make_icon();
                self.say(&r.clone().unwrap_or_else(|e| e), r.is_err())
            }
            Act::Quit => self.quit = true,
        }
        self.dirty = true;
    }

    fn click(&mut self, b: u8, x: i32, y: i32) {
        if self.watching() && self.menu.is_none() && self.vid_box.has(x, y) {
            if b == 1 {
                self.act(Act::Pause, x);
            }
            return;
        }
        let hit = self.hit(x, y);
        if self.menu.is_some() {
            let inside = self.menu.as_ref().is_some_and(|m| m.items.iter().any(|i| Some(&i.1) == hit.as_ref()));
            self.close_menu();
            if inside && b == 1 {
                self.act(hit.unwrap(), x);
            }
            return;
        }
        match b {
            1 => {
                if hit != Some(Act::Field) && self.typing {
                    self.typing = false;
                    self.dirty = true;
                }
                if let Some(a) = hit {
                    self.act(a, x);
                }
                if self.drag {
                    self.drag_to(y);
                }
            }
            2 if hit == Some(Act::Field) => self.paste(AtomEnum::PRIMARY.into()),
            3 => {
                if let Some(Act::Card(i)) = hit {
                    self.select(i, false);
                    let saved = self.saved.iter().any(|s| s.id == self.items()[i].id);
                    self.open_menu(x, y, vec![("Play", Act::Play(i, false)), ("Play sound only", Act::Play(i, true)),
                        (if saved { "Remove from Saved" } else { "Save" }, Act::Save(i)),
                        ("Search this channel's name", Act::Channel(i)), ("Copy link", Act::Copy(i))]);
                }
            }
            4 | 5 if !self.watching() => self.scroll_to(self.scroll + if b == 4 { -80 } else { 80 }),
            _ => {}
        }
    }

    fn drag_to(&mut self, y: i32) {
        let (b, max) = (self.body(), self.max_scroll());
        let th = (b.h * b.h / (max + b.h)).max(30);
        self.scroll_to((y - b.y - th / 2) * max / (b.h - th).max(1));
        self.dirty = true;
    }

    fn motion(&mut self, x: i32, y: i32) {
        if (x, y) == self.mouse {
            return;
        }
        self.mouse = (x, y);
        self.mouse_at = Instant::now();
        if self.full_win {
            self.place_video();
        }
        if self.drag {
            return self.drag_to(y);
        }
        let h = self.hit(x, y);
        if self.menu.is_none() {
            if let Some(Act::Card(i)) = h {
                self.select(i, false);
            }
        }
        if h != self.hover || self.menu.is_some() {
            self.hover = h;
            self.dirty = true;
        }
    }

    fn paste(&self, from: u32) {
        let _ = self.c.convert_selection(self.win, from, self.a.UTF8_STRING, self.a.MEHTUBE_PASTE, 0u32);
    }

    fn insert(&mut self, s: &str) {
        if self.all {
            (self.field, self.caret) = (String::new(), 0);
            self.all = false;
        }
        let s: String = s.chars().filter(|c| !c.is_control()).take(300).collect();
        self.field.insert_str(self.caret, &s);
        self.caret += s.len();
        self.dirty = true;
    }

    fn sym(&self, code: u8, state: u16) -> u32 {
        let n = self.keys.keysyms_per_keycode as usize;
        let at = (code.saturating_sub(self.min_key)) as usize * n;
        let row = &self.keys.keysyms[at..(at + n).min(self.keys.keysyms.len())];
        let get = |i: usize| row.get(i).copied().filter(|&k| k != 0);
        let shift = (state & 1) as usize;
        let base = if state & 0x80 != 0 { get(4 + shift).or(get(shift)) } else { get(shift) }.or(get(0)).unwrap_or(0);
        if state & 2 != 0 && (0x61..=0x7a).contains(&base) { base - 32 } else { base }
    }

    fn key(&mut self, code: u8, state: u16) {
        let k = self.sym(code, state);
        let ctrl = state & 4 != 0;
        let ch = match k {
            0x20..=0x7e | 0xa0..=0xff => char::from_u32(k),
            0x0100_0100.. => char::from_u32(k - 0x0100_0000),
            0x20ac => Some('€'),
            0xffaa..=0xffb9 => char::from_u32(k - 0xff80),
            _ => None,
        };
        if ctrl && ch == Some('q') {
            self.quit = true;
            return;
        }
        if self.menu.is_some() {
            return self.close_menu();
        }
        self.dirty = true;
        if self.typing {
            let prev = |s: &str, i: usize| s[..i].chars().next_back().map_or(0, |c| i - c.len_utf8());
            let next = |s: &str, i: usize| s[i..].chars().next().map_or(i, |c| i + c.len_utf8());
            let wipe = self.all && matches!(k, 0xff08 | 0xffff);
            match k {
                _ if ctrl && ch == Some('a') => return self.all = true,
                _ if ctrl && ch == Some('v') => return self.paste(self.a.CLIPBOARD),
                _ if wipe => (self.field, self.caret) = (String::new(), 0),
                0xff08 if self.caret > 0 => {
                    self.caret = prev(&self.field, self.caret);
                    self.field.remove(self.caret);
                }
                0xffff if self.caret < self.field.len() => {
                    self.field.remove(self.caret);
                }
                0xff51 => self.caret = if self.all { 0 } else { prev(&self.field, self.caret) },
                0xff53 => self.caret = if self.all { self.field.len() } else { next(&self.field, self.caret) },
                0xff50 => self.caret = 0,
                0xff57 => self.caret = self.field.len(),
                0xff0d | 0xff8d => return self.search(self.field.clone()),
                0xff1b | 0xff09 | 0xff54 => self.typing = false,
                _ => {
                    if let (Some(c), false) = (ch, ctrl) {
                        self.insert(&c.to_string());
                    }
                }
            }
            self.all = false;
            return;
        }
        let (n, cols) = (self.items().len() as i32, self.cols());
        let step = |me: &mut App, s: i32| {
            let i = me.sel.map_or(0, |i| i as i32 + s);
            if (0..n).contains(&i) {
                me.select(i as usize, true)
            }
        };
        let playing = self.player.is_some();
        let watching = self.watching();
        match k {
            0xff51 if watching => self.act(Act::Skip(-10), 0),
            0xff53 if watching => self.act(Act::Skip(10), 0),
            0xff51 => step(self, -1),
            0xff53 => step(self, 1),
            0xff52 if !watching => step(self, -cols),
            0xff54 if !watching => step(self, cols),
            0xff55 if !watching => self.scroll_to(self.scroll - self.body().h),
            0xff56 if !watching => self.scroll_to(self.scroll + self.body().h),
            0xff0d | 0xff8d if !watching => {
                if let Some(i) = self.sel {
                    self.act(Act::Card(i), 0)
                }
            }
            0xff1b if self.full_win => self.set_full(false),
            0xff1b => self.stop(),
            0x20 if playing => self.act(Act::Pause, 0),
            0x66 | 0x46 if watching => self.act(Act::Full, 0),
            0x63 | 0x43 if playing && !self.tracks.is_empty() => {
                let on = if self.track.is_some() { None } else { Some(0) };
                self.act(Act::Track(on), 0)
            }
            0x2f => {
                (self.typing, self.all) = (true, true);
                self.dirty = true;
            }
            0x73 | 0x53 if !watching => {
                if let Some(i) = self.sel {
                    self.act(Act::Save(i), 0)
                }
            }
            0x61 | 0x41 if !watching => {
                if let Some(i) = self.sel {
                    self.act(Act::Play(i, true), 0)
                }
            }
            _ => {}
        }
    }

    fn message(&mut self, m: Msg) {
        match m {
            Msg::Results(n, v, more, added) if n == self.search_n => {
                let got = !v.is_empty();
                if added {
                    let known: HashSet<String> = self.results.iter().map(|r| r.id.clone()).collect();
                    self.results.extend(v.into_iter().filter(|x| !known.contains(&x.id)));
                } else {
                    self.results = v;
                }
                self.more = more.filter(|_| got);
                self.loading_more = false;
                if self.player.is_none() && self.now.is_none() {
                    self.say(if self.results.is_empty() { "Nothing found. Try other words." } else { "" }, false);
                }
                self.want_thumbs();
                self.dirty = true;
            }
            Msg::NoSearch(n, e) if n == self.search_n => {
                self.loading_more = false;
                self.more = None;
                self.say(&e, true)
            }
            Msg::Links(n, l) if n == self.play_n => {
                self.say("", false);
                self.links(l)
            }
            Msg::NoLinks(n, e, last) if n == self.play_n => {
                if last || !self.try_backup() {
                    self.now = None;
                    self.say(&format!("Can't play this one: {e}"), true)
                }
            }
            Msg::Thumb(id, t) if self.asked.contains(&id) && !self.watching() => {
                self.thumbs.insert(id, t);
                self.dirty = true;
            }
            Msg::Subs(n, r) if n == self.subs_n => match r {
                Ok(c) => self.cues = c,
                Err(e) => {
                    self.set_track(None);
                    self.say(&e, true)
                }
            },
            Msg::Say(s, bad) => self.say(&s, bad),
            _ => {}
        }
    }

    fn event(&mut self, e: Event) -> R<()> {
        match e {
            Event::Expose(e) if e.window == self.win => self.dirty = true,
            Event::Expose(_) => {
                if let Some(p) = &self.player {
                    p.s.redraw.store(true, Relaxed)
                }
            }
            Event::ConfigureNotify(e) if e.window == self.win => self.resize(e.width as i32, e.height as i32)?,
            Event::MotionNotify(e) => self.motion(e.event_x as i32, e.event_y as i32),
            Event::ButtonPress(e) => {
                self.mouse_at = Instant::now();
                self.click(e.detail, e.event_x as i32, e.event_y as i32)
            }
            Event::ButtonRelease(_) => self.drag = false,
            Event::KeyPress(e) => self.key(e.detail, u16::from(e.state)),
            Event::MappingNotify(_) => {
                let max = self.c.setup().max_keycode;
                self.keys = self.c.get_keyboard_mapping(self.min_key, max - self.min_key + 1)?.reply()?;
            }
            Event::ClientMessage(e) if e.format == 32 && e.data.as_data32()[0] == self.a.WM_DELETE_WINDOW => self.quit = true,
            Event::SelectionNotify(e) if e.property != 0 => {
                let p = self.c.get_property(true, self.win, e.property, AtomEnum::ANY, 0, 4096)?.reply()?;
                self.insert(&String::from_utf8_lossy(&p.value));
            }
            Event::SelectionRequest(e) => {
                let mut prop = if e.property == 0 { e.target } else { e.property };
                if e.target == self.a.TARGETS {
                    self.c.change_property32(PropMode::REPLACE, e.requestor, prop, AtomEnum::ATOM,
                        &[self.a.TARGETS, self.a.UTF8_STRING, AtomEnum::STRING.into()])?;
                } else if e.target == self.a.UTF8_STRING || e.target == u32::from(AtomEnum::STRING) {
                    self.c.change_property8(PropMode::REPLACE, e.requestor, prop, e.target, self.clip.as_bytes())?;
                } else {
                    prop = 0;
                }
                self.c.send_event(false, e.requestor, EventMask::NO_EVENT, SelectionNotifyEvent {
                    response_type: SELECTION_NOTIFY_EVENT, sequence: 0, time: e.time, requestor: e.requestor,
                    selection: e.selection, target: e.target, property: prop })?;
            }
            _ => {}
        }
        Ok(())
    }

    fn run(&mut self, inbox: Receiver<Msg>) -> R<()> {
        let mut fds = [self.c.stream().as_raw_fd(), self.post.1].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        while !self.quit {
            while let Some(e) = self.c.poll_for_event()? {
                self.event(e)?;
            }
            while let Ok(m) = inbox.try_recv() {
                self.message(m);
            }
            if self.quit {
                break;
            }
            let t = Instant::now();
            if self.peek.as_ref().is_some_and(|p| p.0 <= t) {
                let id = self.peek.take().unwrap().1;
                let mut q = self.jobs.0.lock().unwrap();
                q.retain(|j| !matches!(j, Job::Peek(_)));
                drop(q);
                if !self.watching() {
                    self.jobs.push(Job::Peek(id), false);
                }
            }
            if self.player.is_some() && self.tick <= t {
                let quick = self.now.as_ref().is_some_and(|n| n.started.is_none());
                self.tick = t + Duration::from_millis(if quick { 100 } else { 500 });
                self.check_player();
                if self.full_win && self.body().h < self.h {
                    self.dirty = true;
                }
            }
            let subs = self.check_subs();
            if self.dirty {
                self.draw();
                continue; // events may have come in meanwhile
            }
            self.c.flush()?;
            let mut wait = Duration::from_secs(60);
            if let Some(p) = &self.peek {
                wait = wait.min(p.0.saturating_duration_since(t));
            }
            if self.player.is_some() {
                wait = wait.min(self.tick.saturating_duration_since(t));
            }
            if let Some(d) = subs {
                wait = wait.min(d);
            }
            unsafe {
                libc::poll(fds.as_mut_ptr(), 2, wait.as_millis() as i32 + 1);
                if fds[1].revents != 0 {
                    let mut b = 0u64;
                    libc::read(self.post.1, &mut b as *mut u64 as *mut _, 8);
                }
            }
        }
        self.stop();
        self.store();
        trim_thumbs();
        Ok(())
    }
}

/// A menu entry and a desktop icon that start this very file, wherever it is.
fn make_icon() -> Result<String, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let entry = format!("[Desktop Entry]\nType=Application\nName=MehTube\nComment=YouTube for old computers\n\
        Exec=\"{}\"\nIcon=multimedia-video-player\nCategories=AudioVideo;Video;Player;\n", me.display());
    let apps = yt::home().join(".local/share/applications");
    let _ = std::fs::create_dir_all(&apps);
    std::fs::write(apps.join("mehtube.desktop"), &entry).map_err(|e| e.to_string())?;
    let desk = yt::home().join("Desktop");
    if !desk.is_dir() {
        return Ok("Added to the menu. Keep the MehTube file where it is now.".into());
    }
    use std::os::unix::fs::PermissionsExt;
    let f = desk.join("mehtube.desktop");
    std::fs::write(&f, &entry).map_err(|e| e.to_string())?;
    let _ = std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755));
    Ok("Icon added. Keep the MehTube file where it is now.".into())
}

fn main() {
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 1); // one heap for all threads, much less waste
        libc::mallopt(libc::M_MMAP_THRESHOLD, 64 * 1024); // big blocks go straight back when freed
        libc::mallopt(libc::M_TRIM_THRESHOLD, 128 * 1024);
    }
    let (tx, rx) = channel();
    let wake = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
    let r = App::new(Post(tx, wake)).and_then(|mut a| {
        if let Some(u) = std::env::args().nth(1) {
            a.search(u); // a link given by MehBrowse
        }
        a.run(rx)
    });
    if let Err(e) = r {
        eprintln!("MehTube stopped: {e}");
        std::process::exit(1);
    }
    std::process::exit(0); // don't wait for background downloads
}
