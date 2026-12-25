//! His head: opens the .meh file, cuts text into tokens and thinks one token at a time.

use crate::math::*;
use std::collections::HashMap;
use std::fs::File;
use std::os::fd::AsRawFd;

pub const MAX_REPLY: usize = 160;

pub struct Conf {
    pub dim: usize,
    pub hidden: usize,
    pub layers: usize,
    pub heads: usize,
    pub kv: usize,
    pub vocab: usize,
    pub ctx: usize,
    pub im_start: u32,
    pub im_end: u32,
    single_digits: bool,
    eps: f32,
}

struct Layer {
    n1: &'static [f32],
    n2: &'static [f32],
    q: Mat,
    k: Mat,
    v: Mat,
    o: Mat,
    w1: Mat,
    w2: Mat,
    w3: Mat,
}

pub struct Reader {
    pub file: &'static [u8],
    pub at: usize,
}
impl Reader {
    pub fn take(&mut self, n: usize) -> Result<&'static [u8], String> {
        let r = self.file.get(self.at..self.at + n).ok_or("the brain file is not complete, download it again")?;
        self.at += n;
        Ok(r)
    }
    pub fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    pub fn align(&mut self, n: usize) {
        self.at = (self.at + n - 1) / n * n;
    }
    pub fn floats(&mut self, n: usize) -> Result<&'static [f32], String> {
        self.align(64);
        let b = self.take(n * 4)?;
        Ok(unsafe { std::slice::from_raw_parts(b.as_ptr() as *const f32, n) })
    }
    fn mat(&mut self, rows: usize, cols: usize) -> Result<Mat, String> {
        self.align(64);
        let q = self.take(rows * cols)?.as_ptr() as *const i8;
        let s = self.floats(rows * (cols / GROUP))?.as_ptr();
        Ok(Mat { q, s, rows, cols })
    }
}

pub struct Brain {
    pub c: Conf,
    pub math: Math,
    pub words: Vec<&'static [u8]>,
    byte_id: Vec<u32>,
    merges: HashMap<(u32, u32), (u32, u32), Quick>,
    table: Mat,
    layers: Vec<Layer>,
    last: &'static [f32],
    keys: Aligned<f32>,
    values: Aligned<f32>,
    cos: Vec<f32>,
    sin: Vec<f32>,
    x: Aligned<f32>,
    y: Aligned<f32>,
    q: Aligned<f32>,
    a: Aligned<f32>,
    b: Aligned<f32>,
    att: Vec<f32>,
    pub scores: Vec<f32>,
    /// the tokens he may say. The others are only for reading
    pub may: Vec<u32>,
}

/// A very small hash, good enough for pairs of numbers
#[derive(Default, Clone, Copy)]
pub struct Quick(u32);
impl std::hash::Hasher for Quick {
    fn finish(&self) -> u64 {
        let h = self.0 ^ (self.0 >> 15);
        (h as u64) << 25 ^ h as u64
    }
    fn write(&mut self, b: &[u8]) {
        for &c in b {
            self.write_u32(c as u32)
        }
    }
    fn write_u32(&mut self, v: u32) {
        self.0 = (self.0.rotate_left(5) ^ v).wrapping_mul(0x9E37_79B1);
    }
}
impl std::hash::BuildHasher for Quick {
    type Hasher = Quick;
    fn build_hasher(&self) -> Quick {
        Quick(0)
    }
}

/// The file as memory, without loading it. Linux reads the parts when they are needed
pub fn map(path: &std::path::Path, missing: &str) -> Result<&'static [u8], String> {
    let f = File::open(path).map_err(|_| missing.to_string())?;
    let n = f.metadata().map_err(|e| e.to_string())?.len() as usize;
    let p = unsafe { libc::mmap(std::ptr::null_mut(), n.max(1), libc::PROT_READ, libc::MAP_PRIVATE, f.as_raw_fd(), 0) };
    if p == libc::MAP_FAILED {
        return Err("cannot read the file".into());
    }
    Ok(unsafe { std::slice::from_raw_parts(p as *const u8, n) })
}

impl Brain {
    pub fn open(path: &std::path::Path, lines: &str) -> Result<Brain, String> {
        let mut r = Reader { file: map(path, "no brain found")?, at: 0 };
        if r.take(8)? != b"MEHBRN1\0" {
            return Err("this is not a .meh brain".into());
        }
        let mut n = [0usize; 11];
        for v in n.iter_mut() {
            *v = r.u32()? as usize;
        }
        let theta = f32::from_bits(r.u32()?) as f64;
        let eps = f32::from_bits(r.u32()?);
        let c = Conf { dim: n[0], hidden: n[1], layers: n[2], heads: n[3], kv: n[4], vocab: n[5], ctx: n[6], im_start: n[8] as u32, im_end: n[9] as u32, single_digits: n[10] != 0, eps };
        let mut words = Vec::with_capacity(c.vocab);
        for _ in 0..c.vocab {
            let l = u16::from_le_bytes(r.take(2)?.try_into().unwrap()) as usize;
            words.push(r.take(l)?);
        }
        r.align(4);
        let byte_id = (0..256).map(|_| r.u32()).collect::<Result<_, _>>()?;
        let mut merges = HashMap::with_capacity_and_hasher(n[7], Quick(0));
        for rank in 0..n[7] as u32 {
            let (a, b, to) = (r.u32()?, r.u32()?, r.u32()?);
            merges.entry((a, b)).or_insert((rank, to));
        }
        let hd = c.dim / c.heads;
        let kd = hd * c.kv;
        let table = r.mat(c.vocab, c.dim)?;
        let mut layers = Vec::new();
        for _ in 0..c.layers {
            let n1 = r.floats(c.dim)?;
            let (q, k, v, o) = (r.mat(c.dim, c.dim)?, r.mat(kd, c.dim)?, r.mat(kd, c.dim)?, r.mat(c.dim, c.dim)?);
            let n2 = r.floats(c.dim)?;
            let (w1, w3, w2) = (r.mat(c.hidden, c.dim)?, r.mat(c.hidden, c.dim)?, r.mat(c.dim, c.hidden)?);
            layers.push(Layer { n1, n2, q, k, v, o, w1, w2, w3 });
        }
        let last = r.floats(c.dim)?;
        // read everything once now, so the first answer isn't slow
        let mut wake = 0u8;
        for i in (0..r.file.len()).step_by(4096) {
            wake = wake.wrapping_add(unsafe { std::ptr::read_volatile(&r.file[i]) });
        }
        std::hint::black_box(wake);
        let (mut cos, mut sin) = (Vec::new(), Vec::new());
        for p in 0..c.ctx {
            for i in 0..hd / 2 {
                let f = p as f64 / theta.powf(2.0 * i as f64 / hd as f64);
                cos.push(f.cos() as f32);
                sin.push(f.sin() as f32);
            }
        }
        let big = c.hidden.max(c.dim);
        let mut math = Math::new(big);
        math.pick(&layers[0].w1);
        let mut b = Brain {
            math,
            byte_id,
            merges,
            table,
            layers,
            last,
            keys: Aligned::new(c.layers * c.ctx * kd),
            values: Aligned::new(c.layers * c.ctx * kd),
            cos,
            sin,
            x: Aligned::new(big),
            y: Aligned::new(big),
            q: Aligned::new(big),
            a: Aligned::new(big),
            b: Aligned::new(big),
            att: vec![0.0; c.ctx + 4],
            scores: vec![0.0; c.vocab],
            may: vec![],
            words,
            c,
        };
        let mut ok: Vec<bool> = b.words.iter().map(|w| may_say(w)).collect();
        ok[b.c.im_end as usize] = true;
        for row in lines.lines().filter(|l| !l.starts_with(['?', '#'])) {
            let row = row.split_once(" > ").map_or(row.trim_start_matches("! "), |r| r.1);
            if row.starts_with(|c: char| c.is_lowercase()) {
                continue; // those are your lines, not his
            }
            for t in b.encode(row) {
                ok[t as usize] = true;
            }
        }
        b.may = (0..b.c.vocab as u32).filter(|&i| ok[i as usize]).collect();
        Ok(b)
    }

    /// one of the big tables, for trying out the speed
    pub fn big_table(&self) -> Mat {
        self.layers[self.layers.len() / 2].w1
    }

    fn norm(out: &mut [f32], v: &[f32], w: &[f32], eps: f32) {
        let f = 1.0 / (dot(v, v) / v.len() as f32 + eps).sqrt();
        for i in 0..v.len() {
            out[i] = v[i] * w[i] * f;
        }
    }

    /// Reads one token at this place. speak: also work out what could come next
    pub fn step(&mut self, token: u32, pos: usize, speak: bool) {
        let c = &self.c;
        let (dim, hd, ctx) = (c.dim, c.dim / c.heads, c.ctx);
        let (kd, per) = (hd * c.kv, c.heads / c.kv);
        let t = token as usize;
        for i in 0..dim {
            unsafe { self.x[i] = *self.table.q.add(t * dim + i) as f32 * *self.table.s.add(t * (dim / GROUP) + i / GROUP) }
        }
        let (cos, sin) = (&self.cos[pos * hd / 2..(pos + 1) * hd / 2], &self.sin[pos * hd / 2..(pos + 1) * hd / 2]);
        let turn = |v: &mut [f32]| {
            let (a, b) = v.split_at_mut(hd / 2);
            for i in 0..hd / 2 {
                let (x, y) = (a[i], b[i]);
                a[i] = x * cos[i] - y * sin[i];
                b[i] = y * cos[i] + x * sin[i];
            }
        };
        for (l, a) in self.layers.iter().enumerate() {
            let here = (l * ctx + pos) * kd;
            Self::norm(&mut self.y[..dim], &self.x[..dim], a.n1, c.eps);
            self.math.times(&mut self.q[..dim], &self.y[..dim], &a.q);
            self.math.times(&mut self.keys[here..here + kd], &self.y[..dim], &a.k);
            self.math.times(&mut self.values[here..here + kd], &self.y[..dim], &a.v);
            self.q[..dim].chunks_exact_mut(hd).for_each(turn);
            self.keys[here..here + kd].chunks_exact_mut(hd).for_each(turn);
            self.y[..dim].fill(0.0);
            let f = 1.0 / (hd as f32).sqrt();
            for h in 0..c.heads {
                let q = &self.q[h * hd..(h + 1) * hd];
                let base = l * ctx * kd + h / per * hd;
                for p in 0..=pos {
                    self.att[p] = dot(q, &self.keys[base + p * kd..base + p * kd + hd]) * f;
                }
                softmax(&mut self.att, pos + 1);
                let out = &mut self.y[h * hd..(h + 1) * hd];
                for p in 0..=pos {
                    if self.att[p] > 1e-7 {
                        add_scaled(out, &self.values[base + p * kd..base + p * kd + hd], self.att[p]);
                    }
                }
            }
            self.math.times(&mut self.a[..dim], &self.y[..dim], &a.o);
            add_scaled(&mut self.x[..dim], &self.a[..dim], 1.0);
            Self::norm(&mut self.y[..dim], &self.x[..dim], a.n2, c.eps);
            self.math.times(&mut self.a[..], &self.y[..dim], &a.w1);
            self.math.times(&mut self.b[..], &self.y[..dim], &a.w3);
            gate(&mut self.a[..c.hidden], &self.b[..c.hidden]);
            self.math.times(&mut self.y[..dim], &self.a[..c.hidden], &a.w2);
            add_scaled(&mut self.x[..dim], &self.y[..dim], 1.0);
        }
        if speak {
            Self::norm(&mut self.y[..dim], &self.x[..dim], self.last, c.eps);
            self.math.times_some(&mut self.scores, &self.y[..dim], &self.table, &self.may);
        }
    }

    // ---------------------------------------------------------------- text <-> tokens

    fn piece(&self, s: &[u8], out: &mut Vec<u32>) {
        let mut t: Vec<u32> = s.iter().map(|&b| self.byte_id[b as usize]).collect();
        loop {
            let best = t.windows(2).enumerate().filter_map(|(i, w)| self.merges.get(&(w[0], w[1])).map(|&(r, to)| (r, i, to))).min();
            let Some((_, i, to)) = best else { break };
            t[i] = to;
            t.remove(i + 1);
        }
        out.extend(t);
    }

    pub fn encode(&self, text: &str) -> Vec<u32> {
        let mut out = Vec::new();
        if !self.c.single_digits {
            self.encode_part(text, &mut out);
            return out;
        }
        let b = text.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if b[i].is_ascii_digit() {
                self.piece(&b[i..i + 1], &mut out);
                i += 1;
                continue;
            }
            let j = (i..b.len()).find(|&j| b[j].is_ascii_digit()).unwrap_or(b.len());
            self.encode_part(&text[i..j], &mut out);
            i = j;
        }
        out
    }

    /// The same cuts GPT-2 makes: words with the blank in front, numbers, signs, blanks
    fn encode_part(&self, text: &str, out: &mut Vec<u32>) {
        let s: Vec<(usize, char)> = text.char_indices().collect();
        let at = |i: usize| s.get(i).map_or(text.len(), |v| v.0);
        let kind = |c: char| if c.is_whitespace() { 0 } else if c.is_alphabetic() { 1 } else if c.is_numeric() { 2 } else { 3 };
        let mut i = 0;
        while i < s.len() {
            let from = i;
            let rest = &text[at(i)..];
            if let Some(n) = ["'s", "'t", "'re", "'ve", "'m", "'ll", "'d"].iter().find(|p| rest.starts_with(**p)).map(|p| p.len()) {
                self.piece(rest[..n].as_bytes(), out);
                i += n;
                continue;
            }
            let mut k = kind(s[i].1);
            if k == 0 {
                let mut e = i;
                while e < s.len() && kind(s[e].1) == 0 {
                    e += 1;
                }
                if e < s.len() && e - i > 1 {
                    e -= 1; // the last blank goes with the next word
                } else if e < s.len() && s[i].1 == ' ' {
                    i += 1;
                    k = kind(s[i].1);
                    while i < s.len() && kind(s[i].1) == k {
                        i += 1;
                    }
                    self.piece(text[at(from)..at(i)].as_bytes(), out);
                    continue;
                }
                self.piece(text[at(i)..at(e)].as_bytes(), out);
                i = e;
                continue;
            }
            while i < s.len() && kind(s[i].1) == k {
                i += 1;
            }
            self.piece(text[at(from)..at(i)].as_bytes(), out);
        }
    }

    // ---------------------------------------------------------------- picking the next word

    pub fn choose(&mut self, said: &[u32], heat: f32, dice: &mut Dice) -> (u32, Vec<u8>) {
        let from = said.len().saturating_sub(64);
        let mut done: Vec<u32> = Vec::new();
        for &t in &said[from..] {
            if !done.contains(&t) {
                done.push(t);
                if let Ok(i) = self.may.binary_search(&t) {
                    let v = &mut self.scores[i];
                    *v = if *v > 0.0 { *v / 1.15 } else { *v * 1.15 };
                }
            }
        }
        const TOP: usize = 40;
        let mut best: Vec<(f32, u32)> = Vec::with_capacity(TOP + 1);
        for (i, &v) in self.scores[..self.may.len()].iter().enumerate() {
            if best.len() < TOP || v > best[TOP - 1].0 {
                let at = best.partition_point(|b| b.0 >= v);
                best.insert(at, (v, self.may[i]));
                best.truncate(TOP);
            }
        }
        self.look_twice(&mut best);
        if heat < 0.01 {
            return self.big(best[0].1);
        }
        let top = best[0].0;
        let share: Vec<f32> = best.iter().map(|b| ((b.0 - top) / heat).exp()).collect();
        let all: f32 = share.iter().sum();
        let (mut run, mut keep) = (0.0, 0);
        while keep < share.len() {
            run += share[keep];
            keep += 1;
            if run >= 0.9 * all {
                break;
            }
        }
        let mut r = dice.next() * run;
        for i in 0..keep {
            r -= share[i];
            if r <= 0.0 {
                return self.big(best[i].1);
            }
        }
        self.big(best[0].1)
    }

    /// He only thought about words that start big. "Of" + "paint" would become "Ofpaint" then, when he
    /// meant "of paint". So for the few best ones the small word with a blank gets a chance too.
    fn look_twice(&mut self, best: &mut [(f32, u32)]) {
        let (mut twins, mut at) = (Vec::new(), Vec::new());
        for (i, b) in best.iter().enumerate() {
            let w = self.words[b.1 as usize];
            if w.first().map_or(false, |c| c.is_ascii_lowercase()) {
                if let Some(t) = self.one(&[b" ", w].concat()) {
                    twins.push(t);
                    at.push(i);
                }
            }
        }
        let mut s = vec![0f32; twins.len()];
        let dim = self.c.dim;
        self.math.times_some(&mut s, &self.y[..dim], &self.table, &twins);
        for (k, &i) in at.iter().enumerate() {
            if s[k] > best[i].0 {
                best[i] = (s[k], twins[k]);
            }
        }
        best.sort_by(|a, b| b.0.total_cmp(&a.0));
    }

    /// The token for exactly this text, if there is one
    fn one(&self, w: &[u8]) -> Option<u32> {
        let mut t = Vec::new();
        self.piece(w, &mut t);
        (t.len() == 1).then(|| t[0])
    }

    /// Every Word Starts Big. Gives the token to remember and the letters to show
    fn big(&self, t: u32) -> (u32, Vec<u8>) {
        let mut w = self.words[t as usize].to_vec();
        if w.len() > 1 && w[0] == b' ' && w[1].is_ascii_lowercase() && self.may.binary_search(&t).is_err() {
            w[1] = w[1].to_ascii_uppercase();
            return (self.one(&w).unwrap_or(t), w);
        }
        (t, w)
    }
}

/// He Writes Like This, so words that start small are only for reading (the ones in his own lines
/// are added again in `open`). Leaving the rest out makes every word a bit faster.
fn may_say(w: &[u8]) -> bool {
    match w {
        [] => false,
        [b' ', c, ..] => *c < 0x80 && !c.is_ascii_lowercase(),
        [c, ..] => *c < 0x80,
    }
}

/// Random numbers, small and quick
pub struct Dice(u32);
impl Dice {
    pub fn new() -> Dice {
        let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(1, |d| d.subsec_nanos() ^ d.as_secs() as u32);
        Dice(t | 1)
    }
    pub fn next(&mut self) -> f32 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 17;
        self.0 ^= self.0 << 5;
        (self.0 >> 8) as f32 / (1 << 24) as f32
    }
    pub fn pick<'a, T>(&mut self, v: &'a [T]) -> &'a T {
        &v[(self.next() * v.len() as f32) as usize % v.len()]
    }
}
