//! One open page: its document, its scripts, what it still waits for.
use crate::cook::{self, Code, Step};
use crate::host::{self, call_api, heads, id, jobs, log, natives, num, Act, Host, JsDoc, Pass, PEEK};
use crate::feed::Feeder;
use crate::gfx::{rect, Face, Gfx, Rect};
use crate::lexer::scan;
use crate::net::{self, Ask, Kind, Reply};
use crate::paint::{self, IRect};
use blitz_dom::{BaseDocument, DocumentConfig, EventDriver, FontContext, NoopEventHandler, UserAgentStylesheet};
use blitz_html::HtmlProvider;
use blitz_traits::events::{UiEvent, UiEventData};
use blitz_traits::navigation::{NavigationOptions, NavigationProvider};
use blitz_traits::net::{Bytes, NetHandler, NetProvider, Request};
use blitz_traits::shell::{ClipboardError, ColorScheme, ShellProvider, Viewport};
use cursor_icon::CursorIcon;
use markup5ever::LocalName;
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{CatchResultExt, Context, Ctx, Function, Module, Object, Persistent, Runtime, Value};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::Sender;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};
use url::Url;

pub enum Msg {
    Hide(u32, u64), // an ad left an empty place
    Site(String, bool), // its name and icon are there, or not
    Loaded(u32, Result<Reply, String>),
    Paint(u32),
    Script(u32, u64, Option<Code>),
    Needs(u32, String, Vec<String>),
    Module(u32, String, String, Result<(Code, Vec<String>), String>),
    Js(u32, i32, Result<Reply, String>),
    Picture(u32, u64, Option<(u32, u32)>),
    Nav(u32, Box<NavigationOptions>),
    Cursor(u32, u8),
    Copy(String),
    WantPaste,
    Say(String),
}

#[derive(Clone)]
pub struct Wire(pub Sender<Msg>, pub i32);
impl Wire {
    pub fn send(&self, m: Msg) {
        let _ = self.0.send(m);
        unsafe { libc::write(self.1, [1u64].as_ptr() as *const _, 8) };
    }
}

// ------------------------------------------------------------------ what the engine asks for

struct Waiting {
    node: u64,
    req: Request,
    handler: Box<dyn NetHandler>,
}
type Slot = Arc<Mutex<Option<(String, Box<dyn NetHandler>)>>>;

pub struct PageNet {
    wire: Wire,
    page: u32,
    url: Url,
    cancel: Arc<AtomicBool>,
    waiting: Mutex<Vec<Waiting>>,
    css: Mutex<Vec<Slot>>,
}

/// Style sheets can colour the shapes in SVG pictures, but the engine doesn't know "fill" and
/// "stroke". Under another name they pass through and are put back into the pictures later.
fn svg_css(b: Vec<u8>) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut at = 0;
    let mut i = 0;
    while i + 6 < b.len() {
        let n = if b[i] == b'f' && b[i..].starts_with(b"fill") { 4 } else if b[i] == b's' && b[i..].starts_with(b"stroke") { 6 } else { i += 1; continue };
        let before = i == 0 || matches!(b[i - 1], b'{' | b';' | b' ' | b'\n' | b'\r' | b'\t' | b'/');
        let mut j = i + n;
        while j < b.len() && b[j] == b' ' { j += 1 }
        if before && b.get(j) == Some(&b':') {
            out.extend_from_slice(&b[at..i]);
            out.extend_from_slice(b"--meh-");
            at = i;
        }
        i += n;
    }
    if at == 0 && out.is_empty() {
        return b;
    }
    blitz_dom::meh::SVG_CSS.store(true, Relaxed);
    out.extend_from_slice(&b[at..]);
    out
}

/// The same for the styles inside a page.
fn svg_css_in(html: String) -> String {
    if !html.contains("fill") && !html.contains("stroke") || !html.contains("<style") {
        return html;
    }
    let mut out = String::with_capacity(html.len() + 200);
    let mut rest = html.as_str();
    while let Some(a) = rest.find("<style") {
        let b = rest[a..].find("</style").map_or(rest.len(), |b| a + b);
        out += &rest[..a];
        out += &String::from_utf8(svg_css(rest[a..b].as_bytes().to_vec())).unwrap_or_default();
        rest = &rest[b..];
        if b >= html.len() {
            break;
        }
    }
    out + rest
}

fn ms(t: Instant) -> f32 {
    t.elapsed().as_secs_f32() * 1000.0
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('"', "&quot;")
}

fn frame_note(u: &Url) -> String {
    let host = u.host_str().unwrap_or("");
    let video = host.contains("youtube") && u.path().starts_with("/embed/");
    let (to, what) = if video {
        (format!("https://www.youtube.com/watch?v={}", u.path().trim_start_matches("/embed/")), "▶ Watch this video".to_string())
    } else {
        (u.to_string(), format!("Embedded page from {}", escape(host)))
    };
    format!("<body style='margin:0;font:14px sans-serif;background:#f3f1f6'><a target=_top style='display:block;padding:12px;color:#4a3b6b' href=\"{}\">{what}</a>", escape(&to))
}

impl PageNet {
    fn picture(&self, w: Waiting) {
        let a = Ask::get(Kind::Image, w.req.url.clone(), Some(self.url.clone()), self.cancel.clone());
        let (wire, page) = (self.wire.clone(), self.page);
        net::send(a, Box::new(move |r| match r {
            Ok(r) if r.status < 400 => w.handler.bytes(r.url.to_string(), Bytes::from(r.body)),
            Ok(r) => w.handler.error(r.url.to_string(), "missing".into()),
            Err(e) if e == "blocked" => {
                wire.send(Msg::Hide(page, w.node));
                w.handler.error(w.req.url.to_string(), e)
            }
            Err(e) => w.handler.error(w.req.url.to_string(), e),
        }));
    }
}

struct Net(Arc<PageNet>);
impl NetProvider for Net {
    fn fetch(&self, _doc: usize, req: Request, handler: Box<dyn NetHandler>) {
        let me = &self.0;
        let head = |k: &str| req.headers.get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
        if head("accept").starts_with("text/css") {
            let slot: Slot = Arc::new(Mutex::new(Some((req.url.to_string(), handler))));
            me.css.lock().unwrap().push(slot.clone());
            net::send(Ask::get(Kind::Css, req.url, Some(me.url.clone()), me.cancel.clone()), Box::new(move |r| {
                if let Some((u, h)) = slot.lock().unwrap().take() {
                    match r {
                        Ok(r) if r.status < 400 => h.bytes(r.url.to_string(), Bytes::from(svg_css(r.body))),
                        _ => h.bytes(u, Bytes::new()),
                    }
                }
            }));
            return;
        }
        if let Ok(node) = head("x-node").parse::<u64>() {
            let w = Waiting { node, req, handler };
            if w.req.url.scheme() == "data" {
                me.picture(w);
            } else {
                me.waiting.lock().unwrap().push(w);
                me.wire.send(Msg::Paint(me.page));
            }
            return;
        }
        let path = req.url.path().to_ascii_lowercase();
        if [".ttf", ".otf", ".woff", ".woff2", ".eot", ".ttc", ".svg"].iter().any(|e| path.ends_with(e)) || req.url.scheme() == "data" {
            return handler.error(req.url.to_string(), "fonts are not loaded".into());
        }
        let html = if crate::ads::blocked(&req.url, Some(&me.url), Kind::Page, true) { String::new() } else { frame_note(&req.url) };
        handler.bytes(req.url.to_string(), Bytes::from(html.into_bytes()));
    }
}

struct Nav(Arc<PageNet>);
impl NavigationProvider for Nav {
    fn navigate_to(&self, o: NavigationOptions) {
        self.0.wire.send(Msg::Nav(self.0.page, Box::new(o)));
    }
}

struct Shell(Arc<PageNet>);
impl ShellProvider for Shell {
    fn request_redraw(&self) {
        // what happens in the window itself is noticed anyway, this is for things that arrive
        if std::thread::current().name().is_some_and(|n| n.starts_with("net")) {
            self.0.wire.send(Msg::Paint(self.0.page));
        }
    }
    fn set_cursor(&self, c: Option<CursorIcon>) {
        let k = match c {
            Some(CursorIcon::Pointer) => 1,
            Some(CursorIcon::Text | CursorIcon::VerticalText) => 2,
            _ => 0,
        };
        self.0.wire.send(Msg::Cursor(self.0.page, k));
    }
    fn request_clipboard_text(&self) -> Result<(), ClipboardError> {
        self.0.wire.send(Msg::WantPaste);
        Ok(())
    }
    fn set_clipboard_text(&self, t: String) -> Result<(), ClipboardError> {
        self.0.wire.send(Msg::Copy(t));
        Ok(())
    }
}

// ------------------------------------------------------------------ fonts and looks

/// Map a file so only the parts actually used take memory.
fn map_file(path: &str) -> Option<&'static [u8]> {
    use std::os::fd::AsRawFd;
    let f = std::fs::File::open(path).ok()?;
    let len = f.metadata().ok()?.len() as usize;
    unsafe {
        let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_PRIVATE, f.as_raw_fd(), 0);
        (p != libc::MAP_FAILED).then(|| std::slice::from_raw_parts(p as *const u8, len))
    }
}

pub fn fonts() -> FontContext {
    use parley::fontique::{Blob, FontInfoOverride};
    use parley::GenericFamily as G;
    let mut c = FontContext::default();
    macro_rules! font { ($f:literal) => { include_bytes!(concat!("../assets/", $f, ".ttf")) as &'static [u8] }; }
    let sans = [font!("LiberationSans-Regular"), font!("LiberationSans-Bold"), font!("LiberationSans-Italic")];
    let serif = [font!("LiberationSerif-Regular"), font!("LiberationSerif-Bold")];
    let mono = [font!("LiberationMono-Regular")];
    let mut add = |names: &[&str], files: &[&'static [u8]]| {
        for f in files {
            let b = Blob::new(Arc::new(*f) as _);
            for n in names {
                c.collection.register_fonts(b.clone(), Some(FontInfoOverride { family_name: Some(n), ..Default::default() }));
            }
        }
    };
    add(&["Liberation Sans", "Arial", "Helvetica", "Helvetica Neue"], &sans);
    add(&["Liberation Serif", "Times New Roman", "Times", "Georgia"], &serif);
    add(&["Liberation Mono", "Courier New", "Courier", "Consolas", "Menlo", "Monaco"], &mono);
    add(&["Meh Symbols"], &[font!("DejaVuSans")]);
    let mut extra = vec!["Meh Symbols"];
    for (n, p) in [
        ("Meh Asia", "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf"), ("Meh Asia", "/usr/share/fonts/truetype/droid/DroidSansFallback.ttf"),
        ("Meh Asia", "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc"), ("Meh More", "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf"),
        ("Meh Emoji", "/usr/share/fonts/truetype/noto/NotoEmoji-Regular.ttf"), ("Meh Noto", "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf"),
        ("Meh Uni", "/usr/share/fonts/truetype/unifont/unifont.ttf"),
    ] {
        if !extra.contains(&n) {
            if let Some(d) = map_file(p) {
                add(&[n], &[d]);
                extra.push(n);
            }
        }
    }
    for (g, n) in [(G::SansSerif, "Liberation Sans"), (G::SystemUi, "Liberation Sans"), (G::UiSansSerif, "Liberation Sans"), (G::Serif, "Liberation Serif"),
        (G::Monospace, "Liberation Mono"), (G::UiMonospace, "Liberation Mono"), (G::Cursive, "Liberation Sans"), (G::Fantasy, "Liberation Sans"), (G::Emoji, "Meh Symbols")] {
        let l: Vec<_> = std::iter::once(n).chain(extra.iter().copied()).filter_map(|n| c.collection.family_id(n)).collect();
        c.collection.set_generic_families(g, l.into_iter());
    }
    c
}

const LOOKS: &str = "
select { appearance:none; display:inline-block; border:1px solid #8a8496; border-radius:3px; background:#f6f4f9; color:#201b29; padding:2px 20px 2px 6px; line-height:normal; white-space:nowrap; overflow:hidden; max-width:100%; box-sizing:border-box; min-height:1.4em; min-width:3em; vertical-align:middle }
select option, select optgroup { display:none }
select optgroup:has(option[meh-on]) { display:block }
select optgroup::before { display:none; content:none }
select option[meh-on] { display:block }
select[multiple] { padding:2px; max-height:9em; overflow:auto }
select[multiple] option { display:block; padding:1px 4px } select[multiple] option[selected] { background:#4a3b6b; color:#fff }
iframe { border:1px solid #cbc5d6; max-width:100% }
dialog:not([open]) { display:none } dialog[data-modal] { position:fixed; top:10%; left:0; right:0; margin:auto; z-index:99999 }
video, audio { background:#201b29; min-height:30px } template, datalist { display:none }
[meh-hide] { display:none !important }
canvas { background:transparent } shadow-root { display:contents }
";
const NO_NOSCRIPT: &str = "noscript { display:none !important }";

fn sheets(js: bool, looks: Option<&crate::ads::Looks>) -> Vec<UserAgentStylesheet> {
    static A: LazyLock<UserAgentStylesheet> = LazyLock::new(|| UserAgentStylesheet::parse(LOOKS));
    static B: LazyLock<UserAgentStylesheet> = LazyLock::new(|| UserAgentStylesheet::parse(NO_NOSCRIPT));
    let mut l = vec![UserAgentStylesheet::default_sheet(), A.clone()];
    if js {
        l.push(B.clone());
    }
    if let Some(k) = looks.filter(|k| !k.css.is_empty()) {
        l.push(UserAgentStylesheet::parse(&k.css));
    }
    l
}

// ------------------------------------------------------------------ modules

enum Mod {
    Loading,
    Ready(Code, Vec<String>),
    Taken(Vec<String>),
    Failed(String),
}

#[derive(Default)]
struct Mods {
    map: HashMap<String, Mod>,
    names: Vec<(String, String)>, // from <script type=importmap>
}

impl Mods {
    fn resolve(&self, base: &str, name: &str) -> Option<String> {
        let near = name.starts_with('/') || name.starts_with("./") || name.starts_with("../");
        let base = Url::parse(base).ok();
        let full = if near { base.as_ref().and_then(|b| b.join(name).ok()) } else { Url::parse(name).ok() };
        let key = full.as_ref().map_or(name.to_string(), |u| u.to_string());
        if let Some(m) = self.names.iter().find(|m| m.0 == key || m.0 == name) {
            return Some(m.1.clone());
        }
        let mut best: Option<(&str, &str)> = None;
        for (k, v) in &self.names {
            if k.ends_with('/') && (key.starts_with(k.as_str()) || name.starts_with(k.as_str())) && best.is_none_or(|b| b.0.len() < k.len()) {
                best = Some((k, v));
            }
        }
        if let Some((k, v)) = best {
            let rest = key.strip_prefix(k).or(name.strip_prefix(k))?;
            return Some(format!("{v}{rest}"));
        }
        full.map(|u| u.to_string())
    }
    /// None while something is still being fetched.
    fn ready(&self, url: &str) -> Option<Result<(), String>> {
        let (mut seen, mut todo, mut bad) = (HashSet::new(), vec![url.to_string()], None);
        while let Some(u) = todo.pop() {
            if !seen.insert(u.clone()) {
                continue;
            }
            match self.map.get(&u) {
                None | Some(Mod::Loading) => return None,
                Some(Mod::Ready(_, d) | Mod::Taken(d)) => todo.extend(d.iter().cloned()),
                Some(Mod::Failed(e)) => bad = Some(e.clone()),
            }
        }
        Some(bad.map_or(Ok(()), Err))
    }
}

struct Names(Rc<RefCell<Mods>>);
impl Resolver for Names {
    fn resolve<'js>(&mut self, _: &Ctx<'js>, base: &str, name: &str, _: Option<ImportAttributes<'js>>) -> rquickjs::Result<String> {
        self.0.borrow().resolve(base, name).ok_or_else(|| rquickjs::Error::new_resolving(base, name))
    }
}
struct Files(Rc<RefCell<Mods>>, Rc<Host>);
impl Loader for Files {
    fn load<'js>(&mut self, ctx: &Ctx<'js>, name: &str, _: Option<ImportAttributes<'js>>) -> rquickjs::Result<Module<'js, Declared>> {
        let old = self.0.borrow_mut().map.remove(name);
        let (code, deps) = match old {
            Some(Mod::Ready(c, d)) => (c, d),
            _ => {
                // nobody expected this one: fetch it now
                let u = Url::parse(name).map_err(|_| rquickjs::Error::new_loading(name))?;
                let a = Ask::get(Kind::Script, u, Some(self.1.url.borrow().clone()), Default::default());
                let r = net::fetch(&a).ok().filter(|r| r.status < 400).ok_or_else(|| rquickjs::Error::new_loading(name))?;
                (Code { name: name.into(), text: module_text(&r), made: None }, vec![])
            }
        };
        self.0.borrow_mut().map.insert(name.into(), Mod::Taken(deps));
        let m = cook::module(ctx, code)?;
        m.meta()?.set("url", name.split("#inline").next().unwrap())?;
        Ok(m)
    }
}

/// A module that nobody looked at before it was needed.
fn module_text(r: &Reply) -> String {
    let t = r.text();
    if r.kind().contains("json") {
        return format!("export default {t}");
    }
    scan(&t, "import.meta.url").1.unwrap_or(t)
}

// ------------------------------------------------------------------ the page

#[derive(PartialEq, Clone, Copy, Debug)]
enum Order {
    Sync,
    Defer,
    Async,
    Queue,
}

struct Script {
    node: u64,
    order: Order,
    module: Option<String>,
    text: Option<Option<Code>>, // None inside: it didn't arrive
    remote: bool,
}

type Rejects = Rc<RefCell<Vec<(Persistent<Value<'static>>, Persistent<Value<'static>>)>>>;

/// A world for scripts with window, document and so on, ready for a page to move in.
pub struct Js {
    host: Rc<Host>,
    mods: Rc<RefCell<Mods>>,
    rejects: Rejects,
    ctx: Context,
    rt: Runtime,
}

impl Js {
    pub fn new(wire: Wire) -> Option<Js> {
        let (host, mods, rejects) = (Host::new(wire), Rc::new(RefCell::new(Mods::default())), Rejects::default());
        let rt = Runtime::new().ok()?;
        rt.set_memory_limit(160 << 20);
        rt.set_max_stack_size(3 << 20);
        rt.set_gc_threshold(6 << 20);
        rt.set_loader(Names(mods.clone()), Files(mods.clone(), host.clone()));
        let h = host.clone();
        let last = Cell::new(Instant::now());
        rt.set_interrupt_handler(Some(Box::new(move || {
            if last.get().elapsed() < Duration::from_millis(80) {
                return false;
            }
            last.set(Instant::now());
            let ran = h.started_at.get().elapsed();
            let stop = PEEK.with(|p| p.try_borrow_mut().is_ok_and(|mut p| p.as_mut().is_some_and(|f| f(ran))));
            if stop || ran > Duration::from_secs(30) {
                h.stopped.set(true);
                return true;
            }
            false
        })));
        let l = rejects.clone();
        rt.set_host_promise_rejection_tracker(Some(Box::new(move |ctx, p, r, handled| {
            let mut l = l.borrow_mut();
            if handled {
                l.retain(|x| x.0.clone().restore(&ctx).is_ok_and(|q| q != p));
            } else if l.len() < 50 {
                l.push((Persistent::save(&ctx, p), Persistent::save(&ctx, r)));
            }
        })));
        let ctx = Context::full(&rt).ok()?;
        let js = Js { host, mods, rejects, ctx, rt };
        let ok = js.ctx.with(|ctx| {
            let r = (|| {
                let f: Function = cook::run_prelude(&ctx)?.into_function().ok_or(rquickjs::Error::Unknown)?;
                let api: Object = f.call((natives(&ctx, &js.host)?,))?;
                *js.host.api.borrow_mut() = Some(Persistent::save(&ctx, api));
                Ok(())
            })();
            match r.catch(&ctx) {
                Ok(()) => true,
                Err(e) => {
                    log(3, &format!("start: {e}"));
                    false
                }
            }
        });
        ok.then_some(js)
    }
}

impl Drop for Js {
    fn drop(&mut self) {
        self.rejects.borrow_mut().clear();
        self.host.api.borrow_mut().take();
    }
}

pub struct Page {
    pub id: u32,
    js: Option<Js>,
    pub host: Rc<Host>,
    pub net: Arc<PageNet>,
    mods: Rc<RefCell<Mods>>,
    scripts: Vec<Script>,
    imports: Vec<(i32, String)>,
    stage: u8, // 0 loading, 1 interactive, 2 complete
    pub painted: bool,
    pub born: Instant,
    pub next: f64, // when the next timer is due, in ms, -1 for never
    pub refresh: Option<(Instant, String)>,
    fixed: RefCell<Option<Option<Vec<[f64; 4]>>>>, // what stays in place, once it's known
    pub hints: RefCell<Vec<Hint>>,
    pub plain: bool,
    inline: u32,
    pub cost: RefCell<Cost>,
    pub zoom: f32,
    pub secret: bool, // must not be written to the disk
    pub kept: bool,   // its picture is saved for the next visit
    pub asked: String, // the address before the site sent us on
    pub first: Url,    // the address it came from, before scripts changed it
    left: bool,
    feeder: Option<Feeder>, // while the page is still being read
    early: HashMap<String, (u64, Option<Option<Code>>)>, // scripts fetched before their place in the page was read
}

/// Where the time went, for the log.
#[derive(Default, Debug)]
pub struct Cost {
    pub parse: f32,
    pub js_start: f32,
    pub scripts: f32,
    pub other_js: f32,
    pub layout: f32,
    pub layouts: u32,
    pub paint: f32,
    pub paints: u32,
}

/// Things in fields that the engine doesn't draw: the grey help text, the arrow of a list.
pub struct Hint {
    node: blitz_dom::NodeId,
    text: Option<String>,
    size: u8,
}

pub struct Load {
    pub reply: Reply,
    pub view: (i32, i32),
    pub js: bool,
    pub referrer: String,
    pub hlen: usize,
    pub session: Rc<RefCell<HashMap<String, String>>>,
    pub fonts: FontContext,
    pub wire: Wire,
    pub zoom: f32,
    pub spare: Option<Js>,
    pub secret: bool,
    pub asked: String,
}

fn attr(d: &BaseDocument, n: u64, k: &str) -> Option<String> {
    d.get_node(blitz_dom::NodeId::from_u64(n))?.attr(LocalName::from(k)).map(String::from)
}

impl Page {
    pub fn new(pid: u32, l: Load) -> Page {
        blitz_dom::net::PICTURE_BYTES.store(0, Relaxed);
        let url = l.reply.url.clone();
        let kind = l.reply.kind().to_ascii_lowercase();
        let html_like = kind.is_empty() || kind.contains("html") || kind.contains("xhtml") || (kind.contains("xml") && !kind.contains("svg"));
        let html = if kind.starts_with("image/") {
            format!("<title>{0}</title><body style='margin:0;background:#201b29;text-align:center'><img src=\"{0}\" style='max-width:100%'>", escape(url.as_str()))
        } else if html_like {
            svg_css_in(l.reply.text())
        } else {
            let t = l.reply.text();
            format!("<title>{}</title><body><pre style='white-space:pre-wrap;font-size:13px'>{}</pre>", escape(url.as_str()), escape(&t))
        };
        let js_on = l.js && html_like && url.scheme() != "meh";
        let born = Instant::now();
        let js = if js_on { l.spare.or_else(|| Js::new(l.wire.clone())) } else { None };
        let js_start = ms(born);
        let host = js.as_ref().map_or_else(|| Host::new(l.wire.clone()), |j| j.host.clone());
        let net = Arc::new(PageNet { wire: l.wire, page: pid, url: url.clone(), cancel: host.cancel.clone(), waiting: Default::default(), css: Default::default() });
        let mut v = Viewport::new(l.view.0 as u32, l.view.1 as u32, 1.0, ColorScheme::Light);
        v.set_zoom(l.zoom);
        let t = Instant::now();
        let looks = crate::ads::looks(&url);
        let mut doc = BaseDocument::new(DocumentConfig {
            viewport: Some(v),
            base_url: Some(url.to_string()),
            ua_stylesheets: sheets(js_on, looks.as_ref()),
            net_provider: Some(Arc::new(Net(net.clone()))),
            navigation_provider: Some(Arc::new(Nav(net.clone()))),
            shell_provider: Some(Arc::new(Shell(net.clone()))),
            html_parser_provider: Some(Arc::new(HtmlProvider)),
            font_ctx: Some(l.fonts),
            ..Default::default()
        });
        doc.meh_watch = looks.as_ref().is_some_and(|l| l.general);
        let mut feeder = Feeder::new(&mut doc, html);
        feeder.feed(&mut doc, feeder.first, Duration::from_secs(9));
        let parse = ms(t);
        *host.doc.borrow_mut() = doc;
        *host.looks.borrow_mut() = looks;
        host.page.set(pid);
        host.t0.set(Instant::now());
        *host.url.borrow_mut() = url.clone();
        *host.referrer.borrow_mut() = l.referrer;
        host.view.set(l.view);
        host.hlen.set(l.hlen);
        *host.session.borrow_mut() = l.session;
        let mods = js.as_ref().map_or_else(Default::default, |j| j.mods.clone());
        let mut p = Page { id: pid, js, host, net, mods, scripts: vec![], imports: vec![], stage: 0, painted: false,
            born, next: -1.0, refresh: None, fixed: Default::default(), hints: Default::default(), plain: !html_like, inline: 0, cost: RefCell::new(Cost { parse, js_start, ..Default::default() }),
            zoom: l.zoom, secret: l.secret, kept: false, asked: l.asked, first: url.clone(), left: false, feeder: Some(feeder), early: Default::default() };
        if p.feeder.as_ref().unwrap().done() {
            p.whole();
        } else if p.js.is_some() {
            p.fetch_ahead();
        }
        p
    }

    /// The page has been read to its end.
    fn whole(&mut self) {
        self.feeder = None;
        let url = self.host.url.borrow().clone();
        if self.js.is_some() {
            self.with(|ctx, h| { call_api(ctx, h, "begin", ()); });
            self.collect(&url);
        }
        self.find_refresh(&url);
        self.host.lists.set(true);
        self.host.touch();
    }

    pub fn reading(&self) -> bool {
        self.feeder.is_some()
    }

    /// Has enough been read to show the top of the page?
    pub fn has_top(&self) -> bool {
        self.feeder.as_ref().is_none_or(|f| f.at_first())
    }

    /// Read another piece.
    pub fn read_on(&mut self, time: Duration) {
        let Some(f) = &mut self.feeder else { return };
        let t = Instant::now();
        f.feed(&mut self.host.doc.borrow_mut(), usize::MAX, time);
        self.cost.borrow_mut().parse += ms(t);
        if f.done() {
            log(0, &format!("read to the end after {:.0} ms", ms(self.born)));
            self.whole();
        }
    }

    /// While the page is being read, fetch the scripts that come later.
    fn fetch_ahead(&mut self) {
        let base = self.host.base();
        for (src, module) in self.feeder.as_ref().unwrap().scripts() {
            let Ok(u) = base.join(src.trim()) else { continue };
            if module {
                self.want(u.as_str());
            } else if !self.early.contains_key(u.as_str()) {
                let k = u64::MAX - 1 - self.early.len() as u64;
                self.early.insert(u.to_string(), (k, None));
                self.fetch_script(k, u);
            }
        }
    }

    fn fetch_script(&self, node: u64, u: Url) {
        let (w, page, cancel) = (self.host.wire.clone(), self.id, self.host.cancel.clone());
        let a = Ask::get(Kind::Script, u, Some(self.host.url.borrow().clone()), cancel.clone());
        net::send(a, Box::new(move |r| match r {
            Ok(r) if r.status < 400 && !r.kind().contains("html") => {
                let name = r.url.to_string();
                let base = serde_json::to_string(&name).unwrap();
                cook::prepare(false, name, base, Box::new(move || r.text()), cancel, Box::new(move |s| if let Step::Done(c, _) = s { w.send(Msg::Script(page, node, Some(c))) }));
            }
            _ => w.send(Msg::Script(page, node, None)),
        }));
    }

    pub fn has_js(&self) -> bool {
        self.js.is_some()
    }

    fn find_refresh(&mut self, url: &Url) {
        let d = self.host.doc.borrow();
        let mut found = None;
        host::walk(&d, d.root_node().id, &mut |i, n| {
            let is = |k: &str| n.attr(LocalName::from(k));
            if found.is_none() && n.element_data().is_some_and(|e| e.name.local.as_ref() as &str == "meta") && is("http-equiv").is_some_and(|v| v.trim().eq_ignore_ascii_case("refresh")) && is("content").is_some() {
                found = Some(i);
            }
        });
        if let Some(m) = found {
            if self.js.is_some() && d.closest(m, "noscript").ok().flatten().is_some() {
                return;
            }
            let c = d.get_node(m).and_then(|n| n.attr(LocalName::from("content"))).unwrap_or("").to_string();
            let secs: f32 = c.split([';', ',']).next().unwrap_or("").trim().parse().unwrap_or(999.0);
            let to = c.to_ascii_lowercase().find("url=").map(|i| c[i + 4..].trim_matches(['"', '\'', ' ']).to_string());
            if let (true, Some(u)) = (secs <= 30.0, to.and_then(|t| url.join(&t).ok())) {
                self.refresh = Some((Instant::now() + Duration::from_secs_f32(secs.max(0.1)), u.to_string()));
            }
        }
    }

    /// Note all the scripts of a fresh page and start fetching them.
    fn collect(&mut self, url: &Url) {
        let mut found = vec![];
        {
            let d = self.host.doc.borrow();
            host::walk(&d, d.root_node().id, &mut |i, n| {
                if n.element_data().is_some_and(|e| e.name.local.as_ref() as &str == "script") {
                    found.push((i.as_u64(), n.text_content()));
                }
            });
        }
        for (n, text) in found {
            self.host.started.borrow_mut().insert(n);
            let a = |k| attr(&self.host.doc.borrow(), n, k);
            let t = a("type").unwrap_or_default().trim().to_ascii_lowercase();
            let t = t.split(';').next().unwrap();
            if t == "importmap" {
                if let Ok(j) = serde_json::from_str::<serde_json::Value>(&text) {
                    for (k, v) in j["imports"].as_object().into_iter().flatten() {
                        let near = k.starts_with('/') || k.starts_with("./");
                        let k = if near { url.join(k).map_or(k.clone(), |u| u.to_string()) } else { k.clone() };
                        if let Some(v) = v.as_str().and_then(|v| url.join(v).ok()) {
                            self.mods.borrow_mut().names.push((k, v.to_string()));
                        }
                    }
                }
                continue;
            }
            let module = t == "module";
            let classic = matches!(t, "" | "text/javascript" | "application/javascript" | "application/x-javascript" | "text/ecmascript" | "application/ecmascript");
            if !module && !classic || classic && a("nomodule").is_some() {
                continue;
            }
            let (src, is_async) = (a("src"), a("async").is_some());
            let order = if is_async && (src.is_some() || module) { Order::Async } else if module || a("defer").is_some() && src.is_some() { Order::Defer } else { Order::Sync };
            self.add_script(n, src, module, order, text);
        }
    }

    fn add_script(&mut self, node: u64, src: Option<String>, module: bool, order: Order, text: String) {
        let base = self.host.base();
        let here = self.host.url.borrow().to_string();
        let mut s = Script { node, order, module: None, text: None, remote: src.is_some() };
        if let Some(src) = src {
            match base.join(src.trim()) {
                Ok(u) if module => {
                    s.module = Some(u.to_string());
                    self.want(u.as_str());
                }
                Ok(u) => match self.early.remove(u.as_str()) {
                    Some((_, Some(c))) => s.text = Some(c),
                    // still on its way: it will be for this element
                    Some((k, None)) => { self.early.insert(format!("{k}"), (node, None)); }
                    None => self.fetch_script(node, u),
                },
                Err(_) => s.text = Some(None),
            }
        } else if module {
            self.inline += 1;
            let name = format!("{}#inline{}", base.as_str().split('#').next().unwrap(), self.inline);
            self.add_module(&name, text, base.as_str());
            s.module = Some(name);
        } else {
            let base = serde_json::to_string(base.as_str()).unwrap();
            if text.len() < cook::WORTH {
                let (_, new) = scan(&text, &base);
                s.text = Some(Some(Code { name: here, text: new.unwrap_or(text), made: None }));
            } else {
                let (w, page) = (self.host.wire.clone(), self.id);
                cook::prepare(false, here, base, Box::new(move || text), self.host.cancel.clone(), Box::new(move |s| if let Step::Done(c, _) = s { w.send(Msg::Script(page, node, Some(c))) }));
            }
        }
        self.scripts.push(s);
    }

    fn want(&self, url: &str) {
        if self.mods.borrow().map.contains_key(url) {
            return;
        }
        let Ok(u) = Url::parse(url) else {
            self.mods.borrow_mut().map.insert(url.into(), Mod::Failed("bad address".into()));
            return;
        };
        self.mods.borrow_mut().map.insert(url.into(), Mod::Loading);
        let (w, page, name, cancel) = (self.host.wire.clone(), self.id, url.to_string(), self.host.cancel.clone());
        let a = Ask::get(Kind::Script, u, Some(self.host.url.borrow().clone()), cancel.clone());
        net::send(a, Box::new(move |r| match r {
            Ok(r) if r.status < 400 => {
                let base = r.url.to_string();
                let text = move || if r.kind().contains("json") { format!("export default {}", r.text()) } else { r.text() };
                let n = name.clone();
                cook::prepare(true, name, "import.meta.url".into(), Box::new(text), cancel, Box::new(move |s| w.send(match s {
                    Step::Needs(l) => Msg::Needs(page, base.clone(), l),
                    Step::Done(c, l) => Msg::Module(page, n.clone(), base.clone(), Ok((c, l))),
                })));
            }
            Ok(r) => w.send(Msg::Module(page, name, String::new(), Err(format!("answer {}", r.status)))),
            Err(e) => w.send(Msg::Module(page, name, String::new(), Err(e))),
        }));
    }

    fn add_module(&self, name: &str, text: String, base: &str) {
        let (needs, new) = scan(&text, "import.meta.url");
        let deps: Vec<String> = needs.iter().filter_map(|n| self.mods.borrow().resolve(base, n)).collect();
        for d in &deps {
            self.want(d);
        }
        self.mods.borrow_mut().map.insert(name.into(), Mod::Ready(Code { name: name.into(), text: new.unwrap_or(text), made: None }, deps));
    }

    // ---- answers from the network

    pub fn got_script(&mut self, node: u64, c: Option<Code>) {
        // was it sent for before its place in the page was known?
        if let Some(e) = self.early.values_mut().find(|e| e.0 == node && e.1.is_none()) {
            e.1 = Some(c);
            return;
        }
        let node = self.early.remove(&format!("{node}")).map_or(node, |e| e.0);
        if let Some(s) = self.scripts.iter_mut().find(|s| s.node == node && s.text.is_none()) {
            s.text = Some(c);
        }
    }

    /// A module isn't compiled yet, but what it imports can be fetched already.
    pub fn got_needs(&mut self, base: String, l: Vec<String>) {
        for n in l {
            let u = self.mods.borrow().resolve(&base, &n);
            if let Some(u) = u {
                self.want(&u);
            }
        }
    }

    pub fn got_module(&mut self, name: String, base: String, r: Result<(Code, Vec<String>), String>) {
        let m = match r {
            Ok((c, needs)) => {
                let deps: Vec<String> = needs.iter().filter_map(|n| self.mods.borrow().resolve(&base, n)).collect();
                for d in &deps {
                    self.want(d);
                }
                Mod::Ready(c, deps)
            }
            Err(e) => Mod::Failed(e),
        };
        self.mods.borrow_mut().map.insert(name, m);
    }

    pub fn got_answer(&mut self, k: i32, r: Result<Reply, String>) {
        self.host.asks.borrow_mut().remove(&k);
        self.with(|ctx, h| {
            let Ok(null) = Ok::<_, ()>(Value::new_null(ctx.clone())) else { return };
            match r {
                Ok(r) => {
                    let body = rquickjs::TypedArray::<u8>::new(ctx.clone(), r.body);
                    if let Ok(b) = body {
                        call_api(ctx, h, "answer", (k, r.status, r.url.to_string(), heads(&r.headers), b, null));
                    }
                }
                Err(e) => { call_api(ctx, h, "answer", (k, 0, "", Vec::<String>::new(), null, e)); }
            }
        });
    }

    pub fn got_picture(&mut self, node: u64, size: Option<(u32, u32)>) {
        if let Some(s) = size {
            self.host.images.borrow_mut().insert(node, s);
        }
        self.fire(node, if size.is_some() { "load" } else { "error" });
    }

    // ---- running scripts

    /// Run something in the page's JavaScript, then whatever that set in motion.
    pub fn with<R: Default>(&self, f: impl FnOnce(&Ctx, &Rc<Host>) -> R) -> R {
        let Some(js) = self.js.as_ref().filter(|_| self.feeder.is_none()) else { return R::default() };
        let t = Instant::now();
        self.host.started_at.set(t);
        let r = js.ctx.with(|ctx| {
            let r = f(&ctx, &self.host);
            jobs(&ctx);
            let l: Vec<_> = js.rejects.borrow_mut().drain(..).collect();
            for (p, why) in l {
                if let (Ok(p), Ok(why)) = (p.restore(&ctx), why.restore(&ctx)) {
                    call_api(&ctx, &self.host, "reject", (p, why));
                }
            }
            jobs(&ctx);
            r
        });
        self.cost.borrow_mut().other_js += ms(t);
        if self.host.stopped.take() {
            self.host.acts.borrow_mut().push(Act::Say("Stopped a script that took too long".into()));
        }
        r
    }

    fn fire(&self, node: u64, name: &str) {
        self.with(|ctx, h| {
            if let Ok(o) = Object::new(ctx.clone()) {
                call_api(ctx, h, "event", (name, node as f64, "Event", o));
            }
        });
    }

    fn run_script(&mut self, s: Script) {
        let node = s.node;
        let t = Instant::now();
        let was = self.cost.borrow().other_js;
        let mut ok = true;
        if let Some(name) = s.module {
            match self.mods.borrow().ready(&name) {
                Some(Err(e)) => {
                    log(2, &format!("module {name}: {e}"));
                    ok = false;
                }
                _ => {}
            }
            self.with(|ctx, h| match Module::import(ctx, name.as_str()).catch(ctx) {
                Ok(_) => {}
                Err(e) => log(3, &format!("module {name}: {e} {}", h.page.get())),
            });
        } else if let Some(Some(code)) = s.text {
            let name = code.name.clone();
            self.with(|ctx, h| {
                call_api(ctx, h, "script", (node as f64,));
                if let Err(rquickjs::Error::Exception) = cook::run(ctx, code) {
                    let e = ctx.catch();
                    log(2, &format!("in {}", &name[..name.len().min(120)]));
                    call_api(ctx, h, "report", (e,));
                }
                jobs(ctx);
                call_api(ctx, h, "script", (-1.0,));
            });
        } else {
            ok = false;
        }
        if s.remote {
            self.fire(node, if ok { "load" } else { "error" });
        }
        let mut c = self.cost.borrow_mut();
        c.scripts += ms(t);
        c.other_js = was;
    }

    fn is_ready(&self, s: &Script) -> bool {
        match &s.module {
            Some(m) => self.mods.borrow().ready(m).is_some(),
            None => s.text.is_some(),
        }
    }

    /// Run at most one waiting script. True when something was done.
    pub fn pump(&mut self) -> bool {
        if self.js.is_none() || self.feeder.is_some() {
            return false;
        }
        let l = std::mem::take(&mut *self.host.scripts.borrow_mut());
        for n in l {
            let a = |k| attr(&self.host.doc.borrow(), n, k);
            let (src, module) = (a("src"), a("type").is_some_and(|t| t.trim().eq_ignore_ascii_case("module")));
            let text = self.host.doc.borrow().get_node(id(n as f64)).map_or(String::new(), |n| n.text_content());
            let order = if self.host.ordered.borrow().contains(&n) { Order::Queue } else { Order::Async };
            self.add_script(n, src, module, order, text);
        }
        let l = std::mem::take(&mut *self.host.imports.borrow_mut());
        for (k, base, name) in l {
            let u = self.mods.borrow().resolve(&base, &name);
            match u {
                Some(u) => {
                    self.want(&u);
                    self.imports.push((k, u));
                }
                None => { self.with(|ctx, h| { call_api(ctx, h, "answer", (k, 0, "", Vec::<String>::new(), Value::new_null(ctx.clone()), "unknown name")); }); }
            }
        }
        // the page first, then the scripts
        if !self.painted && self.born.elapsed() < Duration::from_secs(5) {
            return false;
        }
        let i = self.imports.iter().position(|i| self.mods.borrow().ready(&i.1).is_some());
        if let Some(i) = i {
            let (k, u) = self.imports.remove(i);
            let bad = self.mods.borrow().ready(&u).and_then(|r| r.err());
            self.with(|ctx, h| { call_api(ctx, h, "answer", (k, 0, u, Vec::<String>::new(), Value::new_null(ctx.clone()), bad)); });
            return true;
        }
        for o in [Order::Sync, Order::Queue, Order::Async, Order::Defer] {
            if o == Order::Defer && self.scripts.iter().any(|s| s.order == Order::Sync) {
                break;
            }
            let i = if o == Order::Async { self.scripts.iter().position(|s| s.order == o && self.is_ready(s)) }
                else { self.scripts.iter().position(|s| s.order == o).filter(|&i| self.is_ready(&self.scripts[i])) };
            if let Some(i) = i {
                let s = self.scripts.remove(i);
                self.run_script(s);
                return true;
            }
        }
        let left = |o: Order| self.scripts.iter().any(|s| s.order == o);
        if self.stage == 0 && !left(Order::Sync) && !left(Order::Defer) {
            self.stage = 1;
            self.with(|ctx, h| { call_api(ctx, h, "state", ("interactive",)); });
            return true;
        }
        if self.stage == 1 && (self.scripts.is_empty() || self.born.elapsed() > Duration::from_secs(12)) {
            self.stage = 2;
            log(0, &format!("complete after {:.0} ms, {:?}", ms(self.born), self.cost.borrow()));
            self.with(|ctx, h| { call_api(ctx, h, "state", ("complete",)); });
            return true;
        }
        false
    }

    /// Timers, animation frames and waiting events. Sets when to come back.
    pub fn tick(&mut self, frame: bool) {
        if self.host.doc.borrow().has_pending_events() {
            self.drive(|e| e.flush_pending_events(), |e| e.flush_pending_events());
        }
        if self.js.is_none() || self.feeder.is_some() {
            return;
        }
        let now = self.host.t0.get().elapsed().as_secs_f64() * 1000.0;
        if self.next >= 0.0 && self.next <= now || frame {
            self.check_timers(frame);
        }
        if self.host.look.get() && !self.host.dirty.get() {
            self.host.look.set(false);
            self.with(|ctx, h| { call_api(ctx, h, "look", ()); });
            self.check_timers(false);
        }
    }

    pub fn check_timers(&mut self, frame: bool) {
        let now = self.host.t0.get().elapsed().as_secs_f64() * 1000.0;
        let wait = self.with(|ctx, h| call_api(ctx, h, "tick", (frame,)).and_then(|v| v.as_number()).unwrap_or(-1.0));
        self.next = if wait < 0.0 { -1.0 } else { now + wait };
    }

    fn drive(&self, a: impl FnOnce(&mut EventDriver<Pass>), b: impl FnOnce(&mut EventDriver<NoopEventHandler>)) {
        let mut d = JsDoc(self.host.doc.clone());
        if self.js.is_some() && self.feeder.is_none() {
            self.with(|ctx, h| a(&mut EventDriver::new(&mut d, Pass { ctx: ctx.clone(), host: h.clone() })));
        } else {
            b(&mut EventDriver::new(&mut d, NoopEventHandler));
        }
    }

    /// Something the user did.
    pub fn input(&mut self, e: UiEventData) {
        let moved = matches!(e, UiEventData::PointerMove(_) | UiEventData::PointerLeave(_));
        let wheel = matches!(e, UiEventData::Wheel(_));
        let was = self.host.doc.borrow().get_hover_node_id();
        self.host.gesture.set(!moved);
        let ev = UiEvent::new(e, self.host.now());
        let ev2 = ev.clone();
        self.drive(move |d| d.handle_ui_event(ev), move |d| d.handle_ui_event(ev2));
        self.host.gesture.set(false);
        if !moved && !wheel {
            self.host.touch();
        } else if self.host.doc.borrow().get_hover_node_id() != was {
            self.host.restyle();
        }
        if self.js.is_some() && (!moved || self.host.dirty.get()) {
            self.check_timers(false);
        }
    }

    pub fn event_to(&self, node: u64, name: &str) {
        self.with(|ctx, h| {
            if let Ok(o) = Object::new(ctx.clone()) {
                let _ = o.set("bubbles", true);
                call_api(ctx, h, "event", (name, node as f64, "Event", o));
            }
        });
        self.host.touch();
    }

    pub fn js_call(&mut self, f: impl FnOnce(&Ctx, &Rc<Host>)) {
        self.with(|c, h| f(c, h));
        self.check_timers(false);
    }

    /// Fetch the pictures that are on or near the screen.
    pub fn want_pictures(&self) {
        let mut w = self.net.waiting.lock().unwrap();
        if w.is_empty() || !self.painted {
            return;
        }
        let d = self.host.doc.borrow();
        let h = self.host.view.get().1 as f64;
        let mut i = 0;
        while i < w.len() {
            let n = blitz_dom::NodeId::from_u64(w[i].node);
            let near = match d.get_node(n) {
                None => true,
                Some(_) => d.get_client_bounding_rect(n).is_some_and(|r| r.y < h * 1.7 && r.y + r.height > -h * 0.7),
            };
            if near {
                let x = w.swap_remove(i);
                self.net.picture(x);
            } else {
                i += 1;
            }
        }
    }

    /// Style sheets that take too long are left out.
    pub fn give_up_on_css(&self) {
        for s in self.net.css.lock().unwrap().drain(..) {
            if let Some((u, h)) = s.lock().unwrap().take() {
                h.bytes(u, Bytes::new());
            }
        }
    }

    pub fn waits_for_css(&self) -> bool {
        self.host.doc.borrow().has_pending_critical_resources()
    }

    pub fn layout(&self) {
        let again = self.host.dirty.get();
        self.host.doc.borrow_mut().set_frame_time(self.host.now());
        let t = Instant::now();
        self.host.flush();
        if again {
            let mut c = self.cost.borrow_mut();
            c.layout += ms(t);
            c.layouts += 1;
        }
        if again {
            *self.fixed.borrow_mut() = None;
            self.host.look.set(true);
            let d = self.host.doc.borrow();
            let mut l = vec![];
            for n in d.query_selector_all("input[placeholder],textarea[placeholder],select:not([multiple])").into_iter().flatten().take(200) {
                let px = d.resolved_style_value(n, "font-size").trim_end_matches("px").parse::<f32>().unwrap_or(14.0);
                let text = d.get_node(n).and_then(|x| x.attr(LocalName::from("placeholder"))).map(String::from);
                l.push(Hint { node: n, text, size: px.clamp(8.0, 60.0) as u8 });
            }
            *self.hints.borrow_mut() = l;
        }
    }

    pub fn draw_hints(&self, g: &mut Gfx, at: (i32, i32), clip: Rect, zoom: f32) {
        let l = self.hints.borrow();
        if l.is_empty() {
            return;
        }
        let d = self.host.doc.borrow();
        for h in l.iter() {
            if h.text.is_some() && d.meh_value(h.node).is_none_or(|v| !v.is_empty()) {
                continue;
            }
            let Some(r) = d.get_client_bounding_rect(h.node) else { continue };
            let z = zoom as f64;
            let (x, y, w, t) = ((r.x * z) as i32 + at.0, (r.y * z) as i32 + at.1, (r.width * z) as i32, (r.height * z) as i32);
            if w < 8 || t < 8 || y > clip.y + clip.h || y + t < clip.y {
                continue;
            }
            // not when something else lies on top
            let mid = d.element_from_point((r.x + r.width / 2.0) as f32, (r.y + r.height / 2.0) as f32);
            if mid.is_none_or(|m| m != h.node && d.get_node(m).and_then(|m| m.parent) != Some(h.node)) {
                continue;
            }
            let lay = *d.get_node(h.node).unwrap().final_layout();
            let left = ((lay.padding.left + lay.border.left) * zoom) as i32;
            let f = Face(false, (h.size as f32 * zoom).clamp(8.0, 80.0) as u8);
            g.clip = clip.cut(&rect(x, y, w, t));
            match &h.text {
                Some(s) => {
                    let area = d.meh_is_area(h.node);
                    let ty = if area { y + ((lay.padding.top + lay.border.top) * zoom) as i32 } else { y + (t - f.1 as i32 * 5 / 4) / 2 };
                    g.text(f, x + left + 1, ty, s, 0xff8a8494);
                }
                None => {
                    let f = Face(false, 12);
                    g.text(f, x + w - 16, y + (t - 15) / 2, "▾", 0xff5d5470);
                }
            }
        }
    }

    /// The parts of the window that have to be painted again after its contents were moved by
    /// 'step' pixels, or None when it's better to paint everything.
    pub fn after_scroll(&self, step: i32, tip: Option<IRect>) -> Option<Vec<IRect>> {
        let (w, h) = self.host.view.get();
        if self.fixed.borrow().is_none() {
            let f = self.host.doc.borrow().meh_fixed_areas();
            *self.fixed.borrow_mut() = Some(f);
        }
        let mut l = vec![if step > 0 { IRect::new(0, h - step, w, h) } else { IRect::new(0, 0, w, -step) }];
        let z = self.zoom as f64;
        // with room for a shadow around them
        let fixed = self.fixed.borrow();
        let still = fixed.as_ref()?.as_ref()?.iter().map(|f| IRect::new((f[0] * z) as i32 - 20, (f[1] * z) as i32 - 20, (f[2] * z) as i32 + 21, (f[3] * z) as i32 + 21));
        for r in still.chain(tip) {
            // where it is, and where its moved picture is now
            let r = IRect::new(r.x0, r.y0.min(r.y0 - step), r.x1, r.y1.max(r.y1 - step)).cut(&IRect::new(0, 0, w, h));
            if !r.empty() {
                l.push(r);
            }
        }
        few(l, w, h)
    }

    /// The parts that look different since the last time, unless that's most of the window.
    pub fn changed_parts(&self) -> Option<Vec<IRect>> {
        let (w, h) = self.host.view.get();
        let z = self.zoom as f64;
        let f = |v: f64| (v * z).clamp(-1e5, 1e5);
        let l = std::mem::take(&mut *self.host.areas.borrow_mut());
        few(l.iter().map(|a| IRect::new(f(a[0]).floor() as i32, f(a[1]).floor() as i32, f(a[2]).ceil() as i32, f(a[3]).ceil() as i32).cut(&IRect::new(0, 0, w, h))).filter(|r| !r.empty()).collect(), w, h)
    }

    pub fn paint(&mut self, px: *mut u32, stride: usize, r: IRect, cache: &mut paint::Cache) {
        let t = Instant::now();
        let px = unsafe { px.add(r.y0 as usize * stride + r.x0 as usize) };
        let (w, h) = (r.x1 - r.x0, r.y1 - r.y0);
        for y in 0..h as usize {
            unsafe { std::slice::from_raw_parts_mut(px.add(y * stride), w as usize) }.fill(0xffffffff);
        }
        let d = self.host.doc.borrow();
        if d.has_pending_critical_resources() || d.try_root_element().is_none() {
            return;
        }
        let mut p = unsafe { paint::Painter::new(px, stride, w, h, IRect::new(0, 0, w, h), cache) };
        blitz_paint::paint_part(&mut p, &d, r.x0, r.y0, w as u32, h as u32);
        drop(d);
        if !self.painted {
            log(0, &format!("first paint after {:.0} ms", ms(self.born)));
        }
        self.painted = true;
        let mut c = self.cost.borrow_mut();
        c.paint += ms(t);
        c.paints += 1;
    }

    /// The user goes elsewhere. With 'back' the page may be shown again later, just as it is.
    pub fn leave(&mut self, back: bool) {
        if !self.left {
            self.left = true;
            self.with(|ctx, h| { call_api(ctx, h, "leave", (back,)); });
        }
        if !back {
            self.host.cancel.store(true, Relaxed);
            for c in self.host.asks.borrow().values() {
                c.store(true, Relaxed);
            }
        }
    }

    /// Shown again after it was left.
    pub fn wake(&mut self, w: i32, h: i32, zoom: f32) {
        self.left = false;
        if self.host.view.get() != (w, h) || self.zoom != zoom {
            self.resize(w, h, zoom);
        }
        self.with(|ctx, h| { call_api(ctx, h, "wake", ()); });
        self.check_timers(false);
        self.host.changed.set(true);
    }

    /// How much there is on the page.
    pub fn count(&self) -> usize {
        self.host.doc.borrow().tree().len()
    }

    /// The links on the screen, in screen pixels.
    pub fn links_in_view(&self) -> Vec<([i32; 4], String)> {
        let (d, base) = (self.host.doc.borrow(), self.host.base());
        let (w, h) = self.host.view.get();
        let z = self.zoom as f64;
        let mut out = vec![];
        for n in d.query_selector_all("a[href]").into_iter().flatten().take(1500) {
            let Some(r) = d.get_client_bounding_rect(n) else { continue };
            let r = [(r.x * z) as i32, (r.y * z) as i32, (r.width * z).ceil() as i32, (r.height * z).ceil() as i32];
            if r[2] < 3 || r[3] < 3 || r[0] >= w || r[1] >= h || r[0] + r[2] <= 0 || r[1] + r[3] <= 0 {
                continue;
            }
            let u = d.get_node(n).and_then(|n| n.attr(LocalName::from("href"))).and_then(|u| base.join(u).ok());
            if let Some(u) = u.filter(|u| matches!(u.scheme(), "http" | "https") && u.as_str().len() < 600) {
                out.push((r, u.to_string()));
            }
            if out.len() >= 250 {
                break;
            }
        }
        out
    }

    /// Is there a field for a password on the screen?
    pub fn has_password(&self) -> bool {
        let d = self.host.doc.borrow();
        let (w, h) = self.host.view.get();
        let z = self.zoom as f64;
        d.query_selector_all("input[type=password]").into_iter().flatten().any(|n| {
            d.get_client_bounding_rect(n).is_some_and(|r| {
                r.width * z > 2.0 && r.height * z > 2.0 && r.x * z < w as f64 && r.y * z < h as f64 && r.x + r.width > 0.0 && r.y + r.height > 0.0
            })
        })
    }

    /// Do everything a first paint would lead to, without painting.
    pub fn pretend_painted(&mut self) {
        self.layout();
        self.painted = true;
        log(0, &format!("laid out behind the saved picture after {:.0} ms", ms(self.born)));
    }

    pub fn pictures_wait(&self) -> bool {
        !self.net.waiting.lock().unwrap().is_empty()
    }

    pub fn resize(&mut self, w: i32, h: i32, zoom: f32) {
        self.host.view.set((w, h));
        self.zoom = zoom;
        {
            let mut d = self.host.doc.borrow_mut();
            let mut v = Viewport::new(w as u32, h as u32, 1.0, ColorScheme::Light);
            v.set_zoom(zoom);
            d.set_viewport(v);
        }
        self.host.touch();
        if self.js.is_some() {
            self.js_call(|c, h| { call_api(c, h, "resize", ()); });
        }
    }

    pub fn title(&self) -> String {
        let d = self.host.doc.borrow();
        let t = d.find_title_node().map_or(String::new(), |n| n.text_content());
        t.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    pub fn busy(&self) -> bool {
        self.js.is_some() && self.stage < 2 || self.feeder.is_some()
    }

    pub fn stage(&self) -> u8 {
        self.stage
    }

    pub fn memory(&self) -> usize {
        self.js.as_ref().map_or(0, |j| j.rt.memory_usage().malloc_size as usize)
    }

    pub fn root(&self) -> f64 {
        num(Some(self.host.doc.borrow().root_node().id))
    }
}

/// Makes one part of parts that touch. None when there's not much left to save.
fn few(mut l: Vec<IRect>, w: i32, h: i32) -> Option<Vec<IRect>> {
    let mut k = 0;
    while k < l.len() {
        if let Some(m) = (k + 1..l.len()).find(|&m| !l[k].cut(&l[m]).empty()) {
            let o = l.remove(m);
            l[k] = IRect::new(l[k].x0.min(o.x0), l[k].y0.min(o.y0), l[k].x1.max(o.x1), l[k].y1.max(o.y1));
            k = 0;
        } else {
            k += 1;
        }
    }
    let area: i32 = l.iter().map(|r| (r.x1 - r.x0) * (r.y1 - r.y0)).sum();
    (area * 10 < w * h * 7 && l.len() < 12).then_some(l)
}

impl Drop for Page {
    fn drop(&mut self) {
        log(0, &format!("page left after {:.0} ms, {:?}", ms(self.born), self.cost.borrow()));
        self.leave(false);
        self.net.waiting.lock().unwrap().clear();
        self.net.css.lock().unwrap().clear();
        self.js = None;
    }
}
