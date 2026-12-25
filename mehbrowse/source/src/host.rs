//! What JavaScript can ask of the browser: the native functions behind js/*.js.
use crate::net::{self, Ask, Kind};
use crate::page::{Msg, Wire};
use blitz_dom::meh::CHOSEN;
use blitz_dom::node::NodeData;
use blitz_dom::{BaseDocument, DocGuard, DocGuardMut, Document, EventDriver, EventHandler, NodeId, ScrollBehavior, ScrollLogicalPosition};
use blitz_traits::events::*;
use blitz_traits::time::Timestamp;
use markup5ever::{ns, LocalName, QualName};
use rquickjs::context::EvalOptions;
use rquickjs::function::{Func, Opt};
use rquickjs::{CatchResultExt, Ctx, FromJs, Function, IntoJs, Object, Persistent, TypedArray, Value};
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::Arc;
use std::time::Instant;
use url::Url;

/// What a page wants from the window around it.
pub enum Act {
    Nav(String, bool),
    Reload,
    Go(i32),
    Push(String, Option<String>, bool),
    Open(String),
    Copy(String),
    Say(String),
    Close,
}

thread_local! {
    /// Lets the window look at its events while a script is busy. True means: stop the script.
    pub static PEEK: RefCell<Option<Box<dyn FnMut() -> bool>>> = const { RefCell::new(None) };
    /// Shows a question and waits: text, kind (0 alert, 1 confirm, 2 prompt), first answer.
    pub static ASK: RefCell<Option<Box<dyn FnMut(&str, i32, &str) -> Option<String>>>> = const { RefCell::new(None) };
}

pub type Doc = Rc<RefCell<BaseDocument>>;

/// The document as the engine's event code wants to see it.
pub struct JsDoc(pub Doc);
impl Document for JsDoc {
    fn inner(&self) -> DocGuard<'_> {
        DocGuard::RefCell(self.0.borrow())
    }
    fn inner_mut(&mut self) -> DocGuardMut<'_> {
        DocGuardMut::RefCell(self.0.borrow_mut())
    }
}

pub struct Host {
    pub doc: Doc,
    pub page: u32,
    pub t0: Instant,
    pub url: RefCell<Url>,
    pub referrer: String,
    pub acts: RefCell<Vec<Act>>,
    pub types: RefCell<HashSet<String>>,
    pub kept: RefCell<HashSet<u64>>,
    pub dirty: Cell<bool>,    // layout is out of date
    pub changed: Cell<bool>,  // something may look different
    pub raf: Cell<bool>,      // scripts wait for the next frame
    pub look: Cell<bool>,     // observers want to be run
    pub lists: Cell<bool>,    // there may be drop-down lists without a chosen option
    pub values: RefCell<HashMap<u64, String>>, // of fields that aren't laid out yet
    pub checks: RefCell<HashMap<u64, bool>>,
    pub scripts: RefCell<Vec<u64>>,  // script elements to load
    pub started: RefCell<HashSet<u64>>,
    pub ordered: RefCell<HashSet<u64>>, // script elements with async = false
    pub imports: RefCell<Vec<(i32, String, String)>>,
    pub images: RefCell<HashMap<u64, (u32, u32)>>, // loaded without being on the page
    pub view: Cell<(i32, i32)>,
    pub height: Cell<f64>,
    pub hlen: Cell<usize>,
    pub gesture: Cell<bool>,
    pub started_at: Cell<Instant>, // when the running script started
    pub stopped: Cell<bool>,
    pub wire: Wire,
    pub cancel: Arc<AtomicBool>,
    pub asks: RefCell<HashMap<i32, Arc<AtomicBool>>>,
    pub api: RefCell<Option<Persistent<Object<'static>>>>,
    pub session: Rc<RefCell<HashMap<String, String>>>,
}

pub fn id(x: f64) -> NodeId {
    NodeId::from_u64(if x < 0.0 { u64::MAX } else { x as u64 })
}
pub fn num(x: Option<NodeId>) -> f64 {
    x.map_or(-1.0, |n| n.as_u64() as f64)
}
fn attr_name(s: &str) -> QualName {
    QualName::new(None, ns!(), LocalName::from(s))
}

pub fn walk(d: &BaseDocument, root: NodeId, f: &mut dyn FnMut(NodeId, &blitz_dom::Node)) {
    let mut todo = vec![root];
    while let Some(i) = todo.pop() {
        if let Some(n) = d.get_node(i) {
            f(i, n);
            todo.extend(n.children.iter().rev());
        }
    }
}

pub fn tag(d: &BaseDocument, i: NodeId) -> &str {
    d.get_node(i).and_then(|n| n.element_data()).map_or("", |e| e.name.local.as_ref())
}

fn on_page(d: &BaseDocument, i: NodeId) -> bool {
    d.get_node(i).is_some_and(|n| n.flags.is_in_document())
}

fn inside(d: &BaseDocument, outer: NodeId, mut i: NodeId) -> bool {
    while let Some(p) = d.get_node(i).and_then(|n| n.parent) {
        if p == outer {
            return true;
        }
        i = p;
    }
    false
}

/// Text as it looks on the page, roughly.
fn visible_text(d: &BaseDocument, root: NodeId) -> String {
    fn go(d: &BaseDocument, i: NodeId, pre: bool, out: &mut String) {
        let Some(n) = d.get_node(i) else { return };
        match &n.data {
            NodeData::Text(t) => {
                if pre {
                    return out.push_str(&t.content);
                }
                for c in t.content.chars() {
                    if c.is_ascii_whitespace() {
                        if !out.is_empty() && !out.ends_with([' ', '\n']) {
                            out.push(' ')
                        }
                    } else {
                        out.push(c)
                    }
                }
            }
            NodeData::Element(e) => {
                let t = e.name.local.as_ref();
                if matches!(t, "script" | "style" | "noscript" | "template" | "head" | "option") {
                    return;
                }
                if t == "br" {
                    return out.push('\n');
                }
                if n.primary_styles().is_some_and(|s| { use blitz_dom::CopyStyleGetters; s.clone_display().is_none() }) {
                    return;
                }
                let block = matches!(t, "p" | "div" | "li" | "ul" | "ol" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "section"
                    | "article" | "header" | "footer" | "nav" | "main" | "tr" | "table" | "pre" | "blockquote" | "form" | "dd" | "dt");
                let brk = |out: &mut String| {
                    let l = out.trim_end_matches(' ').len();
                    out.truncate(l);
                    if !out.is_empty() && !out.ends_with('\n') {
                        out.push('\n')
                    }
                };
                if block {
                    brk(out)
                }
                for c in &n.children {
                    go(d, *c, pre || matches!(t, "pre" | "textarea"), out);
                }
                if block {
                    brk(out)
                }
                if matches!(t, "td" | "th") {
                    out.push('\t')
                }
            }
            _ => {}
        }
    }
    let mut out = String::new();
    go(d, root, false, &mut out);
    out.trim().to_string()
}

pub fn url_parts(u: &Url) -> Vec<String> {
    let port = u.port().map_or(String::new(), |p| p.to_string());
    let name = u.host_str().unwrap_or("").to_string();
    let host = if port.is_empty() { name.clone() } else { format!("{name}:{port}") };
    let pre = |c: &str, s: Option<&str>| s.filter(|s| !s.is_empty()).map_or(String::new(), |s| format!("{c}{s}"));
    vec![u.to_string(), format!("{}:", u.scheme()), u.username().into(), u.password().unwrap_or("").into(), host, name, port,
        u.path().into(), pre("?", u.query()), pre("#", u.fragment()), u.origin().ascii_serialization()]
}

impl Host {
    /// Bring styles and layout up to date.
    pub fn flush(&self) {
        if !self.dirty.get() {
            return;
        }
        self.dirty.set(false);
        self.changed.set(true);
        let mut d = self.doc.borrow_mut();
        if self.lists.take() {
            d.meh_mark_lists();
        }
        d.resolve_at_frame_time();
        let waiting: Vec<(u64, String)> = self.values.borrow_mut().drain().collect();
        for (i, v) in waiting {
            if d.get_node(id(i as f64)).is_some() && !d.meh_set_value(id(i as f64), &v) {
                self.values.borrow_mut().insert(i, v);
            }
        }
        let v = d.viewport().logical_size().1 as f64;
        self.height.set(d.meh_max_scroll() + v);
    }

    pub fn touch(&self) {
        self.dirty.set(true);
        self.changed.set(true);
    }

    fn ok(&self, i: f64) -> bool {
        self.doc.borrow().get_node(id(i)).is_some()
    }

    pub fn value(&self, i: f64) -> String {
        let d = self.doc.borrow();
        if let Some(v) = self.values.borrow().get(&(i as u64)) {
            return v.clone();
        }
        if let Some(v) = d.meh_value(id(i)) {
            return v;
        }
        let Some(n) = d.get_node(id(i)) else { return String::new() };
        if tag(&d, id(i)) == "textarea" { n.text_content() } else { n.attr(LocalName::from("value")).unwrap_or("").into() }
    }

    pub fn set_value(&self, i: f64, v: &str) {
        if !self.doc.borrow_mut().meh_set_value(id(i), v) {
            self.values.borrow_mut().insert(i as u64, v.into());
        }
        self.touch();
    }

    pub fn checked(&self, i: f64) -> bool {
        let d = self.doc.borrow();
        let Some(e) = d.get_node(id(i)).and_then(|n| n.element_data()) else { return false };
        e.checkbox_input_checked().or(self.checks.borrow().get(&(i as u64)).copied())
            .unwrap_or_else(|| e.attrs().iter().any(|a| a.name.local.as_ref() as &str == "checked"))
    }

    fn set_inner(&self, i: f64, html: &str) {
        let mut d = self.doc.borrow_mut();
        let kids: Vec<NodeId> = d.get_node(id(i)).map(|n| n.children.to_vec()).unwrap_or_default();
        let kept = self.kept.borrow();
        for k in kids {
            let mut used = false;
            walk(&d, k, &mut |i, _| used |= kept.contains(&i.as_u64()));
            let mut m = d.mutate();
            if used {
                m.remove_node(k)
            } else {
                m.remove_and_drop_node(k);
            }
        }
        if !html.is_empty() {
            if !html.contains(['<', '&', '\r', '\0']) {
                let mut m = d.mutate();
                let t = m.create_text_node(html);
                m.append_children(id(i), &[t]);
            } else {
                d.mutate().set_inner_html(id(i), html);
                // scripts that arrive this way never run
                let mut l = vec![];
                walk(&d, id(i), &mut |i, n| {
                    if n.element_data().is_some_and(|e| e.name.local.as_ref() as &str == "script") {
                        l.push(i.as_u64())
                    }
                });
                self.started.borrow_mut().extend(l);
                self.lists.set(self.lists.get() || html.contains("<select") || html.contains("<option"));
            }
        }
        self.touch();
    }

    pub fn view_of(&self) -> (f64, f64) {
        let s = self.doc.borrow().viewport_scroll();
        (s.x, s.y)
    }

    pub fn scroll_to(&self, x: f64, y: f64) {
        self.flush();
        let mut d = self.doc.borrow_mut();
        let s = d.viewport_scroll();
        d.scroll_viewport_by(s.x - x, s.y - y);
        self.changed.set(true);
        self.look.set(true);
    }

    fn resolve_url(&self, s: &str) -> Option<Url> {
        self.base().join(s).ok()
    }

    pub fn base(&self) -> Url {
        let here = self.url.borrow().clone();
        let d = self.doc.borrow();
        if let Ok(Some(b)) = d.query_selector("base[href]") {
            if let Some(u) = d.get_node(b).and_then(|n| n.attr(LocalName::from("href"))).and_then(|h| here.join(h).ok()) {
                return u;
            }
        }
        here
    }

    fn storage_file(&self) -> std::path::PathBuf {
        let name: String = self.url.borrow().origin().ascii_serialization().chars()
            .map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).take(120).collect();
        net::data_dir().join("storage").join(name)
    }

    /// Scripts may not read what other sites didn't offer to everyone.
    fn ask(&self, method: &str, url: &str, heads: Vec<String>, body: Vec<u8>, creds: &str) -> Result<(Ask, bool), String> {
        let u = Url::parse(url).map_err(|e| e.to_string())?;
        let here = self.url.borrow().clone();
        let cross = here.origin() != u.origin() && u.scheme() != "data";
        let near = |u: &Url| u.host_str().is_some_and(|h| {
            h == "localhost" || h.ends_with(".local") || h.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_ok_and(|a| match a {
                std::net::IpAddr::V4(a) => a.is_loopback() || a.is_private() || a.is_link_local() || a.is_unspecified(),
                std::net::IpAddr::V6(a) => a.is_loopback() || a.segments()[0] & 0xfe00 == 0xfc00 || a.segments()[0] & 0xffc0 == 0xfe80,
            })
        });
        if cross && near(&u) && !near(&here) {
            return Err("websites may not look at things on the home network".into());
        }
        if here.scheme() == "https" && u.scheme() == "http" {
            return Err("a secure page may not use an insecure address".into());
        }
        let mut headers: Vec<(String, String)> = heads.chunks_exact(2).map(|c| (c[0].clone(), c[1].clone())).collect();
        headers.retain(|h| !matches!(h.0.as_str(), "host" | "cookie" | "content-length" | "connection" | "origin" | "referer" | "user-agent" | "accept-encoding" | "transfer-encoding"));
        if cross && creds != "include" || creds == "omit" {
            headers.push(("x-meh-no-cookies".into(), String::new()));
        }
        Ok((Ask { kind: Kind::Fetch, method: method.into(), url: u, headers, body, page: Some(here), cancel: Arc::new(AtomicBool::new(false)) }, cross))
    }
}

/// Runs in the background: the question other sites get first, the request, and the check of the answer.
pub fn careful(a: Ask, cross: bool) -> Result<net::Reply, String> {
    let origin = a.page.as_ref().map_or(String::new(), |p| p.origin().ascii_serialization());
    let allowed = |r: &net::Reply| net::header(&r.headers, "access-control-allow-origin").is_some_and(|o| o == "*" || o == origin);
    let simple_head = |h: &(String, String)| match h.0.as_str() {
        "accept" | "accept-language" | "content-language" | "x-meh-no-cookies" => true,
        "content-type" => ["application/x-www-form-urlencoded", "multipart/form-data", "text/plain"].iter().any(|t| h.1.starts_with(t)),
        _ => false,
    };
    if cross && (!matches!(a.method.as_str(), "GET" | "HEAD" | "POST") || !a.headers.iter().all(simple_head)) {
        let names: Vec<&str> = a.headers.iter().filter(|h| !simple_head(h)).map(|h| h.0.as_str()).collect();
        let mut pre = Ask { kind: Kind::Fetch, method: "OPTIONS".into(), url: a.url.clone(), body: vec![], page: a.page.clone(), cancel: a.cancel.clone(),
            headers: vec![("access-control-request-method".into(), a.method.clone()), ("x-meh-no-cookies".into(), String::new())] };
        if !names.is_empty() {
            pre.headers.push(("access-control-request-headers".into(), names.join(",")));
        }
        let r = net::fetch(&pre)?;
        if !(200..300).contains(&r.status) || !allowed(&r) {
            return Err("the other site doesn't allow it".into());
        }
    }
    let r = net::fetch(&a)?;
    if cross && !allowed(&r) {
        return Err("the other site doesn't allow it".into());
    }
    Ok(r)
}

fn key_code(key: &str, code: &str) -> i32 {
    match key {
        "Enter" => 13, "Tab" => 9, "Backspace" => 8, "Escape" => 27, " " => 32, "Delete" => 46, "Insert" => 45,
        "ArrowLeft" => 37, "ArrowUp" => 38, "ArrowRight" => 39, "ArrowDown" => 40, "PageUp" => 33, "PageDown" => 34, "End" => 35, "Home" => 36,
        "Shift" => 16, "Control" => 17, "Alt" => 18, "Meta" => 91,
        _ => {
            if let Some(n) = key.strip_prefix('F').and_then(|n| n.parse::<i32>().ok()) {
                return 111 + n;
            }
            if let Some(c) = code.strip_prefix("Key").or(code.strip_prefix("Digit")) {
                return c.bytes().next().unwrap_or(0) as i32;
            }
            match key { ";" | ":" => 186, "=" | "+" => 187, "," | "<" => 188, "-" | "_" => 189, "." | ">" => 190, "/" | "?" => 191, "`" | "~" => 192, "[" | "{" => 219, "\\" | "|" => 220, "]" | "}" => 221, "'" | "\"" => 222,
                _ => key.chars().next().map_or(0, |c| c.to_ascii_uppercase() as i32) }
        }
    }
}

/// Passes the engine's events on to scripts.
pub struct Pass<'js> {
    pub ctx: Ctx<'js>,
    pub host: Rc<Host>,
}

impl<'js> Pass<'js> {
    fn init(&self, ev: &DomEvent) -> rquickjs::Result<(&'static str, &'static str, Object<'js>)> {
        use DomEventData as D;
        let o = Object::new(self.ctx.clone())?;
        o.set("bubbles", ev.bubbles)?;
        o.set("cancelable", ev.cancelable)?;
        o.set("composed", true)?;
        let mods = |m: keyboard_types::Modifiers| -> rquickjs::Result<()> {
            use keyboard_types::Modifiers as M;
            o.set("ctrlKey", m.contains(M::CONTROL))?;
            o.set("shiftKey", m.contains(M::SHIFT))?;
            o.set("altKey", m.contains(M::ALT))
        };
        let pointer = |p: &BlitzPointerEvent| -> rquickjs::Result<()> {
            o.set("clientX", p.coords.client_x)?;
            o.set("clientY", p.coords.client_y)?;
            o.set("screenX", p.coords.screen_x)?;
            o.set("screenY", p.coords.screen_y)?;
            o.set("button", p.button as i32)?;
            o.set("buttons", p.buttons.bits())?;
            mods(p.mods)
        };
        let mut name = ev.name();
        let kind = match &ev.data {
            D::PointerMove(p) | D::PointerDown(p) | D::PointerUp(p) | D::PointerCancel(p) | D::GotPointerCapture(p) | D::LostPointerCapture(p)
            | D::PointerEnter(p) | D::PointerLeave(p) | D::PointerOver(p) | D::PointerOut(p) => {
                pointer(p)?;
                "PointerEvent"
            }
            D::Click(p) | D::AuxClick(p) | D::ContextMenu(p) | D::DoubleClick(p) => {
                pointer(p)?;
                o.set("detail", if matches!(ev.data, D::DoubleClick(_)) { 2 } else { 1 })?;
                if matches!(ev.data, D::DoubleClick(_)) { "MouseEvent" } else { "PointerEvent" }
            }
            D::MouseMove(p) | D::MouseDown(p) | D::MouseUp(p) | D::MouseEnter(p) | D::MouseLeave(p) | D::MouseOver(p) | D::MouseOut(p) => {
                pointer(p)?;
                o.set("detail", 1)?;
                "MouseEvent"
            }
            D::Wheel(w) => {
                let (x, y) = w.delta.to_pixels(40.0);
                o.set("deltaX", -x)?;
                o.set("deltaY", -y)?;
                o.set("clientX", w.coords.client_x)?;
                o.set("clientY", w.coords.client_y)?;
                mods(w.mods)?;
                "WheelEvent"
            }
            D::KeyDown(k) | D::KeyUp(k) | D::KeyPress(k) => {
                let (key, code) = (k.key.to_string(), k.code.to_string());
                if matches!(ev.data, D::KeyPress(_)) {
                    let c = if key == "Enter" { 13 } else { key.chars().next().map_or(0, |c| c as i32) };
                    o.set("charCode", c)?;
                    o.set("keyCode", c)?;
                } else {
                    o.set("keyCode", key_code(&key, &code))?;
                }
                o.set("key", key)?;
                o.set("code", code)?;
                o.set("repeat", k.is_auto_repeating)?;
                mods(k.modifiers)?;
                "KeyboardEvent"
            }
            D::BeforeInput(b) => {
                o.set("data", b.data.as_ref().map(|s| s.to_string()))?;
                o.set("inputType", b.input_type.as_str())?;
                "InputEvent"
            }
            D::Input(_) => {
                o.set("inputType", "insertText")?;
                "InputEvent"
            }
            D::Focus(_) | D::Blur(_) | D::FocusIn(_) | D::FocusOut(_) => "FocusEvent",
            D::Submit(s) => {
                o.set("submitter", num(s.submitter))?;
                "SubmitEvent"
            }
            D::AnimationStart(a) | D::AnimationIteration(a) | D::AnimationEnd(a) | D::AnimationCancel(a) => {
                o.set("animationName", a.animation_name.as_str())?;
                o.set("elapsedTime", a.elapsed_time)?;
                "AnimationEvent"
            }
            D::TransitionRun(t) | D::TransitionStart(t) | D::TransitionEnd(t) | D::TransitionCancel(t) => {
                o.set("propertyName", t.property_name.as_str())?;
                o.set("elapsedTime", t.elapsed_time)?;
                "TransitionEvent"
            }
            D::Copy(_) | D::Cut(_) | D::Paste(_) => "ClipboardEvent",
            D::WindowFocus => { name = "focus"; "FocusEvent" }
            D::WindowBlur => { name = "blur"; "FocusEvent" }
            D::WindowResize(_) => { name = "resize"; "UIEvent" }
            _ => "Event",
        };
        Ok((name, kind, o))
    }

    fn wanted(&self, name: &str, target: NodeId, bubbles: bool) -> bool {
        if self.host.types.borrow().contains(name) {
            return true;
        }
        let d = self.host.doc.borrow();
        let mut i = Some(target);
        while let Some(n) = i.and_then(|i| d.get_node(i)) {
            if n.element_data().is_some_and(|e| e.attrs().iter().any(|a| a.name.local.strip_prefix("on") == Some(name))) {
                return true;
            }
            if !bubbles {
                return false;
            }
            i = n.parent;
        }
        false
    }
}

impl EventHandler for Pass<'_> {
    fn handle_event(&mut self, _chain: &[NodeId], ev: &mut DomEvent, _doc: &mut dyn Document, st: &mut EventState) {
        let name = match ev.data {
            DomEventData::WindowFocus => "focus",
            DomEventData::WindowBlur => "blur",
            _ => ev.name(),
        };
        if !self.wanted(name, ev.target, ev.bubbles) {
            return;
        }
        // Anonymous boxes don't exist for scripts.
        let mut to = ev.target;
        {
            let d = self.host.doc.borrow();
            while let Some(n) = d.get_node(to) {
                if matches!(n.data, NodeData::Element(_) | NodeData::Document(_)) {
                    break;
                }
                let Some(p) = n.parent else { return };
                to = p;
            }
        }
        let window = matches!(ev.data, DomEventData::WindowFocus | DomEventData::WindowBlur | DomEventData::WindowResize(_));
        let Ok((name, kind, o)) = self.init(ev) else { return };
        // Scripts expect a box to be ticked already when they hear of the click.
        let mut tick = None;
        if matches!(ev.data, DomEventData::Click(_)) {
            let mut d = self.host.doc.borrow_mut();
            let kind = d.get_node(to).and_then(|n| n.element_data()).filter(|e| e.name.local.as_ref() as &str == "input" && !e.attrs().iter().any(|a| &*a.name.local == "disabled"))
                .and_then(|e| Some((e.checkbox_input_checked()?, e.attrs().iter().any(|a| &*a.name.local == "type" && a.value.eq_ignore_ascii_case("radio")))));
            if let Some((was, radio)) = kind {
                tick = Some((was, radio));
                d.meh_set_checked(to, radio || !was);
            }
        }
        let r = call_api(&self.ctx, &self.host, "event", (name, if window { -2.0 } else { num(Some(to)) }, kind, o));
        let r = r.and_then(|v| v.as_int()).unwrap_or(0);
        if let Some((was, radio)) = tick {
            let mut d = self.host.doc.borrow_mut();
            let now = d.get_node(to).and_then(|n| n.element_data()).and_then(|e| e.checkbox_input_checked()).unwrap_or(was);
            // the engine flips it after this, so leave it the other way round
            if r & 1 != 0 {
                d.meh_set_checked(to, was);
            } else if !radio {
                d.meh_set_checked(to, !now);
            }
        }
        if r & 1 != 0 {
            st.prevent_default();
        }
        if r & 2 != 0 {
            st.stop_propagation();
        }
    }
}

/// Call one of the functions at the end of js/5.js.
pub fn call_api<'js, A: rquickjs::function::IntoArgs<'js>>(ctx: &Ctx<'js>, host: &Host, name: &str, args: A) -> Option<Value<'js>> {
    let api = host.api.borrow().clone()?.restore(ctx).ok()?;
    let f: Function = api.get(name).ok()?;
    match f.call::<_, Value>(args).catch(ctx) {
        Ok(v) => Some(v),
        Err(e) => {
            log(3, &format!("{name}: {e}"));
            None
        }
    }
}

pub fn log(level: i32, s: &str) {
    if std::env::var_os("MEHBROWSE_LOG").is_some() {
        eprintln!("js{}: {s}", ["", " warning", " error", " uncaught"][level.clamp(0, 3) as usize]);
    }
}

pub fn run<'js>(ctx: &Ctx<'js>, src: &str, name: &str) -> rquickjs::Result<Value<'js>> {
    let mut o = EvalOptions::default();
    o.global = true;
    o.strict = false;
    o.backtrace_barrier = false;
    o.filename = Some(name.into());
    ctx.eval_with_options(src, o)
}

fn drive(ctx: &Ctx, host: &Rc<Host>, f: impl FnOnce(&mut EventDriver<Pass>)) {
    let mut d = JsDoc(host.doc.clone());
    let mut e = EventDriver::new(&mut d, Pass { ctx: ctx.clone(), host: host.clone() });
    f(&mut e);
}

struct Bytes(Vec<u8>);
impl<'js> IntoJs<'js> for Bytes {
    fn into_js(self, ctx: &Ctx<'js>) -> rquickjs::Result<Value<'js>> {
        TypedArray::<u8>::new(ctx.clone(), self.0)?.into_js(ctx)
    }
}
struct Raw(Vec<u8>);
impl<'js> FromJs<'js> for Raw {
    fn from_js(_: &Ctx<'js>, v: Value<'js>) -> rquickjs::Result<Raw> {
        let t = TypedArray::<u8>::from_value(v)?;
        Ok(Raw(unsafe { t.as_bytes() }.unwrap_or(&[]).to_vec()))
    }
}

/// null for a bad selector
struct OrBad<T>(Option<T>);
impl<'js, T: IntoJs<'js>> IntoJs<'js> for OrBad<T> {
    fn into_js(self, ctx: &Ctx<'js>) -> rquickjs::Result<Value<'js>> {
        match self.0 {
            Some(v) => v.into_js(ctx),
            None => Ok(Value::new_null(ctx.clone())),
        }
    }
}

pub fn heads(h: &[(String, String)]) -> Vec<String> {
    h.iter().filter(|h| !h.0.starts_with("set-cookie")).flat_map(|(k, v)| [k.clone(), v.clone()]).collect()
}

/// The object `n` that js/1.js starts with.
pub fn natives<'js>(ctx: &Ctx<'js>, host: &Rc<Host>) -> rquickjs::Result<Object<'js>> {
    let o = Object::new(ctx.clone())?;
    macro_rules! f {
        ($name:literal, |$h:ident $(, $a:ident : $t:ty)*| $body:expr) => {{
            let $h = host.clone();
            o.set($name, Func::from(move |$($a: $t),*| { let $h = &$h; $body }))?;
        }};
    }
    // ---- nodes
    f!("type", |h, i: f64| {
        let d = h.doc.borrow();
        d.get_node(id(i)).map_or(0, |n| match &n.data {
            NodeData::Document(_) => 9,
            NodeData::Element(e) if e.name.local.as_ref() as &str == "#document-fragment" => 11,
            NodeData::Element(_) => 1,
            NodeData::AnonymousBlock(_) => 0,
            NodeData::Text(_) => 3,
            NodeData::Comment { .. } => 8,
        })
    });
    f!("tag", |h, i: f64| tag(&h.doc.borrow(), id(i)).to_string());
    f!("ns", |h, i: f64| h.doc.borrow().get_node(id(i)).and_then(|n| n.element_data()).map_or(0, |e| if e.name.ns == ns!(svg) { 1 } else if e.name.ns == ns!(mathml) { 2 } else { 0 }));
    f!("keep", |h, i: f64| { h.kept.borrow_mut().insert(i as u64); });
    f!("mk", |h, t: String, ns: i32| {
        let name = QualName::new(None, match ns { 1 => ns!(svg), 2 => ns!(mathml), _ => ns!(html) }, LocalName::from(t.as_str()));
        num(Some(h.doc.borrow_mut().mutate().create_element(name, vec![])))
    });
    f!("mkt", |h, s: String| num(Some(h.doc.borrow_mut().mutate().create_text_node(&s))));
    f!("mkc", |h, s: String| num(Some(h.doc.borrow_mut().mutate().create_comment_node(&s))));
    f!("par", |h, i: f64| num(h.doc.borrow().get_node(id(i)).and_then(|n| n.parent)));
    f!("first", |h, i: f64| num(h.doc.borrow().get_node(id(i)).and_then(|n| n.children.first().copied())));
    f!("last", |h, i: f64| num(h.doc.borrow().get_node(id(i)).and_then(|n| n.children.last().copied())));
    let beside = |h: &Host, i: f64, step: isize| {
        let d = h.doc.borrow();
        let p = d.get_node(id(i)).and_then(|n| n.parent).and_then(|p| d.get_node(p));
        num(p.and_then(|p| {
            let at = p.children.iter().position(|&c| c == id(i))?;
            p.children.get(at.checked_add_signed(step)?).copied()
        }))
    };
    f!("next", |h, i: f64| beside(h, i, 1));
    f!("prev", |h, i: f64| beside(h, i, -1));
    f!("kids", |h, i: f64| h.doc.borrow().get_node(id(i)).map_or(vec![], |n| n.children.iter().map(|&c| num(Some(c))).collect::<Vec<f64>>()));
    f!("con", |h, i: f64| on_page(&h.doc.borrow(), id(i)));
    f!("has", |h, a: f64, b: f64| inside(&h.doc.borrow(), id(a), id(b)));
    f!("cmp", |h, a: f64, b: f64| {
        let d = h.doc.borrow();
        let path = |mut i: NodeId| {
            let mut p = vec![i];
            while let Some(q) = d.get_node(i).and_then(|n| n.parent) {
                p.push(q);
                i = q;
            }
            p.reverse();
            p
        };
        let (p, q) = (path(id(a)), path(id(b)));
        if a == b { 0 } else if p[0] != q[0] { 1 | 32 | if a < b { 4 } else { 2 } }
        else if q.starts_with(&p) { 16 | 4 } else if p.starts_with(&q) { 8 | 2 }
        else {
            let k = p.iter().zip(&q).position(|(x, y)| x != y).unwrap();
            let c = &d.get_node(p[k - 1]).unwrap().children;
            let at = |x| c.iter().position(|&y| y == x);
            if at(p[k]) < at(q[k]) { 4 } else { 2 }
        }
    });
    {
        let h = host.clone();
        // -1: a fragment, -2: would contain itself, -3: wrong place, 0: off the page, 1: on it, a list: scripts to start
        o.set("ins", Func::from(move |ctx: Ctx<'js>, p: f64, c: f64, b: f64| -> rquickjs::Result<Value<'js>> {
            let (pi, ci) = (id(p), id(c));
            let mut d = h.doc.borrow_mut();
            if tag(&d, ci) == "#document-fragment" {
                return (-1).into_js(&ctx);
            }
            if d.get_node(pi).is_none() || d.get_node(ci).is_none() || pi == ci || inside(&d, ci, pi) {
                return (-2).into_js(&ctx);
            }
            if b >= 0.0 && d.get_node(id(b)).and_then(|n| n.parent) != Some(pi) {
                return (-3).into_js(&ctx);
            }
            {
                let mut m = d.mutate();
                if m.node_has_parent(ci) {
                    m.remove_node(ci);
                }
                if b >= 0.0 {
                    m.insert_nodes_before(id(b), &[ci]);
                } else {
                    m.append_children(pi, &[ci]);
                }
            }
            if !on_page(&d, pi) {
                return 0.into_js(&ctx);
            }
            let mut scripts = vec![];
            let mut lists = false;
            walk(&d, ci, &mut |i, n| {
                if let Some(e) = n.element_data() {
                    match e.name.local.as_ref() {
                        "script" => scripts.push(num(Some(i))),
                        "select" | "option" => lists = true,
                        _ => {}
                    }
                }
            });
            h.lists.set(h.lists.get() || lists);
            h.touch();
            if !scripts.is_empty() {
                let started = h.started.borrow();
                scripts.retain(|s| !started.contains(&(*s as u64)));
            }
            if scripts.is_empty() { 1.into_js(&ctx) } else { scripts.into_js(&ctx) }
        }))?;
    }
    f!("rem", |h, i: f64| {
        if h.ok(i) {
            h.doc.borrow_mut().mutate().remove_node(id(i));
            h.touch();
        }
    });
    f!("clone", |h, i: f64, deep: bool| {
        let mut d = h.doc.borrow_mut();
        let Some(n) = d.get_node(id(i)) else { return -1.0 };
        let copy = if deep || n.element_data().is_none() {
            d.mutate().deep_clone_node(id(i))
        } else {
            let e = n.element_data().unwrap();
            let (name, attrs) = (e.name.clone(), e.attrs().to_vec());
            d.mutate().create_element(name, attrs)
        };
        // a copied drop-down keeps its choice, a copied script may run again
        num(Some(copy))
    });
    f!("tpl", |h, i: f64| if h.ok(i) { num(Some(h.doc.borrow_mut().mutate().template_contents(id(i)))) } else { -1.0 });
    // ---- attributes
    f!("ga", |h, i: f64, k: String| (|| -> Option<String> {
        let d = h.doc.borrow();
        let e = d.get_node(id(i))?.element_data()?;
        let l = e.attrs();
        let a = l.iter().find(|a| *a.name.local == *k).or_else(|| {
            let html = e.name.ns == ns!(html);
            if html && k.bytes().any(|c| c.is_ascii_uppercase()) { l.iter().find(|a| str::eq_ignore_ascii_case(&a.name.local, &k)) } else { None }
        })?;
        Some(a.value.clone())
    })());
    f!("sa", |h, i: f64, k: String, v: String| {
        let mut d = h.doc.borrow_mut();
        let Some(e) = d.get_node(id(i)).and_then(|n| n.element_data()) else { return };
        let k = if e.name.ns == ns!(html) { k.to_ascii_lowercase() } else { k };
        let had = e.attrs().iter().find(|a| *a.name.local == *k);
        if had.is_some_and(|a| a.value == v) && !matches!(k.as_str(), "src" | "href") {
            return;
        }
        if k == "checked" {
            // only the starting value: the engine would take it for the current one
            let on = e.checkbox_input_checked();
            d.mutate().set_attribute(id(i), attr_name(&k), &v);
            d.meh_set_checked(id(i), on.unwrap_or(true));
        } else {
            d.mutate().set_attribute(id(i), attr_name(&k), &v);
        }
        if !k.starts_with("data-") && !k.starts_with("aria-") || on_page(&d, id(i)) {
            h.touch();
        }
    });
    f!("ra", |h, i: f64, k: String| {
        let mut d = h.doc.borrow_mut();
        let name = d.get_node(id(i)).and_then(|n| n.element_data()).and_then(|e| e.attrs().iter().find(|a| str::eq_ignore_ascii_case(&a.name.local, &k)).map(|a| a.name.clone()));
        if let Some(name) = name {
            d.mutate().clear_attribute(id(i), name);
            h.touch();
        }
    });
    f!("an", |h, i: f64| h.doc.borrow().get_node(id(i)).and_then(|n| n.element_data()).map_or(vec![], |e| e.attrs().iter().map(|a| a.name.local.to_string()).filter(|k| k != CHOSEN).collect::<Vec<String>>()));
    // ---- text and markup
    f!("gt", |h, i: f64| h.doc.borrow().get_node(id(i)).map_or(String::new(), |n| match &n.data {
        NodeData::Text(t) => t.content.clone(),
        NodeData::Comment { contents } => contents.clone(),
        _ => String::new(),
    }));
    f!("st", |h, i: f64, s: String| {
        if h.ok(i) {
            h.doc.borrow_mut().mutate().set_node_text(id(i), &s);
            h.touch();
        }
    });
    f!("tc", |h, i: f64| h.doc.borrow().get_node(id(i)).map_or(String::new(), |n| n.text_content()));
    f!("it", |h, i: f64| {
        h.flush();
        visible_text(&h.doc.borrow(), id(i))
    });
    let clean = |s: String| if s.contains(CHOSEN) { s.replace(&format!(" {CHOSEN}=\"\""), "") } else { s };
    f!("gh", |h, i: f64| {
        let d = h.doc.borrow();
        let mut s = String::new();
        for c in d.get_node(id(i)).map(|n| n.children.to_vec()).unwrap_or_default() {
            s += &d.get_node(c).map_or(String::new(), |n| n.outer_html());
        }
        clean(s)
    });
    f!("oh", |h, i: f64| clean(h.doc.borrow().get_node(id(i)).map_or(String::new(), |n| n.outer_html())));
    f!("sh", |h, i: f64, s: String| {
        if h.ok(i) {
            h.set_inner(i, &s)
        }
    });
    f!("frag", |h, i: f64, s: String, ctx: String| {
        let mut d = h.doc.borrow_mut();
        let name = QualName::new(None, ns!(html), LocalName::from(ctx.as_str()));
        let mut m = d.mutate();
        let tmp = m.create_element(name, vec![]);
        m.set_inner_html(tmp, &s);
        let kids = m.child_ids(tmp);
        m.append_children(id(i), &kids);
        m.remove_and_drop_node(tmp);
        drop(m);
        let mut l = vec![];
        walk(&d, id(i), &mut |i, n| if n.element_data().is_some_and(|e| e.name.local.as_ref() as &str == "script") { l.push(i.as_u64()) });
        h.started.borrow_mut().extend(l);
        h.lists.set(h.lists.get() || s.contains("<select") || s.contains("<option"));
    });
    // ---- finding
    f!("qs", |h, i: f64, s: String| {
        let d = h.doc.borrow();
        OrBad(if id(i) == d.root_node().id { d.query_selector(&s) } else { d.query_selector_in(id(i), &s) }.ok().map(num))
    });
    f!("qa", |h, i: f64, s: String| {
        let d = h.doc.borrow();
        let r = if id(i) == d.root_node().id { d.query_selector_all(&s) } else { d.query_selector_all_in(id(i), &s) };
        OrBad(r.ok().map(|l| l.iter().map(|&n| num(Some(n))).collect::<Vec<f64>>()))
    });
    f!("mt", |h, i: f64, s: String| OrBad(if h.ok(i) { h.doc.borrow().matches_selector(id(i), &s).ok() } else { Some(false) }));
    f!("cl", |h, i: f64, s: String| OrBad(if h.ok(i) { h.doc.borrow().closest(id(i), &s).ok().map(num) } else { Some(-1.0) }));
    f!("byid", |h, s: String| num(h.doc.borrow().get_element_by_id(&s)));
    f!("ces", |h, i: f64| {
        let mut l = vec![];
        walk(&h.doc.borrow(), id(i), &mut |i, n| if n.element_data().is_some_and(|e| e.name.local.contains('-') && !e.name.local.starts_with('#')) { l.push(num(Some(i))) });
        l
    });
    f!("hit", |h, x: f64, y: f64| {
        h.flush();
        num(h.doc.borrow().element_from_point(x as f32, y as f32))
    });
    // ---- geometry and style
    f!("rect", |h, i: f64| {
        h.flush();
        let d = h.doc.borrow();
        let r = if on_page(&d, id(i)) { d.get_client_bounding_rect(id(i)) } else { None };
        r.map_or(vec![0.0; 4], |r| vec![r.x, r.y, r.width, r.height])
    });
    f!("box", |h, i: f64| {
        h.flush();
        let d = h.doc.borrow();
        let mut v = vec![0.0; 12];
        v.push(-1.0);
        if !on_page(&d, id(i)) {
            return v;
        }
        let n = d.get_node(id(i)).unwrap();
        if let Some(r) = d.offset_rect(id(i)) {
            v[..4].copy_from_slice(&[r.x.round(), r.y.round(), r.width.round(), r.height.round()]);
        }
        let l = n.final_layout();
        let (b, s) = (l.border, n.scroll_offset());
        v[4] = (l.size.width - b.left - b.right).max(0.0) as f64;
        v[5] = (l.size.height - b.top - b.bottom).max(0.0) as f64;
        v[6] = v[4].max(l.scrollable_overflow_rect.right() as f64);
        v[7] = v[5].max(l.scrollable_overflow_rect.bottom() as f64);
        (v[8], v[9]) = (s.y, s.x);
        (v[10], v[11]) = (b.top as f64, b.left as f64);
        v[12] = num(n.offset_parent().map(|p| p.id));
        if tag(&d, id(i)) == "html" {
            let w = h.view.get();
            (v[4], v[5]) = (w.0 as f64, w.1 as f64);
            v[7] = h.height.get().max(v[5]);
        }
        v
    });
    f!("cs", |h, i: f64, k: String| {
        h.flush();
        let d = h.doc.borrow();
        if on_page(&d, id(i)) { d.resolved_style_value(id(i), &k) } else { String::new() }
    });
    f!("off", |h, i: f64, on: bool| { h.doc.borrow_mut().set_stylesheet_disabled(id(i), on); h.touch(); });
    f!("isoff", |h, i: f64| h.doc.borrow().stylesheet_disabled(id(i)));
    f!("sup", |h, k: String, v: String| h.doc.borrow().css_declaration_is_valid(&k, &v));
    f!("supc", |h, s: String| h.doc.borrow().css_supports_condition(&s));
    f!("media", |h, s: String| {
        if s.contains("prefers-reduced-motion") {
            return s.contains("reduce");
        }
        blitz_dom::parse_media_query(&s).matches(&mut h.doc.borrow_mut())
    });
    f!("view", |h| vec![h.view.get().0, h.view.get().1]);
    f!("sy", |h| vec![h.view_of().0, h.view_of().1]);
    f!("ssc", |h, x: f64, y: f64| h.scroll_to(x, y));
    f!("sct", |h, i: f64, x: f64, y: f64| {
        h.flush();
        if h.ok(i) {
            h.doc.borrow_mut().scroll_to(id(i), x, y, ScrollBehavior::Instant);
            h.changed.set(true);
        }
    });
    f!("into", |h, i: f64, b: String| {
        h.flush();
        let there = {
            let d = h.doc.borrow();
            on_page(&d, id(i)) && !d.get_node(id(i)).unwrap().is_viewport_anchored() && d.get_client_bounding_rect(id(i)).is_some_and(|r| r.width > 0.0 || r.height > 0.0)
        };
        if there {
            let p = match b.as_str() { "center" => ScrollLogicalPosition::Center, "end" => ScrollLogicalPosition::End, "nearest" => ScrollLogicalPosition::Nearest, _ => ScrollLogicalPosition::Start };
            h.doc.borrow_mut().scroll_into_view(id(i), ScrollBehavior::Instant, p, ScrollLogicalPosition::Nearest);
            h.changed.set(true);
            h.look.set(true);
        }
    });
    f!("look", |h| h.look.set(true));
    f!("frame", |h| h.raf.set(true));
    f!("img", |h, i: f64| {
        if let Some(&(w, t)) = h.images.borrow().get(&(i as u64)) {
            return vec![w, t, 1];
        }
        let d = h.doc.borrow();
        d.get_node(id(i)).and_then(|n| n.element_data()).and_then(|e| e.raster_image_data().map(|r| vec![r.width, r.height, 1])
            .or_else(|| e.svg_data().map(|s| vec![s.size().width() as u32, s.size().height() as u32, 1]))).unwrap_or(vec![0, 0, 0])
    });
    f!("preload", |h, i: f64, u: String| {
        let Ok(u) = Url::parse(&u) else { return };
        h.images.borrow_mut().remove(&(i as u64));
        let (w, page) = (h.wire.clone(), h.page);
        let a = Ask::get(Kind::Image, u, Some(h.url.borrow().clone()), h.cancel.clone());
        net::send(a, Box::new(move |r| {
            let size = r.ok().filter(|r| r.status < 400).map(|r| {
                image::ImageReader::new(std::io::Cursor::new(&r.body)).with_guessed_format().ok().and_then(|i| i.into_dimensions().ok()).unwrap_or((100, 100))
            });
            w.send(Msg::Picture(page, i as u64, size));
        }));
    });
    // ---- fields
    f!("val", |h, i: f64| h.value(i));
    f!("sval", |h, i: f64, v: String| h.set_value(i, &v));
    f!("chk", |h, i: f64| h.checked(i));
    f!("schk", |h, i: f64, on: bool| {
        if !h.doc.borrow_mut().meh_set_checked(id(i), on) {
            h.checks.borrow_mut().insert(i as u64, on);
        }
        h.touch();
    });
    f!("gsel", |h, i: f64| h.doc.borrow().meh_selection(id(i)).map_or(vec![0, 0], |s| vec![s.0, s.1]));
    f!("ssel", |h, i: f64, a: f64, b: f64| {
        h.flush();
        h.doc.borrow_mut().meh_select_text(id(i), a.max(0.0) as usize, b.max(0.0) as usize);
        h.changed.set(true);
    });
    f!("gidx", |h, i: f64| h.doc.borrow().meh_chosen(id(i)).map_or(-1, |i| i as i32));
    f!("sidx", |h, i: f64, k: i32| {
        if h.ok(i) {
            let n = h.doc.borrow().meh_options(id(i)).len();
            h.doc.borrow_mut().meh_choose(id(i), usize::try_from(k).ok().filter(|&k| k < n));
            h.touch();
        }
    });
    f!("active", |h| num(h.doc.borrow().get_focussed_node_id()));
    {
        let h = host.clone();
        o.set("focus", Func::from(move |ctx: Ctx<'js>, i: f64| {
            h.flush();
            {
                let mut d = h.doc.borrow_mut();
                if i < 0.0 {
                    d.clear_focus();
                } else if on_page(&d, id(i)) {
                    d.set_focus_to(id(i));
                }
            }
            h.touch();
            drive(&ctx, &h, |e| e.flush_pending_events());
        }))?;
        let h = host.clone();
        o.set("click", Func::from(move |ctx: Ctx<'js>, i: f64| {
            if !h.ok(i) {
                return;
            }
            let p = BlitzPointerEvent { id: BlitzPointerId::MOUSE, is_primary: true, coords: PointerCoords { page_x: 0.0, page_y: 0.0, screen_x: 0.0, screen_y: 0.0, client_x: 0.0, client_y: 0.0 },
                button: MouseEventButton::Main, buttons: MouseEventButtons::None, mods: Default::default(), details: Default::default(), element: Default::default(), active_pointers: Default::default() };
            let ev = DomEvent::new(id(i), DomEventData::Click(p), EventDispatchSource::Script, h.now());
            h.touch();
            drive(&ctx, &h, |e| e.handle_dom_event(ev));
        }))?;
    }
    f!("submit", |h, i: f64, by: f64| {
        h.flush();
        h.doc.borrow().submit_form(id(i), id(by))
    });
    f!("sel", |h| h.doc.borrow().get_selected_text().unwrap_or_default());
    f!("unsel", |h| { h.doc.borrow_mut().clear_text_selection(); h.changed.set(true); });
    // ---- scripts
    f!("lis", |h, t: String| { h.types.borrow_mut().insert(t); });
    f!("load", |h, i: f64| if h.started.borrow_mut().insert(i as u64) { h.scripts.borrow_mut().push(i as u64) });
    f!("done", |h, i: f64| { h.started.borrow_mut().insert(i as u64); });
    f!("order", |h, i: f64, on: bool| if on { h.ordered.borrow_mut().insert(i as u64); } else { h.ordered.borrow_mut().remove(&(i as u64)); });
    o.set("run", Func::from(|ctx: Ctx<'js>, s: String, name: String| run(&ctx, &s, &name)))?;
    o.set("jobs", Func::from(|ctx: Ctx<'js>| jobs(&ctx)))?;
    f!("imp", |h, k: i32, base: String, s: String| h.imports.borrow_mut().push((k, base, s)));
    f!("now", |h| h.t0.elapsed().as_secs_f64() * 1000.0);
    f!("log", |_h, l: i32, s: String| log(l, &s));
    // ---- the window
    f!("here", |h| h.url.borrow().to_string());
    f!("base", |h| h.base().to_string());
    f!("ref", |h| h.referrer.clone());
    f!("nav", |h, u: String, r: bool| h.acts.borrow_mut().push(Act::Nav(u, r)));
    f!("reload", |h| h.acts.borrow_mut().push(Act::Reload));
    f!("go", |h, k: i32| h.acts.borrow_mut().push(Act::Go(k)));
    f!("push", |h, u: String, j: Option<String>, r: bool| {
        if let Ok(p) = Url::parse(&u) {
            *h.url.borrow_mut() = p;
        }
        if !r {
            h.hlen.set(h.hlen.get() + 1);
        }
        h.acts.borrow_mut().push(Act::Push(u, j, r))
    });
    f!("hlen", |h| h.hlen.get() as u32);
    f!("open", |h, u: String| if h.gesture.get() { h.acts.borrow_mut().push(Act::Open(u)) } else { h.acts.borrow_mut().push(Act::Say("A pop-up was blocked".into())) });
    f!("close", |h| h.acts.borrow_mut().push(Act::Close));
    f!("say", |h, s: String| h.acts.borrow_mut().push(Act::Say(s)));
    f!("copy", |h, s: String| { let ok = h.gesture.get(); if ok { h.acts.borrow_mut().push(Act::Copy(s)) } ok });
    f!("ask", |h, s: String, k: i32, first: String| {
        let r = ASK.with(|a| a.borrow_mut().as_mut().and_then(|f| f(&s, k, &first)));
        h.started_at.set(Instant::now());
        OrBad(r)
    });
    // ---- addresses, text, numbers
    o.set("url", Func::from(|u: String, base: Option<String>| -> OrBad<Vec<String>> {
        let r = match &base { Some(b) => Url::parse(b).and_then(|b| b.join(&u)), None => Url::parse(&u) };
        OrBad(r.ok().map(|u| url_parts(&u)))
    }))?;
    o.set("urlset", Func::from(|u: String, k: String, v: String| -> OrBad<Vec<String>> {
        let Ok(mut u) = Url::parse(&u) else { return OrBad(None) };
        let opt = |v: &str, c: char| { let v = v.strip_prefix(c).unwrap_or(v).to_string(); if v.is_empty() { None } else { Some(v) } };
        match k.as_str() {
            "protocol" => { let _ = u.set_scheme(v.trim_end_matches(':')); }
            "username" => { let _ = u.set_username(&v); }
            "password" => { let _ = u.set_password(Some(&v)); }
            "host" => match v.rsplit_once(':') {
                Some((h, p)) if p.parse::<u16>().is_ok() => { let _ = u.set_host(Some(h)); let _ = u.set_port(p.parse().ok()); }
                _ => { let _ = u.set_host(Some(&v)); }
            },
            "hostname" => { let _ = u.set_host(Some(&v)); }
            "port" => { let _ = u.set_port(v.parse().ok()); }
            "pathname" => u.set_path(&v),
            "search" => u.set_query(opt(&v, '?').as_deref()),
            "hash" => u.set_fragment(opt(&v, '#').as_deref()),
            _ => {}
        }
        OrBad(Some(url_parts(&u)))
    }))?;
    o.set("enc", Func::from(|s: String| Bytes(s.into_bytes())))?;
    o.set("dec", Func::from(|b: Raw, label: String| encoding_rs::Encoding::for_label(label.as_bytes()).unwrap_or(encoding_rs::UTF_8).decode(&b.0).0.into_owned()))?;
    o.set("rnd", Func::from(|k: f64| {
        let mut b = vec![0u8; k.clamp(0.0, 65536.0) as usize];
        unsafe { libc::getrandom(b.as_mut_ptr() as *mut _, b.len(), 0) };
        Bytes(b)
    }))?;
    o.set("sha", Func::from(|k: String, b: Raw| {
        use ring::digest::*;
        let a = match k.as_str() { "SHA-1" => &SHA1_FOR_LEGACY_USE_ONLY, "SHA-256" => &SHA256, "SHA-384" => &SHA384, "SHA-512" => &SHA512, _ => return OrBad(None) };
        OrBad(Some(Bytes(digest(a, &b.0).as_ref().to_vec())))
    }))?;
    // ---- network and storage
    f!("ck", |h| net::cookies(&h.url.borrow(), true));
    f!("sck", |h, s: String| net::set_cookie(&h.url.borrow(), &s, true));
    f!("net", |h, k: i32, m: String, u: String, heads: Vec<String>, b: Raw, creds: String| {
        let (w, page) = (h.wire.clone(), h.page);
        match h.ask(&m, &u, heads, b.0, &creds) {
            Ok((a, cross)) => {
                h.asks.borrow_mut().insert(k, a.cancel.clone());
                net::later(Kind::Fetch, Box::new(move || w.send(Msg::Js(page, k, careful(a, cross)))));
            }
            Err(e) => w.send(Msg::Js(page, k, Err(e))),
        }
    });
    f!("abort", |h, k: i32| if let Some(c) = h.asks.borrow_mut().remove(&k) { c.store(true, Relaxed) });
    {
        let h = host.clone();
        o.set("sync", Func::from(move |ctx: Ctx<'js>, m: String, u: String, hs: Vec<String>, b: Raw| -> rquickjs::Result<rquickjs::Array<'js>> {
            let r = h.ask(&m, &u, hs, b.0, "same-origin").and_then(|(a, c)| careful(a, c));
            h.started_at.set(Instant::now());
            let l = rquickjs::Array::new(ctx.clone())?;
            match r {
                Ok(r) => {
                    l.set(0, r.status)?;
                    l.set(1, r.url.to_string())?;
                    l.set(2, heads(&r.headers))?;
                    l.set(3, Bytes(r.body))?;
                }
                Err(e) => l.set(4, e)?,
            }
            Ok(l)
        }))?;
    }
    f!("sget", |h, k: String| {
        if k == "local" { std::fs::read_to_string(h.storage_file()).unwrap_or_default() }
        else { h.session.borrow().get(&h.url.borrow().origin().ascii_serialization()).cloned().unwrap_or_default() }
    });
    f!("sput", |h, k: String, v: String| {
        if k == "local" { net::save(h.storage_file(), v.as_bytes()) }
        else { h.session.borrow_mut().insert(h.url.borrow().origin().ascii_serialization(), v); }
    });
    // ---- facts
    o.set("root", num(Some(host.doc.borrow().root_node().id)))?;
    o.set("agent", net::AGENT)?;
    let lang = std::env::var("LANG").unwrap_or_default();
    let lang = lang.split('.').next().unwrap_or("").replace('_', "-");
    o.set("lang", if lang.len() == 5 { lang } else { "en-US".into() })?;
    o.set("tz", std::fs::read_to_string("/etc/timezone").map(|s| s.trim().to_string()).unwrap_or("UTC".into()))?;
    let v = host.view.get();
    o.set("screen", vec![v.0.max(1024), v.1.max(600)])?;
    let _ = Opt::<i32>(None);
    Ok(o)
}

impl Host {
    pub fn now(&self) -> Timestamp {
        Timestamp::from_duration(self.t0.elapsed())
    }
}

/// Promises and async functions that can go on.
pub fn jobs(ctx: &Ctx) {
    for _ in 0..50 {
        match ctx.drain_jobs() {
            Ok(()) => break,
            Err(e) => log(3, &e.to_string()),
        }
    }
}
