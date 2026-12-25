//! A small software painter for old CPUs. The page engine describes what to draw,
//! this puts it into plain 32-bit pixels: rectangles, text, pictures, curves, shadows.
use anyrender::{
    AntiAliasing, BoxShadowKind, Filter, Glyph, GlyphPixelSnap, MaskMode, NonUniformRoundedRect, NormalizedCoord,
    Paint, PaintRef, PaintScene, RenderContext,
};
use kurbo::{Affine, PathEl, Point, Rect, Shape, Stroke, Vec2};
use peniko::{BlendMode, Color, Extend, Fill, FontData, Gradient, GradientKind, ImageData, ImageFormat, StyleRef};
use skrifa::instance::{LocationRef, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, GlyphId, MetadataProvider};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct IRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl IRect {
    pub fn new(x0: i32, y0: i32, x1: i32, y1: i32) -> IRect {
        IRect { x0, y0, x1, y1 }
    }
    pub fn cut(&self, o: &IRect) -> IRect {
        IRect::new(self.x0.max(o.x0), self.y0.max(o.y0), self.x1.min(o.x1), self.y1.min(o.y1))
    }
    pub fn empty(&self) -> bool {
        self.x1 <= self.x0 || self.y1 <= self.y0
    }
    fn w(&self) -> usize {
        (self.x1 - self.x0).max(0) as usize
    }
    fn h(&self) -> usize {
        (self.y1 - self.y0).max(0) as usize
    }
    fn around(r: Rect) -> IRect {
        let f = |v: f64| v.clamp(-1e6, 1e6);
        IRect::new(f(r.x0.floor()) as i32, f(r.y0.floor()) as i32, f(r.x1.ceil()) as i32, f(r.y1.ceil()) as i32)
    }
}

/// Coverage of a shape, 0 to 255 per pixel.
pub struct Mask {
    r: IRect,
    a: Vec<u8>,
}

impl Mask {
    fn row(&self, y: i32, x0: i32, x1: i32) -> &[u8] {
        let i = (y - self.r.y0) as usize * self.r.w();
        &self.a[i + (x0 - self.r.x0) as usize..i + (x1 - self.r.x0) as usize]
    }
}

#[derive(Clone)]
struct Clip {
    r: IRect,
    mask: Option<Rc<Mask>>,
}

enum Kind {
    Clip,
    Alpha(f32),
    Mask(MaskMode),
}

struct Layer {
    kind: Kind,
    clip: Clip,           // before this layer
    buf: Option<Surface>, // where the layer's own pixels go
}

struct Surface {
    px: *mut u32,
    own: Vec<u32>,
    r: IRect,
    stride: usize,
}

/// Things worth keeping between frames.
#[derive(Default)]
pub struct Cache {
    glyphs: HashMap<(u64, u32, u32, u8), Rc<GlyphMask>>,
    glyph_bytes: usize,
    pics: HashMap<(u64, u32, u32), (Rc<Vec<u32>>, u32)>,
    pic_bytes: usize,
    tick: u32,
}

struct GlyphMask {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    a: Vec<u8>,
}

impl Cache {
    pub fn clear(&mut self) {
        *self = Cache::default();
    }
}

pub struct Painter<'c> {
    layers: Vec<Layer>,
    base: Surface,
    clip: Clip,
    cache: &'c mut Cache,
    edges: Vec<Edge>,
}

#[derive(Clone, Copy)]
struct Edge {
    y0: f32,
    y1: f32,
    x0: f32, // at y0
    dx: f32,
    dir: f32,
}

fn premul(c: Color, alpha: f32) -> u32 {
    let c = c.to_rgba8();
    let a = (c.a as f32 * alpha.clamp(0.0, 1.0) + 0.5) as u32;
    let m = |v: u8| (v as u32 * a + 127) / 255;
    a << 24 | m(c.r) << 16 | m(c.g) << 8 | m(c.b)
}

#[inline(always)]
fn over(d: u32, s: u32) -> u32 {
    let ia = 256 - (s >> 24) - (s >> 31);
    let rb = ((d & 0x00ff_00ff) * ia >> 8) & 0x00ff_00ff;
    let ag = ((d >> 8) & 0x00ff_00ff) * ia & 0xff00_ff00;
    s.wrapping_add(rb | ag)
}

#[inline(always)]
fn scale(s: u32, a: u32) -> u32 {
    let a = a + (a >> 7);
    let rb = ((s & 0x00ff_00ff) * a >> 8) & 0x00ff_00ff;
    let ag = ((s >> 8) & 0x00ff_00ff) * a & 0xff00_ff00;
    rb | ag
}

enum Shade<'a> {
    Solid(u32),
    Grad { lut: Vec<u32>, g: &'a Gradient, inv: Affine },
    Pic { px: Rc<Vec<u32>>, w: i32, h: i32, inv: Affine, rx: Extend, ry: Extend, alpha: u32, exact: bool },
}

impl Shade<'_> {
    fn fill(&self, y: i32, x0: i32, out: &mut [u32]) {
        match self {
            Shade::Solid(c) => out.fill(*c),
            Shade::Grad { lut, g, inv } => {
                let p = *inv * Point::new(x0 as f64 + 0.5, y as f64 + 0.5);
                let c = inv.as_coeffs();
                let (mut px, mut py) = (p.x as f32, p.y as f32);
                let (dx, dy) = (c[0] as f32, c[1] as f32);
                let ext = |t: f32| match g.extend {
                    Extend::Pad => t.clamp(0.0, 1.0),
                    Extend::Repeat => t - t.floor(),
                    Extend::Reflect => 1.0 - (t.rem_euclid(2.0) - 1.0).abs(),
                };
                let at = |t: f32| lut[(ext(t) * 255.0) as usize & 255];
                match &g.kind {
                    GradientKind::Linear(l) => {
                        let (sx, sy) = (l.start.x as f32, l.start.y as f32);
                        let (vx, vy) = (l.end.x as f32 - sx, l.end.y as f32 - sy);
                        let n = (vx * vx + vy * vy).max(1e-9);
                        let mut t = ((px - sx) * vx + (py - sy) * vy) / n;
                        let dt = (dx * vx + dy * vy) / n;
                        if dt.abs() < 1e-7 {
                            return out.fill(at(t));
                        }
                        for o in out {
                            *o = at(t);
                            t += dt;
                        }
                    }
                    GradientKind::Radial(r) => {
                        let (cx, cy) = (r.end_center.x as f32, r.end_center.y as f32);
                        let len = (r.end_radius - r.start_radius).max(1e-6);
                        for o in out {
                            let d = ((px - cx).powi(2) + (py - cy).powi(2)).sqrt();
                            *o = at((d - r.start_radius) / len);
                            px += dx;
                            py += dy;
                        }
                    }
                    GradientKind::Sweep(s) => {
                        let (cx, cy) = (s.center.x as f32, s.center.y as f32);
                        let len = (s.end_angle - s.start_angle).max(1e-6);
                        for o in out {
                            let a = (py - cy).atan2(px - cx).rem_euclid(std::f32::consts::TAU);
                            *o = at((a - s.start_angle) / len);
                            px += dx;
                            py += dy;
                        }
                    }
                }
            }
            Shade::Pic { px, w, h, inv, rx, ry, alpha, exact } => {
                let c = inv.as_coeffs();
                let ext = |v: i32, n: i32, e: Extend| match e {
                    Extend::Pad => v.clamp(0, n - 1),
                    Extend::Repeat => v.rem_euclid(n),
                    Extend::Reflect => {
                        let m = v.rem_euclid(2 * n);
                        if m < n { m } else { 2 * n - 1 - m }
                    }
                };
                if *exact {
                    let sx = x0 + c[4].round() as i32;
                    let sy = ext(y + c[5].round() as i32, *h, *ry);
                    let row = &px[(sy * w) as usize..((sy + 1) * w) as usize];
                    if sx >= 0 && sx as usize + out.len() <= *w as usize {
                        out.copy_from_slice(&row[sx as usize..sx as usize + out.len()]);
                    } else {
                        for (i, o) in out.iter_mut().enumerate() {
                            *o = row[ext(sx + i as i32, *w, *rx) as usize];
                        }
                    }
                } else {
                    let p = *inv * Point::new(x0 as f64 + 0.5, y as f64 + 0.5);
                    let f = |v: f64| (v * 65536.0) as i64;
                    let (mut u, mut v) = (f(p.x), f(p.y));
                    let (du, dv) = (f(c[0]), f(c[1]));
                    for o in out.iter_mut() {
                        let (sx, sy) = (ext((u >> 16) as i32, *w, *rx), ext((v >> 16) as i32, *h, *ry));
                        *o = px[(sy * w + sx) as usize];
                        u += du;
                        v += dv;
                    }
                }
                if *alpha < 255 {
                    out.iter_mut().for_each(|o| *o = scale(*o, *alpha));
                }
            }
        }
    }
}

impl Surface {
    fn row(&mut self, y: i32, x0: i32, x1: i32) -> &mut [u32] {
        debug_assert!(y >= self.r.y0 && y < self.r.y1 && x0 >= self.r.x0 && x1 <= self.r.x1);
        let at = (y - self.r.y0) as usize * self.stride + (x0 - self.r.x0) as usize;
        unsafe { std::slice::from_raw_parts_mut(self.px.add(at), (x1 - x0) as usize) }
    }
}

impl<'c> Painter<'c> {
    /// Paint into `px`, a picture `w` by `h`, touching only `dirty`.
    ///
    /// # Safety
    /// `px` must stay valid for `stride * h` pixels while the painter lives.
    pub unsafe fn new(px: *mut u32, stride: usize, w: i32, h: i32, dirty: IRect, cache: &'c mut Cache) -> Painter<'c> {
        let r = IRect::new(0, 0, w, h);
        cache.tick += 1;
        Painter {
            layers: vec![], base: Surface { px, own: vec![], r, stride },
            clip: Clip { r: r.cut(&dirty), mask: None }, cache, edges: vec![],
        }
    }

    fn surface(&mut self) -> &mut Surface {
        match self.layers.iter_mut().rev().find(|l| l.buf.is_some()) {
            Some(l) => l.buf.as_mut().unwrap(),
            None => &mut self.base,
        }
    }

    /// Everything ends up here: one row of pixels, with optional coverage.
    fn span(&mut self, y: i32, x0: i32, x1: i32, cov: Option<&[u8]>, shade: &Shade, tmp: &mut Vec<u32>) {
        let c = self.clip.r;
        let (a, b) = (x0.max(c.x0), x1.min(c.x1));
        if y < c.y0 || y >= c.y1 || a >= b {
            return;
        }
        let cov = cov.map(|v| &v[(a - x0) as usize..(b - x0) as usize]);
        let mask = self.clip.mask.clone();
        let m = mask.as_ref().map(|m| m.row(y, a, b));
        let solid = if let Shade::Solid(c) = shade { Some(*c) } else { None };
        let dst = self.surface().row(y, a, b);
        if let (Some(s), None, None) = (solid, cov, m) {
            if s >> 24 == 255 {
                dst.fill(s);
            } else if s != 0 {
                dst.iter_mut().for_each(|d| *d = over(*d, s));
            }
            return;
        }
        let src: Option<&[u32]> = if solid.is_none() {
            tmp.resize(dst.len(), 0);
            shade.fill(y, a, tmp);
            Some(tmp)
        } else {
            None
        };
        for i in 0..dst.len() {
            let mut k = cov.map_or(255, |c| c[i] as u32);
            if let Some(m) = m {
                k = k * m[i] as u32 / 255;
            }
            if k == 0 {
                continue;
            }
            let s = src.map_or_else(|| solid.unwrap(), |s| s[i]);
            let s = if k == 255 { s } else { scale(s, k) };
            dst[i] = if s >> 24 == 255 { s } else { over(dst[i], s) };
        }
    }

    // ---- curves

    fn add_edge(&mut self, a: Point, b: Point) {
        let (ax, ay, bx, by) = (a.x as f32, a.y as f32, b.x as f32, b.y as f32);
        if ay == by || !(ax + ay + bx + by).is_finite() {
            return;
        }
        let dx = (bx - ax) / (by - ay);
        self.edges.push(if ay < by { Edge { y0: ay, y1: by, x0: ax, dx, dir: 1.0 } } else { Edge { y0: by, y1: ay, x0: bx, dx, dir: -1.0 } });
    }

    fn add_path(&mut self, path: impl Iterator<Item = PathEl>, t: Affine) {
        let (mut first, mut last) = (Point::ZERO, Point::ZERO);
        let mut lines = vec![];
        kurbo::flatten(path.map(|e| t * e), 0.15, |e| lines.push(e));
        for e in lines {
            match e {
                PathEl::MoveTo(p) => {
                    self.add_edge(last, first);
                    (first, last) = (p, p);
                }
                PathEl::LineTo(p) => {
                    self.add_edge(last, p);
                    last = p;
                }
                PathEl::ClosePath => {
                    self.add_edge(last, first);
                    last = first;
                }
                _ => {}
            }
        }
        self.add_edge(last, first);
    }

    /// Turn the collected edges into rows of coverage.
    fn scan(&mut self, area: IRect, even_odd: bool, mut out: impl FnMut(&mut Self, i32, &[u8])) {
        let mut edges = std::mem::take(&mut self.edges);
        if !area.empty() && !edges.is_empty() {
            edges.sort_unstable_by(|a, b| a.y0.total_cmp(&b.y0));
            let w = area.w();
            let (mut acc, mut cov) = (vec![0f32; w + 2], vec![0u8; w]);
            let (mut next, mut live): (usize, Vec<Edge>) = (0, vec![]);
            for y in area.y0..area.y1 {
                let (top, bot) = (y as f32, y as f32 + 1.0);
                while next < edges.len() && edges[next].y0 < bot {
                    live.push(edges[next]);
                    next += 1;
                }
                live.retain(|e| e.y1 > top);
                if live.is_empty() {
                    if next == edges.len() {
                        break;
                    }
                    continue;
                }
                acc.fill(0.0);
                for e in &live {
                    let (ya, yb) = (e.y0.max(top), e.y1.min(bot));
                    if yb <= ya {
                        continue;
                    }
                    let d = (yb - ya) * e.dir;
                    let xa = e.x0 + (ya - e.y0) * e.dx - area.x0 as f32;
                    let xb = e.x0 + (yb - e.y0) * e.dx - area.x0 as f32;
                    let (l, r) = if xa < xb { (xa, xb) } else { (xb, xa) };
                    let (l, r) = (l.clamp(0.0, w as f32), r.clamp(0.0, w as f32));
                    let (i0, i1) = (l as usize, r.ceil() as usize);
                    if i1 <= i0 + 1 {
                        let m = (l + r) * 0.5 - i0 as f32;
                        acc[i0] += d * (1.0 - m);
                        acc[i0 + 1] += d * m;
                    } else {
                        // the edge crosses several pixels in this row
                        let s = 1.0 / (r - l);
                        let mut before = 0.0;
                        for (i, slot) in acc[i0..=i1.min(w)].iter_mut().enumerate() {
                            let x = (i0 + i) as f32 + 1.0;
                            let c = if x <= l { 0.0 } else if x - 1.0 >= r { 1.0 } else {
                                let (p, q) = (l.max(x - 1.0), r.min(x));
                                let part = (q - p) * s;
                                let full = (p - l) * s;
                                full + part * (x - (p + q) * 0.5)
                            };
                            *slot += d * (c - before);
                            before = c;
                        }
                        if i1 < w + 1 {
                            acc[(i1 + 1).min(w + 1)] += d * (1.0 - before);
                        }
                    }
                }
                let mut sum = 0.0;
                for (c, a) in cov.iter_mut().zip(&acc) {
                    sum += a;
                    let v = if even_odd { 1.0 - (sum.abs().rem_euclid(2.0) - 1.0).abs() } else { sum.abs().min(1.0) };
                    *c = (v * 255.0 + 0.5) as u8;
                }
                out(self, y, &cov);
            }
        }
        edges.clear();
        self.edges = edges;
    }

    fn fill_path(&mut self, path: impl Iterator<Item = PathEl>, bounds: Rect, t: Affine, even_odd: bool, shade: &Shade) {
        let area = IRect::around(t.transform_rect_bbox(bounds)).cut(&self.clip.r);
        if area.empty() {
            return;
        }
        self.add_path(path, t);
        let mut tmp = vec![];
        self.scan(area, even_odd, |me, y, cov| me.span(y, area.x0, area.x1, Some(cov), shade, &mut tmp));
    }

    fn fill_rect(&mut self, r: Rect, shade: &Shade) {
        // Thin lines must not disappear or blur, so snap to whole pixels.
        let snap = |a: f64, b: f64| {
            let (p, q) = (a.clamp(-1e6, 1e6).round() as i32, b.clamp(-1e6, 1e6).round() as i32);
            if q <= p && b - a > 0.05 { (p, p + 1) } else { (p, q) }
        };
        let ((x0, x1), (y0, y1)) = (snap(r.x0, r.x1), snap(r.y0, r.y1));
        let c = IRect::new(x0, y0, x1, y1).cut(&self.clip.r);
        let mut tmp = vec![];
        for y in c.y0..c.y1 {
            self.span(y, c.x0, c.x1, None, shade, &mut tmp);
        }
    }

    fn shade<'a>(&mut self, brush: PaintRef<'a>, t: Affine, bt: Option<Affine>, alpha: f32) -> Option<Shade<'a>> {
        let full = t * bt.unwrap_or(Affine::IDENTITY);
        Some(match brush {
            Paint::Solid(c) => {
                let c = premul(c, alpha);
                if c >> 24 == 0 {
                    return None;
                }
                Shade::Solid(c)
            }
            Paint::Gradient(g) => {
                if g.stops.is_empty() || full.determinant().abs() < 1e-12 {
                    return None;
                }
                let mut lut = vec![0u32; 256];
                let stops: Vec<(f32, [f32; 4])> = g.stops.iter().map(|s| {
                    let c = s.color.to_alpha_color::<peniko::color::Srgb>().premultiply().components;
                    (s.offset, c)
                }).collect();
                for (i, o) in lut.iter_mut().enumerate() {
                    let at = i as f32 / 255.0;
                    let k = stops.partition_point(|s| s.0 <= at);
                    let c = if k == 0 { stops[0].1 } else if k == stops.len() { stops[k - 1].1 } else {
                        let (a, b) = (&stops[k - 1], &stops[k]);
                        let f = (at - a.0) / (b.0 - a.0).max(1e-6);
                        std::array::from_fn(|j| a.1[j] + (b.1[j] - a.1[j]) * f)
                    };
                    let v = |j: usize| (c[j].clamp(0.0, 1.0) * alpha * 255.0 + 0.5) as u32;
                    *o = v(3) << 24 | v(0) << 16 | v(1) << 8 | v(2);
                }
                Shade::Grad { lut, g, inv: full.inverse() }
            }
            Paint::Image(i) => return self.picture(i.image, full, i.sampler.x_extend, i.sampler.y_extend, i.sampler.alpha * alpha),
            _ => return None,
        })
    }

    /// Pictures are resized once, nicely, and kept, so scrolling only copies them.
    fn picture<'a>(&mut self, im: &ImageData, t: Affine, rx: Extend, ry: Extend, alpha: f32) -> Option<Shade<'a>> {
        let c = t.as_coeffs();
        let (w, h) = (im.width, im.height);
        let (sw, sh) = stored(im);
        if w == 0 || h == 0 || sw == 0 || t.determinant().abs() < 1e-12 {
            return None;
        }
        let plain = c[1].abs() < 1e-6 && c[2].abs() < 1e-6 && c[0] > 0.0 && c[3] > 0.0;
        let (mut tw, mut th) = (sw, sh);
        let mut exact = false;
        if plain {
            tw = ((w as f64 * c[0]).round() as u32).max(1);
            th = ((h as f64 * c[3]).round() as u32).max(1);
            exact = true;
            if tw as u64 * th as u64 > 3_000_000 {
                (tw, th) = (sw, sh);
                exact = false;
            }
        }
        let key = (im.data.id(), tw, th);
        let tick = self.cache.tick;
        let px = match self.cache.pics.get_mut(&key) {
            Some(p) => {
                p.1 = tick;
                p.0.clone()
            }
            None => {
                let made = Rc::new(resize(im, tw, th));
                let size = made.len() * 4;
                while self.cache.pic_bytes + size > 10 << 20 {
                    let Some(old) = self.cache.pics.iter().min_by_key(|p| p.1 .1).map(|p| *p.0) else { break };
                    self.cache.pic_bytes -= self.cache.pics.remove(&old).map_or(0, |p| p.0.len() * 4);
                }
                self.cache.pic_bytes += size;
                self.cache.pics.insert(key, (made.clone(), tick));
                made
            }
        };
        let fit = t * Affine::scale_non_uniform(w as f64 / tw as f64, h as f64 / th as f64);
        let mut inv = fit.inverse();
        if exact {
            inv = Affine::translate((-c[4].round(), -c[5].round()));
        }
        Some(Shade::Pic { px, w: tw as i32, h: th as i32, inv, rx, ry, alpha: (alpha * 255.0 + 0.5) as u32, exact })
    }

    fn glyph(&mut self, font: &FontData, face: &skrifa::outline::OutlineGlyphCollection, id: u32, size: f32, sub: u8, bold: f32) -> Rc<GlyphMask> {
        let key = (font.data.id() ^ (font.index as u64) << 56 ^ ((bold * 16.0) as u64) << 48, id, (size * 16.0) as u32, sub);
        if let Some(g) = self.cache.glyphs.get(&key) {
            return g.clone();
        }
        struct Pen(kurbo::BezPath);
        impl OutlinePen for Pen {
            fn move_to(&mut self, x: f32, y: f32) {
                self.0.move_to((x as f64, -y as f64))
            }
            fn line_to(&mut self, x: f32, y: f32) {
                self.0.line_to((x as f64, -y as f64))
            }
            fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
                self.0.quad_to((a as f64, -b as f64), (x as f64, -y as f64))
            }
            fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
                self.0.curve_to((a as f64, -b as f64), (c as f64, -d as f64), (x as f64, -y as f64))
            }
            fn close(&mut self) {
                self.0.close_path()
            }
        }
        let mut pen = Pen(kurbo::BezPath::new());
        if let Some(g) = face.get(GlyphId::new(id)) {
            let _ = g.draw(DrawSettings::unhinted(Size::new(size), LocationRef::default()), &mut pen);
        }
        let t = Affine::translate((sub as f64 / 4.0, 0.0));
        let mut r = IRect::around(t.transform_rect_bbox(pen.0.bounding_box()));
        let mut g = GlyphMask { x: 0, y: 0, w: 0, h: 0, a: vec![] };
        if !pen.0.elements().is_empty() && r.w() < 2000 && r.h() < 2000 {
            if bold > 0.0 {
                r.x1 += 1;
            }
            (g.x, g.y, g.w, g.h) = (r.x0, r.y0, r.w() as i32, r.h() as i32);
            g.a = vec![0; r.w() * r.h()];
            self.add_path(pen.0.iter(), t);
            let w = r.w();
            let a = &mut g.a;
            self.scan(r, false, |_, y, cov| a[(y - r.y0) as usize * w..][..w].copy_from_slice(cov));
            if bold > 0.0 {
                // made-up bold for fonts that have none: smear by part of a pixel
                let k = (bold.min(1.0) * 255.0) as u32;
                for row in g.a.chunks_mut(w) {
                    for x in (1..w).rev() {
                        row[x] = row[x].max((row[x - 1] as u32 * k / 255) as u8);
                    }
                }
            }
        }
        if self.cache.glyph_bytes > 1_500_000 {
            self.cache.glyphs.clear();
            self.cache.glyph_bytes = 0;
        }
        self.cache.glyph_bytes += g.a.len() + 64;
        let g = Rc::new(g);
        self.cache.glyphs.insert(key, g.clone());
        g
    }

    fn mask_of(&mut self, clip: &impl Shape, t: Affine, even_odd: bool) -> Clip {
        let old = self.clip.clone();
        let c = t.as_coeffs();
        if let (Some(r), true) = (clip.as_rect(), c[1] == 0.0 && c[2] == 0.0) {
            let r = t.transform_rect_bbox(r);
            let f = |v: f64| v.clamp(-1e6, 1e6).round() as i32;
            return Clip { r: IRect::new(f(r.x0), f(r.y0), f(r.x1), f(r.y1)).cut(&old.r), mask: old.mask };
        }
        let r = IRect::around(t.transform_rect_bbox(clip.bounding_box())).cut(&old.r);
        if r.empty() {
            return Clip { r, mask: None };
        }
        let mut a = vec![0u8; r.w() * r.h()];
        self.add_path(clip.path_elements(0.15), t);
        let w = r.w();
        self.scan(r, even_odd, |_, y, cov| a[(y - r.y0) as usize * w..][..w].copy_from_slice(cov));
        if let Some(m) = &old.mask {
            for y in r.y0..r.y1 {
                let o = m.row(y, r.x0, r.x1);
                for (p, q) in a[(y - r.y0) as usize * w..][..w].iter_mut().zip(o) {
                    *p = (*p as u32 * *q as u32 / 255) as u8;
                }
            }
        }
        Clip { r, mask: Some(Rc::new(Mask { r, a })) }
    }

    fn push(&mut self, kind: Kind, new: Clip) {
        let old = std::mem::replace(&mut self.clip, new);
        let buf = (!matches!(kind, Kind::Clip)).then(|| {
            let mut r = self.clip.r;
            if r.empty() {
                r = IRect::new(r.x0, r.y0, r.x0, r.y0);
            }
            let mut own = vec![0u32; r.w() * r.h()];
            Surface { px: own.as_mut_ptr(), stride: r.w(), own, r }
        });
        self.layers.push(Layer { kind, clip: old, buf });
    }
}

/// Area average when shrinking, straight pick-and-blend when growing. RGBA to premultiplied.
/// The engine keeps big pictures at a smaller size, noted in 8 bytes at the end.
fn stored(im: &ImageData) -> (u32, u32) {
    let d = im.data.data();
    let full = im.width as usize * im.height as usize * 4;
    if d.len() >= full {
        return (im.width, im.height);
    }
    let Some(t) = d.len().checked_sub(8) else { return (0, 0) };
    let n = |i: usize| u32::from_le_bytes(d[i..i + 4].try_into().unwrap());
    let (w, h) = (n(t), n(t + 4));
    if w as usize * h as usize * 4 == t { (w, h) } else { (0, 0) }
}

fn resize(im: &ImageData, tw: u32, th: u32) -> Vec<u32> {
    let (sw, sh) = stored(im);
    let (w, h, d) = (sw as usize, sh as usize, im.data.data());
    let bgr = matches!(im.format, ImageFormat::Bgra8);
    let get = |i: usize| -> [u32; 4] {
        let p = &d[i * 4..i * 4 + 4];
        let a = p[3] as u32;
        let m = |v: u8| if a == 255 { v as u32 } else { (v as u32 * a + 127) / 255 };
        if bgr { [m(p[2]), m(p[1]), m(p[0]), a] } else { [m(p[0]), m(p[1]), m(p[2]), a] }
    };
    let pack = |c: [u32; 4]| c[3] << 24 | c[0] << 16 | c[1] << 8 | c[2];
    let (tw, th) = (tw as usize, th as usize);
    if (tw, th) == (w, h) {
        return (0..w * h).map(|i| pack(get(i))).collect();
    }
    let mut out = Vec::with_capacity(tw * th);
    if tw <= w && th <= h {
        let mut acc = vec![[0u32; 4]; tw];
        for y in 0..th {
            let (y0, y1) = (y * h / th, ((y + 1) * h / th).max(y * h / th + 1));
            // a few rows are enough for a good average
            let step = ((y1 - y0) / 4).max(1);
            acc.fill([0; 4]);
            let mut n = 0;
            for sy in (y0..y1).step_by(step) {
                n += 1;
                for (x, a) in acc.iter_mut().enumerate() {
                    let (x0, x1) = (x * w / tw, ((x + 1) * w / tw).max(x * w / tw + 1));
                    let sx = ((x1 - x0) / 4).max(1);
                    let (mut s, mut k) = ([0u32; 4], 0);
                    for i in (x0..x1).step_by(sx) {
                        let c = get(sy * w + i);
                        (0..4).for_each(|j| s[j] += c[j]);
                        k += 1;
                    }
                    (0..4).for_each(|j| a[j] += s[j] / k);
                }
            }
            out.extend(acc.iter().map(|a| pack([a[0] / n, a[1] / n, a[2] / n, a[3] / n])));
        }
    } else {
        for y in 0..th {
            let fy = ((y * 2 + 1) * h * 128 / th).saturating_sub(128);
            let (y0, ky) = ((fy >> 8).min(h - 1), (fy & 255) as u32);
            let y1 = (y0 + 1).min(h - 1);
            for x in 0..tw {
                let fx = ((x * 2 + 1) * w * 128 / tw).saturating_sub(128);
                let (x0, kx) = ((fx >> 8).min(w - 1), (fx & 255) as u32);
                let x1 = (x0 + 1).min(w - 1);
                let (a, b, c, e) = (get(y0 * w + x0), get(y0 * w + x1), get(y1 * w + x0), get(y1 * w + x1));
                out.push(pack(std::array::from_fn(|j| {
                    ((a[j] * (256 - kx) + b[j] * kx) * (256 - ky) + (c[j] * (256 - kx) + e[j] * kx) * ky) >> 16
                })));
            }
        }
    }
    out
}

impl RenderContext for Painter<'_> {}

impl PaintScene for Painter<'_> {
    fn reset(&mut self) {}

    fn push_layer(&mut self, fill: Fill, _blend: impl Into<BlendMode>, alpha: f32, transform: Affine, clip: &impl Shape,
                  _filter: Option<Arc<Filter>>, _backdrop: Option<Arc<Filter>>) {
        let c = self.mask_of(clip, transform, fill == Fill::EvenOdd);
        self.push(if alpha > 0.995 { Kind::Clip } else { Kind::Alpha(alpha) }, c);
    }

    fn push_clip_layer(&mut self, fill: Fill, transform: Affine, clip: &impl Shape) {
        let c = self.mask_of(clip, transform, fill == Fill::EvenOdd);
        self.push(Kind::Clip, c);
    }

    fn push_mask_layer(&mut self, fill: Fill, mode: MaskMode, transform: Affine, clip: &impl Shape) {
        let c = self.mask_of(clip, transform, fill == Fill::EvenOdd);
        self.push(Kind::Mask(mode), c);
    }

    fn pop_layer(&mut self) {
        let Some(mut l) = self.layers.pop() else { return };
        let inner = std::mem::replace(&mut self.clip, l.clip.clone());
        let Some(buf) = l.buf.as_mut() else { return };
        let r = buf.r.cut(&self.clip.r);
        match l.kind {
            Kind::Alpha(a) => {
                let k = (a * 255.0 + 0.5) as u32;
                for y in r.y0..r.y1 {
                    let src = buf.row(y, r.x0, r.x1);
                    let dst = self.surface().row(y, r.x0, r.x1);
                    for (d, s) in dst.iter_mut().zip(src) {
                        if *s != 0 {
                            *d = over(*d, scale(*s, k));
                        }
                    }
                }
            }
            Kind::Mask(mode) if self.layers.iter().any(|l| l.buf.is_some()) => {
                let _ = inner;
                for y in r.y0..r.y1 {
                    let src = buf.row(y, r.x0, r.x1);
                    let dst = self.surface().row(y, r.x0, r.x1);
                    for (d, s) in dst.iter_mut().zip(src) {
                        let k = match mode {
                            MaskMode::Alpha => *s >> 24,
                            MaskMode::Luminance => ((*s >> 16 & 255) * 54 + (*s >> 8 & 255) * 183 + (*s & 255) * 19) >> 8,
                        };
                        *d = scale(*d, k);
                    }
                }
            }
            _ => {}
        }
        let _ = &buf.own;
    }

    fn stroke<'a>(&mut self, style: &Stroke, transform: Affine, brush: impl Into<PaintRef<'a>>, bt: Option<Affine>,
                  shape: &impl Shape, _aa: AntiAliasing) {
        let Some(shade) = self.shade(brush.into(), transform, bt, 1.0) else { return };
        let grow = style.width.max(1.0) * 2.0;
        let b = shape.bounding_box().inflate(grow, grow);
        if IRect::around(transform.transform_rect_bbox(b)).cut(&self.clip.r).empty() {
            return;
        }
        let p = kurbo::stroke(shape.path_elements(0.15), style, &Default::default(), 0.15);
        self.fill_path(p.iter(), p.bounding_box(), transform, false, &shade);
    }

    fn fill<'a>(&mut self, style: Fill, transform: Affine, brush: impl Into<PaintRef<'a>>, bt: Option<Affine>,
                shape: &impl Shape, _aa: AntiAliasing) {
        let b = transform.transform_rect_bbox(shape.bounding_box());
        if IRect::around(b).cut(&self.clip.r).empty() {
            return;
        }
        let Some(shade) = self.shade(brush.into(), transform, bt, 1.0) else { return };
        let c = transform.as_coeffs();
        if shape.as_rect().is_some() && c[1] == 0.0 && c[2] == 0.0 {
            self.fill_rect(b, &shade);
        } else {
            self.fill_path(shape.path_elements(0.15), shape.bounding_box(), transform, style == Fill::EvenOdd, &shade);
        }
    }

    fn draw_glyphs<'a, 's: 'a>(&'s mut self, font: &'a FontData, size: f32, _snap: GlyphPixelSnap,
                               _coords: &'a [NormalizedCoord], embolden: Vec2, _style: impl Into<StyleRef<'a>>,
                               brush: impl Into<PaintRef<'a>>, alpha: f32, transform: Affine, glyph_t: Option<Affine>,
                               glyphs: impl Iterator<Item = Glyph> + Clone, _aa: AntiAliasing) {
        let Ok(f) = FontRef::from_index(font.data.data(), font.index) else { return };
        let face = f.outline_glyphs();
        let c = transform.as_coeffs();
        let k = c[3].abs().max(0.01);
        let Some(shade) = self.shade(brush.into(), transform, None, alpha) else { return };
        let (size, slant) = (size * k as f32, glyph_t.map_or(0.0, |g| -g.as_coeffs()[2]));
        let bold = (embolden.x as f32 * k as f32 * 2.0).max(0.0);
        let clip = self.clip.r;
        let reach = size as i32 * 2 + 4;
        let mut tmp = vec![];
        for g in glyphs {
            let p = transform * Point::new(g.x as f64, g.y as f64);
            let (x, y) = (p.x as f32, p.y.round() as i32);
            if y + reach < clip.y0 || y - reach > clip.y1 || (x as i32) > clip.x1 || (x as i32) + reach < clip.x0 {
                continue;
            }
            let fx = x.floor();
            let sub = ((x - fx) * 4.0) as u8 & 3;
            let m = self.glyph(font, &face, g.id, size, sub, bold);
            for row in 0..m.h {
                let yy = y + m.y + row;
                if yy < clip.y0 || yy >= clip.y1 {
                    continue;
                }
                let lean = if slant != 0.0 { (-(m.y + row) as f64 * slant).round() as i32 } else { 0 };
                let xx = fx as i32 + m.x + lean;
                self.span(yy, xx, xx + m.w, Some(&m.a[(row * m.w) as usize..((row + 1) * m.w) as usize]), &shade, &mut tmp);
            }
        }
    }

    fn draw_box_shadow(&mut self, transform: Affine, shape: &NonUniformRoundedRect, offset: Vec2, spread: f64,
                       std_dev: f64, color: Color, kind: BoxShadowKind) {
        if !matches!(kind, BoxShadowKind::Outset | BoxShadowKind::OutsetUnclipped) {
            return;
        }
        let color = premul(color, 1.0);
        let inside = transform.transform_rect_bbox(shape.rect);
        let r = transform.transform_rect_bbox(shape.rect.inflate(spread, spread) + offset);
        let s = (std_dev * transform.as_coeffs()[0].abs()).max(0.3) as f32;
        let area = IRect::around(r.inflate(s as f64 * 2.5, s as f64 * 2.5)).cut(&self.clip.r);
        if area.empty() || color >> 24 == 0 {
            return;
        }
        // The blur of a box is one soft edge across times one soft edge down.
        let soft = |v: f32| 0.5 + 0.5 * (v / (s * 0.85)).clamp(-3.0, 3.0).tanh();
        let line = |a: i32, b: i32, lo: f64, hi: f64| -> Vec<f32> {
            (a..b).map(|i| (soft(i as f32 + 0.5 - lo as f32) * soft(hi as f32 - i as f32 - 0.5)).max(0.0)).collect()
        };
        let (ax, ay) = (line(area.x0, area.x1, r.x0, r.x1), line(area.y0, area.y1, r.y0, r.y1));
        let hole = IRect::new(inside.x0.round() as i32, inside.y0.round() as i32, inside.x1.round() as i32, inside.y1.round() as i32);
        let (mut cov, mut tmp) = (vec![0u8; area.w()], vec![]);
        for y in area.y0..area.y1 {
            let k = ay[(y - area.y0) as usize] * 255.0;
            if k < 1.0 {
                continue;
            }
            cov.iter_mut().zip(&ax).for_each(|(c, a)| *c = (a * k) as u8);
            let radius = shape.radii.top_left.x.max(shape.radii.bottom_left.x) as i32;
            if y >= hole.y0 && y < hole.y1 {
                // only where the box itself will not be painted
                let d = (radius - (y - hole.y0).min(hole.y1 - 1 - y)).max(0);
                let cut = if d > 0 { radius - ((radius * radius - d * d).max(0) as f32).sqrt() as i32 } else { 0 };
                let (a, b) = ((hole.x0 + cut).clamp(area.x0, area.x1), (hole.x1 - cut).clamp(area.x0, area.x1));
                if a < b {
                    cov[(a - area.x0) as usize..(b - area.x0) as usize].fill(0);
                }
            }
            self.span(y, area.x0, area.x1, Some(&cov), &Shade::Solid(color), &mut tmp);
        }
    }
}
