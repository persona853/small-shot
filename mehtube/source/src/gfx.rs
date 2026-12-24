//! Drawing into plain memory: rectangles, text and thumbnails.
use ab_glyph::{Font, FontRef, PxScale, ScaleFont};
use std::collections::HashMap;

pub const TW: i32 = 240;
pub const TH: i32 = 135;

static SANS: &[u8] = include_bytes!("../assets/DejaVuSans.ttf");
static BOLD: &[u8] = include_bytes!("../assets/DejaVuSans-Bold.ttf");
// For Japanese, Chinese and Korean titles, if the system has one of these.
const EXTRA: [&str; 6] = [
    "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
    "/usr/share/fonts/truetype/droid/DroidSansFallback.ttf",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
    "/usr/share/fonts/truetype/unifont/unifont.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", // scripts left out of the built-in copy
];

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
pub fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect { x, y, w, h }
}
impl Rect {
    pub fn has(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    fn cut(&self, o: &Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        rect(x, y, (self.x + self.w).min(o.x + o.w) - x, (self.y + self.h).min(o.y + o.h) - y)
    }
}

/// bold?, size in pixels
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Face(pub bool, pub u8);

struct Glyph {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    adv: f32,
    a: Box<[u8]>,
}

pub struct Gfx {
    pub px: *mut u32,
    pub w: i32,
    pub h: i32,
    pub clip: Rect,
    sans: FontRef<'static>,
    bold: FontRef<'static>,
    extra: Option<Vec<(FontRef<'static>, &'static [u8])>>,
    glyphs: HashMap<(Face, char), Glyph>,
}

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

impl Gfx {
    pub fn new() -> Gfx {
        Gfx {
            px: std::ptr::null_mut(), w: 0, h: 0, clip: Rect::default(),
            sans: FontRef::try_from_slice(SANS).unwrap(), bold: FontRef::try_from_slice(BOLD).unwrap(),
            extra: None, glyphs: HashMap::new(),
        }
    }

    /// Let go of the big system fonts until a title needs them again.
    pub fn rest(&self) {
        for (_, d) in self.extra.iter().flatten() {
            unsafe { libc::madvise(d.as_ptr() as *mut _, d.len(), libc::MADV_DONTNEED) };
        }
    }

    /// Give back the memory of the rows the video covers. They are drawn again when needed.
    pub fn forget(&mut self, y: i32, h: i32) {
        let line = self.w as usize * 4;
        let from = (self.px as usize + y as usize * line).next_multiple_of(4096);
        let to = (self.px as usize + (y + h) as usize * line) & !4095;
        if to > from {
            unsafe { libc::madvise(from as *mut _, to - from, libc::MADV_REMOVE) };
        }
    }

    pub fn row(&mut self, y: i32) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.px.add((y * self.w) as usize), self.w as usize) }
    }

    pub fn fill(&mut self, r: Rect, c: u32) {
        let r = r.cut(&self.clip);
        if r.w > 0 {
            for y in r.y..r.y + r.h {
                self.row(y)[r.x as usize..(r.x + r.w) as usize].fill(c);
            }
        }
    }

    pub fn frame(&mut self, r: Rect, t: i32, c: u32) {
        self.fill(rect(r.x, r.y, r.w, t), c);
        self.fill(rect(r.x, r.y + r.h - t, r.w, t), c);
        self.fill(rect(r.x, r.y, t, r.h), c);
        self.fill(rect(r.x + r.w - t, r.y, t, r.h), c);
    }

    pub fn thumb(&mut self, x: i32, y: i32, img: &[u16]) {
        let r = rect(x, y, TW, TH).cut(&self.clip);
        for yy in r.y..r.y + r.h.max(0) {
            let src = &img[((yy - y) * TW + r.x - x) as usize..];
            for (d, &s) in self.row(yy)[r.x as usize..(r.x + r.w.max(0)) as usize].iter_mut().zip(src) {
                let s = s as u32;
                *d = 0xff00_0000 | (s & 0xf800) << 8 | (s & 0x07e0) << 5 | (s & 0x1f) << 3;
            }
        }
    }

    fn glyph(&mut self, f: Face, ch: char) -> &Glyph {
        if !self.glyphs.contains_key(&(f, ch)) {
            if self.glyphs.len() > 1500 {
                self.glyphs.clear();
            }
            let main = if f.0 { &self.bold } else { &self.sans };
            let mut id = main.glyph_id(ch);
            let mut font = main;
            if id.0 == 0 {
                let e = self.extra.get_or_insert_with(|| {
                    EXTRA.iter().filter_map(|p| map_file(p))
                        .filter_map(|d| Some((FontRef::try_from_slice(d).ok()?, d))).collect()
                });
                if let Some((e, _)) = e.iter().find(|e| e.0.glyph_id(ch).0 != 0) {
                    id = e.glyph_id(ch);
                    font = e;
                }
            }
            // ab_glyph sizes by line height, we want the usual "font size"
            let em = font.units_per_em().unwrap_or(2048.0);
            let px = PxScale::from(f.1 as f32 * font.height_unscaled() / em);
            let sf = font.as_scaled(px);
            let mut g = Glyph { x: 0, y: 0, w: 0, h: 0, adv: sf.h_advance(id), a: Box::new([]) };
            if let Some(o) = font.outline_glyph(id.with_scale(px)) {
                let b = o.px_bounds();
                (g.x, g.y) = (b.min.x as i32, b.min.y as i32);
                (g.w, g.h) = (b.width() as i32, b.height() as i32);
                let mut a = vec![0u8; (g.w * g.h) as usize];
                let w = g.w as u32;
                o.draw(|x, y, c| {
                    if let Some(p) = a.get_mut((y * w + x) as usize) {
                        *p = (c * 255.0).min(255.0) as u8
                    }
                });
                g.a = a.into();
            }
            self.glyphs.insert((f, ch), g);
        }
        &self.glyphs[&(f, ch)]
    }

    pub fn width(&mut self, f: Face, s: &str) -> i32 {
        s.chars().map(|c| self.glyph(f, c).adv).sum::<f32>().ceil() as i32
    }

    /// y is the top of the line. Returns where the text ended.
    pub fn text(&mut self, f: Face, x: i32, y: i32, s: &str, col: u32) -> i32 {
        let base = y + f.1 as i32;
        let (clip, w, px) = (self.clip, self.w, self.px);
        let (cr, cg, cb) = (col >> 16 & 255, col >> 8 & 255, col & 255);
        let mut pen = x as f32;
        for ch in s.chars() {
            let g = self.glyph(f, ch);
            let gx = pen.round() as i32 + g.x;
            let r = rect(gx, base + g.y, g.w, g.h).cut(&clip);
            for yy in r.y..r.y + r.h.max(0) {
                for xx in r.x..r.x + r.w.max(0) {
                    let a = g.a[((yy - base - g.y) * g.w + xx - gx) as usize] as u32;
                    if a > 0 {
                        let p = unsafe { &mut *px.add((yy * w + xx) as usize) };
                        let mix = |c: u32, d: u32| (c * a + d * (255 - a) + 127) / 255;
                        *p = 0xff00_0000 | mix(cr, *p >> 16 & 255) << 16 | mix(cg, *p >> 8 & 255) << 8 | mix(cb, *p & 255);
                    }
                }
            }
            pen += g.adv;
        }
        pen.ceil() as i32
    }

    /// Wrap to at most `lines` lines, with … when cut.
    pub fn fit(&mut self, f: Face, s: &str, width: i32, lines: usize) -> Vec<String> {
        let mut out: Vec<String> = vec![];
        let mut line = String::new();
        let mut cut = false;
        for word in s.split_whitespace() {
            let word: String = word.chars().filter(|c| !is_emoji(*c)).collect();
            if word.is_empty() {
                continue;
            }
            let trial = if line.is_empty() { word.clone() } else { format!("{line} {word}") };
            if self.width(f, &trial) <= width {
                line = trial;
                continue;
            }
            if !line.is_empty() {
                out.push(std::mem::take(&mut line));
            }
            if out.len() == lines {
                cut = true;
                break;
            }
            // break words that are too long, and text without spaces
            for c in word.chars() {
                line.push(c);
                if self.width(f, &line) > width {
                    line.pop();
                    out.push(std::mem::replace(&mut line, c.to_string()));
                    if out.len() == lines {
                        cut = true;
                        break;
                    }
                }
            }
            if cut {
                break;
            }
        }
        if !cut && !line.is_empty() {
            out.push(line);
        }
        if cut {
            let l = out.last_mut().unwrap();
            loop {
                let t = format!("{}…", l.trim_end());
                if self.width(f, &t) <= width || l.pop().is_none() {
                    *l = t;
                    break;
                }
            }
        }
        out
    }
}

fn is_emoji(c: char) -> bool {
    !('♩'..='♯').contains(&c) && matches!(c as u32, 0x1f000.. | 0x2600..=0x27bf | 0x2b00..=0x2bff | 0xfe0f | 0x200d)
}

/// JPEG to a small 16-bit picture of thumbnail size.
pub fn decode_thumb(jpg: &[u8]) -> Option<Vec<u16>> {
    let mut d = zune_jpeg::JpegDecoder::new(jpg);
    let rgb = d.decode().ok()?;
    let (w, h) = d.dimensions()?;
    let n = rgb.len() / (w * h);
    if w < 16 || h < 16 || n < 1 {
        return None;
    }
    let mut out = Vec::with_capacity((TW * TH) as usize);
    let (sx, sy) = ((w << 8) / TW as usize, (h << 8) / TH as usize);
    for y in 0..TH as usize {
        let fy = y * sy + sy / 2;
        let (y0, wy) = ((fy >> 8).min(h - 1), fy & 255);
        let y1 = (y0 + 1).min(h - 1);
        for x in 0..TW as usize {
            let fx = x * sx + sx / 2;
            let (x0, wx) = ((fx >> 8).min(w - 1), fx & 255);
            let x1 = (x0 + 1).min(w - 1);
            let c = |k: usize| {
                let k = k.min(n - 1);
                let p = |yy: usize, xx: usize| rgb[(yy * w + xx) * n + k] as usize;
                ((p(y0, x0) * (256 - wx) + p(y0, x1) * wx) * (256 - wy)
                    + (p(y1, x0) * (256 - wx) + p(y1, x1) * wx) * wy) >> 16
            };
            out.push(((c(0) >> 3) << 11 | (c(1) >> 2) << 5 | c(2) >> 3) as u16);
        }
    }
    Some(out)
}
