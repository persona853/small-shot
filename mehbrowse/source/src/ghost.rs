//! Pictures of pages as they looked last time. The next visit shows the picture at once, with
//! working links, until the real page is ready.
use crate::net;
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::SystemTime;

pub struct Ghost {
    pub w: usize,
    pub h: usize,
    pub nodes: usize, // how much there was on the page
    pub links: Vec<([i32; 4], String)>,
    pub age: u64,     // seconds
    data: Vec<u8>,
    skip: usize,
}

const MOST: usize = 150;
const MOST_BYTES: u64 = 24 << 20;

fn dir() -> PathBuf {
    net::cache_dir().join(net::APP.get().map_or("shots".into(), |a| format!("shots-{a}")))
}

fn file(url: &str) -> PathBuf {
    let bare = url.split('#').next().unwrap();
    let h = ring::digest::digest(&ring::digest::SHA256, bare.as_bytes());
    dir().join(h.as_ref()[..12].iter().map(|b| format!("{b:02x}")).collect::<String>())
}

/// The picture of an address, if there is one that fits the window.
pub fn find(url: &str, w: i32, h: i32, zoom: f32) -> Option<Ghost> {
    let read = |url: &str| {
        let data = std::fs::read(file(url)).ok()?;
        let skip = data.iter().position(|&c| c == b'\n')? + 1;
        let j: Value = serde_json::from_slice(&data[..skip]).ok()?;
        Some((data, skip, j))
    };
    let (mut data, mut skip, mut j) = read(url)?;
    let to = j["to"].as_str().map(String::from);
    if let Some(to) = &to {
        (data, skip, j) = read(to)?;
    }
    let url = to.as_deref().unwrap_or(url);
    let n = |k: &str| j[k].as_i64().unwrap_or(-1);
    if n("w") != w as i64 || n("h") != h as i64 || n("zoom") != (zoom * 100.0).round() as i64 || j["url"].as_str() != url.split('#').next() {
        return None;
    }
    let links = j["links"].as_array()?.iter().filter_map(|l| {
        let v = |k: usize| l[k].as_i64().map(|v| v as i32);
        Some(([v(0)?, v(1)?, v(2)?, v(3)?], l[4].as_str()?.to_string()))
    }).collect();
    Some(Ghost { w: w as usize, h: h as usize, nodes: n("nodes").max(0) as usize, links, age: net::now().saturating_sub(n("time").max(0) as u64), data, skip })
}

/// Keep how a page looks now. 'px' is the first of h rows with 'stride' pixels each.
pub unsafe fn keep(url: &str, px: *const u32, stride: usize, w: usize, h: usize, zoom: f32, nodes: usize, links: &[([i32; 4], String)]) {
    let l: Vec<Value> = links.iter().map(|(r, u)| json!([r[0], r[1], r[2], r[3], u])).collect();
    let j = json!({"url": url.split('#').next(), "w": w, "h": h, "zoom": (zoom * 100.0).round() as i64, "nodes": nodes, "time": net::now(), "links": l});
    let mut out = j.to_string().into_bytes();
    out.push(b'\n');
    out.reserve(200 << 10);
    pack(px, stride, w, h, &mut out);
    net::save(file(url), &out);
}

/// This address leads to that one.
pub fn point(url: &str, to: &str) {
    net::save(file(url), format!("{}\n", json!({"to": to.split('#').next()})).as_bytes());
}

impl Ghost {
    pub unsafe fn draw(&self, px: *mut u32, stride: usize) {
        unpack(&self.data[self.skip..], px, stride, self.w, self.h);
    }
}

/// Throw out the oldest ones.
pub fn trim(all: bool) {
    let Ok(d) = std::fs::read_dir(dir()) else { return };
    let mut l: Vec<(SystemTime, u64, PathBuf)> = d.flatten().filter_map(|e| {
        let m = e.metadata().ok()?;
        Some((m.modified().ok()?, m.len(), e.path()))
    }).collect();
    l.sort();
    let mut total: u64 = l.iter().map(|x| x.1).sum();
    let mut n = l.len();
    for (_, size, p) in l {
        if !all && n <= MOST && total <= MOST_BYTES {
            break;
        }
        let _ = std::fs::remove_file(p);
        n -= 1;
        total -= size;
    }
}

// The format is QOI's (qoiformat.org) without its head: quick to read even for an old processor.

fn place(p: u32) -> usize {
    let (r, g, b) = (p >> 16 & 255, p >> 8 & 255, p & 255);
    (r * 3 + g * 5 + b * 7 + 255 * 11) as usize & 63
}

unsafe fn pack(px: *const u32, stride: usize, w: usize, h: usize, out: &mut Vec<u8>) {
    let mut seen = [0u32; 64];
    let mut last = 0xff000000u32;
    let mut run = 0u8;
    for y in 0..h {
        for &p in std::slice::from_raw_parts(px.add(y * stride), w) {
            let p = p | 0xff000000;
            if p == last {
                run += 1;
                if run == 62 {
                    out.push(0xc0 | 61);
                    run = 0;
                }
                continue;
            }
            if run > 0 {
                out.push(0xc0 | (run - 1));
                run = 0;
            }
            let k = place(p);
            if seen[k] == p {
                out.push(k as u8);
            } else {
                seen[k] = p;
                let d = |s: u32| (p >> s) as u8 as i8 as i32 - (last >> s) as u8 as i8 as i32;
                let (r, g, b) = (d(16) as i8 as i32, d(8) as i8 as i32, d(0) as i8 as i32);
                let small = |v: i32| (-2..2).contains(&v);
                if small(r) && small(g) && small(b) {
                    out.push((0x40 | (r + 2) << 4 | (g + 2) << 2 | (b + 2)) as u8);
                } else if (-32..32).contains(&g) && (-8..8).contains(&(r - g)) && (-8..8).contains(&(b - g)) {
                    out.extend_from_slice(&[(0x80 | (g + 32)) as u8, ((r - g + 8) << 4 | (b - g + 8)) as u8]);
                } else {
                    out.extend_from_slice(&[0xfe, (p >> 16) as u8, (p >> 8) as u8, p as u8]);
                }
            }
            last = p;
        }
    }
    if run > 0 {
        out.push(0xc0 | (run - 1));
    }
}

unsafe fn unpack(d: &[u8], px: *mut u32, stride: usize, w: usize, h: usize) {
    let mut seen = [0u32; 64];
    let mut p = 0xff000000u32;
    let (mut i, mut run) = (0, 0usize);
    let get = |i: usize| d.get(i).copied().unwrap_or(0) as u32;
    for y in 0..h {
        let row = std::slice::from_raw_parts_mut(px.add(y * stride), w);
        let mut x = 0;
        while x < w {
            if run > 0 {
                let n = run.min(w - x);
                row[x..x + n].fill(p);
                (x, run) = (x + n, run - n);
                continue;
            }
            if i >= d.len() {
                row[x..].fill(0xffffffff);
                break;
            }
            let c = d[i] as u32;
            i += 1;
            match c >> 6 {
                0 => p = seen[c as usize],
                1 => {
                    let f = |s: u32, v: u32| ((p >> s & 255).wrapping_add(v).wrapping_sub(2) & 255) << s;
                    p = 0xff000000 | f(16, c >> 4 & 3) | f(8, c >> 2 & 3) | f(0, c & 3);
                }
                2 => {
                    let (g, e) = (c.wrapping_sub(0x80 + 32), get(i));
                    i += 1;
                    let f = |s: u32, v: u32| ((p >> s & 255).wrapping_add(v) & 255) << s;
                    p = 0xff000000 | f(16, g.wrapping_add((e >> 4).wrapping_sub(8))) | f(8, g) | f(0, g.wrapping_add((e & 15).wrapping_sub(8)));
                }
                _ if c == 0xfe => {
                    p = 0xff000000 | get(i) << 16 | get(i + 1) << 8 | get(i + 2);
                    i += 3;
                }
                _ => {
                    run = (c & 63) as usize + 1;
                    continue;
                }
            }
            seen[place(p)] = p;
            row[x] = p;
            x += 1;
        }
    }
}

#[test]
fn round_trip() {
    let (w, h) = (211, 97);
    let mut s = 12345u32;
    let mut a = vec![0u32; w * h];
    for (i, p) in a.iter_mut().enumerate() {
        s = s.wrapping_mul(1664525).wrapping_add(1013904223);
        *p = 0xff000000 | match i / w % 4 { 0 => 0xffffff, 1 => s >> 8, 2 => 0x204060 + (s >> 30), _ => (i as u32 % 9) * 0x030201 + ((s >> 28) & 1) * 0x101010 };
    }
    let mut d = vec![];
    let mut b = vec![0u32; w * h];
    unsafe {
        pack(a.as_ptr(), w, w, h, &mut d);
        unpack(&d, b.as_mut_ptr(), w, w, h);
        assert!(a == b);
        // damaged data must not do harm
        for cut in [0, 1, 5, d.len() / 2, d.len() - 1] {
            unpack(&d[..cut], b.as_mut_ptr(), w, w, h);
        }
        for k in 0..d.len() { d[k] ^= (k as u8).wrapping_mul(31) }
        unpack(&d, b.as_mut_ptr(), w, w, h);
    }
}
