//! Ads, trackers and cookie banners: what is never fetched and what is never shown. The rules come
//! from the EasyList project, packed into one file that is searched where it lies, so that they
//! take next to no memory. See ads/pack.py for how the file is made.
use crate::net::{site, Kind};
use blitz_dom::{BaseDocument, NodeId};
use std::collections::HashSet;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::OnceLock;
use url::Url;

static DATA: &[u8] = include_bytes!("../assets/ads.bin");
pub static ON: AtomicBool = AtomicBool::new(true);
pub static COUNT: AtomicUsize = AtomicUsize::new(0);

const HOSTS: usize = 0; // 5 bytes of hash, 1: only for other sites
const WORDS: usize = 1; // a word's hash, where its rules are
const RULES: usize = 2;
const NAMES: usize = 3; // 6 bytes of hash of ".class" or "#id"
const KEYS: usize = 4; // a name's hash, where the selectors to try are
const TRY: usize = 5;
const SITES: usize = 6; // a site's hash, where its list is
const LISTS: usize = 7;
const TEXTS: usize = 8;

const FROM_HOST: u8 = 1;
const FROM_START: u8 = 2;
const TO_END: u8 = 4;
const OTHERS: u8 = 8;
const OWN: u8 = 16;
const SOME_SITES: u8 = 32;
const ALLOW: u8 = 64;

/// Boxes that are ads on any site, found by more than a class or an id.
const ALWAYS: &str = "[data-ad-slot],[data-ad-client],[data-ad-unit],[data-google-query-id],[id^='div-gpt-ad'],[id^='google_ads_'],[id^='taboola-'],[class^='adsbygoogle'],[data-testid='prism-ad-wrapper'],[data-ad-wrapper],[aria-label='Advertisement'],[aria-label='Pubblicità'],[id^='mrec-leaderboard-'],amp-ad,amp-embed[type='taboola'],amp-sticky-ad,iframe[src*='doubleclick.net'],iframe[src*='googlesyndication.com']";

fn part(k: usize) -> &'static [u8] {
    static P: OnceLock<[&'static [u8]; 9]> = OnceLock::new();
    P.get_or_init(|| {
        let mut at = 44;
        std::array::from_fn(|k| {
            let n = num(&DATA[8 + k * 4..]) as usize;
            at += n;
            &DATA[at - n..at]
        })
    })[k]
}

fn num(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

fn hash(parts: &[&[u8]]) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for c in parts.iter().flat_map(|p| p.iter()) {
        h = (h ^ *c as u64).wrapping_mul(0x100000001b3);
    }
    h = (h ^ h >> 32).wrapping_mul(0x9E3779B97F4A7C15);
    h ^ h >> 29
}

/// Binary search in a sorted table of (hash, place).
fn place(table: usize, h: u32) -> Option<usize> {
    let t = part(table);
    let (mut a, mut b) = (0, t.len() / 8);
    while a < b {
        let m = (a + b) / 2;
        let v = num(&t[m * 8..]);
        if v == h {
            return Some(num(&t[m * 8 + 4..]) as usize);
        }
        if v < h { a = m + 1 } else { b = m }
    }
    None
}

/// Is this whole host an ad server? 1: only when other sites use it.
fn host_rule(host: &str) -> Option<u8> {
    let h = (hash(&[host.as_bytes()]) & 0xff_ffff_ffff).to_be_bytes();
    let (t, h) = (part(HOSTS), &h[3..]);
    let (mut a, mut b) = (0, t.len() / 6);
    while a < b {
        let m = (a + b) / 2;
        let v = &t[m * 6..m * 6 + 5];
        if v == h {
            return Some(t[m * 6 + 5]);
        }
        if v < h { a = m + 1 } else { b = m }
    }
    None
}

/// The names under which a rule can mean this host: "www.google.it", "google.it", "it", "google.*", ...
fn names(host: &str) -> Vec<u32> {
    let mut l = vec![];
    let own = site(host);
    let tail = own.split_once('.').map_or("", |t| t.1);
    let mut h = host;
    loop {
        l.push(hash(&[h.as_bytes()]) as u32);
        if h.len() >= own.len() && !tail.is_empty() {
            l.push(hash(&[h[..h.len() - tail.len()].as_bytes(), b"*"]) as u32);
        }
        match h.split_once('.') {
            Some((_, r)) => h = r,
            None => return l,
        }
    }
}

/// The list of special rules for a host: hide (+), don't hide (-), no hiding at all (E), only what
/// is meant for this site (G), no blocking (A).
fn site_rules(host: &str, mut f: impl FnMut(u8, &'static str)) {
    let (lists, texts) = (part(LISTS), part(TEXTS));
    for h in names(host) {
        let Some(at) = place(SITES, h) else { continue };
        let n = u16::from_le_bytes([lists[at], lists[at + 1]]) as usize;
        for k in 0..n {
            let t = num(&lists[at + 2 + k * 4..]) as usize;
            let len = u16::from_le_bytes([texts[t], texts[t + 1]]) as usize;
            let s = std::str::from_utf8(&texts[t + 2..t + 2 + len]).unwrap_or(" ");
            f(s.as_bytes()[0], &s[1..]);
        }
    }
}

// ------------------------------------------------------------------ addresses

fn edge(c: u8) -> bool {
    !(c.is_ascii_alphanumeric() || b"_-.%".contains(&c))
}

/// Does this piece of a rule stand here? Gives the place after it.
fn stands(p: &[u8], u: &[u8], at: usize) -> Option<usize> {
    let mut j = at;
    for (k, &c) in p.iter().enumerate() {
        match u.get(j) {
            Some(&x) if c == x || c == b'^' && edge(x) => j += 1,
            None if c == b'^' && k + 1 == p.len() => return Some(j), // the end counts as an edge too
            _ => return None,
        }
    }
    Some(j)
}

fn find(p: &[u8], u: &[u8], from: usize) -> Option<usize> {
    if !p.contains(&b'^') {
        return Some(memchr::memmem::find(u.get(from..)?, p)? + from + p.len());
    }
    (from..=u.len()).find_map(|i| stands(p, u, i))
}

fn fits(p: &[u8], how: u8, u: &[u8], host: &Range<usize>) -> bool {
    let rest = |start: Option<usize>| -> bool {
        let mut at = start.unwrap_or(0);
        let mut fixed = start.is_some();
        let mut l = p.split(|&c| c == b'*').peekable();
        while let Some(s) = l.next() {
            if l.peek().is_none() && how & TO_END != 0 {
                let ends = |i: usize| i >= at && stands(s, u, i) == Some(u.len());
                return if fixed { ends(at) } else { u.len() >= s.len() && ends(u.len() - s.len()) || s.last() == Some(&b'^') && ends(u.len() + 1 - s.len()) };
            }
            let Some(e) = (if fixed { stands(s, u, at) } else { find(s, u, at) }) else { return false };
            (at, fixed) = (e, false);
        }
        true
    };
    if how & FROM_START != 0 {
        return rest(Some(0));
    }
    if how & FROM_HOST == 0 {
        return rest(None);
    }
    rest(Some(host.start)) || host.clone().any(|i| u[i] == b'.' && rest(Some(i + 1)))
}

/// Should this file not be fetched? `frame` is for pages inside the page.
pub fn blocked(url: &Url, page: Option<&Url>, kind: Kind, frame: bool) -> bool {
    if !ON.load(Relaxed) || kind == Kind::Page && !frame || !matches!(url.scheme(), "http" | "https") {
        return false;
    }
    let (Some(host), page) = (url.host_str(), page.and_then(|p| p.host_str()).unwrap_or("")) else { return false };
    let other = site(page) != site(host);
    let mut hit = false;
    let mut h = host;
    loop {
        // not when the page itself belongs to that host: then it's what the person came for
        let own = page == h || page.ends_with(h) && page[..page.len() - h.len()].ends_with('.');
        if !own && host_rule(h).is_some_and(|f| f == 0 || other) {
            hit = true;
            break;
        }
        match h.split_once('.') {
            Some((_, r)) if r.contains('.') => h = r,
            _ => break,
        }
    }
    let what = if frame { 32 } else { match kind { Kind::Script => 1, Kind::Image => 2, Kind::Css => 4, Kind::Fetch => 8, Kind::Font => 16, Kind::Page => 32 } };
    let low = url.as_str().to_ascii_lowercase();
    let u = low.as_bytes();
    let start = low.find("://").map_or(0, |i| i + 3);
    let start = low[start..].find('@').filter(|_| !url.username().is_empty()).map_or(start, |i| start + i + 1);
    let range = start..(start + host.len()).min(u.len());
    let here = names(page);
    let rules = part(RULES);
    // the rules of every word in the address, and those without a word
    let mut words: Vec<u32> = vec![0];
    for w in u.split(|c| !(c.is_ascii_alphanumeric() || *c == b'%')).filter(|w| !w.is_empty()) {
        let h = hash(&[w]) as u32;
        if !words.contains(&h) {
            words.push(h);
        }
    }
    let words: Vec<usize> = words.into_iter().filter_map(|w| place(WORDS, w)).collect();
    let any = |allow: bool| words.iter().any(|&at| {
        let n = u16::from_le_bytes([rules[at], rules[at + 1]]);
        let mut at = at + 2;
        (0..n).any(|_| {
            let (how, types, len) = (rules[at], rules[at + 1], rules[at + 2] as usize);
            let p = &rules[at + 3..at + 3 + len];
            at += 3 + len;
            let mut sites: &[u8] = &[];
            if how & SOME_SITES != 0 {
                let k = u16::from_le_bytes([rules[at], rules[at + 1]]) as usize;
                sites = &rules[at + 2..at + 2 + k * 4];
                at += 2 + k * 4;
            }
            if types & what == 0 || allow != (how & ALLOW != 0) || how & OTHERS != 0 && !other || how & OWN != 0 && other {
                return false;
            }
            if !sites.is_empty() {
                let has = |x: u32| sites.chunks_exact(4).any(|c| num(c) == x);
                let named = sites.chunks_exact(4).any(|c| num(c) & 1 == 0);
                if named && !here.iter().any(|h| has(h & !1)) || here.iter().any(|h| has(h | 1)) {
                    return false;
                }
            }
            fits(p, how, u, &range)
        })
    });
    let mut free = false;
    (hit || any(false)) && !any(true) && {
        site_rules(page, |k, _| free |= k == b'A');
        !free
    }
}

// ------------------------------------------------------------------ boxes

/// What to hide on one page.
pub struct Looks {
    page: Url,
    pub css: String,
    pub general: bool,
    keep: HashSet<u64>,
}

/// None: nothing is hidden on this site.
pub fn looks(url: &Url) -> Option<Looks> {
    let host = url.host_str().filter(|_| ON.load(Relaxed) && matches!(url.scheme(), "http" | "https"))?;
    let (mut l, mut off) = (Looks { page: url.clone(), css: String::new(), general: true, keep: HashSet::new() }, false);
    let mut hide: Vec<&str> = vec![];
    site_rules(host, |k, s| match k {
        b'+' => hide.push(s),
        b'-' => { l.keep.insert(hash(&[s.as_bytes()])); }
        b'G' => l.general = false,
        _ => off = true,
    });
    if off {
        return None;
    }
    // one rule each, so that one that isn't understood doesn't spoil the others
    for s in hide {
        if !l.keep.contains(&hash(&[s.as_bytes()])) {
            l.css += s;
            l.css += "{display:none!important}\n";
        }
    }
    if l.general {
        l.css += ALWAYS;
        l.css += "{display:none!important}";
    }
    Some(l)
}

impl Looks {
    /// What a class (.), id (#) or own tag means. 0: nothing, 1: hide it, else: rules to try.
    fn meaning(&self, kind: u8, name: &str) -> u32 {
        let h = hash(&[if kind == 0 { &[] } else { std::slice::from_ref(&kind) }, name.as_bytes()]);
        if self.keep.contains(&h) {
            return 0;
        }
        if kind != 0 {
            let t = part(NAMES);
            let k = &(h & 0xffff_ffff_ffff).to_be_bytes()[2..];
            let (mut a, mut b) = (0, t.len() / 6);
            while a < b {
                let m = (a + b) / 2;
                let v = &t[m * 6..m * 6 + 6];
                if v == k {
                    return 1;
                }
                if v < k { a = m + 1 } else { b = m }
            }
        }
        place(KEYS, h as u32).map_or(0, |p| p as u32 + 2)
    }

    /// Look at the elements that are new or have other classes, and hide those that are ads.
    pub fn check(&self, d: &mut BaseDocument) {
        for (n, m) in d.meh_fresh(|k, s| self.meaning(k, s)) {
            let hide = match m {
                1 => true,
                u32::MAX => d.get_node(n).and_then(|x| self.page.join(x.attr("src".into())?).ok()).is_some_and(|u| blocked(&u, Some(&self.page), Kind::Page, true)),
                _ => self.fits(d, n, m as usize - 2),
            };
            if !hide {
                continue;
            }
            d.meh_hide(n);
        }
    }

    fn fits(&self, d: &BaseDocument, n: NodeId, mut at: usize) -> bool {
        let t = part(TRY);
        let count = t[at];
        at += 1;
        (0..count).any(|_| {
            let len = u16::from_le_bytes([t[at], t[at + 1]]) as usize;
            let s = std::str::from_utf8(&t[at + 2..at + 2 + len]).unwrap_or("");
            at += 2 + len;
            !self.keep.contains(&hash(&[s.as_bytes()])) && d.meh_fits(n, s).unwrap_or(false)
        })
    }
}

/// Reads "kind address page" lines and says which are blocked, to compare with other blockers.
#[cfg(feature = "check")]
pub fn compare() {
    for l in std::io::stdin().lines().map_while(Result::ok) {
        let p: Vec<&str> = l.split('\t').collect();
        let (Ok(u), Ok(page)) = (Url::parse(p[1]), Url::parse(p[2])) else { println!("?"); continue };
        let k = match p[0] { "script" => Kind::Script, "image" => Kind::Image, "stylesheet" => Kind::Css, "font" => Kind::Font, _ => Kind::Fetch };
        println!("{}", blocked(&u, Some(&page), k, p[0] == "sub_frame") as u8);
    }
}
