//! MehLaunch: any site as if it were a program, with its own window, icon and cookies.
use crate::gfx::{rect, Face, Gfx};
use crate::net::{self, Ask, Kind};
use crate::paint;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::time::SystemTime;
use url::Url;

#[derive(Clone, Default, Debug)]
pub struct Site {
    pub id: String,
    pub name: String,
    pub url: String,
    pub color: Option<u32>, // the site's own, for the bar of its window
    pub ready: bool,        // name and icon have been looked up
    pub outside: bool,      // needs the big browser
}

#[derive(Clone)]
pub struct Mark {
    pub url: String,
    pub title: String,
    pub site: String,
}

#[derive(Default)]
pub struct Shelf {
    pub sites: Vec<Site>,
    pub marks: Vec<Mark>,
}

fn file() -> PathBuf {
    net::own_dir().join("launcher.json")
}

pub fn changed() -> Option<SystemTime> {
    file().metadata().ok()?.modified().ok()
}

pub fn dir(id: &str) -> PathBuf {
    net::own_dir().join("apps").join(id)
}

fn icon_file(id: &str) -> PathBuf {
    dir(id).join("icon.png")
}

impl Shelf {
    pub fn read() -> Shelf {
        let v: Value = std::fs::read(file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
        let s = |v: &Value, k: &str| v[k].as_str().unwrap_or("").to_string();
        let good = |id: &str| !id.is_empty() && id.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-');
        Shelf {
            sites: v["sites"].as_array().into_iter().flatten().map(|x| Site { id: s(x, "id"), name: s(x, "name"), url: s(x, "url"), color: x["color"].as_u64().map(|c| c as u32), ready: x["ready"].as_bool().unwrap_or(false), outside: x["outside"].as_bool().unwrap_or(false) }).filter(|x| good(&x.id)).collect(),
            marks: v["marks"].as_array().into_iter().flatten().map(|x| Mark { url: s(x, "url"), title: s(x, "title"), site: s(x, "site") }).collect(),
        }
    }

    pub fn site(&self, id: &str) -> Option<&Site> {
        self.sites.iter().find(|s| s.id == id)
    }

    /// Put a link on the shelf. Gives its id, and whether it's new.
    pub fn add(&mut self, url: &Url) -> (String, bool) {
        let same = |a: &str| a.trim_end_matches('/') == url.as_str().trim_end_matches('/');
        if let Some(s) = self.sites.iter().find(|s| same(&s.url)) {
            return (s.id.clone(), false);
        }
        let host = url.host_str().unwrap_or("site").trim_start_matches("www.").to_string();
        let slug: String = host.chars().map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' }).collect();
        let slug = slug.trim_matches('-').to_string();
        let id = (1..).map(|n| if n == 1 { slug.clone() } else { format!("{slug}-{n}") }).find(|i| self.site(i).is_none()).unwrap();
        self.sites.push(Site { id: id.clone(), name: host, url: url.to_string(), color: None, ready: false, outside: needs_more(url) && crate::big_browser().is_some() });
        (id, true)
    }
}

/// Sites that MehBrowse can't do: their text boxes, calls or copy protection need a big browser.
fn needs_more(u: &Url) -> bool {
    let h = u.host_str().unwrap_or("").trim_start_matches("www.");
    ["claude.ai", "chatgpt.com", "gemini.google.com", "discord.com", "web.whatsapp.com", "web.telegram.org", "messenger.com", "mail.google.com",
        "docs.google.com", "drive.google.com", "meet.google.com", "teams.microsoft.com", "netflix.com", "open.spotify.com", "primevideo.com", "disneyplus.com"].contains(&h)
}

/// Change the shelf. Several windows can do that, one after the other.
pub fn change<T>(f: impl FnOnce(&mut Shelf) -> T) -> T {
    let _ = std::fs::create_dir_all(net::own_dir());
    let lock = std::fs::File::create(net::own_dir().join("launcher.lock")).ok();
    if let Some(l) = &lock {
        unsafe { libc::flock(l.as_raw_fd(), libc::LOCK_EX) };
    }
    let mut s = Shelf::read();
    let r = f(&mut s);
    let sites: Vec<Value> = s.sites.iter().map(|x| json!({"id": x.id, "name": x.name, "url": x.url, "color": x.color, "ready": x.ready, "outside": x.outside})).collect();
    let marks: Vec<Value> = s.marks.iter().map(|x| json!({"url": x.url, "title": x.title, "site": x.site})).collect();
    net::save(file(), json!({"sites": sites, "marks": marks}).to_string().as_bytes());
    r
}

/// All links in a piece of text: one address, a list of them, or a file with bookmarks.
pub fn links_in(text: &str) -> Vec<Url> {
    let mut l: Vec<Url> = vec![];
    for w in text.split(|c: char| c.is_whitespace() || "\"'<>()[]{}|\\^`".contains(c)) {
        let w = w.trim_matches([',', ';', '.', '!']);
        let at = w.find("https://").or(w.find("http://"));
        let full = match at {
            Some(i) => w[i..].to_string(),
            None => {
                let host = w.split(['/', '?', '#']).next().unwrap_or("");
                let end = host.rsplit('.').next().unwrap_or("");
                if !host.contains('.') || host.contains('@') || end.len() < 2 || !end.chars().all(|c| c.is_alphabetic()) {
                    continue;
                }
                format!("https://{w}")
            }
        };
        let Ok(u) = Url::parse(&full) else { continue };
        if u.host_str().is_some_and(|h| h.contains('.') || h == "localhost") && !l.contains(&u) && l.len() < 200 {
            l.push(u);
        }
    }
    l
}

// ------------------------------------------------------------------ name and icon

/// The attributes of every <name ...> in the first part of a page.
fn tags(html: &str, name: &str) -> Vec<HashMap<String, String>> {
    let low = html.to_ascii_lowercase();
    let open = format!("<{name}");
    let mut out = vec![];
    let mut at = 0;
    while let Some(i) = low[at..].find(&open) {
        at += i + open.len();
        let b = html.as_bytes();
        let mut m = HashMap::new();
        let mut j = at;
        if !b.get(j).is_some_and(|c| c.is_ascii_whitespace() || *c == b'>' || *c == b'/') {
            continue;
        }
        while j < b.len() && b[j] != b'>' {
            if b[j].is_ascii_whitespace() || b[j] == b'/' {
                j += 1;
                continue;
            }
            let k = j;
            while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'=' && b[j] != b'>' {
                j += 1;
            }
            let key = low[k..j].to_string();
            while j < b.len() && b[j].is_ascii_whitespace() {
                j += 1;
            }
            let mut v = String::new();
            if b.get(j) == Some(&b'=') {
                j += 1;
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                let q = b.get(j).copied().filter(|c| *c == b'"' || *c == b'\'');
                let k = j + q.is_some() as usize;
                j = k;
                while j < b.len() && match q { Some(q) => b[j] != q, None => !b[j].is_ascii_whitespace() && b[j] != b'>' } {
                    j += 1;
                }
                v = plain(&html[k..j]);
                j += q.is_some() as usize;
            } else if j == k {
                j += 1;
            }
            m.entry(key).or_insert(v);
        }
        at = j.min(html.len());
        out.push(m);
    }
    out
}

/// Text without &amp; and friends.
fn plain(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out += &rest[..i];
        rest = &rest[i..];
        let end = rest.char_indices().take(10).find(|c| c.1 == ';').map(|c| c.0);
        let c = end.and_then(|e| {
            let n = &rest[1..e];
            match n {
                "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" => Some('\''), "nbsp" => Some(' '), "ndash" => Some('–'),
                "mdash" => Some('—'), "middot" => Some('·'), "bull" => Some('•'), "raquo" => Some('»'), "laquo" => Some('«'),
                "egrave" => Some('è'), "eacute" => Some('é'), "agrave" => Some('à'), "ograve" => Some('ò'), "ugrave" => Some('ù'), "igrave" => Some('ì'),
                _ => {
                    let n = n.strip_prefix('#')?;
                    let v = match n.strip_prefix(['x', 'X']) { Some(h) => u32::from_str_radix(h, 16), None => n.parse() };
                    v.ok().and_then(char::from_u32)
                }
            }
        });
        match c {
            Some(c) => { out.push(c); rest = &rest[end.unwrap() + 1..]; }
            None => { out.push('&'); rest = &rest[1..]; }
        }
    }
    (out + rest).split_whitespace().collect::<Vec<_>>().join(" ")
}

/// "Home | BBC News" on bbc.co.uk -> "BBC News"
fn short_name(title: &str, host: &str, front: bool) -> String {
    let own = net::site(host).split('.').next().unwrap_or("").to_lowercase();
    let mut parts = vec![title];
    for sep in [" | ", " - ", " – ", " — ", " · ", " • ", " :: ", " » ", " / ", ": "] {
        parts = parts.into_iter().flat_map(|p| p.split(sep)).collect();
    }
    let parts: Vec<&str> = parts.into_iter().map(|p| p.trim()).filter(|p| !p.is_empty()).collect();
    let bare = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let own = bare(&own);
    let brand = parts.iter().filter(|p| { let b = bare(p); !own.is_empty() && (b.contains(&own) || b.len() > 2 && own.contains(&b)) }).min_by_key(|p| p.chars().count());
    const EMPTY: [&str; 16] = ["home", "homepage", "welcome", "index", "start", "mainpage", "frontpage", "login", "benvenuto", "benvenuti", "paginaprincipale", "accueil", "startseite", "inicio", "blog", "news"];
    let first = parts.iter().find(|p| !EMPTY.contains(&bare(p).as_str())).or(parts.first());
    let s = if front { brand.or(first) } else { first };
    s.unwrap_or(&host).to_string()
}

fn cut(s: &str, most: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= most {
        return s.to_string();
    }
    let t: String = s.chars().take(most).collect();
    let t = t.rsplit_once(' ').filter(|p| p.0.chars().count() > most / 2).map_or(t.clone(), |p| p.0.to_string());
    format!("{}…", t.trim_end_matches([',', '.', ':', ' ']))
}

fn color(s: &str) -> Option<u32> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix('#') {
        let v = u32::from_str_radix(h, 16).ok()?;
        return match h.len() {
            3 => Some((v >> 8 & 15) * 0x110000 | (v >> 4 & 15) * 0x1100 | (v & 15) * 0x11),
            6 => Some(v),
            8 => Some(v >> 8),
            _ => None,
        };
    }
    let n = s.strip_prefix("rgb(").or(s.strip_prefix("rgba("))?;
    let l: Vec<u32> = n.trim_end_matches(')').split([',', ' ', '/']).filter_map(|p| p.trim().parse::<u32>().ok()).take(3).collect();
    (l.len() == 3 && l.iter().all(|v| *v < 256)).then(|| l[0] << 16 | l[1] << 8 | l[2])
}

fn side(sizes: &str) -> u32 {
    sizes.split_whitespace().filter_map(|s| s.to_ascii_lowercase().split('x').next()?.parse().ok()).max().unwrap_or(0)
}

/// Ask the site for its name, colour and icon, and remember them.
pub fn look_up(id: &str) -> bool {
    let Some(s) = Shelf::read().site(id).cloned() else { return false };
    let Ok(url) = Url::parse(&s.url) else { return false };
    let get = |u: Url, k: Kind, page: Option<Url>| net::fetch(&Ask::get(k, u, page, Default::default())).ok().filter(|r| r.status == 200 && !r.body.is_empty());
    // some sites show their pages only to browsers they know, their icons are there for everyone
    let page = net::fetch(&Ask::get(Kind::Page, url.clone(), None, Default::default())).ok();
    let there = page.is_some();
    let (mut name, mut tint) = (String::new(), None);
    let mut icons: Vec<(u32, Url)> = vec![];
    let at = page.as_ref().map_or(url.clone(), |p| p.url.clone());
    // the link leads to the site itself, not to a page in it (the site may send visitors to its login page)
    let front = [&url, &at].iter().any(|u| u.path().len() < 2 && u.query().is_none());
    if let Some(p) = page.filter(|p| p.status == 200 && p.kind().contains("html")) {
        let t = p.text();
        let mut e = t.len().min(400_000);
        while !t.is_char_boundary(e) {
            e -= 1;
        }
        let t = &t[..e];
        let base = tags(t, "base").first().and_then(|b| at.join(b.get("href")?).ok()).unwrap_or(at.clone());
        let metas = tags(t, "meta");
        let meta = |n: &str| metas.iter().find(|m| m.get("name").or(m.get("property")).is_some_and(|k| k.eq_ignore_ascii_case(n))).and_then(|m| m.get("content")).filter(|c| !c.trim().is_empty()).cloned();
        let title = {
            let low = t.to_ascii_lowercase();
            low.find("<title").and_then(|i| { let a = i + low[i..].find('>')? + 1; Some(plain(&t[a..a + low[a..].find("</title")?])) }).unwrap_or_default()
        };
        let host = at.host_str().unwrap_or("");
        if front {
            name = meta("apple-mobile-web-app-title").or(meta("application-name")).or(meta("og:site_name")).filter(|n| n.chars().count() < 28).unwrap_or_default();
        }
        if name.is_empty() {
            name = short_name(&meta("og:title").filter(|_| !front).unwrap_or(title), host, front);
        }
        tint = meta("theme-color").and_then(|c| color(&c));
        for l in tags(t, "link") {
            let (Some(rel), Some(href)) = (l.get("rel").map(|r| r.to_ascii_lowercase()), l.get("href").filter(|h| !h.is_empty())) else { continue };
            let Ok(u) = base.join(href) else { continue };
            let size = l.get("sizes").map_or(0, |s| side(s));
            let svg = u.path().ends_with(".svg") || l.get("type").is_some_and(|t| t.contains("svg"));
            let score = if rel.contains("apple-touch-icon") { 300 + size.min(200) }
                else if rel.split(' ').any(|r| r == "icon") { if svg { 290 } else if size >= 64 { 200 + (size.min(256) / 4) } else { 100 + size } }
                else { continue };
            icons.push((score, u));
        }
        if !icons.iter().any(|i| i.0 >= 200) {
            // the bigger icons may be in the site's manifest
            let m = tags(t, "link").into_iter().find(|l| l.get("rel").is_some_and(|r| r.eq_ignore_ascii_case("manifest"))).and_then(|l| base.join(l.get("href")?).ok());
            if let Some((r, u)) = m.and_then(|u| Some((get(u.clone(), Kind::Fetch, Some(at.clone()))?, u))) {
                let v: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
                for i in v["icons"].as_array().into_iter().flatten() {
                    if let Some(u) = i["src"].as_str().and_then(|s| u.join(s).ok()) {
                        let k = side(i["sizes"].as_str().unwrap_or(""));
                        icons.push((if (64..=300).contains(&k) { 250 } else { 210 }, u));
                    }
                }
            }
        }
    }
    for (score, p) in [(150, "/apple-touch-icon.png"), (90, "/favicon.ico")] {
        if let (Ok(u), true) = (at.join(p), there) {
            icons.push((score, u));
        }
    }
    icons.sort_by_key(|i| std::cmp::Reverse(i.0));
    let mut seen = vec![];
    icons.retain(|i| !seen.contains(&i.1) && { seen.push(i.1.clone()); true });
    let pic = icons.into_iter().take(7).find_map(|(_, u)| {
        let r = if u.scheme() == "data" { net::fetch(&Ask::get(Kind::Image, u, Some(at.clone()), Default::default())).ok()? } else { get(u, Kind::Image, Some(at.clone()))? };
        decode(&r.body)
    });
    if name.trim().is_empty() && there && front {
        // "claude.ai" -> "Claude"
        let own = net::site(url.host_str().unwrap_or("")).split('.').next().unwrap_or("");
        name = own.chars().next().map_or(String::new(), |c| c.to_uppercase().chain(own.chars().skip(1)).collect());
    }
    let name = if name.trim().is_empty() { s.name.clone() } else { cut(&name, 34) };
    let icon = match pic {
        Some((w, h, px)) => compose(w, h, &px),
        None => letter(&name, &url),
    };
    if there || !icon_file(id).exists() {
        save_icon(id, &icon);
    }
    change(|l| {
        if let Some(x) = l.sites.iter_mut().find(|x| x.id == id) {
            if x.name == s.name {
                x.name = name; // unless it was given another one in the meantime
            }
            (x.color, x.ready) = (tint.or(x.color), there);
        }
    });
    there
}

pub const SIDE: usize = 64;

/// A picture as pixels with the colours already multiplied by how solid they are.
fn decode(b: &[u8]) -> Option<(usize, usize, Vec<u32>)> {
    let head = String::from_utf8_lossy(&b[..b.len().min(2000)]).to_ascii_lowercase();
    if head.contains("<svg") {
        let tree = anyrender_svg::usvg::Tree::from_data(b, &Default::default(), &Default::default()).ok()?;
        let k = 128.0 / tree.size().width().max(tree.size().height()) as f64;
        let (w, h) = ((tree.size().width() as f64 * k) as i32, (tree.size().height() as f64 * k) as i32);
        if w < 1 || h < 1 {
            return None;
        }
        let mut px = vec![0u32; (w * h) as usize];
        let mut cache = paint::Cache::default();
        let mut p = unsafe { paint::Painter::new(px.as_mut_ptr(), w as usize, w, h, paint::IRect::new(0, 0, w, h), &mut cache) };
        anyrender_svg::render_svg_tree(&mut p, &tree, kurbo::Affine::scale(k));
        drop(p);
        return px.iter().any(|p| p >> 24 > 0).then_some((w as usize, h as usize, px));
    }
    let mut r = image::ImageReader::new(std::io::Cursor::new(b)).with_guessed_format().ok()?;
    let mut lim = image::Limits::default();
    (lim.max_image_width, lim.max_image_height, lim.max_alloc) = (Some(2048), Some(2048), Some(24 << 20));
    r.limits(lim);
    let i = r.decode().ok()?.into_rgba8();
    let (w, h) = (i.width() as usize, i.height() as usize);
    let px: Vec<u32> = i.pixels().map(|p| {
        let a = p.0[3] as u32;
        let m = |c: u8| (c as u32 * a + 127) / 255;
        a << 24 | m(p.0[0]) << 16 | m(p.0[1]) << 8 | m(p.0[2])
    }).collect();
    (w > 1 && h > 1 && px.iter().any(|p| p >> 24 > 0)).then_some((w, h, px))
}

/// Make a picture smaller (or bigger), every new pixel is the average of what it covers.
pub fn resize(w: usize, h: usize, px: &[u32], tw: usize, th: usize) -> Vec<u32> {
    let mut out = vec![0u32; tw * th];
    let (sx, sy) = (w as f32 / tw as f32, h as f32 / th as f32);
    for y in 0..th {
        for x in 0..tw {
            let (x0, y0) = (x as f32 * sx, y as f32 * sy);
            let (x1, y1) = ((x0 + sx.max(1.0)).min(w as f32), (y0 + sy.max(1.0)).min(h as f32));
            let (mut c, mut n) = ([0f32; 4], 0f32);
            for yy in y0 as usize..(y1.ceil() as usize).min(h) {
                let wy = (y1.min(yy as f32 + 1.0) - y0.max(yy as f32)).max(0.0);
                for xx in x0 as usize..(x1.ceil() as usize).min(w) {
                    let k = wy * (x1.min(xx as f32 + 1.0) - x0.max(xx as f32)).max(0.0);
                    let p = px[yy * w + xx];
                    for (i, c) in c.iter_mut().enumerate() {
                        *c += (p >> (24 - i * 8) & 255) as f32 * k;
                    }
                    n += k;
                }
            }
            out[y * tw + x] = c.iter().fold(0, |v, c| v << 8 | (c / n.max(1e-6) + 0.5) as u32);
        }
    }
    out
}

/// How much of a pixel lies inside a square with round corners, 0 to 255.
fn inside(x: usize, y: usize, r: f32) -> u32 {
    let e = SIDE as f32 / 2.0 - r;
    let (dx, dy) = (((x as f32 + 0.5 - SIDE as f32 / 2.0).abs() - e).max(0.0), ((y as f32 + 0.5 - SIDE as f32 / 2.0).abs() - e).max(0.0));
    ((r + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0) * 255.0) as u32
}

fn times(p: u32, a: u32) -> u32 {
    (0..4).fold(0, |v, i| v | ((p >> (i * 8) & 255) * a + 127) / 255 << (i * 8))
}

fn plate(c: u32) -> Vec<u32> {
    (0..SIDE * SIDE).map(|i| times(0xff00_0000 | c, inside(i % SIDE, i / SIDE, 14.0))).collect()
}

/// All icons get the same size and a shape that stands out from the dark background.
fn compose(w: usize, h: usize, px: &[u32]) -> Vec<u32> {
    let clear = px.iter().filter(|p| *p >> 24 < 200).count() as f32 / px.len() as f32;
    let big = w.min(h) >= 57;
    if big && clear < 0.25 && w == h {
        // it fills its square, or has a shape of its own
        let s = resize(w, h, px, SIDE, SIDE);
        return if clear > 0.02 { s } else { s.iter().enumerate().map(|(i, p)| times(*p, inside(i % SIDE, i / SIDE, 14.0))).collect() };
    }
    let most = if w.max(h) <= 24 { w.max(h) * 2 } else { w.max(h).min(46) };
    let (tw, th) = ((w * most / w.max(h)).max(1), (h * most / w.max(h)).max(1));
    let s = resize(w, h, px, tw, th);
    let (mut light, mut n) = (0.0, 0.0);
    for p in s.iter().filter(|p| *p >> 24 > 60) {
        let a = (p >> 24) as f32;
        light += ((p >> 16 & 255) as f32 * 0.3 + (p >> 8 & 255) as f32 * 0.59 + (p & 255) as f32 * 0.11) / a;
        n += 1.0;
    }
    let mut out = plate(if light / f32::max(n, 1.0) > 0.86 { 0x4a3f5e } else { 0xf6f3fa });
    let (ox, oy) = ((SIDE - tw) / 2, (SIDE - th) / 2);
    for y in 0..th {
        for x in 0..tw {
            let (s, d) = (s[y * tw + x], &mut out[(y + oy) * SIDE + x + ox]);
            *d = s.wrapping_add(times(*d, 255 - (s >> 24)));
        }
    }
    out
}

/// For sites without an icon: their first letter.
fn letter(name: &str, url: &Url) -> Vec<u32> {
    let host = url.host_str().unwrap_or("");
    let k = host.bytes().fold(7u32, |h, c| h.wrapping_mul(31).wrapping_add(c as u32));
    let c = [0xd95f4b, 0x3f8f6b, 0x4a78c8, 0x9a5cc6, 0xc7862b, 0x2f8f9c, 0xb8487f, 0x6b7a3a][k as usize % 8];
    let mut px = vec![0xff00_0000 | c; SIDE * SIDE];
    let mut g = Gfx::new();
    (g.px, g.w, g.h) = (px.as_mut_ptr(), SIDE as i32, SIDE as i32);
    g.clip = rect(0, 0, SIDE as i32, SIDE as i32);
    let s = name.chars().find(|c| c.is_alphanumeric()).unwrap_or('?').to_uppercase().to_string();
    let f = Face(true, 36);
    let w = g.width(f, &s);
    g.text(f, (SIDE as i32 - w) / 2, 9, &s, 0xffffffff);
    px.iter().enumerate().map(|(i, p)| times(*p, inside(i % SIDE, i / SIDE, 14.0))).collect()
}

fn save_icon(id: &str, px: &[u32]) {
    let _ = std::fs::create_dir_all(dir(id));
    net::save(icon_file(id), &png(px));
}

fn png(px: &[u32]) -> Vec<u8> {
    use image::ImageEncoder;
    let mut rgba = Vec::with_capacity(px.len() * 4);
    for p in px {
        let a = p >> 24;
        let c = |v: u32| if a == 0 { 0 } else { ((v & 255) * 255 / a).min(255) as u8 };
        rgba.extend([c(p >> 16), c(p >> 8), c(*p), a as u8]);
    }
    let mut out = vec![];
    let _ = image::codecs::png::PngEncoder::new(&mut out).write_image(&rgba, SIDE as u32, SIDE as u32, image::ExtendedColorType::Rgba8);
    out
}

/// The icon as the window manager wants it: width, height and pixels, in a few sizes.
pub fn window_icon(id: &str) -> Vec<u32> {
    let own = include_bytes!("../assets/mehlaunch.png");
    let b = if id.is_empty() { own.to_vec() } else { std::fs::read(icon_file(id)).unwrap_or_default() };
    let Some((w, h, px)) = decode(&b) else { return vec![] };
    let mut out = vec![];
    for s in [16, 32, 48] {
        out.extend([s as u32, s as u32]);
        out.extend(resize(w, h, &px, s, s).iter().map(|p| {
            let a = p >> 24;
            let c = |v: u32| if a == 0 { 0 } else { ((v & 255) * 255 / a).min(255) };
            a << 24 | c(p >> 16) << 16 | c(p >> 8) << 8 | c(*p)
        }));
    }
    out
}

// ------------------------------------------------------------------ menu and desktop

fn entry(name: &str, comment: &str, exec: &str, icon: &str, class: &str) -> String {
    let clean = |s: &str| s.replace(['\n', '\r', '\\'], " ");
    format!("[Desktop Entry]\nType=Application\nName={}\nComment={}\nExec={exec}\nIcon={icon}\nCategories=Network;\nStartupWMClass={class}\n", clean(name), clean(comment))
}

fn write_entry(f: PathBuf, text: &str) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(d) = f.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    std::fs::write(&f, text).map_err(|e| e.to_string())?;
    let _ = std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o755));
    Ok(())
}

fn me() -> String {
    crate::me().display().to_string()
}

fn menu_file(id: &str) -> PathBuf {
    crate::home().join(".local/share/applications").join(format!("mehapp-{id}.desktop"))
}

/// The shortcut on the desktop is found by what it starts, its name follows the site's name.
fn desk_files(id: &str) -> Vec<PathBuf> {
    let start = format!("--app={id}\n");
    std::fs::read_dir(crate::user_dir("DESKTOP", "Desktop")).into_iter().flatten().flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "desktop") && std::fs::read_to_string(p).is_ok_and(|t| t.contains(&start))).collect()
}

pub fn on_desktop(id: &str) -> bool {
    !desk_files(id).is_empty()
}

pub fn to_desktop(s: &Site) -> Result<(), String> {
    let text = entry(&s.name, if s.outside { "Opens in Firefox" } else { "Opens in its own window, without ads" }, &format!("\"{}\" --app={}", me(), s.id), &icon_file(&s.id).display().to_string(), &format!("mehapp-{}", s.id));
    let _ = write_entry(menu_file(&s.id), &text);
    for f in desk_files(&s.id) {
        let _ = std::fs::remove_file(f);
    }
    let name: String = s.name.chars().map(|c| if c.is_alphanumeric() || " ._-".contains(c) { c } else { ' ' }).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches('.').to_string();
    let desk = crate::user_dir("DESKTOP", "Desktop");
    let free = (1..).map(|n| desk.join(if n == 1 { format!("{name}.desktop") } else { format!("{name} {n}.desktop") })).find(|p| !p.exists()).unwrap();
    write_entry(free, &text)
}

pub fn off_desktop(id: &str) {
    for f in desk_files(id).into_iter().chain([menu_file(id)]) {
        let _ = std::fs::remove_file(f);
    }
}

pub fn remove(id: &str) {
    off_desktop(id);
    let _ = std::fs::remove_dir_all(dir(id));
    let _ = std::fs::remove_dir_all(net::cache_dir().join(format!("shots-{id}")));
    change(|l| {
        l.sites.retain(|s| s.id != id);
        l.marks.retain(|m| m.site != id);
    });
}

/// Set up MehLaunch itself: its command, and its place in the menu and on the desktop.
pub fn install() -> Result<(), String> {
    let icon = net::own_dir().join("mehlaunch.png");
    net::save(icon.clone(), include_bytes!("../assets/mehlaunch.png"));
    let bin = crate::me();
    let link = bin.with_file_name("mehlaunch");
    let _ = std::fs::remove_file(&link);
    let _ = std::os::unix::fs::symlink(bin.file_name().unwrap_or_default(), &link);
    let text = entry("MehLaunch", "Turns any site into an app without ads", &format!("\"{}\" --launcher", me()), &icon.display().to_string(), "mehlaunch");
    write_entry(crate::home().join(".local/share/applications/mehlaunch.desktop"), &text)?;
    write_entry(crate::user_dir("DESKTOP", "Desktop").join("mehlaunch.desktop"), &text)
}

// ------------------------------------------------------------------ the window

fn html(s: &str) -> String {
    crate::html(s).replace('\'', "&#39;")
}

fn icon_src(id: &str) -> String {
    const L: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let b = std::fs::read(icon_file(id)).unwrap_or_default();
    let mut s = String::from("data:image/png;base64,");
    for c in b.chunks(3) {
        let v = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            s.push(if i <= c.len() { L[(v >> (18 - 6 * i) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

const LOOK: &str = "<style>
body{margin:0;background:#201b29;color:#f1ecf6;font:14px sans-serif}
a{text-decoration:none;color:#f2b632}
.top{display:flex;align-items:center;padding:18px 22px 12px}
h1{font-size:22px;margin:0 22px 0 0;white-space:nowrap}h1 b{color:#f2b632}
form{display:flex;flex:1;margin:0}
input{flex:1;min-width:0;background:#3a3149;color:#f1ecf6;border:1px solid #6a5a8c;padding:9px 12px;font-size:15px;border-radius:6px;margin-right:8px}
input:focus{outline:none;border-color:#f2b632}
button{background:#f2b632;color:#201b29;border:0;padding:9px 22px;font-size:15px;font-weight:bold;border-radius:6px}
.all{display:flex;flex-wrap:wrap;padding:4px 14px}
.t{position:relative;width:118px;height:126px;border-radius:10px;margin:2px}
.t:hover{background:#30293d}
.o{display:block;height:114px;padding-top:12px;text-align:center;color:#f1ecf6}
.o img{display:block;width:64px;height:64px;margin:0 auto 8px}
.o i{display:block;width:64px;height:64px;margin:0 auto 8px;border-radius:14px;background:#3a3149}
.o span{display:block;height:32px;overflow:hidden;padding:0 6px;font-size:13px;line-height:16px}
.m{position:absolute;right:2px;top:0;padding:2px 8px 6px;font-size:16px;color:#8f849f}
.m:hover{color:#f2b632}
h2{font-size:14px;color:#b0a5c0;margin:16px 24px 6px;font-weight:normal}
.b{display:flex;align-items:center;margin:0 18px;padding:5px 6px;border-radius:6px}.b:hover{background:#30293d}
.b img{width:20px;height:20px;margin-right:10px}.b a{color:#f1ecf6}.b .g{flex:1;overflow:hidden;white-space:nowrap}.b .x{color:#8f849f;padding:0 8px}
p{margin:14px 24px;color:#b0a5c0;line-height:21px}.q a{display:inline-block;background:#30293d;border-radius:14px;padding:4px 14px;margin:0 8px 8px 0}
</style>";

/// What the MehLaunch window shows. `typed` is what's in the box at the moment.
pub fn page(s: &Shelf, typed: &str, marks: usize) -> String {
    let mut h = format!("<title>MehLaunch</title>{LOOK}<div class=top><h1><b>:|</b> MehLaunch</h1><form action='meh:add'><input name=u id=box autocomplete=off placeholder='Paste a link here' value='{}'><button>Add</button></form></div>", html(typed));
    if s.sites.is_empty() {
        h += "<p>Paste any link and press Enter. The site gets a tile here and opens in its own window, like an app. Ads, trackers and cookie banners are blocked in all of them.</p><p class=q>";
        for (n, u) in [("Wikipedia", "https://www.wikipedia.org/"), ("Hacker News", "https://news.ycombinator.com/"), ("Old Reddit", "https://old.reddit.com/"), ("Luanti", "https://www.luanti.org/"), ("CNN Lite", "https://lite.cnn.com/")] {
            h += &format!("<a href='meh:add?u={}'>+ {n}</a>", crate::enc(u));
        }
        if marks > 0 {
            h += &format!("<a href='meh:import'>+ My {marks} MehBrowse bookmark{}</a>", if marks > 1 { "s" } else { "" });
        }
        return h + "</p>";
    }
    h += "<div class=all>";
    for x in &s.sites {
        let pic = if icon_file(&x.id).exists() { format!("<img src='{}'>", icon_src(&x.id)) } else { "<i></i>".into() };
        h += &format!("<div class=t><a class=o href='meh:open?{0}'>{pic}<span>{1}</span></a><a class=m href='meh:menu?{0}'>⋯</a></div>", x.id, html(&x.name));
    }
    h += "</div>";
    if !s.marks.is_empty() {
        h += "<h2>Bookmarks</h2>";
        for (i, m) in s.marks.iter().enumerate() {
            h += &format!("<div class=b><img src='{}'><a class=g href='meh:mark?{i}'>{}</a><a class=x href='meh:unmark?{i}'>×</a></div>", icon_src(&m.site), html(&cut(&m.title, 90)));
        }
    }
    h + "<p>&nbsp;</p>"
}
