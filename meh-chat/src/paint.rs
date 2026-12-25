//! Draws into plain memory: boxes, round bubbles, lines, letters. No toolkit needed.

use fontdue::{Font, FontSettings, Metrics};
use std::collections::HashMap;

pub struct Paint {
    pub w: i32,
    pub h: i32,
    pub px: Vec<u32>,
    /// nothing gets painted above or below this
    pub clip: (i32, i32),
    fonts: [Font; 2],
    glyphs: HashMap<(char, u32, bool), (Metrics, Vec<u8>)>,
}

fn mix(old: u32, new: u32, a: u32) -> u32 {
    if a >= 255 {
        return new;
    }
    let one = |s: u32| {
        let (o, n) = (old >> s & 255, new >> s & 255);
        ((o * (255 - a) + n * a + 127) / 255) << s
    };
    one(16) | one(8) | one(0)
}

impl Paint {
    pub fn new() -> Paint {
        let open = |b: &[u8]| Font::from_bytes(b, FontSettings::default()).unwrap();
        Paint { w: 0, h: 0, px: vec![], clip: (0, 0), fonts: [open(include_bytes!("../assets/font.ttf")), open(include_bytes!("../assets/font-Bold.ttf"))], glyphs: HashMap::new() }
    }

    pub fn size(&mut self, w: i32, h: i32) {
        (self.w, self.h) = (w, h);
        self.px = vec![0; (w * h) as usize];
        self.clip = (0, h);
    }

    fn dot(&mut self, x: i32, y: i32, c: u32, a: u32) {
        if x >= 0 && x < self.w && y >= self.clip.0 && y < self.clip.1 && a > 0 {
            let p = &mut self.px[(y * self.w + x) as usize];
            *p = mix(*p, c, a);
        }
    }

    pub fn fill(&mut self, x: i32, y: i32, w: i32, h: i32, c: u32) {
        let (a, b) = (x.clamp(0, self.w), (x + w).clamp(0, self.w));
        if a < b {
            for y in y.max(self.clip.0)..(y + h).min(self.clip.1) {
                let row = (y * self.w) as usize;
                self.px[row + a as usize..row + b as usize].fill(c);
            }
        }
    }

    /// a square picture
    pub fn picture(&mut self, x: i32, y: i32, side: i32, px: &[u32]) {
        let (a, b) = (x.max(0), (x + side).min(self.w));
        for row in y.max(self.clip.0)..(y + side).min(self.clip.1) {
            if a < b {
                let (to, from) = ((row * self.w + a) as usize, ((row - y) * side + a - x) as usize);
                let n = (b - a) as usize;
                self.px[to..to + n].copy_from_slice(&px[from..from + n]);
            }
        }
    }

    /// a box with round corners
    pub fn round(&mut self, x: i32, y: i32, w: i32, h: i32, r: i32, c: u32) {
        let r = r.min(w / 2).min(h / 2);
        self.fill(x, y + r, w, h - 2 * r, c);
        self.fill(x + r, y, w - 2 * r, r, c);
        self.fill(x + r, y + h - r, w - 2 * r, r, c);
        for j in 0..r {
            for i in 0..r {
                let (dx, dy) = ((r - i) as f32 - 0.5, (r - j) as f32 - 0.5);
                let a = ((r as f32 + 0.5 - (dx * dx + dy * dy).sqrt()).clamp(0.0, 1.0) * 255.0) as u32;
                for (px, py) in [(x + i, y + j), (x + w - 1 - i, y + j), (x + i, y + h - 1 - j), (x + w - 1 - i, y + h - 1 - j)] {
                    self.dot(px, py, c, a);
                }
            }
        }
    }

    pub fn line(&mut self, a: (f32, f32), b: (f32, f32), wide: f32, c: u32) {
        let (r, d) = (wide / 2.0, (b.0 - a.0, b.1 - a.1));
        let len = (d.0 * d.0 + d.1 * d.1).max(1e-6);
        for y in (a.1.min(b.1) - r - 1.0) as i32..=(a.1.max(b.1) + r + 1.0) as i32 {
            for x in (a.0.min(b.0) - r - 1.0) as i32..=(a.0.max(b.0) + r + 1.0) as i32 {
                let p = (x as f32 + 0.5 - a.0, y as f32 + 0.5 - a.1);
                let t = ((p.0 * d.0 + p.1 * d.1) / len).clamp(0.0, 1.0);
                let e = (p.0 - t * d.0, p.1 - t * d.1);
                self.dot(x, y, c, ((r + 0.5 - (e.0 * e.0 + e.1 * e.1).sqrt()).clamp(0.0, 1.0) * 255.0) as u32);
            }
        }
    }

    /// any filled shape, 16 looks per dot so the edges are smooth
    fn shape(&mut self, from: (f32, f32), to: (f32, f32), c: u32, inside: impl Fn(f32, f32) -> bool) {
        for y in from.1.floor() as i32..to.1.ceil() as i32 {
            for x in from.0.floor() as i32..to.0.ceil() as i32 {
                let n = (0..16).filter(|k| inside(x as f32 + (k % 4) as f32 / 4.0 + 0.125, y as f32 + (k / 4) as f32 / 4.0 + 0.125)).count();
                self.dot(x, y, c, n as u32 * 255 / 16);
            }
        }
    }

    pub fn oval(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: u32) {
        let (cx, cy, rx, ry) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0, (x1 - x0) / 2.0, (y1 - y0) / 2.0);
        self.shape((x0, y0), (x1, y1), c, |x, y| ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) <= 1.0);
    }

    pub fn poly(&mut self, p: &[(f32, f32)], c: u32) {
        let edge = |f: fn(f32, f32) -> f32, s: f32| p.iter().fold((s, s), |a, b| (f(a.0, b.0), f(a.1, b.1)));
        self.shape(edge(f32::min, f32::MAX), edge(f32::max, f32::MIN), c, |x, y| {
            let mut odd = false;
            for i in 0..p.len() {
                let (a, b) = (p[i], p[(i + 1) % p.len()]);
                odd ^= (a.1 > y) != (b.1 > y) && x < (b.0 - a.0) * (y - a.1) / (b.1 - a.1) + a.0;
            }
            odd
        });
    }

    fn glyph(&mut self, c: char, size: f32, bold: bool) -> &(Metrics, Vec<u8>) {
        let f = &self.fonts[bold as usize];
        self.glyphs.entry((c, size.to_bits(), bold)).or_insert_with(|| {
            let c = if f.lookup_glyph_index(c) == 0 { '?' } else { c };
            f.rasterize(c, size)
        })
    }

    pub fn wide(&mut self, s: &str, size: f32, bold: bool) -> f32 {
        s.chars().map(|c| self.glyph(c, size, bold).0.advance_width).sum()
    }

    /// Writes on this line, returns where it ended. Nothing is painted left of `from` or right of `to`
    pub fn text(&mut self, x: f32, line: i32, s: &str, size: f32, bold: bool, c: u32, from: i32, to: i32) -> f32 {
        let mut x = x;
        for ch in s.chars() {
            let (m, bits) = {
                let g = self.glyph(ch, size, bold);
                (g.0, g.1.clone())
            };
            let (left, top) = (x.round() as i32 + m.xmin, line - m.ymin - m.height as i32);
            if left < to && left + m.width as i32 > from {
                for j in 0..m.height {
                    for i in 0..m.width {
                        let at = left + i as i32;
                        if at >= from && at < to {
                            self.dot(at, top + j as i32, c, bits[j * m.width + i] as u32);
                        }
                    }
                }
            }
            x += m.advance_width;
        }
        x
    }

    /// Cuts a text into lines that fit
    pub fn wrap(&mut self, text: &str, size: f32, fits: f32) -> Vec<String> {
        let mut out = Vec::new();
        for part in text.split('\n') {
            let (mut line, mut w) = (String::new(), 0.0);
            for word in part.split_inclusive(' ') {
                let bare = self.wide(word.trim_end(), size, false);
                if w + bare > fits && !line.is_empty() {
                    out.push(std::mem::take(&mut line));
                    w = 0.0;
                }
                if bare <= fits {
                    line.push_str(word);
                    w += self.wide(word, size, false);
                    continue;
                }
                for c in word.chars() {
                    let one = self.wide(c.encode_utf8(&mut [0; 4]), size, false);
                    if w + one > fits && !line.is_empty() {
                        out.push(std::mem::take(&mut line));
                        w = 0.0;
                    }
                    line.push(c);
                    w += one;
                }
            }
            out.push(line);
        }
        out
    }
}
