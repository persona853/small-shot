//! His hand. Draws a picture from a few words.
//!
//! Three parts, one after the other: read the words (12 layers), paint a small blurry plan of the
//! picture in a single step, then turn the plan into pixels. Pictures are kept pixel by pixel, all
//! channels of a pixel next to each other, so a 3x3 look at a pixel is just three runs of memory
//! and nothing has to be copied around first.
//!
//! Everything heavy ends up in `four`: 8 bit weights times 14 bit numbers. The trick is that it only
//! ever touches a piece that fits into the smallest and fastest memory of the chip (24 kb on his).

use crate::brain::{map, Dice, Reader};
use crate::math::{exp4, softmax, Aligned};
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::Arc;

#[cfg(target_arch = "x86")]
use core::arch::x86::*;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::*;

const TOP: f32 = 8191.0;
/// one stripe of a table is so wide
const SEG: usize = 256;
/// so many pixels are worked out together
const PIX: usize = 32;

#[repr(align(64))]
struct Small<const N: usize>([i16; N]);

/// rows x cols numbers of 8 bit, in stripes, one scale and one extra per row
struct Table {
    q: *const i8,
    s: &'static [f32],
    b: &'static [f32],
    rows: usize,
    cols: usize,
}
unsafe impl Send for Table {}
unsafe impl Sync for Table {}

struct Norm(&'static [f32], &'static [f32]);

struct Attend {
    n: Norm,
    q: Table,
    k: Table,
    v: Table,
    o: Table,
}
struct Look {
    n: Norm,
    i: Table,
    own: Attend,
    words: Attend,
    n3: Norm,
    up: Table,
    down: Table,
    o: Table,
}
struct Res {
    n1: Norm,
    c1: Table,
    clock: &'static [f32],
    n2: Norm,
    c2: Table,
    short: Option<Table>,
}
struct Floor {
    res: Vec<(Res, Option<Look>)>,
    step: Option<Table>,
}
struct Reading {
    n1: Norm,
    n2: Norm,
    t: [Table; 6],
}
enum Pixel {
    Conv(Table),
    Block([Table; 3]),
    Grow,
    Relu,
}

pub struct Hand {
    file: &'static [u8],
    byte_id: Vec<u32>,
    last_id: Vec<u32>,
    merges: HashMap<(u32, u32), (u32, u32)>,
    start: u32,
    end: u32,
    pad: u32,
    names: Table,
    place: &'static [f32],
    reading: Vec<Reading>,
    read_end: Norm,
    mix: &'static [f32],
    first: Table,
    down: Vec<Floor>,
    up: Vec<Floor>,
    last_norm: Norm,
    last: Table,
    pixels: Vec<Pixel>,
    p: Pen,
}

/// How far he is (in thousandths), and the stop button
#[derive(Clone, Default)]
pub struct Watch {
    pub done: Arc<AtomicU32>,
    pub stop: Arc<AtomicBool>,
}

/// A picture on its way: h x w pixels, c numbers each
struct Pic {
    h: usize,
    w: usize,
    c: usize,
    v: Aligned<f32>,
}
impl Pic {
    fn new(h: usize, w: usize, c: usize) -> Pic {
        Pic { h, w, c, v: Aligned::new(h * w * c) }
    }
}

/// The working memory
struct Pen {
    x: Aligned<i16>,
    two: bool,
    work: f64,
    all: f64,
    watch: Watch,
}

impl Reader {
    fn table(&mut self) -> Result<Table, String> {
        let (rows, cols) = (self.u32()? as usize, self.u32()? as usize);
        if rows == 0 || rows > 60_000 || cols == 0 || cols > 60_000 || cols % 8 != 0 {
            return Err("the drawing file is broken, download it again".into());
        }
        self.align(64);
        let q = self.take(rows * cols)?.as_ptr() as *const i8;
        Ok(Table { q, s: self.floats(rows)?, b: self.floats(rows)?, rows, cols })
    }
    fn norm(&mut self, n: usize) -> Result<Norm, String> {
        Ok(Norm(self.floats(n)?, self.floats(n)?))
    }
    fn attend(&mut self, n: usize) -> Result<Attend, String> {
        Ok(Attend { n: self.norm(n)?, q: self.table()?, k: self.table()?, v: self.table()?, o: self.table()? })
    }
    fn look(&mut self, n: usize) -> Result<Look, String> {
        Ok(Look { n: self.norm(n)?, i: self.table()?, own: self.attend(n)?, words: self.attend(n)?, n3: self.norm(n)?, up: self.table()?, down: self.table()?, o: self.table()? })
    }
    fn res(&mut self, from: usize, to: usize) -> Result<Res, String> {
        let (n1, c1, clock, n2, c2) = (self.norm(from)?, self.table()?, self.floats(to)?, self.norm(to)?, self.table()?);
        let short = if self.u32()? != 0 { Some(self.table()?) } else { None };
        Ok(Res { n1, c1, clock, n2, c2, short })
    }
}

impl Drop for Hand {
    fn drop(&mut self) {
        unsafe { libc::munmap(self.file.as_ptr() as *mut _, self.file.len()) };
    }
}

impl Hand {
    pub fn open(path: &Path, watch: Watch) -> Result<Hand, String> {
        let mut r = Reader { file: map(path, "no drawing file found")?, at: 0 };
        if r.take(8)? != b"MEHART1\0" {
            return Err("this is not a drawing file".into());
        }
        let n = [r.u32()?, r.u32()?, r.u32()?, r.u32()?, r.u32()?];
        let byte_id = (0..256).map(|_| r.u32()).collect::<Result<_, _>>()?;
        let last_id = (0..256).map(|_| r.u32()).collect::<Result<_, _>>()?;
        let mut merges = HashMap::with_capacity(n[0] as usize);
        for i in 0..n[0] {
            let (a, b, to) = (r.u32()?, r.u32()?, r.u32()?);
            merges.entry((a, b)).or_insert((i, to));
        }
        let names = r.table()?;
        let d = names.cols;
        let place = r.floats(77 * d)?;
        let mut reading = Vec::new();
        for _ in 0..12 {
            let (n1, n2) = (r.norm(d)?, r.norm(d)?);
            reading.push(Reading { n1, n2, t: [r.table()?, r.table()?, r.table()?, r.table()?, r.table()?, r.table()?] });
        }
        let read_end = r.norm(d)?;
        let mix = r.floats(2)?;
        let first = r.table()?;
        let (c, mut down, mut up) = ([320, 640, 1280], Vec::new(), Vec::new());
        for i in 0..3 {
            let res = r.res(c[i.max(1) - 1], c[i])?;
            let look = if r.u32()? != 0 { Some(r.look(c[i])?) } else { None };
            let step = if r.u32()? != 0 { Some(r.table()?) } else { None };
            down.push(Floor { res: vec![(res, look)], step });
        }
        // what comes from below plus what was remembered on the way down
        let from = [[1280 + 1280, 1280 + 640], [1280 + 640, 640 + 320], [640 + 320, 320 + 320]];
        for i in 0..3 {
            let mut res = Vec::new();
            for f in from[i] {
                let a = r.res(f, c[2 - i])?;
                let look = if r.u32()? != 0 { Some(r.look(c[2 - i])?) } else { None };
                res.push((a, look));
            }
            let step = if r.u32()? != 0 { Some(r.table()?) } else { None };
            up.push(Floor { res, step });
        }
        let (last_norm, last) = (r.norm(320)?, r.table()?);
        let mut pixels = Vec::new();
        loop {
            pixels.push(match r.u32()? {
                0 => break,
                1 => Pixel::Conv(r.table()?),
                2 => Pixel::Block([r.table()?, r.table()?, r.table()?]),
                3 => Pixel::Grow,
                _ => Pixel::Relu,
            });
        }
        let two = std::thread::available_parallelism().map_or(1, |n| n.get()) > 1;
        let p = Pen { x: Aligned::new(8), two, work: 0.0, all: 1.0, watch };
        Ok(Hand { file: r.file, byte_id, last_id, merges, start: n[2], end: n[3], pad: n[4], names, place, reading, read_end, mix, first, down, up, last_norm, last, pixels, p })
    }

    /// The words as numbers, always 77 of them
    pub fn ids(&self, text: &str) -> Vec<u32> {
        let mut all = vec![self.start];
        let low = text.to_lowercase();
        let mut words: Vec<String> = Vec::new();
        let mut kind = 0;
        for c in low.chars() {
            // letters stick together, numbers stand alone, other signs stick together
            let k = if c.is_whitespace() || c.is_control() { 0 } else if c.is_alphabetic() { 1 } else if c.is_numeric() { 2 } else { 3 };
            if k != 0 {
                match words.last_mut() {
                    Some(w) if k == kind && k != 2 => w.push(c),
                    _ => words.push(c.into()),
                }
            }
            kind = k;
        }
        for w in words {
            let b = w.as_bytes();
            let mut t: Vec<u32> = b.iter().map(|&v| self.byte_id[v as usize]).collect();
            *t.last_mut().unwrap() = self.last_id[b[b.len() - 1] as usize];
            while let Some((_, to, i)) = t.windows(2).enumerate().filter_map(|(i, p)| self.merges.get(&(p[0], p[1])).map(|&(r, to)| (r, to, i))).min() {
                t[i] = to;
                t.remove(i + 1);
            }
            all.extend(t);
        }
        all.truncate(76);
        all.push(self.end);
        all.resize(77, self.pad);
        all
    }

    /// Words in, picture out: size x size pixels, red green blue
    pub fn draw(&mut self, text: &str, size: usize, dice: &mut Dice) -> Result<Vec<u8>, String> {
        let s = size / 8;
        self.begin(size);
        let noise: Vec<f32> = (0..s * s * 4).map(|_| {
            let (a, b) = (dice.next().max(1e-9), dice.next());
            (-2.0 * a.ln()).sqrt() * (std::f32::consts::TAU * b).cos()
        }).collect();
        let words = self.read(&self.ids(text));
        let answer = self.paint(&words, &noise, s);
        self.check()?;
        let plan: Vec<f32> = noise.iter().zip(&answer).map(|(n, a)| self.mix[0] * n + self.mix[1] * a).collect();
        let out = self.develop(&plan, s);
        self.check()?;
        Ok(out)
    }

    fn check(&self) -> Result<(), String> {
        if self.p.watch.stop.load(Ordering::Relaxed) { Err(String::new()) } else { Ok(()) }
    }

    /// Sets the clock for the progress. The numbers are millions of multiplications
    fn begin(&mut self, size: usize) {
        let px = (size * size) as f64 / 65536.0;
        self.p.work = 0.0;
        self.p.all = 6650.0 + 64_700.0 * px + 190.0 * px * px;
        self.p.watch.done.store(0, Ordering::Relaxed);
    }

    // ------------------------------------------------------------ 1. words

    fn read(&mut self, ids: &[u32]) -> Vec<f32> {
        let d = self.names.cols;
        let n = ids.len();
        let mut x = Aligned::<f32>::new(n * d);
        for (i, &id) in ids.iter().enumerate() {
            let id = id as usize;
            for k in 0..d {
                let v = unsafe { *self.names.q.add(k / SEG * SEG * self.names.rows + id * SEG + k % SEG) };
                x[i * d + k] = v as f32 * self.names.s[id] + self.place[i * d + k];
            }
        }
        let p = &mut self.p;
        for l in &self.reading {
            let mut a = copy(&x);
            layer_norm(&mut a, &l.n1);
            let a = p.attend(&a, &a, [&l.t[0], &l.t[1], &l.t[2], &l.t[3]], 12, true);
            add(&mut x, &a);
            let mut a = copy(&x);
            layer_norm(&mut a, &l.n2);
            let mut a = p.lines(&l.t[4], &a);
            curve(&mut a, 1.702);
            let a = p.lines(&l.t[5], &a);
            add(&mut x, &a);
        }
        layer_norm(&mut x, &self.read_end);
        x.to_vec()
    }

    // ------------------------------------------------------------ 2. the plan

    fn paint(&mut self, words: &[f32], noise: &[f32], s: usize) -> Vec<f32> {
        let p = &mut self.p;
        // 4 numbers per pixel, filled up to 8
        let mut x = Pic::new(s, s, 8);
        for i in 0..s * s {
            x.v[i * 8..i * 8 + 4].copy_from_slice(&noise[i * 4..i * 4 + 4]);
        }
        let mut words8 = Aligned::new(words.len());
        words8.copy_from_slice(words);
        let mut x = p.conv(&self.first, &x, 1);
        let mut kept = vec![twin(&x)];
        for f in &self.down {
            let (r, l) = &f.res[0];
            x = p.res(r, x);
            if let Some(l) = l {
                x = p.look(l, x, &words8);
            }
            kept.push(twin(&x));
            if let Some(t) = &f.step {
                x = p.conv(t, &x, 2);
                kept.push(twin(&x));
            }
        }
        for f in &self.up {
            for (r, l) in &f.res {
                x = p.res(r, beside(&x, &kept.pop().unwrap()));
                if let Some(l) = l {
                    x = p.look(l, x, &words8);
                }
            }
            if let Some(t) = &f.step {
                x = p.conv(t, &grow(&x), 1);
            }
        }
        group_norm(&mut x, &self.last_norm, 1e-5);
        curve(&mut x.v, 1.0);
        p.conv(&self.last, &x, 1).v.to_vec()
    }

    // ------------------------------------------------------------ 3. pixels

    fn develop(&mut self, plan: &[f32], s: usize) -> Vec<u8> {
        let mut x = Pic::new(s, s, 8);
        for i in 0..s * s {
            for k in 0..4 {
                x.v[i * 8 + k] = (plan[i * 4 + k] / 3.0).tanh() * 3.0;
            }
        }
        let end = self.pixels.iter().rposition(|l| matches!(l, Pixel::Grow)).unwrap_or(0);
        let x = self.p.pixels(&self.pixels[..end], x);
        // The full size needs a lot of memory, so that is done in stripes. Every pixel depends on the ones
        // up to 5 further away, so the stripes are a bit bigger than what is kept of them
        let (w, mut out) = (x.w * 2, Vec::new());
        for y in (0..x.h).step_by(32) {
            let (a, b, to) = (y.saturating_sub(3), (y + 35).min(x.h), (y + 32).min(x.h));
            let line = x.w * x.c;
            let part = Pic { h: b - a, w: x.w, c: x.c, v: copy(&x.v[a * line..b * line]) };
            let o = self.p.pixels(&self.pixels[end..], part);
            out.extend(o.v[(y - a) * 2 * w * 3..(to - a) * 2 * w * 3].iter().map(|v| (v * 255.0 + 0.5).clamp(0.0, 255.0) as u8));
        }
        out
    }
}

// ---------------------------------------------------------------- the heavy part

/// One row of weights with four pixels. By hand, because his chip does things strictly in order and
/// waits a lot if the order is bad
#[inline(always)]
unsafe fn four(w: *const i16, x: *const i16, n: usize) -> __m128i {
    let (a, b, c, d): (__m128i, __m128i, __m128i, __m128i);
    std::arch::asm!(
        "pxor {a}, {a}",
        "pxor {b}, {b}",
        "pxor {c}, {c}",
        "pxor {d}, {d}",
        "2:",
        "movdqa {v}, [{w} + {i}]",
        "movdqa {r}, {v}",
        "movdqa {s}, {v}",
        "pmaddwd {r}, [{x} + {i}]",
        "movdqa {t}, {v}",
        "pmaddwd {s}, [{x} + {i} + 512]",
        "pmaddwd {t}, [{x} + {i} + 1024]",
        "paddd {a}, {r}",
        "pmaddwd {v}, [{x} + {i} + 1536]",
        "paddd {b}, {s}",
        "paddd {c}, {t}",
        "add {i}, 16",
        "paddd {d}, {v}",
        "cmp {i}, {n}",
        "jne 2b",
        a = out(xmm_reg) a, b = out(xmm_reg) b, c = out(xmm_reg) c, d = out(xmm_reg) d,
        v = out(xmm_reg) _, r = out(xmm_reg) _, s = out(xmm_reg) _, t = out(xmm_reg) _,
        w = in(reg) w, x = in(reg) x, i = inout(reg) 0usize => _, n = in(reg) n * 2,
        options(nostack, readonly)
    );
    sums(a, b, c, d)
}

/// each of the four added up
#[inline(always)]
unsafe fn sums(a: __m128i, b: __m128i, c: __m128i, d: __m128i) -> __m128i {
    let ab = _mm_add_epi32(_mm_unpacklo_epi32(a, b), _mm_unpackhi_epi32(a, b));
    let cd = _mm_add_epi32(_mm_unpacklo_epi32(c, d), _mm_unpackhi_epi32(c, d));
    _mm_add_epi32(_mm_unpacklo_epi64(ab, cd), _mm_unpackhi_epi64(ab, cd))
}

/// The same for rows that are `step` apart
#[inline(always)]
unsafe fn dots4(w: *const i16, x: *const i16, step: usize, n: usize) -> __m128i {
    let z = _mm_setzero_si128();
    let mut a = [z; 4];
    for i in (0..n).step_by(8) {
        let v = _mm_load_si128(w.add(i) as *const __m128i);
        for (k, a) in a.iter_mut().enumerate() {
            *a = _mm_add_epi32(*a, _mm_madd_epi16(v, _mm_load_si128(x.add(k * step + i) as *const __m128i)));
        }
    }
    sums(a[0], a[1], a[2], a[3])
}

#[inline(always)]
unsafe fn widen(q: *const i8, w: *mut i16, n: usize) {
    for i in (0..n).step_by(8) {
        let b = _mm_loadl_epi64(q.add(i) as *const __m128i);
        _mm_store_si128(w.add(i) as *mut __m128i, _mm_srai_epi16(_mm_unpacklo_epi8(b, b), 8));
    }
}

fn biggest(v: &[f32]) -> f32 {
    let mut t = [0f32; 4];
    let whole = v.len() / 4 * 4;
    unsafe {
        let sign = _mm_castsi128_ps(_mm_set1_epi32(0x7fff_ffff));
        let mut m = _mm_setzero_ps();
        for i in (0..whole).step_by(4) {
            m = _mm_max_ps(m, _mm_and_ps(sign, _mm_loadu_ps(v.as_ptr().add(i))));
        }
        _mm_storeu_ps(t.as_mut_ptr(), m);
    }
    v[whole..].iter().fold(t.iter().fold(1e-9f32, |a, &b| a.max(b)), |a, &b| a.max(b.abs()))
}

/// floats -> 16 bit numbers, n is a multiple of 8
unsafe fn squeeze(v: *const f32, x: *mut i16, n: usize, f: f32) {
    let f = _mm_set1_ps(f);
    for i in (0..n).step_by(8) {
        let a = _mm_cvtps_epi32(_mm_mul_ps(f, _mm_loadu_ps(v.add(i))));
        let b = _mm_cvtps_epi32(_mm_mul_ps(f, _mm_loadu_ps(v.add(i + 4))));
        _mm_storeu_si128(x.add(i) as *mut __m128i, _mm_packs_epi32(a, b));
    }
}

fn room<T: Copy + Default>(a: &mut Aligned<T>, n: usize) {
    if a.n < n {
        *a = Aligned::new(0);
        *a = Aligned::new(n);
    }
}

/// A table times many pixels. `at` says where the numbers of a pixel start
struct Job<'a, F: Fn(usize, usize) -> usize + Sync> {
    t: &'a Table,
    x: &'a [i16],
    runs: usize,
    f: f32,
    at: F,
}
impl<F: Fn(usize, usize) -> usize + Sync> Job<'_, F> {
    fn part(&self, from: usize, out: &mut [f32], mut did: impl FnMut(usize) -> bool) {
        let t = self.t;
        let long = t.cols / self.runs;
        let mut acc = Aligned::<f32>::new(t.rows * PIX);
        let (mut w, mut px) = (Small([0; SEG]), Small([0; SEG * PIX]));
        for (k, out) in out.chunks_mut(PIX * t.rows).enumerate() {
            let m = out.len() / t.rows;
            if did(m) {
                return;
            }
            acc.fill(0.0);
            let mut q = t.q;
            for run in 0..self.runs {
                for o in (0..long).step_by(SEG) {
                    let n = SEG.min(long - o);
                    for i in 0..m {
                        let a = (self.at)(run, from + k * PIX + i) + o;
                        px.0[i * SEG..][..n].copy_from_slice(&self.x[a..a + n]);
                    }
                    for r in 0..t.rows {
                        unsafe {
                            widen(q, w.0.as_mut_ptr(), n);
                            q = q.add(n);
                            for i in (0..m).step_by(4) {
                                let a = acc.as_mut_ptr().add(r * PIX + i);
                                let s = _mm_cvtepi32_ps(four(w.0.as_ptr(), px.0.as_ptr().add(i * SEG), n));
                                _mm_store_ps(a, _mm_add_ps(_mm_load_ps(a), s));
                            }
                        }
                    }
                }
            }
            for (i, out) in out.chunks_exact_mut(t.rows).enumerate() {
                for (r, o) in out.iter_mut().enumerate() {
                    *o = acc[r * PIX + i] * (t.s[r] * self.f) + t.b[r];
                }
            }
        }
    }
}

impl Pen {
    /// true = you pressed stop, then nothing is worked out any more
    fn did(&mut self, millions: f64) -> bool {
        self.work += millions;
        self.watch.done.store((self.work / self.all * 1000.0).min(999.0) as u32, Ordering::Relaxed);
        self.watch.stop.load(Ordering::Relaxed)
    }

    /// Both halves of the chip work on it, if it has two
    fn go<F: Fn(usize, usize) -> usize + Sync>(&mut self, j: Job<F>, out: &mut [f32]) {
        let all = out.len() / j.t.rows;
        let half = if self.two && all > 2 * PIX { (all / 2 + PIX - 1) / PIX * PIX } else { all };
        let (a, b) = out.split_at_mut(half * j.t.rows);
        let each = (j.t.rows * j.t.cols) as f64 / 1e6 * all as f64 / half as f64;
        let stop = self.watch.stop.clone();
        std::thread::scope(|s| {
            if !b.is_empty() {
                s.spawn(|| j.part(half, b, |_| stop.load(Ordering::Relaxed)));
            }
            j.part(0, a, |m| self.did(m as f64 * each));
        });
    }

    /// Rows of numbers times a table
    fn lines(&mut self, t: &Table, v: &[f32]) -> Aligned<f32> {
        let s = biggest(v);
        let mut x = std::mem::replace(&mut self.x, Aligned::new(0));
        room(&mut x, v.len());
        unsafe { squeeze(v.as_ptr(), x.as_mut_ptr(), v.len(), TOP / s) };
        let mut out = Aligned::new(v.len() / t.cols * t.rows);
        self.go(Job { t, x: &x, runs: 1, f: s / TOP, at: |_, i| i * t.cols }, &mut out);
        self.x = x;
        out
    }

    /// A 3x3 look at every pixel (or every second one)
    fn conv(&mut self, t: &Table, p: &Pic, step: usize) -> Pic {
        if t.cols == p.c {
            return Pic { h: p.h, w: p.w, c: t.rows, v: self.lines(t, &p.v) };
        }
        let c = p.c;
        assert_eq!(t.cols, c * 9);
        let (w2, s) = (p.w + 2, biggest(&p.v));
        // one empty pixel all around
        let mut x = std::mem::replace(&mut self.x, Aligned::new(0));
        room(&mut x, (p.h + 2) * w2 * c);
        x[..w2 * c].fill(0);
        x[(p.h + 1) * w2 * c..(p.h + 2) * w2 * c].fill(0);
        for y in 0..p.h {
            let r = (y + 1) * w2 * c;
            x[r..r + c].fill(0);
            x[r + (p.w + 1) * c..r + w2 * c].fill(0);
            unsafe { squeeze(p.v.as_ptr().add(y * p.w * c), x.as_mut_ptr().add(r + c), p.w * c, TOP / s) };
        }
        let mut out = Pic::new(p.h / step, p.w / step, t.rows);
        let wide = out.w;
        self.go(Job { t, x: &x, runs: 3, f: s / TOP, at: |run, i| ((i / wide * step + run) * w2 + i % wide * step) * c }, &mut out.v);
        self.x = x;
        out
    }

    /// Everybody looks at everybody. x asks, y answers
    fn attend(&mut self, x: &[f32], y: &[f32], t: [&Table; 4], heads: usize, only_back: bool) -> Aligned<f32> {
        let d = t[0].rows;
        let (n, m, h) = (x.len() / t[0].cols, y.len() / t[1].cols, d / heads);
        let (q, k, v) = (self.lines(t[0], x), self.lines(t[1], y), self.lines(t[2], y));
        let m8 = (m + 7) / 8 * 8;
        let (sq, sk, sv) = (biggest(&q), biggest(&k), biggest(&v));
        const Q: f32 = 2895.0;
        const S: f32 = 4095.0;
        const V: f32 = 2047.0;
        let (mut ks, mut vs) = (Aligned::<i16>::new((m + 3) * h), Aligned::<i16>::new((h + 3) * m8));
        let mut out = Aligned::<f32>::new(n * d);
        let f = sq / Q * sk / Q / (h as f32).sqrt();
        for a in 0..heads {
            for i in 0..m {
                unsafe { squeeze(k.as_ptr().add(i * d + a * h), ks.as_mut_ptr().add(i * h), h, Q / sk) };
                for j in 0..h {
                    vs[j * m8 + i] = (v[i * d + a * h + j] * (V / sv)) as i16;
                }
            }
            if self.did((2 * n * m * h) as f64 / 1e6) {
                break;
            }
            let part = |from: usize, out: &mut [f32]| {
                let (mut one, mut share) = (Aligned::<i16>::new(h.max(m8)), Aligned::<f32>::new(m8 + 4));
                for (i, out) in out.chunks_exact_mut(d).enumerate() {
                    let i = from + i;
                    let see = if only_back { i + 1 } else { m };
                    unsafe {
                        squeeze(q.as_ptr().add(i * d + a * h), one.as_mut_ptr(), h, Q / sq);
                        for j in (0..see).step_by(4) {
                            let s = dots4(one.as_ptr(), ks.as_ptr().add(j * h), h, h);
                            _mm_storeu_ps(share.as_mut_ptr().add(j), _mm_mul_ps(_mm_set1_ps(f), _mm_cvtepi32_ps(s)));
                        }
                        softmax(&mut share, see);
                        share[see..m8].fill(0.0);
                        let top = biggest(&share[..see]);
                        squeeze(share.as_ptr(), one.as_mut_ptr(), m8, S / top);
                        let f = _mm_set1_ps(top / S * sv / V);
                        for j in (0..h).step_by(4) {
                            let mut s = _mm_setzero_ps();
                            for o in (0..m8).step_by(256) {
                                s = _mm_add_ps(s, _mm_cvtepi32_ps(dots4(one.as_ptr().add(o), vs.as_ptr().add(j * m8 + o), m8, 256.min(m8 - o))));
                            }
                            _mm_storeu_ps(out.as_mut_ptr().add(a * h + j), _mm_mul_ps(s, f));
                        }
                    }
                }
            };
            let half = if self.two { n / 2 } else { n };
            let (one, two) = out.split_at_mut(half * d);
            std::thread::scope(|s| {
                if !two.is_empty() {
                    s.spawn(|| part(half, two));
                }
                part(0, one);
            });
        }
        self.lines(t[3], &out)
    }

    fn pixels(&mut self, layers: &[Pixel], mut x: Pic) -> Pic {
        for l in layers {
            match l {
                Pixel::Conv(t) => x = self.conv(t, &x, 1),
                Pixel::Relu => relu(&mut x.v),
                Pixel::Grow => x = grow(&x),
                Pixel::Block(t) => {
                    let mut a = self.conv(&t[0], &x, 1);
                    relu(&mut a.v);
                    a = self.conv(&t[1], &a, 1);
                    relu(&mut a.v);
                    a = self.conv(&t[2], &a, 1);
                    add(&mut a.v, &x.v);
                    relu(&mut a.v);
                    x = a;
                }
            }
        }
        x
    }

    fn res(&mut self, r: &Res, x: Pic) -> Pic {
        let mut a = twin(&x);
        group_norm(&mut a, &r.n1, 1e-5);
        curve(&mut a.v, 1.0);
        let mut a = self.conv(&r.c1, &a, 1);
        for px in a.v.chunks_exact_mut(r.clock.len()) {
            add(px, r.clock);
        }
        group_norm(&mut a, &r.n2, 1e-5);
        curve(&mut a.v, 1.0);
        let mut a = self.conv(&r.c2, &a, 1);
        match &r.short {
            Some(t) => add(&mut a.v, &self.conv(t, &x, 1).v),
            None => add(&mut a.v, &x.v),
        }
        a
    }

    fn look(&mut self, l: &Look, x: Pic, words: &[f32]) -> Pic {
        let mut a = twin(&x);
        group_norm(&mut a, &l.n, 1e-6);
        let mut v = self.lines(&l.i, &a.v);
        drop(a);
        for (at, own) in [(&l.own, true), (&l.words, false)] {
            let mut n = copy(&v);
            layer_norm(&mut n, &at.n);
            let a = self.attend(&n, if own { &n } else { words }, [&at.q, &at.k, &at.v, &at.o], 8, false);
            add(&mut v, &a);
        }
        let mut n = copy(&v);
        layer_norm(&mut n, &l.n3);
        // half of it decides how much of the other half gets through
        let wide = self.lines(&l.up, &n);
        let half = l.up.rows / 2;
        let mut g = Aligned::new(wide.n / 2);
        for (o, w) in g.chunks_exact_mut(half).zip(wide.chunks_exact(2 * half)) {
            gelu_gate(o, &w[..half], &w[half..]);
        }
        drop(wide);
        add(&mut v, &self.lines(&l.down, &g));
        let mut o = Pic { h: x.h, w: x.w, c: x.c, v: self.lines(&l.o, &v) };
        add(&mut o.v, &x.v);
        o
    }
}

// ---------------------------------------------------------------- the light part

fn copy(v: &[f32]) -> Aligned<f32> {
    let mut a = Aligned::new(v.len());
    a.copy_from_slice(v);
    a
}
fn twin(p: &Pic) -> Pic {
    Pic { v: copy(&p.v), ..*p }
}

fn add(a: &mut [f32], b: &[f32]) {
    a.iter_mut().zip(b).for_each(|(a, b)| *a += b);
}
fn relu(a: &mut [f32]) {
    a.iter_mut().for_each(|v| *v = v.max(0.0));
}

/// every pixel four times
fn grow(p: &Pic) -> Pic {
    let mut o = Pic::new(p.h * 2, p.w * 2, p.c);
    let (c, row) = (p.c, p.w * 2 * p.c);
    for y in 0..p.h {
        for x in 0..p.w {
            let from = &p.v[(y * p.w + x) * c..][..c];
            o.v[2 * y * row + 2 * x * c..][..c].copy_from_slice(from);
            o.v[2 * y * row + (2 * x + 1) * c..][..c].copy_from_slice(from);
        }
        o.v.copy_within(2 * y * row..(2 * y + 1) * row, (2 * y + 1) * row);
    }
    o
}

fn beside(a: &Pic, b: &Pic) -> Pic {
    let mut o = Pic::new(a.h, a.w, a.c + b.c);
    for (o, (a, b)) in o.v.chunks_exact_mut(a.c + b.c).zip(a.v.chunks_exact(a.c).zip(b.v.chunks_exact(b.c))) {
        o[..a.len()].copy_from_slice(a);
        o[a.len()..].copy_from_slice(b);
    }
    o
}

fn layer_norm(v: &mut [f32], n: &Norm) {
    let d = n.0.len();
    for row in v.chunks_exact_mut(d) {
        let mean = row.iter().sum::<f32>() / d as f32;
        let var = row.iter().map(|x| (x - mean) * (x - mean)).sum::<f32>() / d as f32;
        let f = 1.0 / (var + 1e-5).sqrt();
        for ((x, a), b) in row.iter_mut().zip(n.0).zip(n.1) {
            *x = (*x - mean) * f * a + b;
        }
    }
}

/// 32 groups of channels, each over the whole picture
fn group_norm(p: &mut Pic, n: &Norm, eps: f64) {
    let (c, g) = (p.c, p.c / 32);
    let (mut sum, mut sq) = (vec![0f64; c], vec![0f64; c]);
    let (mut a, mut b) = (vec![0f32; c], vec![0f32; c]);
    for line in p.v.chunks_exact(p.w * c) {
        a.fill(0.0);
        b.fill(0.0);
        for px in line.chunks_exact(c) {
            for ((x, a), b) in px.iter().zip(&mut a).zip(&mut b) {
                *a += x;
                *b += x * x;
            }
        }
        for i in 0..c {
            sum[i] += a[i] as f64;
            sq[i] += b[i] as f64;
        }
    }
    let all = (p.h * p.w * g) as f64;
    for k in 0..32 {
        let mean = sum[k * g..(k + 1) * g].iter().sum::<f64>() / all;
        let var = sq[k * g..(k + 1) * g].iter().sum::<f64>() / all - mean * mean;
        let f = 1.0 / (var + eps).sqrt();
        for i in k * g..(k + 1) * g {
            a[i] = n.0[i] * f as f32;
            b[i] = n.1[i] - (mean * f) as f32 * n.0[i];
        }
    }
    for px in p.v.chunks_exact_mut(c) {
        for ((x, a), b) in px.iter_mut().zip(&a).zip(&b) {
            *x = *x * a + b;
        }
    }
}

/// x * sigmoid(k * x)
fn curve(v: &mut [f32], k: f32) {
    let n = v.len();
    let mut f = |i: usize| unsafe {
        let p = v.as_mut_ptr().add(i);
        let x = _mm_loadu_ps(p);
        let e = exp4(_mm_mul_ps(_mm_set1_ps(-k), x));
        _mm_storeu_ps(p, _mm_div_ps(x, _mm_add_ps(_mm_set1_ps(1.0), e)));
    };
    assert!(n % 4 == 0);
    (0..n).step_by(4).for_each(&mut f);
}

/// o = a * gelu(b)
fn gelu_gate(o: &mut [f32], a: &[f32], b: &[f32]) {
    unsafe {
        let one = _mm_set1_ps(1.0);
        let sign = _mm_castsi128_ps(_mm_set1_epi32(i32::MIN));
        for i in (0..o.len()).step_by(4) {
            let b = _mm_loadu_ps(b.as_ptr().add(i));
            let z = _mm_mul_ps(_mm_andnot_ps(sign, b), _mm_set1_ps(std::f32::consts::FRAC_1_SQRT_2));
            let t = _mm_div_ps(one, _mm_add_ps(one, _mm_mul_ps(z, _mm_set1_ps(0.327_591_1))));
            let mut p = _mm_set1_ps(1.061_405_4);
            for c in [-1.453_152, 1.421_413_7, -0.284_496_74, 0.254_829_6] {
                p = _mm_add_ps(_mm_mul_ps(p, t), _mm_set1_ps(c));
            }
            let tail = _mm_mul_ps(_mm_mul_ps(p, t), exp4(_mm_sub_ps(_mm_setzero_ps(), _mm_mul_ps(z, z))));
            let erf = _mm_or_ps(_mm_sub_ps(one, tail), _mm_and_ps(sign, b));
            let share = _mm_mul_ps(_mm_set1_ps(0.5), _mm_add_ps(one, erf));
            _mm_storeu_ps(o.as_mut_ptr().add(i), _mm_mul_ps(_mm_loadu_ps(a.as_ptr().add(i)), _mm_mul_ps(b, share)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn file(name: &str) -> Vec<u8> {
        std::fs::read(format!("{}/{name}", std::env::var("ART").unwrap())).unwrap()
    }
    fn floats(name: &str) -> Vec<f32> {
        file(name).chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()
    }
    fn off(a: &[f32], b: &[f32]) -> f32 {
        assert_eq!(a.len(), b.len());
        let e: f32 = a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum();
        (e / b.iter().map(|b| b * b).sum::<f32>()).sqrt()
    }
    #[test]
    fn same_as_the_original() {
        let mut h = Hand::open(Path::new(&format!("{}/art.meh", std::env::var("ART").unwrap())), Watch::default()).unwrap();
        let ids = h.ids("a photo of a cute orange cat sitting on a couch, detailed fur");
        assert_eq!(ids, file("pictures/packed.ids").chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).collect::<Vec<_>>());
        let t = std::time::Instant::now();
        h.begin(256);
        let w = h.read(&ids);
        println!("words {:?} work {}, off from packed {} from original {}", t.elapsed(), h.p.work, off(&w, &floats("pictures/packed.words")), off(&w, &floats("pictures/original.words")));
        let noise = floats("pictures/packed.noise");
        let t = std::time::Instant::now();
        let p = h.paint(&w, &noise, 32);
        println!("plan {:?} work {}, off from packed {} from original {}, packed from original {}", t.elapsed(), h.p.work, off(&p, &floats("pictures/packed.plan")), off(&p, &floats("pictures/original.plan")), off(&floats("pictures/packed.plan"), &floats("pictures/original.plan")));
        let t = std::time::Instant::now();
        let plan: Vec<f32> = noise.iter().zip(&p).map(|(n, a)| h.mix[0] * n + h.mix[1] * a).collect();
        let px = h.develop(&plan, 32);
        println!("pixels {:?} work {} of {}", t.elapsed(), h.p.work, h.p.all);
        for side in [128, 256, 384, 512] {
            let t = std::time::Instant::now();
            h.draw("a cat", side, &mut Dice::new()).unwrap();
            println!("{side}: {:?}, {:.0} million, thought {:.0}", t.elapsed(), h.p.work, h.p.all);
        }
        std::fs::write(format!("{}/mine.png", std::env::var("ART").unwrap()), crate::studio::png(&px, 256, 256)).unwrap();
    }
}
