//! MehBrowse - a web browser for very old computers.
mod ads;
mod cook;
mod dialog;
mod feed;
mod gfx;
mod ghost;
mod host;
mod launch;
mod lexer;
mod net;
mod page;
mod paint;
mod shm;

use blitz_traits::events::*;
use gfx::{rect, Face, Gfx, Rect};
use host::{call_api, num, Act};
use keyboard_types::{Code, Key, Location, Modifiers, NamedKey};
use net::{Ask, Kind, Reply};
use page::{Load, Msg, Page, Wire};
use serde_json::{json, Value};
use shm::Shm;
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet, VecDeque};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use url::Url;
use x11rb::connection::Connection;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;

const BG: u32 = 0xff201b29;
const PANEL: u32 = 0xff2c2538;
const FIELD: u32 = 0xff3a3149;
const TEXT: u32 = 0xfff1ecf6;
const SOFT: u32 = 0xffb0a5c0;
const MUSTARD: u32 = 0xfff2b632;
const UI: Face = Face(false, 14);
const SMALL: Face = Face(false, 12);
const ICON: Face = Face(false, 17);
const BOLD: Face = Face(true, 12);

const TABS: i32 = 25;
const BAR: i32 = 12; // scroll bar

thread_local! {
    /// 1: the pointer is a watch because a script is busy, 2: there is also a line of text.
    static BUSY: Cell<u8> = const { Cell::new(0) };
    static HEIGHT: Cell<i32> = const { Cell::new(0) };
    /// How high the bar at the top is.
    static BAR_HEIGHT: Cell<i32> = const { Cell::new(36) };
}

fn top() -> i32 {
    BAR_HEIGHT.get()
}

/// What this window is for.
enum Mode {
    Browser,
    Launcher,
    App(launch::Site),
}

x11rb::atom_manager! {
    Atoms: AtomsCookie {
        WM_PROTOCOLS, WM_DELETE_WINDOW, _NET_WM_NAME, UTF8_STRING, _NET_WM_STATE,
        _NET_WM_STATE_FULLSCREEN, CLIPBOARD, TARGETS, MEH_PASTE, MEH_OPEN, _NET_WM_ICON, _NET_CLIENT_LIST, _NET_ACTIVE_WINDOW, CARDINAL,
    }
}

#[derive(Clone, PartialEq, Debug)]
enum Do {
    Back,
    Forward,
    Reload,
    Stop,
    Field,
    Js,
    Star,
    Menu,
    NewTab,
    Tab(usize),
    CloseTab(usize),
    Go(String),
    GoNew(String),
    CopyText(String),
    Outside(String),
    Choose(u64, usize),
    Forget,
    Ads,
    Zoom(i32),
    Full,
    Icon,
    Quit,
    Nothing,
    // MehLaunch and its apps
    Home,
    Browse(String),
    ToLauncher,
    Launcher,
    AppOpen(String),
    AppDesk(String, bool),
    AppName(String),
    AppMove(String, i32),
    AppGone(String),
    AppWhere(String, bool),
    Paste,
}

struct Menu {
    r: Rect,
    items: Vec<(String, Do)>,
    top: usize,
}

struct Entry {
    url: String,
    title: String,
    scroll: f64,
    page: u32,
    state: Option<String>,
}

struct Loading {
    id: u32,
    cancel: Arc<AtomicBool>,
    how: How,
    url: String,
    plain_http: bool, // typed without https://, so http:// may be tried too
    get: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum How {
    New,
    Replace,
    Hist(usize),
}

#[derive(Default)]
struct Tab {
    page: Option<Page>,
    hist: Vec<Entry>,
    at: usize,
    loading: Option<Loading>,
    title: String,
    session: Rc<RefCell<HashMap<String, String>>>,
    aside: Vec<Aside>,
    shade: Option<Shade>,
}

/// A page that was left but is still alive, for Back and Forward.
struct Aside {
    at: usize, // which history entry it was showing
    page: Page,
    left: Instant,
}

/// The picture from last time, on the screen until the page itself is ready.
struct Shade {
    g: ghost::Ghost,
    load: u32,
    since: Instant,
    wheel: f64,
    hurry: bool,
}

/// A page that's fetched before the click is complete.
struct Early {
    id: u32,
    url: String,
    cancel: Arc<AtomicBool>,
    at: Instant,
    reply: Option<Result<Reply, String>>,
    pressed: bool, // by a mouse button that went down, not just by a resting mouse
}

struct App {
    mode: Mode,
    stale: Option<Instant>, // since when the launcher shows something old
    seen: Option<std::time::SystemTime>, // which state of the shelf it shows
    c: Rc<RustConnection>,
    a: Atoms,
    win: u32,
    root: u32,
    gc: u32,
    depth: u8,
    shm: Option<Shm>,
    g: Gfx,
    w: i32,
    h: i32,
    cursors: [u32; 3],
    cursor: u8,
    keys: GetKeyboardMappingReply,
    min_key: u8,
    inbox_events: Rc<RefCell<VecDeque<Event>>>,
    wire: Wire,
    fonts: blitz_dom::FontContext,
    cache: paint::Cache,

    tabs: Vec<Tab>,
    cur: usize,
    ids: u32,
    marks: Vec<(String, String)>,
    history: Vec<(String, String)>,
    no_js: HashSet<String>,
    zoom: f32,

    field: String,
    caret: usize,
    all: bool,
    typing: bool,
    clip: String,
    menu: Option<Menu>,
    hits: Vec<(Rect, Do)>,
    mouse: (i32, i32),
    mods: u16,
    buttons: u8,
    drag_bar: bool,
    full: bool,
    note: Option<(String, Instant)>,
    link: String,
    ui: bool,        // the bars need drawing
    whole: bool,     // the page needs drawing
    scroll: f64,     // what's on the screen now
    next_frame: Instant,
    last_click: (Instant, i32, i32),
    saved: Instant,
    quit: bool,
    spare: Option<page::Js>, // for the next page
    quiet: Instant,          // since when nothing happens
    trash: Vec<Page>,        // pages to free when there's time
    early: Option<Early>,
    early_ok: HashMap<String, bool>, // does fetching early work out on this site? Some handle clicks with scripts
    hover: Instant,          // since when the mouse is on this link
    touched: Instant,        // last time the user did something
    tip: bool,               // the text at the bottom needs drawing
    tip_was: i32,            // how wide it is on the screen
}

type R<T> = Result<T, Box<dyn std::error::Error>>;

fn home() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or("/tmp".into())
}

fn user_dir(kind: &str, or: &str) -> PathBuf {
    let o = std::process::Command::new("xdg-user-dir").arg(kind).output().ok().map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());
    match o {
        Some(p) if p.starts_with('/') && PathBuf::from(&p) != home() => p.into(),
        _ => home().join(or),
    }
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

pub fn html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

/// What was typed: an address, or words to search for. True: http:// is worth a try too.
fn guess(s: &str) -> (String, bool) {
    let s = s.trim();
    let scheme = s.split(':').next().unwrap_or("");
    if s.contains("://") || matches!(scheme, "about" | "data" | "meh" | "javascript" | "view-source") {
        return (s.into(), false);
    }
    if s.starts_with('/') {
        return (format!("file://{s}"), false);
    }
    let host = s.split(['/', '?', '#']).next().unwrap_or("");
    let name = host.split(':').next().unwrap_or("");
    let dotted = name.contains('.') && !name.ends_with('.') && !name.starts_with('.') && name.rsplit('.').next().is_some_and(|t| t.len() > 1 || t.parse::<u8>().is_ok());
    if !s.contains(' ') && (dotted || name == "localhost") {
        let local = name == "localhost" || name.parse::<std::net::IpAddr>().is_ok();
        return (format!("{}://{s}", if local { "http" } else { "https" }), !local);
    }
    (format!("https://html.duckduckgo.com/html/?q={}", enc(s)), false)
}

fn video(u: &Url) -> Option<String> {
    let h = u.host_str()?.trim_start_matches("www.").trim_start_matches("m.");
    let id = match h {
        "youtu.be" => u.path().trim_start_matches('/').to_string(),
        "youtube.com" | "youtube-nocookie.com" => {
            if u.path() == "/watch" {
                u.query_pairs().find(|q| q.0 == "v")?.1.to_string()
            } else {
                u.path().strip_prefix("/shorts/").or(u.path().strip_prefix("/embed/"))?.to_string()
            }
        }
        _ => return None,
    };
    let id: String = id.chars().take_while(|c| c.is_ascii_alphanumeric() || "-_".contains(*c)).collect();
    (id.len() == 11).then(|| format!("https://www.youtube.com/watch?v={id}"))
}

fn find_program(names: &[&str]) -> Option<PathBuf> {
    let path = std::env::var("PATH").unwrap_or_default();
    let mut dirs: Vec<PathBuf> = vec![home().join(".local/bin")];
    dirs.extend(path.split(':').map(PathBuf::from));
    names.iter().find_map(|n| dirs.iter().map(|d| d.join(n)).find(|p| p.is_file()))
}

pub fn big_browser() -> Option<PathBuf> {
    find_program(&["firefox-esr", "firefox", "badwolf", "x-www-browser"])
}

fn spawn(p: PathBuf, arg: &str) -> bool {
    start(p, &[arg])
}

/// This program. After an update the name of the old file gets a remark, but the new one is in its place.
fn me() -> PathBuf {
    let p = std::env::current_exe().unwrap_or("mehbrowse".into());
    match p.to_str().and_then(|s| s.strip_suffix(" (deleted)")) {
        Some(s) => s.into(),
        None => p,
    }
}

fn start(p: PathBuf, args: &[&str]) -> bool {
    use std::process::{Command, Stdio};
    let r = Command::new(p).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    if let Ok(mut c) = r {
        std::thread::spawn(move || c.wait());
        return true;
    }
    false
}

fn log(s: &str) {
    if std::env::var_os("MEHBROWSE_LOG").is_some() {
        eprintln!("main: {s}");
    }
}

/// What the program takes at the moment, in MB.
fn memory() -> usize {
    let s = std::fs::read_to_string("/proc/self/statm").unwrap_or_default();
    s.split(' ').nth(1).and_then(|p| p.parse::<usize>().ok()).unwrap_or(0) >> 8
}

/// The window of an app that's already open.
fn find_window(c: &RustConnection, a: &Atoms, root: u32, name: &str) -> Option<u32> {
    let l = c.get_property(false, root, a._NET_CLIENT_LIST, AtomEnum::WINDOW, 0, 4096).ok()?.reply().ok()?;
    let l: Vec<u32> = l.value32()?.collect();
    l.into_iter().find(|&w| {
        let p = c.get_property(false, w, AtomEnum::WM_CLASS, AtomEnum::STRING, 0, 256).ok().and_then(|p| p.reply().ok());
        p.is_some_and(|p| p.value.split(|b| *b == 0).next() == Some(name.as_bytes()))
    })
}

/// If this app is open already, bring it to the front and let it show the address.
fn hand_over(name: &str, url: Option<&str>) -> bool {
    let run = || -> R<bool> {
        let (c, n) = x11rb::connect(None)?;
        let a = Atoms::new(&c)?.reply()?;
        let root = c.setup().roots[n].root;
        let Some(w) = find_window(&c, &a, root, name) else { return Ok(false) };
        if let Some(u) = url {
            c.change_property8(PropMode::REPLACE, w, a.MEH_OPEN, a.UTF8_STRING, u.as_bytes())?;
        }
        let e = ClientMessageEvent::new(32, w, a._NET_ACTIVE_WINDOW, [2u32, 0, 0, 0, 0]);
        c.send_event(false, root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, e)?;
        c.map_window(w)?;
        c.get_input_focus()?.reply()?;
        Ok(true)
    };
    run().unwrap_or(false)
}

impl App {
    fn new(wire: Wire, mode: Mode) -> R<App> {
        BAR_HEIGHT.set(match mode { Mode::Browser => 36, Mode::App(_) => 30, Mode::Launcher => 0 });
        let (c, n) = x11rb::connect(None)?;
        let a = Atoms::new(&c)?.reply()?;
        let s = &c.setup().roots[n];
        let (root, depth) = (s.root, s.root_depth);
        let (sw, sh) = (s.width_in_pixels as i32, s.height_in_pixels as i32);
        if depth != 24 && depth != 32 {
            return Err("MehBrowse needs a 24-bit colour screen".into());
        }
        c.shm_query_version()?.reply()?;
        let (win, gc) = (c.generate_id()?, c.generate_id()?);
        let (w, h) = if matches!(mode, Mode::Launcher) { (sw.min(900), (sh - 60).clamp(360, 560)) } else { (sw.min(1200), (sh - 50).clamp(360, 900)) };
        let ev = EventMask::EXPOSURE | EventMask::STRUCTURE_NOTIFY | EventMask::KEY_PRESS | EventMask::KEY_RELEASE | EventMask::FOCUS_CHANGE
            | EventMask::BUTTON_PRESS | EventMask::BUTTON_RELEASE | EventMask::POINTER_MOTION | EventMask::LEAVE_WINDOW
            | if matches!(mode, Mode::App(_)) { EventMask::PROPERTY_CHANGE } else { EventMask::NO_EVENT };
        c.create_window(depth, win, root, 0, 0, w as u16, h as u16, 0, WindowClass::INPUT_OUTPUT, 0,
            &CreateWindowAux::new().background_pixmap(0u32).event_mask(ev))?;
        c.create_gc(gc, win, &CreateGCAux::new().graphics_exposures(0))?;
        let class = match &mode { Mode::Browser => "mehbrowse\0MehBrowse\0".into(), Mode::Launcher => "mehlaunch\0MehLaunch\0".into(), Mode::App(s) => format!("mehapp-{0}\0mehapp-{0}\0", s.id) };
        c.change_property8(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, class.as_bytes())?;
        if !matches!(mode, Mode::Browser) {
            let icon = launch::window_icon(if let Mode::App(s) = &mode { &s.id } else { "" });
            c.change_property32(PropMode::REPLACE, win, a._NET_WM_ICON, AtomEnum::CARDINAL, &icon)?;
        }
        c.change_property32(PropMode::REPLACE, win, a.WM_PROTOCOLS, AtomEnum::ATOM, &[a.WM_DELETE_WINDOW])?;
        let mut hints = x11rb::properties::WmSizeHints::new();
        hints.min_size = Some((480, 300));
        hints.set_normal_hints(&c, win)?;
        let font = c.generate_id()?;
        c.open_font(font, b"cursor")?;
        let mut cursors = [0u32; 3];
        for (i, g) in [68u16, 60, 152].iter().enumerate() {
            cursors[i] = c.generate_id()?;
            c.create_glyph_cursor(cursors[i], font, font, *g, g + 1, 0, 0, 0, 0xffff, 0xffff, 0xffff)?;
        }
        dialog::OWNER.store(win, Relaxed);
        c.map_window(win)?;
        let (min_key, max_key) = (c.setup().min_keycode, c.setup().max_keycode);
        let keys = c.get_keyboard_mapping(min_key, max_key - min_key + 1)?.reply()?;
        c.flush()?;
        let c = Rc::new(c);
        let q: Rc<RefCell<VecDeque<Event>>> = Default::default();
        let (c2, q2, del) = (c.clone(), q.clone(), a.WM_DELETE_WINDOW);
        let (watch, pen, plain) = (c.generate_id()?, c.generate_id()?, c.generate_id()?);
        c.create_glyph_cursor(watch, font, font, 150, 151, 0, 0, 0, 0xffff, 0xffff, 0xffff)?;
        c.open_font(plain, b"fixed")?;
        c.create_gc(pen, win, &CreateGCAux::new().foreground(MUSTARD & 0xffffff).background(PANEL & 0xffffff).font(plain))?;
        let (syms, per) = (keys.keysyms.clone(), keys.keysyms_per_keycode as usize);
        host::PEEK.with(|p| *p.borrow_mut() = Some(Box::new(move |ran| {
            let long = ran > Duration::from_secs(3);
            let mut stop = false;
            while let Ok(Some(e)) = c2.poll_for_event() {
                // what leads away from the page stops its script, in doubt only one that takes long
                stop |= match &e {
                    Event::KeyPress(k) => {
                        let state = u16::from(k.state);
                        match syms.get((k.detail - min_key) as usize * per).copied().unwrap_or(0) {
                            0xff1b | 0xffc2 => true, // Esc, F5
                            0x71 | 0x77 | 0x72 => state & 4 != 0, // Ctrl and Q, W, R
                            0xff51 | 0xff53 => state & 8 != 0, // Alt and an arrow
                            0x74 | 0x6c | 0xff09 => long && state & 4 != 0, // Ctrl and T, L, Tab
                            _ => false,
                        }
                    }
                    Event::ButtonPress(b) => b.detail == 1 && (b.event_y as i32) < top() && (long || b.event_x < 104),
                    Event::ClientMessage(m) => m.format == 32 && m.data.as_data32()[0] == del,
                    _ => false,
                };
                q2.borrow_mut().push_back(e);
            }
            // the window can't draw itself now, so say with the simplest means what's going on
            if ran > Duration::from_millis(800) && BUSY.get() == 0 {
                BUSY.set(1);
                let _ = c2.change_window_attributes(win, &ChangeWindowAttributesAux::new().cursor(watch));
                let _ = c2.flush();
            }
            if long && !stop && BUSY.get() == 1 {
                BUSY.set(2);
                let _ = c2.image_text8(win, pen, 8, HEIGHT.get() as i16 - 7, b" This page is still busy. Esc stops it. ");
                let _ = c2.flush();
            }
            stop
        })));
        host::ASK.with(|p| *p.borrow_mut() = Some(Box::new(dialog::ask)));
        let lib: Value = std::fs::read(net::data_dir().join("library.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        let list = |k: &str| -> Vec<(String, String)> {
            lib[k].as_array().into_iter().flatten().filter_map(|v| Some((v[0].as_str()?.to_string(), v[1].as_str()?.to_string()))).collect()
        };
        ads::ON.store(lib["ads"].as_bool() != Some(true), Relaxed);
        let t = Instant::now();
        let mut app = App {
            stale: None, seen: None,
            c, a, win, root, gc, depth, shm: None, g: Gfx::new(), w: 0, h: 0, cursors, cursor: 0, keys, min_key, inbox_events: q, wire,
            fonts: page::fonts(), cache: Default::default(), tabs: vec![], cur: 0, ids: 0,
            marks: match &mode { Mode::App(s) => launch::Shelf::read().marks.into_iter().filter(|m| m.site == s.id).map(|m| (m.url, m.title)).collect(), _ => list("marks") }, history: list("history"),
            no_js: lib["nojs"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(String::from)).collect(),
            zoom: lib["zoom"].as_f64().unwrap_or(1.0) as f32,
            field: String::new(), caret: 0, all: false, typing: true, clip: String::new(), menu: None, hits: vec![], mouse: (-1, -1), mods: 0, buttons: 0,
            drag_bar: false, full: false, note: None, link: String::new(), ui: true, whole: true, scroll: 0.0, next_frame: t, last_click: (t, 0, 0), saved: t, quit: false, spare: None, quiet: t, trash: vec![], early: None, early_ok: HashMap::new(), hover: t, touched: t, tip: false, tip_was: 0, mode,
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
        HEIGHT.set(h);
        self.fit();
        Ok(())
    }

    fn fit(&mut self) {
        let b = self.body();
        let z = self.zoom;
        for t in &mut self.tabs {
            if let Some(p) = &mut t.page {
                if p.host.view.get() != (b.w, b.h) {
                    p.resize(b.w, b.h, z);
                }
            }
        }
        (self.ui, self.whole) = (true, true);
    }

    /// Where the page goes.
    fn body(&self) -> Rect {
        let y = if self.full { 0 } else { top() + if self.tabs.len() > 1 { TABS } else { 0 } };
        rect(0, y, (self.w - BAR).max(50), (self.h - y).max(50))
    }

    fn tab(&mut self) -> &mut Tab {
        let i = self.cur;
        &mut self.tabs[i]
    }

    fn page(&mut self) -> Option<&mut Page> {
        let i = self.cur;
        self.tabs[i].page.as_mut()
    }

    fn say(&mut self, s: &str) {
        self.note = Some((s.into(), Instant::now() + Duration::from_secs(5)));
        self.ui = true;
    }

    fn here(&self) -> String {
        let t = &self.tabs[self.cur];
        if let Some(l) = &t.loading {
            return l.url.clone();
        }
        t.hist.get(t.at).map_or(String::new(), |e| e.url.clone())
    }

    fn show_address(&mut self) {
        if !self.typing {
            let u = self.here();
            self.field = if u.starts_with("meh:") { String::new() } else { u };
            self.caret = self.field.len();
        }
        let t = &self.tabs[self.cur];
        let name = match &self.mode {
            Mode::Launcher => "MehLaunch".to_string(),
            Mode::App(s) if t.title.is_empty() || t.title.contains(&s.name) => if t.title.is_empty() { s.name.clone() } else { t.title.clone() },
            Mode::App(s) => format!("{} - {}", t.title, s.name),
            Mode::Browser if t.title.is_empty() => "MehBrowse".to_string(),
            Mode::Browser => format!("{} - MehBrowse", t.title),
        };
        let _ = self.c.change_property8(PropMode::REPLACE, self.win, self.a._NET_WM_NAME, self.a.UTF8_STRING, name.as_bytes());
        let _ = self.c.change_property8(PropMode::REPLACE, self.win, AtomEnum::WM_NAME, AtomEnum::STRING, name.as_bytes());
        self.ui = true;
    }

    // ---------------------------------------------------------------- going places

    fn new_tab(&mut self, url: &str, show: bool) {
        self.tabs.push(Tab::default());
        let i = self.tabs.len() - 1;
        let was = self.cur;
        self.cur = i;
        self.open(url, How::New, false);
        if !show {
            self.cur = was;
        }
        self.fit();
        if show {
            self.typing = url == "meh:home" && matches!(self.mode, Mode::Browser);
            self.all = false;
            self.show_address();
        }
    }

    fn close_tab(&mut self, i: usize) {
        let mut t = self.tabs.remove(i);
        for mut p in t.page.take().into_iter().chain(t.aside.drain(..).map(|a| a.page)) {
            p.leave(false);
            self.trash.push(p);
        }
        if self.tabs.is_empty() {
            self.quit = true;
            self.tabs.push(Tab::default());
            self.cur = 0;
            return;
        }
        if self.cur > i || self.cur >= self.tabs.len() {
            self.cur -= 1;
        }
        self.typing = false;
        self.fit();
        self.show_address();
    }

    fn open(&mut self, s: &str, how: How, typed: bool) {
        let (s, plain_http) = if typed { guess(s) } else { (s.to_string(), false) };
        if let Some(code) = s.strip_prefix("javascript:") {
            let code = String::from_utf8_lossy(&net::percent(code.as_bytes())).into_owned();
            if let Some(p) = self.page() {
                p.js_call(|c, h| { call_api(c, h, "link", (code,)); });
            }
            return;
        }
        let url = match Url::parse(&s) {
            Ok(u) => u,
            Err(e) => return self.say(&format!("That's not an address MehBrowse understands ({e})")),
        };
        if let Mode::Launcher = self.mode {
            if url.as_str() != "meh:launch" {
                return self.launch_do(&url);
            }
        }
        if let (Some(v), true) = (video(&url), !matches!(how, How::Hist(_))) {
            if let Some(p) = find_program(&["mehtube"]) {
                spawn(p, &v);
                return self.say("Opening the video in MehTube");
            }
        }
        if matches!(url.scheme(), "mailto" | "tel") {
            return self.say(&format!("MehBrowse can't open {} links. The address is {}", url.scheme(), url.path()));
        }
        // only a jump within this page?
        let t = &mut self.tabs[self.cur];
        if let (Some(p), Some(e), How::New) = (&mut t.page, t.hist.get(t.at), how) {
            let now = p.host.url.borrow().clone();
            let bare = |u: &Url| { let mut u = u.clone(); u.set_fragment(None); u };
            if bare(&now) == bare(&url) && url.fragment().is_some() && e.page == p.id {
                self.jump(&url);
                return;
            }
        }
        let a = Ask::get(Kind::Page, url, None, Default::default());
        self.load(a, how, plain_http);
    }

    fn jump(&mut self, url: &Url) {
        self.note_scroll();
        let t = &mut self.tabs[self.cur];
        let Some(p) = &mut t.page else { return };
        let old = p.host.url.replace(url.clone()).to_string();
        p.layout();
        let f = String::from_utf8_lossy(&net::percent(url.fragment().unwrap_or("").as_bytes())).into_owned();
        if f.is_empty() || f == "top" {
            p.host.scroll_to(0.0, 0.0);
        } else {
            p.host.doc.borrow_mut().scroll_to_fragment(&f);
        }
        if old != url.as_str() {
            t.hist.truncate(t.at + 1);
            t.hist.push(Entry { url: url.to_string(), title: t.title.clone(), scroll: 0.0, page: p.id, state: None });
            t.at += 1;
            p.host.hlen.set(t.hist.len());
            let now = url.to_string();
            p.js_call(|c, h| { call_api(c, h, "hash", (old, now)); });
        }
        p.host.changed.set(true);
        self.whole = true;
        self.show_address();
    }

    fn note_scroll(&mut self) {
        let t = self.tab();
        if let (Some(p), Some(e)) = (&t.page, t.hist.get_mut(t.at)) {
            e.scroll = p.host.view_of().1;
        }
    }

    fn load(&mut self, mut a: Ask, how: How, plain_http: bool) {
        self.ids += 1;
        let mut id = self.ids;
        let url = a.url.to_string();
        if let Some(l) = self.tab().loading.take() {
            l.cancel.store(true, Relaxed);
        }
        self.tab().shade = None;
        let get = a.method == "GET";
        // maybe it was already sent for while the mouse button went down
        let early = self.early.take().filter(|e| get && e.url == url && e.at.elapsed() < Duration::from_secs(20) && !matches!(e.reply, Some(Err(_))));
        let mut there = None;
        let sent = early.is_some();
        if let Some(e) = early {
            self.early_ok.insert(net::site(a.url.host_str().unwrap_or("")).to_string(), true);
            log(&format!("fetched {:?} before the click", e.at.elapsed()));
            (id, a.cancel, there) = (e.id, e.cancel, e.reply);
        }
        self.tab().loading = Some(Loading { id, cancel: a.cancel.clone(), how, url: url.clone(), plain_http, get });
        self.typing = false;
        self.show_address();
        if get && there.is_none() {
            self.show_shade(&url, id, how);
        }
        if a.url.scheme() == "meh" || a.url.scheme() == "about" {
            let body = match a.url.as_str() { "meh:home" => self.start_page(), "meh:launch" => self.shelf_page(), _ => String::new() };
            let r = Reply { status: 200, url: a.url, headers: vec![("content-type".into(), "text/html;charset=utf-8".into())], body: body.into_bytes() };
            return self.loaded(id, Ok(r));
        }
        if a.page.is_none() && matches!(how, How::New) {
            a.page = None;
        }
        if let Some(r) = there {
            return self.loaded(id, r);
        }
        if !sent {
            let w = self.wire.clone();
            net::send(a, Box::new(move |r| w.send(Msg::Loaded(id, r))));
        }
    }

    /// Show how the page looked last time, right now.
    fn show_shade(&mut self, url: &str, load: u32, how: How) {
        let t = self.tab();
        if let How::Hist(k) = how {
            // not for a reload, and only when it starts at the top
            if k == t.at && t.page.is_some() || t.hist.get(k).is_some_and(|e| e.scroll > 0.0) {
                return;
            }
        }
        let b = self.body();
        if let Some(g) = ghost::find(url, b.w, b.h, self.zoom) {
            log(&format!("saved picture, {} s old, {} links", g.age, g.links.len()));
            self.tab().shade = Some(Shade { g, load, since: Instant::now(), wheel: 0.0, hurry: false });
            self.link.clear();
            self.whole = true;
            self.next_frame = Instant::now();
        }
    }

    /// Can the real page take the place of the picture?
    fn ready(&self) -> bool {
        let t = &self.tabs[self.cur];
        let (Some(s), None) = (&t.shade, &t.loading) else { return t.shade.is_none() };
        let Some(p) = t.page.as_ref().filter(|p| p.id > s.load) else { return true };
        let full = !p.has_js() || p.stage() == 2 || p.count() * 10 >= s.g.nodes * 6;
        let calm = s.hurry || net::BUSY.load(Relaxed) == 0 || p.born.elapsed() > Duration::from_millis(1500);
        p.painted && full && calm || p.born.elapsed() > Duration::from_secs(8)
    }

    /// Fetch a page that will probably be asked for in a moment.
    fn send_early(&mut self, url: &str, pressed: bool) {
        let bare = url.split('#').next().unwrap();
        if self.early.as_ref().is_some_and(|e| e.url == url && e.at.elapsed() < Duration::from_secs(20)) || self.tab().loading.is_some() || self.here().split('#').next() == Some(bare) {
            return;
        }
        let Ok(u) = Url::parse(url) else { return };
        if !matches!(u.scheme(), "http" | "https") || video(&u).is_some() {
            return;
        }
        // on a new site only for a click that has begun, until that turned out to be useful
        let ok = self.early_ok.get(net::site(u.host_str().unwrap_or(""))).copied();
        if ok == Some(false) || ok.is_none() && !pressed {
            return;
        }
        if let Some(e) = self.early.take() {
            e.cancel.store(true, Relaxed);
        }
        self.ids += 1;
        let id = self.ids;
        let from = self.page().map(|p| p.host.url.borrow().clone()).filter(|p| matches!(p.scheme(), "http" | "https"));
        let a = Ask::get(Kind::Page, u, from, Default::default());
        self.early = Some(Early { id, url: url.into(), cancel: a.cancel.clone(), at: Instant::now(), reply: None, pressed });
        let w = self.wire.clone();
        net::send(a, Box::new(move |r| w.send(Msg::Loaded(id, r))));
    }

    /// A link that only leads to a page, as far as one can tell from its address.
    fn harmless(&self, url: &str) -> bool {
        let (Ok(u), Ok(h)) = (Url::parse(url), Url::parse(&self.here())) else { return false };
        let l = url.to_ascii_lowercase();
        u.origin() == h.origin() && u.query().is_none()
            && !["logout", "log-out", "signout", "sign-out", "sign_out", "log_out", "delete", "remove", "unsubscribe", "download", "cancel", "confirm", "vote", "buy", "cart"].iter().any(|w| l.contains(w))
            && !u.path().rsplit('.').next().is_some_and(|e| matches!(e, "zip" | "exe" | "deb" | "iso" | "pdf" | "mp4" | "mp3" | "gz" | "dmg" | "apk" | "jpg" | "png"))
    }

    /// Keep a page that was left, for Back and Forward.
    fn put_aside(&mut self, i: usize, at: usize, mut p: Page) {
        let keep = p.painted && !p.busy() && !p.plain && matches!(p.host.url.borrow().scheme(), "http" | "https") && self.tabs[i].hist.iter().any(|e| e.page == p.id);
        p.leave(keep);
        if keep {
            self.tabs[i].aside.push(Aside { at, page: p, left: Instant::now() });
        } else {
            self.trash.push(p);
        }
        self.tidy();
    }

    /// Let go of pages that can't be reached any more, and of the oldest ones when there are too many.
    fn tidy(&mut self) {
        for t in &mut self.tabs {
            for k in (0..t.aside.len()).rev() {
                if !t.hist.iter().any(|e| e.page == t.aside[k].page.id) {
                    let mut p = t.aside.remove(k).page;
                    p.leave(false);
                    self.trash.push(p);
                }
            }
        }
        loop {
            let n: usize = self.tabs.iter().map(|t| t.aside.len()).sum();
            if n == 0 || n <= 3 && (memory() < 70 || !self.trash.is_empty()) {
                return;
            }
            let t = self.tabs.iter_mut().filter(|t| !t.aside.is_empty()).min_by_key(|t| t.aside[0].left).unwrap();
            let mut p = t.aside.remove(0).page;
            p.leave(false);
            self.trash.push(p);
        }
    }

    /// Keep how the page looks now, for the next visit.
    fn keep_picture(&mut self) {
        let (b, w) = (self.body(), self.w as usize);
        let Some(p) = self.tabs[self.cur].page.as_mut() else { return };
        p.kept = true;
        if p.has_password() {
            return;
        }
        let t = Instant::now();
        let url = p.host.url.borrow().to_string();
        let links = p.links_in_view();
        unsafe { ghost::keep(&url, self.g.px.add((b.y * self.w) as usize), w, b.w as usize, b.h as usize, p.zoom, p.count(), &links) };
        if p.asked != url {
            ghost::point(&p.asked, &url);
        }
        log(&format!("kept a picture in {:?}", t.elapsed()));
    }

    fn loaded(&mut self, id: u32, r: Result<Reply, String>) {
        let Some(i) = self.tabs.iter().position(|t| t.loading.as_ref().is_some_and(|l| l.id == id)) else { return };
        let l = self.tabs[i].loading.take().unwrap();
        let mut reply = match r {
            Ok(r) => r,
            Err(e) if e == "stopped" => return self.show_address(),
            Err(e) => {
                if l.plain_http {
                    if let Ok(u) = Url::parse(&l.url.replacen("https://", "http://", 1)) {
                        let was = std::mem::replace(&mut self.cur, i);
                        self.load(Ask::get(Kind::Page, u, None, Default::default()), l.how, false);
                        self.cur = was;
                        return;
                    }
                }
                let body = format!("<title>Can't open this page</title>{}<h1>This page didn't open</h1><p>{}</p><p><a href=\"{}\">Try again</a></p></div>", STYLE, html(&e), html(&l.url));
                Reply { status: 0, url: Url::parse(&l.url).unwrap_or(Url::parse("about:blank").unwrap()), headers: vec![("content-type".into(), "text/html;charset=utf-8".into())], body: body.into_bytes() }
            }
        };
        let kind = reply.kind().to_ascii_lowercase();
        let attached = net::header(&reply.headers, "content-disposition").is_some_and(|d| d.trim_start().to_ascii_lowercase().starts_with("attachment"));
        let shown = kind.is_empty() || kind.starts_with("text/") || kind.starts_with("image/") || kind.contains("html") || kind.contains("json") || kind.contains("javascript") || kind.contains("xml");
        if attached || !shown {
            return self.save_file(&reply);
        }
        if reply.status == 204 {
            return self.show_address();
        }
        if reply.body.is_empty() && reply.status >= 400 {
            reply.body = format!("<title>{0}</title>{STYLE}<h1>The site answered with error {0}</h1></div>", reply.status).into_bytes();
            reply.headers = vec![("content-type".into(), "text/html".into())];
        }
        self.ids += 1;
        let pid = self.ids;
        let b = self.body();
        let was = std::mem::replace(&mut self.cur, i);
        self.note_scroll();
        let url = reply.url.to_string();
        let js = reply.status != 0 && !self.no_js.contains(net::site(reply.url.host_str().unwrap_or("")));
        let t = &mut self.tabs[i];
        let referrer = t.page.as_ref().map_or(String::new(), |p| p.host.url.borrow().to_string());
        let failed = reply.status == 0;
        let secret = !l.get || failed || reply.status >= 400 || net::header(&reply.headers, "cache-control").is_some_and(|c| c.to_ascii_lowercase().contains("no-store"));
        let (old, old_at) = (t.page.take(), t.at);
        self.cache.clear();
        let (mut state, mut scroll) = (None, 0.0);
        match l.how {
            How::Hist(k) if k < t.hist.len() => {
                t.at = k;
                (state, scroll) = (t.hist[k].state.clone(), t.hist[k].scroll);
                t.hist[k].page = pid;
                t.hist[k].url = url.clone();
            }
            How::Replace if !t.hist.is_empty() => {
                let k = t.at;
                t.hist[k] = Entry { url: url.clone(), title: String::new(), scroll: 0.0, page: pid, state: None };
            }
            _ => {
                if !t.hist.is_empty() {
                    t.hist.truncate(t.at + 1);
                }
                t.hist.push(Entry { url: url.clone(), title: String::new(), scroll: 0.0, page: pid, state: None });
                t.at = t.hist.len() - 1;
            }
        }
        let _ = state;
        if let Some(o) = old {
            self.put_aside(i, old_at, o);
        }
        let t = &mut self.tabs[i];
        let p = Page::new(pid, Load { reply, view: (b.w, b.h), js, referrer, hlen: t.hist.len(), session: t.session.clone(), fonts: self.fonts.clone(), wire: self.wire.clone(), zoom: self.zoom, spare: self.spare.take(), secret, asked: l.url });
        t.title = p.title();
        let title = if t.title.is_empty() { url.clone() } else { t.title.clone() };
        t.hist[t.at].title = title.clone();
        t.hist[t.at].scroll = scroll;
        t.page = Some(p);
        if !url.starts_with("meh:") && !url.starts_with("data:") && !failed {
            self.history.retain(|h| h.0 != url);
            self.history.insert(0, (url, title));
            self.history.truncate(400);
        }
        self.cur = was;
        if i == was {
            self.whole = true;
            self.scroll = 0.0;
            self.link.clear();
            self.show_address();
        }
        self.next_frame = Instant::now();
        self.store(false);
    }

    fn go(&mut self, to: usize) {
        let t = &mut self.tabs[self.cur];
        if to >= t.hist.len() || to == t.at && t.loading.is_none() {
            return;
        }
        self.note_scroll();
        let (i, b, z) = (self.cur, self.body(), self.zoom);
        let t = &mut self.tabs[i];
        let mut other = false;
        if let Some(k) = t.aside.iter().position(|a| a.page.id == t.hist[to].page) {
            // still there, exactly as it was left
            if let Some(l) = t.loading.take() {
                l.cancel.store(true, Relaxed);
            }
            t.shade = None;
            let mut a = t.aside.remove(k);
            a.page.wake(b.w, b.h, z);
            other = a.at != to;
            let (old, old_at) = (t.page.replace(a.page), t.at);
            t.at = to;
            t.title = t.hist[to].title.clone();
            if let Some(o) = old {
                self.put_aside(i, old_at, o);
            }
            self.cache.clear();
            self.link.clear();
            self.whole = true;
            self.next_frame = Instant::now();
            self.scroll = self.page().map_or(0.0, |p| p.host.view_of().1);
            self.show_address();
            if !other {
                return;
            }
        }
        let t = &mut self.tabs[i];
        if let Some(p) = &mut t.page {
            if other || t.hist[to].page == p.id {
                // the same page, only another state of it
                let now = t.hist[to].url.clone();
                let old = Url::parse(&now).map(|u| p.host.url.replace(u).to_string()).unwrap_or_default();
                let (state, y) = (t.hist[to].state.clone(), t.hist[to].scroll);
                t.at = to;
                p.js_call(|c, h| { call_api(c, h, "pop", (state, old, now)); });
                p.layout();
                p.host.scroll_to(0.0, y);
                self.whole = true;
                return self.show_address();
            }
        }
        let u = t.hist[to].url.clone();
        self.open(&u, How::Hist(to), false);
    }

    fn reload(&mut self) {
        self.note_scroll();
        let (u, at) = (self.here(), self.tab().at);
        let how = if self.tab().hist.is_empty() { How::New } else { How::Hist(at) };
        self.open(&u, how, false);
    }

    fn save_file(&mut self, r: &Reply) {
        let given = net::header(&r.headers, "content-disposition").and_then(|d| d.split("filename=").nth(1)).map(|f| f.split(';').next().unwrap().trim_matches(['"', ' ']).to_string());
        let last = String::from_utf8_lossy(&net::percent(r.url.path().rsplit('/').next().unwrap_or("").as_bytes())).into_owned();
        let name: String = given.unwrap_or(last).chars().map(|c| if c.is_alphanumeric() || " ._-()".contains(c) { c } else { '_' }).take(120).collect();
        let name = name.trim_start_matches('.').to_string();
        let name = if name.is_empty() { "download".to_string() } else { name };
        let dir = user_dir("DOWNLOAD", "Downloads");
        let _ = std::fs::create_dir_all(&dir);
        let mut p = dir.join(&name);
        let mut k = 1;
        while p.exists() {
            p = dir.join(format!("{k}-{name}"));
            k += 1;
        }
        let ok = std::fs::write(&p, &r.body);
        self.show_address();
        self.say(&match ok {
            Ok(()) => format!("Saved {}", p.display()),
            Err(e) => format!("Couldn't save {}: {e}", p.display()),
        });
    }

    fn start_page(&self) -> String {
        let link = |(u, t): &(String, String)| {
            let host = Url::parse(u).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_default();
            format!("<li><a href=\"{}\">{}</a> <small>{}</small></li>", html(u), html(&t.chars().take(70).collect::<String>()), html(&host))
        };
        let marks: String = self.marks.iter().take(40).map(link).collect();
        let recent: String = self.history.iter().take(12).map(link).collect();
        let crash = std::env::args().any(|a| a == "--crashed");
        let mut s = format!("<title>New tab</title>{STYLE}<h1><b>:|</b> MehBrowse</h1><form action='https://html.duckduckgo.com/html/'><input name=q placeholder='Search the web' size=48> <button>Search</button></form>");
        if crash {
            s += "<p class=note>MehBrowse tripped over the last page and started again. If a page keeps doing that, turn off its JavaScript with the JS button.</p>";
        }
        if marks.is_empty() && recent.is_empty() {
            s += "<h2>Start here</h2><ul><li><a href='https://en.wikipedia.org/wiki/Main_Page'>Wikipedia</a></li><li><a href='https://news.ycombinator.com/'>Hacker News</a></li><li><a href='https://lite.cnn.com/'>CNN, light version</a></li><li><a href='https://old.reddit.com/'>Reddit, old version</a></li><li><a href='https://github.com/'>GitHub</a></li></ul>";
        }
        if !marks.is_empty() {
            s += &format!("<h2>Bookmarks</h2><ul>{marks}</ul>");
        }
        if !recent.is_empty() {
            s += &format!("<h2>Recent</h2><ul>{recent}</ul>");
        }
        s + "</div>"
    }

    // ---------------------------------------------------------------- MehLaunch

    /// The box for links, and what's in it.
    fn link_box(&self) -> Option<(blitz_dom::NodeId, String)> {
        let d = self.tabs[self.cur].page.as_ref()?.host.doc.borrow();
        let n = d.get_element_by_id("box")?;
        Some((n, d.meh_value(n).unwrap_or_default()))
    }

    fn shelf_page(&mut self) -> String {
        self.seen = launch::changed();
        self.stale = None;
        let typed = self.link_box().map_or(String::new(), |b| b.1);
        launch::page(&launch::Shelf::read(), &typed, self.marks.len())
    }

    /// Show the shelf as it is now. What's in the box stays, unless it was just added.
    fn refresh(&mut self, empty: bool) {
        if let (true, Some((n, _))) = (empty, self.link_box()) {
            if let Some(p) = self.page() {
                p.host.doc.borrow_mut().meh_set_value(n, "");
            }
        }
        let at = self.tab().at;
        self.open("meh:launch", How::Hist(at), false);
        if let (Some((n, s)), Some(p)) = (self.link_box(), self.page()) {
            let mut d = p.host.doc.borrow_mut();
            d.set_focus_to(n);
            let k = s.encode_utf16().count();
            d.meh_select_text(n, k, k);
        }
    }

    fn launch_do(&mut self, u: &Url) {
        let q = u.query().unwrap_or("").to_string();
        match (u.scheme(), u.path()) {
            ("meh", "add") => {
                let s = u.query_pairs().find(|p| p.0 == "u").map_or(String::new(), |p| p.1.into_owned());
                self.add_links(&s);
            }
            ("meh", "open") => self.act(Do::AppOpen(q)),
            ("meh", "menu") => self.tile_menu(&q),
            ("meh", "import") => {
                let s: Vec<String> = self.marks.iter().rev().map(|m| m.0.clone()).collect();
                self.add_links(&s.join(" "));
            }
            ("meh", k @ ("mark" | "unmark")) => {
                let Some(m) = launch::Shelf::read().marks.into_iter().nth(q.parse().unwrap_or(usize::MAX)) else { return };
                if k == "mark" {
                    return self.open_app(&m.site, Some(&m.url));
                }
                launch::change(|s| s.marks.retain(|x| x.url != m.url || x.site != m.site));
                self.refresh(false);
            }
            _ => {}
        }
    }

    fn add_links(&mut self, text: &str) {
        let l = launch::links_in(text);
        if l.is_empty() {
            return self.say(if text.trim().is_empty() { "Paste the address of a site first" } else { "That's not a link. It should look like wikipedia.org or https://..." });
        }
        let mut new = vec![];
        launch::change(|s| {
            for u in &l {
                let (id, fresh) = s.add(u);
                if fresh {
                    new.push(id);
                }
            }
        });
        let n = new.len();
        let shelf = launch::Shelf::read();
        let out = new.first().and_then(|i| shelf.site(i)).filter(|s| n == 1 && s.outside).map(|s| s.name.clone());
        self.look_up(new, true);
        self.say(&match n {
            1 if out.is_some() => format!("Added. {} is too much for MehBrowse, so this one opens in Firefox", out.unwrap()), 0 => "You already have that one".to_string(), 1 => "Added, getting its name and icon".into(), n => format!("Added {n} links, getting their names and icons") });
        self.refresh(true);
    }

    /// Get names and icons, a few sites at the same time.
    fn look_up(&self, ids: Vec<String>, tell: bool) {
        for l in ids.chunks(ids.len().div_ceil(4).max(1)) {
            let (l, w) = (l.to_vec(), self.wire.clone());
            let _ = std::thread::Builder::new().name("icons".into()).stack_size(1 << 20).spawn(move || {
                for id in l {
                    let ok = launch::look_up(&id);
                    w.send(Msg::Site(id, ok || !tell));
                }
            });
        }
    }

    fn open_app(&mut self, id: &str, url: Option<&str>) {
        let s = launch::Shelf::read();
        let Some(s) = s.site(id) else { return };
        let to = url.unwrap_or(&s.url);
        // YouTube has an app of its own that Meh can play videos with
        if let (Ok(u), Some(p)) = (Url::parse(to), find_program(&["mehtube"])) {
            if u.host_str().is_some_and(|h| matches!(net::site(h), "youtube.com" | "youtu.be")) {
                match video(&u) {
                    Some(v) => spawn(p, &v),
                    None => start(p, &[]),
                };
                return self.say("Opening MehTube");
            }
        }
        if let (true, Some(p)) = (s.outside, big_browser()) {
            spawn(p, to);
            return self.say(&format!("Opening {} in the big browser, this can take a while", s.name));
        }
        let a = format!("--app={id}");
        let args: Vec<&str> = std::iter::once(a.as_str()).chain(url).collect();
        let ok = start(me(), &args);
        self.say(&if ok { format!("Opening {}", s.name) } else { "That didn't work, install MehLaunch again".into() });
    }

    fn tile_menu(&mut self, id: &str) {
        let s = launch::Shelf::read();
        let Some(k) = s.sites.iter().position(|x| x.id == id) else { return };
        let i = id.to_string();
        let desk = launch::on_desktop(id);
        let mut l = vec![("Open".to_string(), Do::AppOpen(i.clone())),
            (if desk { "Take it off the desktop" } else { "Put it on the desktop" }.into(), Do::AppDesk(i.clone(), !desk)), ("Rename".into(), Do::AppName(i.clone()))];
        if k > 0 {
            l.push(("Move left".into(), Do::AppMove(i.clone(), -1)));
        }
        if k + 1 < s.sites.len() {
            l.push(("Move right".into(), Do::AppMove(i.clone(), 1)));
        }
        if big_browser().is_some() {
            let out = s.sites[k].outside;
            l.push((if out { "Open it as an app from now on" } else { "Open it in Firefox from now on" }.into(), Do::AppWhere(i.clone(), !out)));
        }
        l.push(("Copy the link".into(), Do::CopyText(s.sites[k].url.clone())));
        l.push(("Remove".into(), Do::AppGone(i)));
        let (x, y) = self.mouse;
        self.open_menu(x, y, 180, l, 0);
    }

    fn store(&mut self, now: bool) {
        if !now && self.saved.elapsed() < Duration::from_secs(20) {
            return;
        }
        self.saved = Instant::now();
        if let Mode::Launcher = self.mode {
            return; // it only looks at what belongs to MehBrowse
        }
        let j = json!({"marks": self.marks, "history": self.history, "nojs": self.no_js, "zoom": self.zoom, "ads": !ads::ON.load(Relaxed)});
        net::save(net::data_dir().join("library.json"), j.to_string().as_bytes());
        net::save_cookies();
        net::save_certs();
    }

    // ---------------------------------------------------------------- drawing

    fn put(&self, y: i32, h: i32) {
        let seg = self.shm.as_ref().map_or(0, |s| s.seg);
        if h > 0 {
            let _ = self.c.shm_put_image(self.win, self.gc, self.w as u16, self.h as u16, 0, y as u16, self.w as u16, h as u16, 0, y as i16,
                self.depth, ImageFormat::Z_PIXMAP.into(), false, seg, 0);
        }
    }

    fn button(&mut self, x: i32, w: i32, s: &str, d: Do, on: bool, col: u32) {
        let r = rect(x, 4, w, top() - 8);
        if self.menu.is_none() && r.has(self.mouse.0, self.mouse.1) && on {
            self.g.fill(r, FIELD);
        }
        let f = if s == "JS" { BOLD } else { ICON };
        let tw = self.g.width(f, s);
        self.g.text(f, x + (w - tw) / 2, 4 + (top() - 8 - f.1 as i32) / 2 - 2, s, if on { col } else { 0xff5d5470 });
        if on {
            self.hits.push((r, d));
        }
    }

    /// The narrow bar of an app: back, reload, its name, bookmark and menu, in the site's colour.
    fn draw_strip(&mut self) {
        let Mode::App(s) = &self.mode else { return };
        let (name, tint) = (s.name.clone(), s.color.map_or(PANEL, |c| 0xff00_0000 | c));
        let part = |c: u32, i: u32| (c >> i & 255) as i32;
        let light = part(tint, 16) * 30 + part(tint, 8) * 59 + part(tint, 0) * 11 > 14500;
        let mix = |a: u32, b: u32, k: i32| [16, 8, 0].iter().fold(0xff00_0000, |v, &i| v | (((part(a, i) * (100 - k) + part(b, i) * k) / 100) as u32) << i);
        let ink = if light { 0xff201b29 } else { TEXT };
        let (soft, over) = (mix(tint, ink, 65), mix(tint, ink, 14));
        let (w, h) = (self.w, top());
        let t = &self.tabs[self.cur];
        let (back, busy, title) = (t.at > 0, t.loading.is_some(), t.title.clone());
        let marked = self.marks.iter().any(|m| m.0 == self.here());
        self.g.fill(rect(0, 0, w, h), tint);
        let (gold, x) = (if light { 0xff8a5a00 } else { MUSTARD }, w - 34);
        for (x, s, d, on, c) in [(2, "←", Do::Back, back, ink), (34, if busy { "✕" } else { "↻" }, if busy { Do::Stop } else { Do::Reload }, true, ink),
            (x - 32, if marked { "★" } else { "☆" }, Do::Star, true, if marked { gold } else { ink }), (x, "≡", Do::Menu, true, ink)] {
            let r = rect(x, 1, 32, h - 2);
            if on && self.menu.is_none() && r.has(self.mouse.0, self.mouse.1) {
                self.g.fill(r, over);
            }
            let sw = self.g.width(ICON, s);
            self.g.text(ICON, x + (32 - sw) / 2, 4, s, if on { c } else { mix(tint, ink, 30) });
            if on {
                self.hits.push((r, d));
            }
        }
        let n = ads::COUNT.load(Relaxed);
        let ads = if !ads::ON.load(Relaxed) { "ad blocker off".to_string() } else if n > 0 { format!("{n} blocked") } else { String::new() };
        let aw = self.g.width(SMALL, &ads);
        self.g.text(SMALL, x - 44 - aw, 8, &ads, soft);
        let e = self.g.text(BOLD, 76, 8, &name, ink);
        let l = self.g.fit(SMALL, &title, x - 60 - aw - e - 14, 1);
        if let (true, Some(l)) = (title != name, l.first()) {
            self.g.text(SMALL, e + 14, 8, l, soft);
        }
        if busy {
            self.g.fill(rect(0, h - 2, w, 2), gold);
        }
        self.draw_tabs();
    }

    fn draw_tabs(&mut self) {
        let w = self.w;
        if self.tabs.len() > 1 {
            self.g.fill(rect(0, top(), w, TABS), BG);
            let n = self.tabs.len() as i32;
            let tw = ((w - 4) / n).min(220);
            for i in 0..self.tabs.len() {
                let r = rect(2 + i as i32 * tw, top() + 1, tw - 2, TABS - 1);
                let on = i == self.cur;
                self.g.fill(r, if on { FIELD } else { PANEL });
                if on {
                    self.g.fill(rect(r.x, r.y + r.h - 2, r.w, 2), MUSTARD);
                }
                let t = &self.tabs[i];
                let name = if t.loading.is_some() { "Loading…".into() } else if t.title.is_empty() { "New tab".to_string() } else { t.title.clone() };
                let l = self.g.fit(SMALL, &name, r.w - 30, 1);
                self.g.text(SMALL, r.x + 7, r.y + 3, l.first().map_or("", |s| s), if on { TEXT } else { SOFT });
                let c = rect(r.x + r.w - 20, r.y, 20, r.h);
                self.g.text(SMALL, c.x + 5, r.y + 3, "×", SOFT);
                self.hits.push((c, Do::CloseTab(i)));
                self.hits.push((r, Do::Tab(i)));
            }
        }
    }

    fn draw_bars(&mut self) {
        self.g.clip = rect(0, 0, self.w, self.h);
        self.hits.clear();
        if let Mode::App(_) = self.mode {
            if !self.full {
                self.draw_strip();
            }
        } else if !self.full && top() > 0 {
            let (w, t) = (self.w, &self.tabs[self.cur]);
            let (back, fwd, busy) = (t.at > 0, t.at + 1 < t.hist.len(), t.loading.is_some());
            let js = t.page.as_ref().is_some_and(|p| p.has_js());
            let real = !self.here().starts_with("meh:");
            let marked = self.marks.iter().any(|m| m.0 == self.here());
            self.g.fill(rect(0, 0, w, top()), PANEL);
            self.button(4, 32, "←", Do::Back, back, TEXT);
            self.button(36, 32, "→", Do::Forward, fwd, TEXT);
            self.button(68, 32, if busy { "✕" } else { "↻" }, if busy { Do::Stop } else { Do::Reload }, true, TEXT);
            let f = rect(106, 5, w - 106 - 144, top() - 10);
            self.g.fill(f, FIELD);
            if self.typing {
                self.g.frame(f, 1, MUSTARD);
            }
            self.hits.push((f, Do::Field));
            self.g.clip = rect(f.x + 6, f.y, f.w - 12, f.h);
            let text = self.field.clone();
            let cx = self.g.width(UI, &text[..self.caret]);
            let shift = if self.typing { (cx - (f.w - 24)).max(0) } else { 0 };
            let ty = f.y + (f.h - 18) / 2;
            if text.is_empty() && !self.typing {
                self.g.text(UI, f.x + 8, ty, "Search or type an address", SOFT);
            }
            if self.all && self.typing {
                let tw = self.g.width(UI, &text);
                self.g.fill(rect(f.x + 8 - shift, f.y + 4, tw, f.h - 8), 0xff6a5a8c);
            }
            self.g.text(UI, f.x + 8 - shift, ty, &text, TEXT);
            if self.typing {
                self.g.fill(rect(f.x + 8 + cx - shift, f.y + 5, 1, f.h - 10), MUSTARD);
            }
            self.g.clip = rect(0, 0, w, self.h);
            let x = w - 140;
            self.button(x, 34, "JS", Do::Js, real, if js { MUSTARD } else { SOFT });
            self.button(x + 34, 34, if marked { "★" } else { "☆" }, Do::Star, real, if marked { MUSTARD } else { TEXT });
            self.button(x + 68, 34, "+", Do::NewTab, true, TEXT);
            self.button(x + 102, 34, "≡", Do::Menu, true, TEXT);
            self.draw_tabs();
            if busy {
                self.g.fill(rect(0, top() - 2, w, 2), MUSTARD);
            }
        }
        self.draw_scroll_bar();
    }

    fn thumb(&self) -> Option<(Rect, f64)> {
        let b = self.body();
        if self.tabs[self.cur].shade.is_some() {
            return None;
        }
        let p = self.tabs[self.cur].page.as_ref()?;
        let max = p.host.height.get() * self.zoom as f64 - b.h as f64;
        if max < 1.0 {
            return None;
        }
        let th = ((b.h as f64 * b.h as f64 / (max + b.h as f64)) as i32).clamp(24, b.h);
        let y = (p.host.view_of().1 * self.zoom as f64 / max * (b.h - th) as f64) as i32;
        Some((rect(b.w, b.y + y.clamp(0, b.h - th), BAR, th), max / self.zoom as f64))
    }

    fn draw_scroll_bar(&mut self) {
        let b = self.body();
        self.g.clip = rect(0, 0, self.w, self.h);
        let dark = matches!(self.mode, Mode::Launcher);
        self.g.fill(rect(b.w, b.y, self.w - b.w, b.h), if dark { BG } else { 0xffe4dfec });
        if let Some((r, _)) = self.thumb() {
            self.g.fill(rect(r.x + 2, r.y + 1, r.w - 4, r.h - 2), if self.drag_bar || dark { 0xff6a5a8c } else { 0xffa79bbd });
        }
    }

    /// How wide the text at the bottom is, 0 when there is none.
    fn tip_width(&mut self) -> i32 {
        let s = self.note.as_ref().map_or(self.link.clone(), |n| n.0.clone());
        if s.is_empty() {
            return 0;
        }
        let l = self.g.fit(SMALL, &s, self.w * 3 / 4, 1);
        self.g.width(SMALL, l.first().map_or("", |s| s)) + 16
    }

    fn draw_over(&mut self) {
        self.g.clip = rect(0, 0, self.w, self.h);
        let s = match &self.note {
            Some(n) => n.0.clone(),
            None => self.link.clone(),
        };
        if !s.is_empty() {
            let l = self.g.fit(SMALL, &s, self.w * 3 / 4, 1);
            let s = l.first().cloned().unwrap_or_default();
            let w = self.g.width(SMALL, &s) + 16;
            self.g.fill(rect(0, self.h - 22, w, 22), PANEL);
            self.g.text(SMALL, 8, self.h - 19, &s, if self.note.is_some() { MUSTARD } else { SOFT });
        }
        if let Some(m) = self.menu.take() {
            self.g.fill(rect(m.r.x - 1, m.r.y - 1, m.r.w + 2, m.r.h + 2), 0xff6a5a8c);
            self.g.fill(m.r, PANEL);
            let shown = (m.r.h / 26) as usize;
            for (k, (s, _)) in m.items.iter().skip(m.top).take(shown).enumerate() {
                let r = rect(m.r.x, m.r.y + k as i32 * 26, m.r.w, 26);
                if r.has(self.mouse.0, self.mouse.1) {
                    self.g.fill(r, FIELD);
                }
                let l = self.g.fit(SMALL, s, r.w - 20, 1);
                self.g.text(SMALL, r.x + 10, r.y + 5, l.first().map_or("", |s| s), TEXT);
            }
            self.menu = Some(m);
        }
    }

    /// Draw what changed and send it to the screen.
    fn draw(&mut self) {
        let b = self.body();
        let over = self.menu.is_some() || self.note.is_some() || !self.link.is_empty();
        let mut from = self.h;
        let mut to = 0;
        let i = self.cur;
        if self.tabs[i].shade.is_some() {
            let id = self.tabs[i].shade.as_ref().map_or(0, |s| s.load);
            if let Some(p) = self.tabs[i].page.as_ref().filter(|p| p.painted && p.id > id && p.pictures_wait()) {
                p.layout();
                p.want_pictures();
            }
            if !self.ready() {
                if self.whole {
                    let s = self.tabs[i].shade.as_ref().unwrap();
                    unsafe { s.g.draw(self.g.px.add((b.y * self.w) as usize), self.w as usize) };
                }
                if self.whole || self.ui {
                    let h = if self.whole { self.h } else { b.y };
                    self.draw_bars();
                    if over && self.whole {
                        self.draw_over();
                    }
                    self.put(0, h);
                    let _ = self.c.get_input_focus().map(|k| k.reply());
                }
                (self.ui, self.whole) = (false, false);
                return;
            }
            let s = self.tabs[i].shade.take().unwrap();
            log(&format!("the page takes over after {:?}", s.since.elapsed()));
            self.whole = true;
            if let (true, Some(p)) = (s.wheel > 0.0, &self.tabs[i].page) {
                p.host.scroll_to(0.0, s.wheel);
            }
        }
        let menu = self.menu.is_some();
        // the line of text at the bottom, as it was and as it will be
        let tip = std::mem::take(&mut self.tip);
        let text = self.tip_width();
        let line = (text.max(self.tip_was) > 0).then(|| paint::IRect::new(0, b.h - 22, text.max(self.tip_was).min(b.w), b.h));
        if let Some(p) = &mut self.tabs[i].page {
            p.layout();
            let y = p.host.view_of().1;
            let px = unsafe { self.g.px.add((b.y * self.w) as usize) };
            let step = (y - self.scroll) as i32;
            let changed = p.host.changed.take();
            let mut parts = p.changed_parts();
            if self.whole || changed || menu {
                parts = None;
            } else if step != 0 {
                parts = if step.abs() < b.h - 20 && self.zoom == 1.0 && parts.as_ref().is_some_and(|l| l.is_empty()) { p.after_scroll(step, line) } else { None };
                if parts.is_some() {
                    // move what is already there and draw only what came into view
                    let (w, n) = (self.w as usize, (b.h - step.abs()) as usize);
                    unsafe {
                        if step > 0 {
                            for r in 0..n { std::ptr::copy(px.add((r + step as usize) * w), px.add(r * w), b.w as usize) }
                        } else {
                            for r in (0..n).rev() { std::ptr::copy(px.add(r * w), px.add((r + (-step) as usize) * w), b.w as usize) }
                        }
                    }
                    (from, to) = (b.y, self.h);
                }
            } else if let (true, Some(l), Some(t)) = (tip, &mut parts, line) {
                l.push(t);
            }
            for r in parts.unwrap_or_else(|| vec![paint::IRect::new(0, 0, b.w, b.h)]) {
                p.paint(px, self.w as usize, r, &mut self.cache);
                p.draw_hints(&mut self.g, (0, b.y), rect(r.x0, b.y + r.y0, r.x1 - r.x0, r.y1 - r.y0), self.zoom);
                (from, to) = (from.min(b.y + r.y0), to.max(b.y + r.y1));
            }
            self.draw_scroll_bar();
            self.scroll = y;
            if self.tabs[i].page.as_ref().is_some_and(|p| p.painted) {
                self.tabs[i].page.as_ref().unwrap().want_pictures();
            }
        } else if self.whole {
            self.g.clip = rect(0, 0, self.w, self.h);
            self.g.fill(b, 0xffffffff);
            (from, to) = (b.y, self.h);
        }
        if self.ui || self.whole {
            self.draw_bars();
            from = 0;
            to = to.max(b.y);
        }
        if over {
            self.draw_over();
            if menu {
                (from, to) = (0, self.h);
            }
        }
        self.tip_was = text;
        self.put(from, to - from);
        (self.ui, self.whole) = (false, false);
        // Wait until the server has copied it before drawing the next one.
        let _ = self.c.get_input_focus().map(|k| k.reply());
    }

    // ---------------------------------------------------------------- menus

    fn open_menu(&mut self, x: i32, y: i32, min: i32, items: Vec<(String, Do)>, at: usize) {
        if items.is_empty() {
            return;
        }
        let mut w = min;
        for (s, _) in items.iter().take(300) {
            w = w.max(self.g.width(SMALL, s) + 24);
        }
        let w = w.min(self.w - 10);
        let all = items.len() as i32 * 26;
        let below = self.h - y - 4;
        let h = all.min(if below >= all.min(26 * 6) { below } else { self.h - 20 }) / 26 * 26;
        let y = if h <= below { y } else { self.h - h - 4 };
        let shown = (h / 26) as usize;
        let top = at.saturating_sub(shown / 2).min(items.len().saturating_sub(shown));
        self.menu = Some(Menu { r: rect(x.clamp(2, (self.w - w - 2).max(2)), y.max(2), w, h), items, top });
        self.whole = true;
    }

    fn close_menu(&mut self) {
        self.menu = None;
        self.whole = true;
        self.ui = true;
    }

    fn app_menu(&mut self) {
        let u = self.here();
        let mut l: Vec<(String, Do)> = vec![("Home".into(), Do::Home)];
        for (m, t) in self.marks.iter().take(9) {
            l.push((format!("★ {}", t.chars().take(44).collect::<String>()), Do::Go(m.clone())));
        }
        l.push(("Open this page in MehBrowse".into(), Do::Browse(u.clone())));
        l.push(("Open it in the big browser".into(), Do::Outside(u.clone())));
        l.push(("Copy this address".into(), Do::CopyText(u)));
        l.push(("Bigger    Ctrl+plus".into(), Do::Zoom(1)));
        l.push(("Smaller    Ctrl+minus".into(), Do::Zoom(-1)));
        l.push(("Full screen    F11".into(), Do::Full));
        let n = ads::COUNT.load(Relaxed);
        l.push((if ads::ON.load(Relaxed) { format!("Ad blocker is on ({n} blocked)") } else { "Ad blocker is off".into() }, Do::Ads));
        let js = self.page().is_some_and(|p| p.has_js());
        l.push((if js { "JavaScript is on" } else { "JavaScript is off" }.into(), Do::Js));
        l.push(("Forget this app's cookies".into(), Do::Forget));
        l.push(("Close    Ctrl+Q".into(), Do::Quit));
        self.open_menu(self.w - 250, top(), 240, l, 0);
    }

    fn main_menu(&mut self) {
        if let Mode::App(_) = self.mode {
            return self.app_menu();
        }
        let u = self.here();
        let real = !u.starts_with("meh:");
        let mut l: Vec<(String, Do)> = vec![("New tab    Ctrl+T".into(), Do::NewTab)];
        if real {
            l.push(("Open this page in the big browser".into(), Do::Outside(u.clone())));
            l.push(("Copy this address".into(), Do::CopyText(u)));
            l.push(("Add it to MehLaunch as an app".into(), Do::ToLauncher));
        }
        l.push(("Open MehLaunch".into(), Do::Launcher));
        l.push(("Bigger    Ctrl+plus".into(), Do::Zoom(1)));
        l.push(("Smaller    Ctrl+minus".into(), Do::Zoom(-1)));
        l.push(("Full screen    F11".into(), Do::Full));
        let n = ads::COUNT.load(Relaxed);
        l.push((if ads::ON.load(Relaxed) { format!("Ad blocking is on ({n} blocked)") } else { "Ad blocking is off".into() }, Do::Ads));
        l.push(("Forget cookies and history".into(), Do::Forget));
        l.push(("Add an icon to the menu and desktop".into(), Do::Icon));
        l.push(("Quit    Ctrl+Q".into(), Do::Quit));
        self.open_menu(self.w - 260, top(), 250, l, 0);
    }

    fn act(&mut self, d: Do) {
        match d {
            Do::Back => { let a = self.tab().at; if a > 0 { self.go(a - 1) } }
            Do::Forward => { let a = self.tab().at; self.go(a + 1) }
            Do::Reload => self.reload(),
            Do::Stop => {
                if let Some(l) = self.tab().loading.take() {
                    l.cancel.store(true, Relaxed);
                }
                if self.tab().shade.take().is_some() {
                    self.whole = true;
                }
                self.show_address();
            }
            Do::Field => {
                if !self.typing {
                    self.typing = true;
                    self.all = true;
                    self.caret = self.field.len();
                } else {
                    self.all = false;
                }
                self.ui = true;
            }
            Do::Js => {
                let site = Url::parse(&self.here()).ok().and_then(|u| u.host_str().map(|h| net::site(h).to_string())).unwrap_or_default();
                let on = self.no_js.remove(&site);
                if !on {
                    self.no_js.insert(site.clone());
                }
                self.say(&format!("JavaScript is now {} for {site}", if on { "on" } else { "off" }));
                self.reload();
                self.store(true);
            }
            Do::Star => {
                let (u, t) = (self.here(), self.tab().title.clone());
                let n = self.marks.len();
                self.marks.retain(|m| m.0 != u);
                let gone = self.marks.len() < n;
                if !gone {
                    self.marks.insert(0, (u.clone(), if t.is_empty() { u } else { t }));
                }
                if let Mode::App(s) = &self.mode {
                    let (id, u) = (s.id.clone(), self.here());
                    let title = self.marks.first().map_or(String::new(), |m| m.1.clone());
                    launch::change(|l| {
                        l.marks.retain(|m| m.url != u || m.site != id);
                        if !gone {
                            l.marks.insert(0, launch::Mark { url: u, title, site: id });
                        }
                    });
                    return self.say(if gone { "Bookmark removed" } else { "Bookmarked. It's in the menu here and in MehLaunch" });
                }
                self.say(if gone { "Bookmark removed" } else { "Bookmarked. You'll find it on the start page" });
                self.store(true);
            }
            Do::Menu => self.main_menu(),
            Do::NewTab => {
                let u = if let Mode::App(s) = &self.mode { s.url.clone() } else { "meh:home".into() };
                self.new_tab(&u, true)
            }
            Do::Tab(i) => {
                self.cur = i;
                self.typing = false;
                self.link.clear();
                self.fit();
                self.show_address();
            }
            Do::CloseTab(i) => self.close_tab(i),
            Do::Go(u) => self.open(&u, How::New, false),
            Do::GoNew(u) => self.new_tab(&u, false),
            Do::CopyText(s) => self.copy(s),
            Do::Outside(u) => match big_browser() {
                Some(p) => { spawn(p, &u); self.say("Opening it in the big browser, this can take a while"); }
                None => self.say("No other browser found"),
            },
            Do::Choose(n, k) => {
                if let Some(p) = self.page() {
                    let id = blitz_dom::NodeId::from_u64(n);
                    let same = p.host.doc.borrow().meh_chosen(id) == Some(k);
                    if !same {
                        p.host.doc.borrow_mut().meh_choose(id, Some(k));
                        p.host.touch();
                        p.host.gesture.set(true);
                        p.event_to(n, "input");
                        p.event_to(n, "change");
                        p.host.gesture.set(false);
                        p.check_timers(false);
                    }
                }
            }
            Do::Forget => {
                net::forget_cookies();
                net::trim_cache(Some(0));
                net::forget_certs();
                ghost::trim(true);
                cook::trim(true);
                let _ = std::fs::remove_dir_all(net::data_dir().join("storage"));
                self.history.clear();
                self.store(true);
                self.say("Cookies, history and stored files are gone");
            }
            Do::Ads => {
                let on = !ads::ON.load(Relaxed);
                ads::ON.store(on, Relaxed);
                self.say(if on { "Ads are blocked" } else { "Ads are allowed" });
                self.store(true);
            }
            Do::Zoom(d) => {
                let l = [0.5, 0.67, 0.75, 0.85, 1.0, 1.15, 1.3, 1.5, 1.75, 2.0f32];
                let i = l.iter().position(|z| (z - self.zoom).abs() < 0.01).unwrap_or(4) as i32;
                self.zoom = if d == 0 { 1.0 } else { l[(i + d).clamp(0, 9) as usize] };
                let (b, z) = (self.body(), self.zoom);
                for t in &mut self.tabs {
                    if let Some(p) = &mut t.page {
                        p.resize(b.w, b.h, z);
                    }
                }
                self.say(&format!("Size {}%", (z * 100.0).round()));
                self.whole = true;
            }
            Do::Full => {
                self.full = !self.full;
                let data = [self.full as u32, self.a._NET_WM_STATE_FULLSCREEN, 0, 1, 0];
                let e = ClientMessageEvent::new(32, self.win, self.a._NET_WM_STATE, data);
                let _ = self.c.send_event(false, self.root, EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY, e);
                self.fit();
            }
            Do::Icon => {
                let r = make_icon();
                self.say(&r.unwrap_or_else(|e| e));
            }
            Do::Quit => self.quit = true,
            Do::Home => if let Mode::App(s) = &self.mode { let u = s.url.clone(); self.open(&u, How::New, false) },
            Do::Browse(u) => { start(me(), &[&u]); self.say("Opening it in MehBrowse") }
            Do::Launcher => { start(me(), &["--launcher"]); }
            Do::ToLauncher => {
                let Ok(u) = Url::parse(&self.here()) else { return };
                let (id, new) = launch::change(|s| s.add(&u));
                if new {
                    self.look_up(vec![id], false);
                }
                self.say(if new { "It's in MehLaunch now, as an app" } else { "It's already in MehLaunch" });
            }
            Do::AppOpen(id) => self.open_app(&id, None),
            Do::AppDesk(id, on) => {
                let s = launch::Shelf::read();
                let Some(s) = s.site(&id) else { return };
                if on {
                    let r = launch::to_desktop(s);
                    self.say(&match r { Ok(()) => format!("{} is on the desktop now", s.name), Err(e) => format!("That didn't work: {e}") });
                } else {
                    launch::off_desktop(&id);
                    self.say(&format!("{} is off the desktop", s.name));
                }
            }
            Do::AppName(id) => {
                let Some(old) = launch::Shelf::read().site(&id).cloned() else { return };
                let Some(name) = dialog::own("What should it be called?", 2, &old.name).map(|n| n.trim().to_string()).filter(|n| !n.is_empty() && *n != old.name) else { return };
                launch::change(|s| if let Some(x) = s.sites.iter_mut().find(|x| x.id == id) { x.name = name.clone() });
                if launch::on_desktop(&id) {
                    let _ = launch::to_desktop(&launch::Site { name, ..old });
                }
                self.refresh(false);
            }
            Do::AppWhere(id, out) => {
                launch::change(|s| if let Some(x) = s.sites.iter_mut().find(|x| x.id == id) { x.outside = out });
                let s = launch::Shelf::read();
                let Some(s) = s.site(&id) else { return };
                if launch::on_desktop(&id) {
                    let _ = launch::to_desktop(s);
                }
                self.say(&format!("{} opens {} from now on", s.name, if out { "in the big browser" } else { "as an app" }));
            }
            Do::Paste => self.paste(self.a.CLIPBOARD),
            Do::AppMove(id, d) => {
                launch::change(|s| if let Some(k) = s.sites.iter().position(|x| x.id == id) {
                    let to = (k as i32 + d).clamp(0, s.sites.len() as i32 - 1) as usize;
                    s.sites.swap(k, to);
                });
                self.refresh(false);
            }
            Do::AppGone(id) => {
                let Some(s) = launch::Shelf::read().site(&id).cloned() else { return };
                if dialog::own(&format!("Remove {}? Its cookies, its bookmarks and its desktop icon go too.", s.name), 1, "").is_some() {
                    launch::remove(&id);
                    self.refresh(false);
                    self.say(&format!("{} is gone", s.name));
                }
            }
            Do::Nothing => {}
        }
        self.ui = true;
    }

    fn copy(&mut self, s: String) {
        self.clip = s;
        let _ = self.c.set_selection_owner(self.win, self.a.CLIPBOARD, 0u32);
        self.say("Copied");
    }

    // ---------------------------------------------------------------- mouse

    fn mod_flags(&self) -> Modifiers {
        let mut m = Modifiers::empty();
        for (bit, f) in [(1, Modifiers::SHIFT), (4, Modifiers::CONTROL), (8, Modifiers::ALT)] {
            if self.mods & bit != 0 {
                m |= f;
            }
        }
        m
    }

    fn pointer(&mut self, x: i32, y: i32, b: MouseEventButton) -> BlitzPointerEvent {
        let r = self.body();
        let z = self.zoom;
        let s = self.page().map_or((0.0, 0.0), |p| p.host.view_of());
        let (cx, cy) = ((x - r.x) as f32 / z, (y - r.y) as f32 / z);
        BlitzPointerEvent {
            id: BlitzPointerId::MOUSE, is_primary: true,
            coords: PointerCoords { page_x: cx + s.0 as f32, page_y: cy + s.1 as f32, screen_x: x as f32, screen_y: y as f32, client_x: cx, client_y: cy },
            button: b, buttons: MouseEventButtons::from_bits_truncate(self.buttons), mods: self.mod_flags(), details: Default::default(), element: Default::default(), active_pointers: Default::default(),
        }
    }

    /// The link, picture or list under the mouse.
    fn under(&mut self, x: i32, y: i32, what: &str) -> Option<(u64, String)> {
        let (b, z) = (self.body(), self.zoom);
        let p = self.page()?;
        let d = p.host.doc.borrow();
        let n = d.element_from_point((x - b.x) as f32 / z, (y - b.y) as f32 / z)?;
        let n = d.closest(n, what).ok()??;
        let node = d.get_node(n)?;
        let a = if what.starts_with("img") { "src" } else { "href" };
        let v = node.attr(markup5ever::LocalName::from(a)).unwrap_or("").to_string();
        drop(d);
        let full = p.host.base().join(&v).map_or(v, |u| u.to_string());
        Some((n.as_u64(), full))
    }

    fn press(&mut self, b: u8, x: i32, y: i32) {
        if let Some(m) = &mut self.menu {
            if m.r.has(x, y) {
                if b == 4 || b == 5 {
                    let shown = (m.r.h / 26) as usize;
                    m.top = if b == 4 { m.top.saturating_sub(3) } else { (m.top + 3).min(m.items.len().saturating_sub(shown)) };
                    self.whole = true;
                    return;
                }
                let k = m.top + ((y - m.r.y) / 26) as usize;
                let d = m.items.get(k).map(|i| i.1.clone());
                self.close_menu();
                if let Some(d) = d {
                    self.act(d);
                }
            } else {
                self.close_menu();
            }
            return;
        }
        let body = self.body();
        if !body.has(x, y) {
            if x >= body.w && y >= body.y {
                match b {
                    1 => { self.drag_bar = true; self.drag(y) }
                    4 | 5 => self.wheel(b, x, y),
                    _ => {}
                }
                return;
            }
            let hit = self.hits.iter().find(|h| h.0.has(x, y)).map(|h| h.1.clone());
            if hit != Some(Do::Field) && self.typing {
                self.typing = false;
                self.show_address();
            }
            match (b, hit) {
                (1, Some(d)) => self.act(d),
                (2, Some(Do::Tab(i) | Do::CloseTab(i))) => self.close_tab(i),
                (2, Some(Do::Field)) => { self.typing = true; self.all = true; self.paste(AtomEnum::PRIMARY.into()) }
                (4 | 5, _) if self.tabs.len() > 1 && y >= top() => {
                    let n = self.tabs.len();
                    self.act(Do::Tab(if b == 4 { (self.cur + n - 1) % n } else { (self.cur + 1) % n }))
                }
                _ => {}
            }
            return;
        }
        if self.typing {
            self.typing = false;
            self.show_address();
        }
        if let Some(u) = self.shade_link(x, y) {
            if let Some(s) = &mut self.tab().shade {
                s.hurry = true;
            }
            match (b, u) {
                (1, Some(u)) if self.mods & 4 == 0 => self.open(&u, How::New, false),
                (1 | 2, Some(u)) => self.new_tab(&u, false),
                (4 | 5, _) => if let Some(s) = &mut self.tab().shade { s.wheel = (s.wheel + if b == 5 { 90.0 } else { -90.0 }).max(0.0) },
                (8, _) => self.act(Do::Back),
                _ => {}
            }
            return;
        }
        match b {
            1 => {
                let ctrl = self.mods & 4 != 0;
                if ctrl {
                    if let Some((_, u)) = self.under(x, y, "a[href]") {
                        return self.new_tab(&u, false);
                    }
                }
                if let Some((n, _)) = self.under(x, y, "select:not([multiple]):not([disabled])") {
                    return self.open_list(n);
                }
                self.buttons = 1;
                let link = self.under(x, y, "a[href]");
                let e = self.pointer(x, y, MouseEventButton::Main);
                if let Some(p) = self.page() {
                    p.input(UiEventData::PointerDown(e));
                }
                // the click ends about a tenth of a second from now, use that time
                if let Some((_, u)) = link.filter(|l| self.harmless(&l.1)) {
                    self.send_early(&u, true);
                }
            }
            2 => {
                if let Some((_, u)) = self.under(x, y, "a[href]") {
                    self.new_tab(&u, false);
                } else if self.focus_field(x, y) {
                    self.paste(AtomEnum::PRIMARY.into());
                }
            }
            3 if matches!(self.mode, Mode::Launcher) => {
                if let Some((_, u)) = self.under(x, y, "a.o") {
                    self.mouse = (x, y);
                    self.tile_menu(u.split('?').nth(1).unwrap_or(""));
                } else {
                    self.open_menu(x, y, 120, vec![("Paste a link".into(), Do::Paste)], 0);
                }
            }
            3 => {
                let mut l = vec![];
                if self.focus_field(x, y) {
                    l.push(("Paste".into(), Do::Paste));
                }
                if let Some((_, u)) = self.under(x, y, "a[href]") {
                    l.push(("Open in a new tab".into(), Do::GoNew(u.clone())));
                    l.push(("Copy the link".into(), Do::CopyText(u)));
                }
                if let Some((_, u)) = self.under(x, y, "img[src]") {
                    l.push(("Open the picture".into(), Do::GoNew(u)));
                }
                let sel = self.page().and_then(|p| p.host.doc.borrow().get_selected_text()).filter(|s| !s.trim().is_empty());
                if let Some(s) = sel {
                    l.push(("Copy the text".into(), Do::CopyText(s.clone())));
                    l.push(("Search for it".into(), Do::GoNew(guess(&format!(" {} ", s.replace('.', " "))).0)));
                }
                l.push(("Back".into(), Do::Back));
                l.push(("Reload".into(), Do::Reload));
                let u = self.here();
                l.push(("Open this page in the big browser".into(), Do::Outside(u)));
                self.open_menu(x, y, 120, l, 0);
            }
            4..=7 => self.wheel(b, x, y),
            8 => self.act(Do::Back),
            9 => self.act(Do::Forward),
            _ => {}
        }
    }

    /// Put the cursor into the field under the mouse, if there is one.
    fn focus_field(&mut self, x: i32, y: i32) -> bool {
        let Some((n, _)) = self.under(x, y, "input:not([type]),input[type=text],input[type=search],input[type=url],input[type=email],input[type=password],input[type=number],input[type=tel],textarea") else { return false };
        if let Some(p) = self.page() {
            p.host.doc.borrow_mut().set_focus_to(blitz_dom::NodeId::from_u64(n));
            p.host.touch();
        }
        true
    }

    fn open_list(&mut self, n: u64) {
        let b = self.body();
        let z = self.zoom;
        let Some(p) = self.page() else { return };
        let id = blitz_dom::NodeId::from_u64(n);
        let d = p.host.doc.borrow();
        let Some(r) = d.get_client_bounding_rect(id) else { return };
        let l: Vec<(String, Do)> = d.meh_options(id).iter().enumerate().map(|(k, &o)| {
            let node = d.get_node(o).unwrap();
            let off = node.attr(markup5ever::LocalName::from("disabled")).is_some();
            let s = node.text_content().split_whitespace().collect::<Vec<_>>().join(" ");
            (if off { format!("({s})") } else { s }, if off { Do::Nothing } else { Do::Choose(n, k) })
        }).collect();
        let at = d.meh_chosen(id).unwrap_or(0);
        drop(d);
        let y = b.y + ((r.y + r.height) as f32 * z) as i32 + 1;
        self.open_menu(b.x + (r.x as f32 * z) as i32, y, (r.width as f32 * z) as i32, l, at);
    }

    fn release(&mut self, b: u8, x: i32, y: i32) {
        if self.drag_bar {
            self.drag_bar = false;
            self.ui = true;
            return;
        }
        if b != 1 || self.buttons == 0 {
            return;
        }
        self.buttons = 0;
        let e = self.pointer(x, y, MouseEventButton::Main);
        if let Some(p) = self.page() {
            p.input(UiEventData::PointerUp(e));
        }
    }

    fn wheel(&mut self, b: u8, x: i32, y: i32) {
        if self.mods & 4 != 0 && (b == 4 || b == 5) {
            return self.act(Do::Zoom(if b == 4 { 1 } else { -1 }));
        }
        let e = self.pointer(x.min(self.body().w - 1), y, MouseEventButton::Main);
        let d = match b { 4 => (0.0, 90.0), 5 => (0.0, -90.0), 6 => (90.0, 0.0), _ => (-90.0, 0.0) };
        let Some(p) = self.page() else { return };
        let was = p.host.view_of();
        p.input(UiEventData::Wheel(BlitzWheelEvent { delta: BlitzWheelDelta::Pixels(d.0, d.1), phase: Default::default(), source: BlitzWheelSource::Wheel,
            coords: e.coords, buttons: e.buttons, mods: e.mods, element: Default::default() }));
        let now = p.host.view_of();
        if now == was {
            p.host.changed.set(true); // something inside the page scrolled
        } else {
            let mut doc = p.host.doc.borrow_mut();
            let s = doc.viewport_scroll();
            doc.set_viewport_scroll(blitz_dom::util::Point { x: s.x.round(), y: s.y.round() });
        }
        p.host.look.set(true);
    }

    fn drag(&mut self, y: i32) {
        let b = self.body();
        if let Some((r, max)) = self.thumb() {
            let f = (y - b.y - r.h / 2) as f64 / (b.h - r.h).max(1) as f64;
            self.scroll_to((f.clamp(0.0, 1.0) * max).round());
        }
    }

    fn scroll_to(&mut self, y: f64) {
        if let Some(p) = self.page() {
            p.host.scroll_to(0.0, y.round());
            p.host.changed.set(false);
            p.host.look.set(true);
            self.ui |= false;
        }
    }

    fn motion(&mut self, x: i32, y: i32) {
        let was = self.mouse;
        self.mouse = (x, y);
        if self.drag_bar {
            return self.drag(y);
        }
        if let Some(m) = &self.menu {
            if m.r.has(x, y) || m.r.has(was.0, was.1) {
                self.whole = true;
            }
            return;
        }
        let b = self.body();
        if !b.has(x, y) && self.buttons == 0 {
            if y < top() || was.1 < top() {
                self.ui = true;
            }
            self.set_cursor(if self.hits.iter().any(|h| h.1 == Do::Field && h.0.has(x, y)) { 2 } else { 0 });
            if !self.link.is_empty() {
                self.link.clear();
                self.tip = true;
            }
            return;
        }
        if !b.has(was.0, was.1) && !self.full {
            self.ui = true;
        }
        if let Some(u) = self.shade_link(x, y) {
            self.set_cursor(u.is_some() as u8);
            return;
        }
        let e = self.pointer(x, y, MouseEventButton::Main);
        let drag = self.buttons != 0;
        if let Some(p) = self.page() {
            p.input(UiEventData::PointerMove(e));
            if drag {
                p.host.changed.set(true);
            }
        }
        let (l, c) = self.over();
        self.set_cursor(c);
        if l != self.link {
            self.link = l;
            self.tip = true;
            self.hover = Instant::now();
        }
    }

    /// The link under the mouse and the pointer for that place: 0 arrow, 1 hand, 2 text.
    fn over(&mut self) -> (String, u8) {
        let Some(p) = self.page() else { return (String::new(), 0) };
        let d = p.host.doc.borrow();
        let (mut link, mut kind) = (None, 0);
        let mut at = d.get_hover_node_id();
        while let Some(n) = at.and_then(|i| d.get_node(i)) {
            if let Some(e) = n.element_data() {
                let a = |k: &str| n.attr(markup5ever::LocalName::from(k));
                let k = match e.name.local.as_ref() {
                    "a" => {
                        if link.is_none() {
                            link = a("href").map(String::from);
                        }
                        link.is_some() as u8
                    }
                    "button" | "select" | "summary" | "label" => 1,
                    "textarea" => 2,
                    "input" => if matches!(a("type").unwrap_or(""), "submit" | "button" | "checkbox" | "radio" | "image" | "reset" | "file" | "color" | "range") { 1 } else { 2 },
                    _ => (a("role") == Some("button")) as u8,
                };
                if kind == 0 {
                    kind = k;
                }
            }
            at = n.parent;
        }
        if kind == 0 && d.get_cursor() == Some(cursor_icon::CursorIcon::Pointer) {
            kind = 1;
        }
        drop(d);
        let link = link.map_or(String::new(), |l| p.host.base().join(&l).map_or(l, |u| u.to_string()));
        (link, kind)
    }

    /// While last time's picture is on the screen: is there a link at this place?
    fn shade_link(&self, x: i32, y: i32) -> Option<Option<String>> {
        let s = self.tabs[self.cur].shade.as_ref()?;
        let b = self.body();
        let (x, y) = (x - b.x, y - b.y);
        // the innermost link is the smallest one
        let l = s.g.links.iter().filter(|(r, _)| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3]).min_by_key(|(r, _)| r[2] as i64 * r[3] as i64);
        Some(l.map(|l| l.1.clone()))
    }

    fn set_cursor(&mut self, k: u8) {
        if k != self.cursor {
            self.cursor = k;
            let _ = self.c.change_window_attributes(self.win, &ChangeWindowAttributesAux::new().cursor(self.cursors[k as usize]));
        }
    }

    // ---------------------------------------------------------------- keyboard

    fn sym(&self, code: u8, state: u16) -> u32 {
        let n = self.keys.keysyms_per_keycode as usize;
        let at = (code.saturating_sub(self.min_key)) as usize * n;
        let row = &self.keys.keysyms[at..(at + n).min(self.keys.keysyms.len())];
        let get = |i: usize| row.get(i).copied().filter(|&k| k != 0);
        let shift = (state & 1) as usize;
        let base = if state & 0x80 != 0 { get(4 + shift).or(get(shift)) } else { get(shift) }.or(get(0)).unwrap_or(0);
        if state & 2 != 0 && (0x61..=0x7a).contains(&base) { base - 32 } else { base }
    }

    fn paste(&self, from: u32) {
        let _ = self.c.convert_selection(self.win, from, self.a.UTF8_STRING, self.a.MEH_PASTE, 0u32);
    }

    fn insert(&mut self, s: &str) {
        if self.all {
            (self.field, self.caret) = (String::new(), 0);
            self.all = false;
        }
        let s: String = s.chars().filter(|c| !c.is_control()).take(4000).collect();
        self.field.insert_str(self.caret, &s);
        self.caret += s.len();
        self.ui = true;
    }

    fn key(&mut self, code: u8, state: u16, down: bool) {
        let k = self.sym(code, state);
        let (ctrl, alt, shift) = (state & 4 != 0, state & 8 != 0, state & 1 != 0);
        let ch = match k {
            0x20..=0x7e | 0xa0..=0xff => char::from_u32(k),
            0x0100_0100..=0x0110_ffff => char::from_u32(k - 0x0100_0000),
            0x20ac => Some('€'),
            0xffaa..=0xffb9 => char::from_u32(k - 0xff80),
            _ => None,
        };
        if down {
            if self.menu.is_some() && !matches!(k, 0xffe1..=0xffee) {
                return self.close_menu();
            }
            let low = ch.map(|c| c.to_ascii_lowercase());
            let d = match (k, low) {
                (_, Some('q' | 'w')) if ctrl && self.tabs.len() == 1 => Some(Do::Quit),
                (_, Some('q')) if ctrl => Some(Do::Quit),
                _ if matches!(self.mode, Mode::Launcher) && (ctrl || alt) => None,
                (_, Some('l')) if ctrl => { self.typing = false; matches!(self.mode, Mode::Browser).then_some(Do::Field) }
                (_, Some('t')) if ctrl => Some(Do::NewTab),
                (_, Some('w')) if ctrl => Some(Do::CloseTab(self.cur)),
                (_, Some('r')) if ctrl => Some(Do::Reload),
                (_, Some('d')) if ctrl => Some(Do::Star),
                (_, Some('j')) if ctrl => Some(Do::Js),
                (_, Some('+' | '=')) if ctrl => Some(Do::Zoom(1)),
                (_, Some('-')) if ctrl => Some(Do::Zoom(-1)),
                (_, Some('0')) if ctrl => Some(Do::Zoom(0)),
                (0xff09 | 0xfe20, _) if ctrl => { let n = self.tabs.len(); Some(Do::Tab(if shift { (self.cur + n - 1) % n } else { (self.cur + 1) % n })) }
                (0xff51, _) if alt => Some(Do::Back),
                (0xff53, _) if alt => Some(Do::Forward),
                (0xffc2, _) => Some(Do::Reload),
                (0xffc8, _) => Some(Do::Full),
                (0xff1b, _) if self.full => Some(Do::Full),
                (0xff1b, _) if self.tab().loading.is_some() => Some(Do::Stop),
                _ => None,
            };
            if let Some(d) = d {
                return self.act(d);
            }
        }
        if self.typing {
            if !down {
                return;
            }
            self.ui = true;
            let prev = |s: &str, i: usize| s[..i].chars().next_back().map_or(0, |c| i - c.len_utf8());
            let next = |s: &str, i: usize| s[i..].chars().next().map_or(i, |c| i + c.len_utf8());
            let wipe = self.all && matches!(k, 0xff08 | 0xffff);
            match k {
                _ if ctrl && ch == Some('a') => return self.all = true,
                _ if ctrl && ch == Some('v') => return self.paste(self.a.CLIPBOARD),
                _ if ctrl && ch == Some('c') => { let f = self.field.clone(); return self.copy(f) }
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
                0xff0d | 0xff8d => {
                    let f = self.field.clone();
                    if !f.trim().is_empty() {
                        self.typing = false;
                        self.open(&f, How::New, true);
                    }
                    return;
                }
                0xff1b => {
                    self.typing = false;
                    self.show_address();
                }
                0xffe1..=0xffee => return,
                _ => {
                    if let (Some(c), false) = (ch, ctrl) {
                        self.insert(&c.to_string());
                    }
                }
            }
            self.all = false;
            return;
        }
        let named = match k {
            0xff0d | 0xff8d => Some((NamedKey::Enter, Code::Enter)),
            0xff09 | 0xfe20 => Some((NamedKey::Tab, Code::Tab)),
            0xff08 => Some((NamedKey::Backspace, Code::Backspace)),
            0xffff => Some((NamedKey::Delete, Code::Delete)),
            0xff1b => Some((NamedKey::Escape, Code::Escape)),
            0xff51 => Some((NamedKey::ArrowLeft, Code::ArrowLeft)),
            0xff52 => Some((NamedKey::ArrowUp, Code::ArrowUp)),
            0xff53 => Some((NamedKey::ArrowRight, Code::ArrowRight)),
            0xff54 => Some((NamedKey::ArrowDown, Code::ArrowDown)),
            0xff50 => Some((NamedKey::Home, Code::Home)),
            0xff57 => Some((NamedKey::End, Code::End)),
            0xff55 => Some((NamedKey::PageUp, Code::PageUp)),
            0xff56 => Some((NamedKey::PageDown, Code::PageDown)),
            0xffe1 | 0xffe2 => Some((NamedKey::Shift, Code::ShiftLeft)),
            0xffe3 | 0xffe4 => Some((NamedKey::Control, Code::ControlLeft)),
            0xffe9 => Some((NamedKey::Alt, Code::AltLeft)),
            _ => None,
        };
        let (key, code) = match (named, ch) {
            (Some((n, c)), _) => (Key::Named(n), c),
            (None, Some(c)) => {
                let name = match c.to_ascii_uppercase() { c @ 'A'..='Z' => format!("Key{c}"), c @ '0'..='9' => format!("Digit{c}"), ' ' => "Space".into(), _ => String::new() };
                (Key::Character(c.to_string()), name.parse().unwrap_or(Code::Unidentified))
            }
            _ => return,
        };
        let e = BlitzKeyEvent { key, code, modifiers: self.mod_flags(), location: Location::Standard, is_auto_repeating: false, is_composing: false,
            state: if down { KeyState::Pressed } else { KeyState::Released }, text: ch.filter(|_| !ctrl).map(|c| c.to_string().into()) };
        let b = self.body();
        if down && !ctrl && !alt && matches!(self.mode, Mode::Launcher) && ch.is_some_and(|c| !c.is_whitespace()) {
            if let (Some((n, _)), Some(p)) = (self.link_box(), self.page()) {
                let mut d = p.host.doc.borrow_mut();
                if d.get_focussed_node_id() != Some(n) {
                    d.set_focus_to(n);
                }
            }
        }
        let Some(p) = self.page() else { return };
        let field = { let d = p.host.doc.borrow(); d.get_focussed_node_id().is_some_and(|n| d.meh_value(n).is_some()) };
        let before = p.host.view_of().1;
        p.input(if down { UiEventData::KeyDown(e) } else { UiEventData::KeyUp(e) });
        if !down || field || ctrl || alt || p.host.view_of().1 != before {
            return;
        }
        let page = b.h as f64 * 0.88;
        let max = p.host.height.get();
        let to = match k {
            0xff52 => before - 60.0,
            0xff54 => before + 60.0,
            0xff55 => before - page,
            0xff56 => before + page,
            0x20 => before + if shift { -page } else { page },
            0xff50 => 0.0,
            0xff57 => max,
            _ => return,
        };
        self.scroll_to(to.clamp(0.0, max));
    }

    // ---------------------------------------------------------------- events

    fn event(&mut self, e: Event) -> R<()> {
        match e {
            Event::Expose(_) => { self.ui = true; self.whole = true; }
            Event::FocusIn(_) if matches!(self.mode, Mode::Launcher) => {
                // an app may have added a bookmark, or MehBrowse a site
                if self.seen != launch::changed() {
                    self.stale = Some(Instant::now());
                }
            }
            Event::PropertyNotify(e) if e.atom == self.a.MEH_OPEN && e.state == Property::NEW_VALUE => {
                let p = self.c.get_property(true, self.win, e.atom, AtomEnum::ANY, 0, 65536)?.reply()?;
                if let Ok(u) = Url::parse(&String::from_utf8_lossy(&p.value)) {
                    if matches!(u.scheme(), "http" | "https") {
                        self.open(u.as_str(), How::New, false);
                    }
                }
            }
            Event::ConfigureNotify(e) if e.window == self.win => self.resize(e.width as i32, e.height as i32)?,
            Event::MotionNotify(e) => { self.mods = u16::from(e.state); self.motion(e.event_x as i32, e.event_y as i32) }
            Event::LeaveNotify(_) => { self.mouse = (-1, -1); self.ui = true; if !self.link.is_empty() { self.link.clear(); self.tip = true } }
            Event::ButtonPress(e) => { self.mods = u16::from(e.state); self.press(e.detail, e.event_x as i32, e.event_y as i32) }
            Event::ButtonRelease(e) => { self.mods = u16::from(e.state); self.release(e.detail, e.event_x as i32, e.event_y as i32) }
            Event::KeyPress(e) => { self.mods = u16::from(e.state); self.key(e.detail, self.mods, true) }
            Event::KeyRelease(e) => { self.mods = u16::from(e.state); self.key(e.detail, self.mods, false) }
            Event::MappingNotify(_) => {
                let max = self.c.setup().max_keycode;
                self.keys = self.c.get_keyboard_mapping(self.min_key, max - self.min_key + 1)?.reply()?;
            }
            Event::ClientMessage(e) if e.format == 32 && e.data.as_data32()[0] == self.a.WM_DELETE_WINDOW => self.quit = true,
            Event::SelectionNotify(e) if e.property != 0 => {
                let p = self.c.get_property(true, self.win, e.property, AtomEnum::ANY, 0, 65536)?.reply()?;
                let s = String::from_utf8_lossy(&p.value).into_owned();
                let free = matches!(self.mode, Mode::Launcher) && self.page().is_some_and(|p| { let d = p.host.doc.borrow(); d.get_focussed_node_id().is_none_or(|n| d.meh_value(n).is_none()) });
                if self.typing {
                    self.insert(&s);
                } else if free {
                    self.add_links(&s);
                } else if let Some(p) = self.page() {
                    p.input(UiEventData::Paste(s));
                }
            }
            Event::SelectionRequest(e) => {
                let mut prop = if e.property == 0 { e.target } else { e.property };
                if e.target == self.a.TARGETS {
                    self.c.change_property32(PropMode::REPLACE, e.requestor, prop, AtomEnum::ATOM, &[self.a.TARGETS, self.a.UTF8_STRING, AtomEnum::STRING.into()])?;
                } else if e.target == self.a.UTF8_STRING || e.target == u32::from(AtomEnum::STRING) {
                    self.c.change_property8(PropMode::REPLACE, e.requestor, prop, e.target, self.clip.as_bytes())?;
                } else {
                    prop = 0;
                }
                self.c.send_event(false, e.requestor, EventMask::NO_EVENT, SelectionNotifyEvent {
                    response_type: SELECTION_NOTIFY_EVENT, sequence: 0, time: e.time, requestor: e.requestor, selection: e.selection, target: e.target, property: prop })?;
            }
            _ => {}
        }
        Ok(())
    }

    fn message(&mut self, m: Msg) {
        let id = match &m {
            Msg::Loaded(..) | Msg::Copy(_) | Msg::WantPaste | Msg::Say(_) | Msg::Site(..) => 0,
            Msg::Paint(p) | Msg::Script(p, ..) | Msg::Needs(p, ..) | Msg::Module(p, ..) | Msg::Js(p, ..) | Msg::Picture(p, ..) | Msg::Nav(p, _) | Msg::Cursor(p, _) | Msg::Hide(p, _) => *p,
        };
        let t = self.tabs.iter().position(|t| t.page.as_ref().is_some_and(|p| p.id == id));
        match m {
            Msg::Loaded(id, r) => {
                if let Some(e) = self.early.as_mut().filter(|e| e.id == id) {
                    e.reply = Some(r);
                    return;
                }
                return self.loaded(id, r);
            }
            Msg::Copy(s) => return self.copy(s),
            Msg::WantPaste => return self.paste(self.a.CLIPBOARD),
            Msg::Say(s) => return self.say(&s),
            Msg::Site(id, ok) => {
                self.stale = Some(self.stale.unwrap_or(Instant::now()));
                if !ok {
                    let name = launch::Shelf::read().site(&id).map_or(String::new(), |s| s.name.clone());
                    self.say(&format!("{name} didn't answer. It's added, the name and icon come later"));
                }
                return;
            }
            _ => {}
        }
        let Some(t) = t else {
            // for a page that was put aside
            if let Some(a) = self.tabs.iter_mut().flat_map(|t| &mut t.aside).find(|a| a.page.id == id) {
                match m {
                    Msg::Paint(_) => a.page.host.touch(),
                    Msg::Js(_, k, r) => a.page.got_answer(k, r),
                    Msg::Picture(_, n, s) => a.page.got_picture(n, s),
                    _ => {}
                }
            }
            return;
        };
        let p = self.tabs[t].page.as_mut().unwrap();
        match m {
            Msg::Paint(_) => p.host.touch(),
            Msg::Hide(_, n) => {
                p.host.doc.borrow_mut().meh_hide(blitz_dom::NodeId::from_u64(n));
                p.host.touch();
            }
            Msg::Script(_, n, r) => p.got_script(n, r),
            Msg::Needs(_, b, l) => p.got_needs(b, l),
            Msg::Module(_, n, b, r) => p.got_module(n, b, r),
            Msg::Js(_, k, r) => { p.got_answer(k, r); p.check_timers(false) }
            Msg::Picture(_, n, s) => { p.got_picture(n, s); p.check_timers(false) }
            Msg::Nav(_, o) => self.follow(t, *o),
            _ => {}
        }
    }

    /// A link was clicked or a form sent.
    fn follow(&mut self, t: usize, mut o: blitz_traits::navigation::NavigationOptions) {
        use blitz_traits::navigation::NavigationTarget as T;
        use blitz_traits::net::Body;
        let was = std::mem::replace(&mut self.cur, t);
        let from = self.page().map(|p| p.host.url.borrow().clone());
        // a link to a place in this page, whatever address its scripts have given it by now
        if let (Some(p), Some(f), Some(from)) = (self.page(), o.url.fragment(), &from) {
            if o.url.as_str().split('#').next() == p.first.as_str().split('#').next() {
                let mut u = from.clone();
                u.set_fragment(Some(f));
                o.url = u;
            }
        }
        if o.method == blitz_traits::net::Method::GET {
            if o.target == T::Blank && was == t {
                self.new_tab(o.url.as_str(), true);
                return;
            }
            let mut a = Ask::get(Kind::Page, o.url.clone(), from.clone(), Default::default());
            let special = !matches!(o.url.scheme(), "http" | "https") || video(&o.url).is_some() || from.as_ref().is_some_and(|f| f.as_str().split('#').next() == o.url.as_str().split('#').next() && o.url.fragment().is_some());
            if special {
                self.open(o.url.as_str(), How::New, false);
            } else {
                if a.page.as_ref().is_some_and(|p| !matches!(p.scheme(), "http" | "https")) {
                    a.page = None;
                }
                self.load(a, How::New, false);
            }
        } else {
            let mut a = Ask::get(Kind::Page, o.url.clone(), from.filter(|f| matches!(f.scheme(), "http" | "https")), Default::default());
            a.method = "POST".into();
            let multi = o.content_type.as_deref().is_some_and(|c| c.contains("multipart"));
            let edge = format!("----meh{}", net::now());
            a.body = match &o.document_resource {
                Body::Bytes(b) => b.to_vec(),
                Body::Form(f) if multi => {
                    let mut s = String::new();
                    for e in f.iter() {
                        s += &format!("--{edge}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n{}\r\n", e.name.replace('"', "%22"), e.value.as_ref());
                    }
                    (s + &format!("--{edge}--\r\n")).into_bytes()
                }
                Body::Form(f) => f.iter().map(|e| format!("{}={}", enc(&e.name), enc(e.value.as_ref()))).collect::<Vec<_>>().join("&").into_bytes(),
                Body::Empty => vec![],
            };
            a.headers.push(("content-type".into(), if multi { format!("multipart/form-data; boundary={edge}") } else { "application/x-www-form-urlencoded".into() }));
            self.load(a, How::New, false);
        }
        self.cur = was;
        self.show_address();
    }

    fn acts(&mut self) {
        let Some(p) = self.page() else { return };
        let l = std::mem::take(&mut *p.host.acts.borrow_mut());
        for a in l {
            match a {
                Act::Nav(u, r) => {
                    let from = self.page().map(|p| p.host.url.borrow().clone());
                    let (Ok(to), Some(from)) = (Url::parse(&u), from) else { continue };
                    let here = from.as_str().split('#').next() == to.as_str().split('#').next() && to.fragment().is_some();
                    if here || !matches!(to.scheme(), "http" | "https") || video(&to).is_some() {
                        self.open(&u, if r && !here { How::Replace } else { How::New }, false);
                    } else {
                        let young = self.page().is_some_and(|p| p.stage() < 2);
                        self.load(Ask::get(Kind::Page, to, Some(from), Default::default()), if r || young { How::Replace } else { How::New }, false);
                    }
                }
                Act::Reload => self.reload(),
                Act::Go(k) => { let to = self.tab().at as i32 + k; if to >= 0 { self.go(to as usize) } }
                Act::Push(u, s, r) => {
                    self.note_scroll();
                    let t = self.tab();
                    let id = t.page.as_ref().map_or(0, |p| p.id);
                    let e = Entry { url: u, title: t.title.clone(), scroll: 0.0, page: id, state: s };
                    if r && !t.hist.is_empty() {
                        let k = t.at;
                        t.hist[k] = e;
                    } else {
                        t.hist.truncate(t.at + 1);
                        t.hist.push(e);
                        t.at = t.hist.len() - 1;
                    }
                    self.show_address();
                }
                Act::Open(u) => self.new_tab(&u, true),
                Act::Copy(s) => self.copy(s),
                Act::Say(s) => self.say(&s),
                Act::Close => {}
            }
        }
    }

    fn run(&mut self, inbox: Receiver<Msg>) -> R<()> {
        let mut fds = [self.c.stream().as_raw_fd(), self.wire.1].map(|fd| libc::pollfd { fd, events: libc::POLLIN, revents: 0 });
        while !self.quit {
            // the mouse moves a lot, only the last place counts
            let mut moved = None;
            loop {
                let q = self.inbox_events.borrow_mut().pop_front();
                let Some(e) = (match q { Some(e) => Some(e), None => self.c.poll_for_event()? }) else { break };
                if matches!(&e, Event::PropertyNotify(p) if p.atom != self.a.MEH_OPEN) {
                    continue;
                }
                if let Event::MotionNotify(_) = e {
                    moved = Some(e);
                    continue;
                }
                if let Some(m) = moved.take() {
                    self.event(m)?;
                }
                self.event(e)?;
                self.quiet = Instant::now();
                self.touched = self.quiet;
                if self.quit {
                    break;
                }
            }
            if let Some(m) = moved {
                self.event(m)?;
            }
            for _ in 0..40 {
                let Ok(m) = inbox.try_recv() else { break };
                self.message(m);
                self.quiet = Instant::now();
            }
            if self.quit {
                break;
            }
            let now = Instant::now();
            let mut busy = false;
            if BUSY.get() > 0 {
                self.whole |= BUSY.get() > 1;
                BUSY.set(0);
                self.c.change_window_attributes(self.win, &ChangeWindowAttributesAux::new().cursor(self.cursors[self.cursor as usize]))?;
            }
            let shade = self.tabs[self.cur].shade.as_ref().map(|s| s.load);
            let mut more = false;
            if let Some(p) = self.page() {
                // The top of a long page is shown first, unless its picture from last time is there.
                if p.reading() && (shade.is_some() || !p.has_top() || p.painted || p.born.elapsed() > Duration::from_millis(1500)) {
                    p.read_on(Duration::from_millis(25));
                    more = true;
                }
                if shade.is_some_and(|l| p.id > l) && !p.painted && !p.reading() {
                    p.layout(); // also takes in the style sheets that arrived
                    if !p.waits_for_css() {
                        p.pretend_painted();
                    }
                }
                busy = p.pump() | more;
                p.tick(false);
                if p.waits_for_css() && p.born.elapsed() > Duration::from_secs(8) {
                    p.give_up_on_css();
                }
                if p.refresh.as_ref().is_some_and(|r| r.0 <= now) {
                    let u = p.refresh.take().unwrap().1;
                    p.host.acts.borrow_mut().push(Act::Nav(u, true));
                }
            }
            self.acts();
            if matches!(self.mode, Mode::Launcher) && self.stale.is_some_and(|s| s.elapsed() > Duration::from_millis(150)) && self.menu.is_none() && self.buttons == 0 {
                self.refresh(false);
            }
            if self.note.as_ref().is_some_and(|n| n.1 <= now) {
                self.note = None;
                self.whole = true;
            }
            let i = self.cur;
            let mut dirty = self.ui || self.whole || self.tip;
            if let Some(p) = &mut self.tabs[i].page {
                let h = p.host.clone();
                let moving = p.painted && h.doc.borrow().is_animating();
                if h.dirty.get() || h.changed.get() || !h.areas.borrow().is_empty() || h.raf.get() || moving || h.view_of().1 != self.scroll {
                    dirty = true;
                }
                if dirty && self.next_frame <= now {
                    if moving {
                        h.restyle();
                    }
                    if h.raf.take() {
                        p.tick(true);
                    }
                    let title = p.title();
                    if title != self.tabs[i].title {
                        self.tabs[i].title = title;
                        self.show_address();
                    }
                }
            }
            // what's on the screen doesn't change while the rest is being read
            if more && !self.ui && self.touched.elapsed() > Duration::from_millis(300) && self.tabs[i].page.as_ref().is_some_and(|p| p.painted) {
                dirty = false;
            }
            if dirty && self.next_frame <= now {
                let t = Instant::now();
                self.draw();
                let cost = t.elapsed();
                // While a page is loading and nobody touches it, its scripts get most of the time.
                let p = self.tabs[self.cur].page.as_ref();
                let filling = (p.is_some_and(|p| p.busy()) || net::BUSY.load(Relaxed) > 0) && self.touched.elapsed() > Duration::from_millis(400);
                let pause = if self.tabs[self.cur].shade.is_some() { (cost * 3).clamp(Duration::from_millis(40), Duration::from_millis(400)) }
                    else if filling { (cost * 4).clamp(Duration::from_millis(60), Duration::from_millis(900)) }
                    else { (cost / 2).clamp(Duration::from_millis(15), Duration::from_millis(250)) };
                self.next_frame = Instant::now() + pause;
                if std::env::var_os("MEHBROWSE_LOG").is_some() && cost > Duration::from_millis(20) {
                    eprintln!("frame {cost:?}");
                }
                continue;
            }
            if busy {
                self.quiet = Instant::now();
                continue;
            }
            self.c.flush()?;
            let mut wait = Duration::from_secs(if net::sweep() { 5 } else { 60 });
            let resting = self.tabs[i].loading.is_none() && !self.tabs[i].page.as_ref().is_some_and(|p| p.busy()) && self.quiet.elapsed() > Duration::from_millis(150);
            if !self.trash.is_empty() && !resting {
                wait = wait.min(Duration::from_millis(200));
            } else if let Some(p) = self.trash.pop() {
                let t = Instant::now();
                drop(p);
                if self.trash.is_empty() {
                    unsafe { libc::malloc_trim(256 << 10) };
                }
                self.tidy();
                log(&format!("a page is gone, took {:?}, {} MB", t.elapsed(), memory()));
                continue;
            }
            if self.spare.is_none() && !matches!(self.mode, Mode::Launcher) {
                // get the scripts' world for the next page ready while there's nothing else to do
                let still = Duration::from_millis(250).saturating_sub(self.quiet.elapsed());
                let calm = !self.tabs[i].page.as_ref().is_some_and(|p| p.busy());
                if self.tabs[i].loading.is_some() || still.is_zero() && calm {
                    self.spare = page::Js::new(self.wire.clone());
                    continue;
                }
                if calm {
                    wait = wait.min(still);
                }
            }
            if let Some(p) = self.tabs[i].page.as_ref().filter(|p| !p.kept && !p.secret && p.painted && !p.busy() && !p.plain) {
                let web = matches!(p.host.url.borrow().scheme(), "http" | "https");
                let still = Duration::from_millis(900).saturating_sub(self.quiet.elapsed());
                if web && !still.is_zero() {
                    wait = wait.min(still);
                } else if web && !dirty && self.menu.is_none() && self.note.is_none() && self.link.is_empty() && self.scroll == 0.0
                    && self.tabs[i].shade.is_none() && self.tabs[i].loading.is_none() && net::BUSY.load(Relaxed) == 0 {
                    self.keep_picture();
                }
            }
            if self.early.as_ref().is_some_and(|e| e.pressed && self.buttons == 0 && e.at.elapsed() > Duration::from_secs(2)) {
                // the click led nowhere or was handled by a script
                let e = self.early.take().unwrap();
                e.cancel.store(true, Relaxed);
                let site = Url::parse(&e.url).ok().and_then(|u| u.host_str().map(|h| net::site(h).to_string()));
                self.early_ok.insert(site.unwrap_or_default(), false);
            }
            if !self.link.is_empty() && self.buttons == 0 {
                let rest = Duration::from_millis(100).saturating_sub(self.hover.elapsed());
                if !rest.is_zero() {
                    wait = wait.min(rest);
                } else if self.harmless(&self.link) {
                    let l = self.link.clone();
                    self.send_early(&l, false);
                }
            }
            if dirty {
                wait = wait.min(self.next_frame.saturating_duration_since(now));
            }
            if let Some(n) = &self.note {
                wait = wait.min(n.1.saturating_duration_since(now));
            }
            if self.stale.is_some() && matches!(self.mode, Mode::Launcher) {
                wait = wait.min(Duration::from_millis(60));
            }
            if let Some(p) = &self.tabs[i].page {
                if p.next >= 0.0 {
                    let t = p.next - p.host.t0.get().elapsed().as_secs_f64() * 1000.0;
                    wait = wait.min(Duration::from_secs_f64((t / 1000.0).max(0.0)));
                }
                if let Some(r) = &p.refresh {
                    wait = wait.min(r.0.saturating_duration_since(now));
                }
                if p.busy() || p.waits_for_css() {
                    wait = wait.min(Duration::from_millis(400));
                }
            }
            unsafe {
                libc::poll(fds.as_mut_ptr(), 2, ((wait.as_micros() as u64 + 999) / 1000) as i32);
                if fds[1].revents != 0 {
                    let mut b = 0u64;
                    libc::read(self.wire.1, &mut b as *mut u64 as *mut _, 8);
                }
            }
        }
        self.store(true);
        self.spare = None;
        for t in &mut self.tabs {
            for mut p in t.page.take().into_iter().chain(t.aside.drain(..).map(|a| a.page)) {
                p.leave(false);
                std::mem::forget(p); // everything is gone in a moment anyway
            }
        }
        net::trim_cache(None);
        ghost::trim(false);
        cook::trim(false);
        let _ = num(None);
        Ok(())
    }
}

const STYLE: &str = "<style>body{margin:0;background:#201b29;color:#f1ecf6;font:15px sans-serif}div{max-width:760px;margin:0 auto;padding:38px 24px}h1{font-size:30px;margin:0 0 18px}h1 b{color:#f2b632}h2{font-size:15px;color:#b0a5c0;margin:26px 0 8px}a{color:#f2b632;text-decoration:none}ul{list-style:none;margin:0;padding:0}li{padding:4px 0}small{color:#8f849f}input{background:#3a3149;color:#f1ecf6;border:1px solid #6a5a8c;padding:8px 10px;font-size:16px;border-radius:4px}button{background:#f2b632;color:#201b29;border:0;padding:9px 16px;font-size:15px;font-weight:bold;border-radius:4px}.note{background:#3a3149;padding:10px 14px}</style><div>";

/// A menu entry and a desktop icon that start this very file, wherever it is.
fn make_icon() -> Result<String, String> {
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let entry = format!("[Desktop Entry]\nType=Application\nName=MehBrowse\nComment=Web browser for old computers\nExec=\"{}\" %u\nIcon=web-browser\nCategories=Network;WebBrowser;\nMimeType=text/html;x-scheme-handler/http;x-scheme-handler/https;\n", me.display());
    let apps = home().join(".local/share/applications");
    let _ = std::fs::create_dir_all(&apps);
    std::fs::write(apps.join("mehbrowse.desktop"), &entry).map_err(|e| e.to_string())?;
    let desk = user_dir("DESKTOP", "Desktop");
    if !desk.is_dir() {
        return Ok("Added to the menu".into());
    }
    use std::os::unix::fs::PermissionsExt;
    let f = desk.join("mehbrowse.desktop");
    std::fs::write(&f, &entry).map_err(|e| e.to_string())?;
    let _ = std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755));
    Ok("Icon added".into())
}

/// "--app=..." or "--launcher", for a new start.
static WHAT: std::sync::OnceLock<std::ffi::CString> = std::sync::OnceLock::new();

/// Start over with a fresh window, after a crash.
extern "C" fn again(_: i32) {
    unsafe {
        let me = c"/proc/self/exe".as_ptr();
        let what = WHAT.get().map_or(std::ptr::null(), |w| w.as_ptr());
        libc::execv(me, [c"mehbrowse".as_ptr(), c"--crashed".as_ptr(), what, std::ptr::null()].as_ptr());
        libc::_exit(1);
    }
}

fn main() {
    #[cfg(feature = "check")]
    return host::finder();
    #[allow(unreachable_code)]
    unsafe {
        libc::mallopt(libc::M_ARENA_MAX, 1); // one heap for all threads, much less waste
        libc::mallopt(libc::M_MMAP_THRESHOLD, 256 * 1024); // big blocks go straight back when freed
        libc::mallopt(libc::M_TRIM_THRESHOLD, 1024 * 1024);
    }
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--add-launcher") {
        if let Err(e) = launch::install() {
            eprintln!("MehLaunch couldn't be added: {e}");
            std::process::exit(1);
        }
        return;
    }
    let first = args.iter().skip(1).find(|a| !a.starts_with("--")).cloned();
    let crashed = args.iter().any(|a| a == "--crashed");
    let mut mode = Mode::Browser;
    if args.iter().any(|a| a == "--launcher") || args[0].rsplit('/').next() == Some("mehlaunch") {
        mode = Mode::Launcher;
    } else if let Some(id) = args.iter().find_map(|a| a.strip_prefix("--app=")) {
        match launch::Shelf::read().site(id) {
            Some(s) if s.outside && big_browser().is_some() => {
                use std::os::unix::process::CommandExt;
                let e = std::process::Command::new(big_browser().unwrap()).arg(first.as_deref().unwrap_or(&s.url)).exec();
                eprintln!("the big browser didn't start: {e}");
                std::process::exit(1);
            }
            Some(s) => {
                let _ = net::APP.set(id.to_string());
                mode = Mode::App(s.clone());
            }
            None => mode = Mode::Launcher, // it was removed
        }
    }
    let name = match &mode { Mode::Browser => None, Mode::Launcher => Some("mehlaunch".to_string()), Mode::App(s) => Some(format!("mehapp-{}", s.id)) };
    if let Some(n) = name {
        let _ = WHAT.set(std::ffi::CString::new(if n == "mehlaunch" { "--launcher".into() } else { format!("--app={}", &n[7..]) }).unwrap());
        if !crashed && hand_over(&n, first.as_deref()) {
            return;
        }
    }
    net::load_cookies();
    // Old disks are slow at finding places: read the program in one go instead of piece by piece.
    let _ = std::thread::Builder::new().stack_size(64 << 10).spawn(|| {
        if let Ok(f) = std::fs::File::open("/proc/self/exe") {
            unsafe { libc::posix_fadvise(f.as_raw_fd(), 0, 0, libc::POSIX_FADV_WILLNEED) };
        }
    });
    if std::env::var_os("MEHBROWSE_NO_RESTART").is_none() {
        std::panic::set_hook(Box::new(|i| {
            eprintln!("MehBrowse crashed: {i}");
            again(0);
        }));
        unsafe {
            let stack = Box::leak(vec![0u8; 64 << 10].into_boxed_slice());
            let s = libc::stack_t { ss_sp: stack.as_mut_ptr() as *mut _, ss_flags: 0, ss_size: stack.len() };
            libc::sigaltstack(&s, std::ptr::null_mut());
            let mut a: libc::sigaction = std::mem::zeroed();
            a.sa_sigaction = again as *const () as usize;
            a.sa_flags = libc::SA_ONSTACK | libc::SA_NODEFER;
            for s in [libc::SIGSEGV, libc::SIGBUS] {
                libc::sigaction(s, &a, std::ptr::null_mut());
            }
        }
    }
    net::start();
    cook::start();
    let (tx, rx) = channel();
    let wake = unsafe { libc::eventfd(0, libc::EFD_NONBLOCK | libc::EFD_CLOEXEC) };
    let r = App::new(Wire(tx, wake), mode).and_then(|mut a| {
        match &a.mode {
            Mode::Launcher => {
                a.new_tab("meh:launch", true);
                a.refresh(false);
                // those that couldn't be reached last time
                let l: Vec<String> = launch::Shelf::read().sites.into_iter().filter(|s| !s.ready).map(|s| s.id).collect();
                a.look_up(l, false);
            }
            Mode::App(s) => {
                let u = first.unwrap_or(s.url.clone());
                a.new_tab(&u, true);
                if crashed {
                    a.say("It tripped over the last page and started again");
                }
            }
            Mode::Browser => {
                a.new_tab("meh:home", true);
                if let Some(u) = first {
                    a.typing = false;
                    a.open(&u, How::Replace, true);
                }
            }
        }
        a.run(rx)
    });
    if let Err(e) = r {
        eprintln!("MehBrowse stopped: {e}");
        std::process::exit(1);
    }
    std::process::exit(0);
}
