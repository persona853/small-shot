//! The part that has to be fast.
//!
//! A brain is mostly one thing: a big table of 8 bit numbers times a list of numbers, 130 million
//! multiplications for every piece of a word. A few ways to do that are in here, all give the same
//! result. "Ahead" asks the memory for the next numbers early. Which one wins depends on the processor, so Meh tries them when he wakes up
//! and keeps the best. (On a Pentium M from 2008 the really old MMX way can beat the newer SSE2.)

#[cfg(target_arch = "x86")]
use core::arch::x86::*;
#[cfg(target_arch = "x86_64")]
use core::arch::x86_64::*;

pub const GROUP: usize = 64;

/// A table of weights: every 64 of them share one scale.
#[derive(Clone, Copy)]
pub struct Mat {
    pub q: *const i8,
    pub s: *const f32,
    pub rows: usize,
    pub cols: usize,
}
unsafe impl Send for Mat {}
unsafe impl Sync for Mat {}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Way {
    Shift,
    ShiftAhead,
    Mmx,
    MmxAhead,
}
pub const WAYS: [Way; 4] = [Way::Shift, Way::ShiftAhead, Way::Mmx, Way::MmxAhead];

/// Memory that starts at a multiple of 64
pub struct Aligned<T> {
    v: Vec<T>,
    at: usize,
    pub n: usize,
}
impl<T: Copy + Default> Aligned<T> {
    pub fn new(n: usize) -> Self {
        let extra = 64 / std::mem::size_of::<T>();
        let v = vec![T::default(); n + extra];
        let at = (64 - v.as_ptr() as usize % 64) % 64 / std::mem::size_of::<T>();
        Aligned { v, at, n }
    }
}
impl<T> std::ops::Deref for Aligned<T> {
    type Target = [T];
    fn deref(&self) -> &[T] {
        &self.v[self.at..self.at + self.n]
    }
}
impl<T> std::ops::DerefMut for Aligned<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        &mut self.v[self.at..self.at + self.n]
    }
}

pub struct Math {
    pub way: Way,
    x: Aligned<i16>,
}

unsafe fn sum4(v: __m128) -> f32 {
    let mut t = [0f32; 4];
    _mm_storeu_ps(t.as_mut_ptr(), v);
    t[0] + t[1] + t[2] + t[3]
}

impl Math {
    pub fn new(biggest: usize) -> Self {
        Math { way: Way::Shift, x: Aligned::new(biggest + 64) }
    }

    /// floats -> 12 bit numbers, in the order the chosen way likes
    fn squeeze(&mut self, v: &[f32]) -> f32 {
        let n = v.len();
        unsafe {
            let sign = _mm_castsi128_ps(_mm_set1_epi32(0x7fff_ffff));
            let mut big = _mm_setzero_ps();
            for i in (0..n).step_by(4) {
                big = _mm_max_ps(big, _mm_and_ps(sign, _mm_loadu_ps(v.as_ptr().add(i))));
            }
            let mut t = [0f32; 4];
            _mm_storeu_ps(t.as_mut_ptr(), big);
            let m = t.iter().fold(1e-12f32, |a, &b| a.max(b));
            let f = _mm_set1_ps(2047.0 / m);
            let x = self.x.as_mut_ptr();
            let read = |i: usize| {
                _mm_packs_epi32(
                    _mm_cvtps_epi32(_mm_mul_ps(f, _mm_loadu_ps(v.as_ptr().add(i)))),
                    _mm_cvtps_epi32(_mm_mul_ps(f, _mm_loadu_ps(v.as_ptr().add(i + 4)))),
                )
            };
            match self.way {
                Way::Shift | Way::ShiftAhead => {
                    // 8 even ones, then 8 odd ones
                    for i in (0..n).step_by(16) {
                        let (a, b) = (read(i), read(i + 8));
                        let even = |v| _mm_srai_epi32(_mm_slli_epi32(v, 16), 16);
                        _mm_store_si128(x.add(i) as *mut __m128i, _mm_packs_epi32(even(a), even(b)));
                        _mm_store_si128(x.add(i + 8) as *mut __m128i, _mm_packs_epi32(_mm_srai_epi32(a, 16), _mm_srai_epi32(b, 16)));
                    }
                }
                Way::Mmx | Way::MmxAhead => {
                    // 4 even ones, then 4 odd ones
                    for i in (0..n).step_by(8) {
                        let a = read(i);
                        let even = _mm_srai_epi32(_mm_slli_epi32(a, 16), 16);
                        _mm_store_si128(x.add(i) as *mut __m128i, _mm_packs_epi32(even, _mm_srai_epi32(a, 16)));
                    }
                }
            }
            m / 2047.0
        }
    }

    /// out = m * v
    pub fn times(&mut self, out: &mut [f32], v: &[f32], m: &Mat) {
        let f = self.squeeze(v);
        for (r, o) in out.iter_mut().enumerate().take(m.rows) {
            *o = unsafe { self.row(m, r) } * f;
        }
    }

    /// The same, but only for some rows (the words he could say)
    pub fn times_some(&mut self, out: &mut [f32], v: &[f32], m: &Mat, rows: &[u32]) {
        let f = self.squeeze(v);
        for (o, &r) in out.iter_mut().zip(rows) {
            *o = unsafe { self.row(m, r as usize) } * f;
        }
    }

    #[inline(always)]
    unsafe fn row(&self, m: &Mat, r: usize) -> f32 {
        let groups = m.cols / GROUP;
        let w = m.q.add(r * m.cols);
        let s = m.s.add(r * groups);
        let x = self.x.as_ptr();
        match self.way {
            Way::Shift => row_shift::<false>(w, x, s, groups),
            Way::ShiftAhead => row_shift::<true>(w, x, s, groups),
            Way::Mmx => row_mmx(w, x, s, groups),
            Way::MmxAhead => row_mmx_ahead(w, x, s, groups),
        }
    }

    /// Tries all ways on real weights and keeps the fastest. Returns the times in ms per million.
    pub fn pick(&mut self, m: &Mat) -> Vec<(Way, f64)> {
        let v: Vec<f32> = (0..m.cols).map(|i| ((i * 37 % 101) as f32 - 50.0) / 50.0).collect();
        let rows = m.rows.min(4_000_000 / m.cols);
        let part = Mat { rows, ..*m };
        let mut out = vec![0f32; rows];
        let mut best: Vec<(Way, f64)> = WAYS.iter().map(|&w| (w, f64::MAX)).collect();
        for _ in 0..3 {
            for b in best.iter_mut() {
                self.way = b.0;
                let t = std::time::Instant::now();
                self.times(&mut out, &v, &part);
                b.1 = b.1.min(t.elapsed().as_secs_f64() * 1e9 / (rows * m.cols) as f64);
            }
        }
        self.way = best.iter().min_by(|a, b| a.1.total_cmp(&b.1)).unwrap().0;
        best
    }
}

#[inline(always)]
unsafe fn row_shift<const AHEAD: bool>(w: *const i8, x: *const i16, s: *const f32, groups: usize) -> f32 {
    let (mut w, mut x, mut sum) = (w as *const __m128i, x as *const __m128i, _mm_setzero_ps());
    for g in 0..groups {
        if AHEAD {
            _mm_prefetch::<_MM_HINT_NTA>((w as *const i8).wrapping_add(512));
        }
        let mut acc = _mm_setzero_si128();
        for _ in 0..GROUP / 16 {
            let b = _mm_load_si128(w);
            let even = _mm_srai_epi16(_mm_slli_epi16(b, 8), 8);
            let odd = _mm_srai_epi16(b, 8);
            acc = _mm_add_epi32(acc, _mm_madd_epi16(even, _mm_load_si128(x)));
            acc = _mm_add_epi32(acc, _mm_madd_epi16(odd, _mm_load_si128(x.add(1))));
            w = w.add(1);
            x = x.add(2);
        }
        sum = _mm_add_ps(sum, _mm_mul_ps(_mm_cvtepi32_ps(acc), _mm_set1_ps(*s.add(g))));
    }
    sum4(sum)
}

macro_rules! eight { ($a:literal, $b:literal, $c:literal) => { concat!(
    "movq mm0, [{w}+", $a, "]\n", "movq mm1, mm0\n", "psllw mm1, 8\n", "psraw mm0, 8\n", "psraw mm1, 8\n",
    "pmaddwd mm0, [{x}+", $c, "]\n", "pmaddwd mm1, [{x}+", $b, "]\n", "paddd mm7, mm0\n", "paddd mm7, mm1\n") } }

macro_rules! mmx_way { ($name:ident, $($first:literal)?) => {
#[inline(always)]
unsafe fn $name(w: *const i8, x: *const i16, s: *const f32, groups: usize) -> f32 {
    let mut sum = _mm_setzero_ps();
    core::arch::asm!(
        "2:",
        $($first,)?
        "pxor mm7, mm7",
        eight!("0", "0", "8"), eight!("8", "16", "24"), eight!("16", "32", "40"), eight!("24", "48", "56"),
        eight!("32", "64", "72"), eight!("40", "80", "88"), eight!("48", "96", "104"), eight!("56", "112", "120"),
        "movq2dq {t}, mm7",
        "cvtdq2ps {t}, {t}",
        "movss {f}, dword ptr [{s}]",
        "shufps {f}, {f}, 0",
        "mulps {t}, {f}",
        "addps {sum}, {t}",
        "add {w}, 64",
        "add {x}, 128",
        "add {s}, 4",
        "dec {g}",
        "jnz 2b",
        "emms",
        w = inout(reg) w => _, x = inout(reg) x => _, s = inout(reg) s => _, g = inout(reg) groups => _,
        sum = inout(xmm_reg) sum, t = out(xmm_reg) _, f = out(xmm_reg) _,
        out("mm0") _, out("mm1") _, out("mm2") _, out("mm3") _, out("mm4") _, out("mm5") _, out("mm6") _, out("mm7") _,
        out("st(0)") _, out("st(1)") _, out("st(2)") _, out("st(3)") _, out("st(4)") _, out("st(5)") _, out("st(6)") _, out("st(7)") _,
        options(nostack, readonly)
    );
    sum4(sum)
}
} }
mmx_way!(row_mmx,);
mmx_way!(row_mmx_ahead, "prefetchnta [{w}+512]");

pub fn dot(a: &[f32], b: &[f32]) -> f32 {
    unsafe {
        let mut s = _mm_setzero_ps();
        for i in (0..a.len()).step_by(4) {
            s = _mm_add_ps(s, _mm_mul_ps(_mm_loadu_ps(a.as_ptr().add(i)), _mm_loadu_ps(b.as_ptr().add(i))));
        }
        sum4(s)
    }
}

pub fn add_scaled(a: &mut [f32], b: &[f32], f: f32) {
    unsafe {
        let m = _mm_set1_ps(f);
        for i in (0..a.len()).step_by(4) {
            let p = a.as_mut_ptr().add(i);
            _mm_storeu_ps(p, _mm_add_ps(_mm_loadu_ps(p), _mm_mul_ps(m, _mm_loadu_ps(b.as_ptr().add(i)))));
        }
    }
}

/// e^x, four at once, right to about 7 digits
#[inline(always)]
pub unsafe fn exp4(x: __m128) -> __m128 {
    let x = _mm_min_ps(_mm_max_ps(x, _mm_set1_ps(-87.0)), _mm_set1_ps(88.0));
    let n = _mm_cvtps_epi32(_mm_mul_ps(x, _mm_set1_ps(std::f32::consts::LOG2_E)));
    let k = _mm_cvtepi32_ps(n);
    let r = _mm_sub_ps(_mm_sub_ps(x, _mm_mul_ps(k, _mm_set1_ps(0.693_359_4))), _mm_mul_ps(k, _mm_set1_ps(-2.121_944_4e-4)));
    let mut p = _mm_set1_ps(1.0 / 720.0);
    for c in [1.0 / 120.0, 1.0 / 24.0, 1.0 / 6.0, 0.5, 1.0, 1.0] {
        p = _mm_add_ps(_mm_mul_ps(p, r), _mm_set1_ps(c));
    }
    _mm_castsi128_ps(_mm_add_epi32(_mm_castps_si128(p), _mm_slli_epi32(n, 23)))
}

/// a = silu(a) * b
pub fn gate(a: &mut [f32], b: &[f32]) {
    unsafe {
        let one = _mm_set1_ps(1.0);
        for i in (0..a.len()).step_by(4) {
            let p = a.as_mut_ptr().add(i);
            let v = _mm_loadu_ps(p);
            let d = _mm_add_ps(one, exp4(_mm_sub_ps(_mm_setzero_ps(), v)));
            _mm_storeu_ps(p, _mm_mul_ps(_mm_div_ps(v, d), _mm_loadu_ps(b.as_ptr().add(i))));
        }
    }
}

/// Turns scores into shares that add up to 1. The list may be longer than needed (it works in fours).
pub fn softmax(a: &mut [f32], n: usize) {
    let top = a[..n].iter().fold(f32::MIN, |m, &v| m.max(v));
    let up = (n + 3) / 4 * 4;
    for v in &mut a[n..up] {
        *v = f32::MIN / 4.0;
    }
    unsafe {
        let t = _mm_set1_ps(top);
        for i in (0..up).step_by(4) {
            let p = a.as_mut_ptr().add(i);
            _mm_storeu_ps(p, exp4(_mm_sub_ps(_mm_loadu_ps(p), t)));
        }
    }
    let sum: f32 = a[..n].iter().sum();
    a[..n].iter_mut().for_each(|v| *v /= sum);
}
