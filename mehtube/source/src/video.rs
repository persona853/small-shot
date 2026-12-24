//! Putting pictures on the screen. Xv lets the graphics chip scale and convert colours;
//! without it we do both ourselves.
use crate::play::{Dec, Shared};
use std::sync::atomic::Ordering::Relaxed;
use x11rb::connection::{Connection, RequestConnection};
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::xv::{self, ConnectionExt as _};
use x11rb::protocol::Event;
use x11rb::rust_connection::RustConnection;

extern "C" {
    fn dec_size(d: *mut Dec, w: *mut i32, h: *mut i32);
    fn dec_planes(d: *mut Dec, dst: *mut u8, pitch: *const i32, off: *const i32, w: i32, h: i32, swap: i32);
    fn dec_rgb(d: *mut Dec, dst: *mut u32, stride: i32, dw: i32, dh: i32);
}

/// Memory shared with the X server, so pictures aren't sent through a socket.
pub struct Shm {
    pub ptr: *mut u8,
    pub seg: u32,
}
unsafe impl Send for Shm {}

impl Shm {
    pub fn new(c: &RustConnection, len: usize) -> Result<Shm, String> {
        let bad = "Shared memory with the screen isn't available".to_string();
        unsafe {
            let id = libc::shmget(libc::IPC_PRIVATE, len, libc::IPC_CREAT | 0o600);
            if id < 0 {
                return Err(bad);
            }
            let ptr = libc::shmat(id, std::ptr::null(), 0);
            let seg = c.generate_id().map_err(|e| e.to_string())?;
            let ok = c.shm_attach(seg, id as u32, false).ok().is_some_and(|k| k.check().is_ok());
            libc::shmctl(id, libc::IPC_RMID, std::ptr::null_mut()); // gone once we both let go
            if !ok || ptr as isize == -1 {
                return Err(bad);
            }
            Ok(Shm { ptr: ptr as *mut u8, seg })
        }
    }
    pub fn free(self, c: &RustConnection) {
        let _ = c.shm_detach(self.seg);
        unsafe { libc::shmdt(self.ptr as *const _) };
    }
}

struct Xv {
    port: u32,
    format: u32,
    pitch: [i32; 3],
    off: [i32; 3],
    w: u16,
    h: u16,
}

pub struct Out {
    c: RustConnection,
    win: u32,
    gc: u32,
    d: *mut Dec,
    src: (i32, i32),
    xv: Option<Xv>,
    bufs: Vec<(Shm, bool)>, // busy = the server hasn't finished with it
    cur: usize,
    box_: (i32, i32, i32, i32),
    area: (i32, i32),
    depth: u8,
}

const YV12: u32 = 0x3231_5659;
const I420: u32 = 0x3032_3449;

impl Out {
    pub fn new(win: u32, d: *mut Dec) -> Result<Out, String> {
        let e = |x: String| format!("Screen problem: {x}");
        let (c, n) = x11rb::connect(None).map_err(|x| e(x.to_string()))?;
        c.shm_query_version().map_err(|x| e(x.to_string()))?.reply().map_err(|x| e(x.to_string()))?;
        let gc = c.generate_id().map_err(|x| e(x.to_string()))?;
        c.create_gc(gc, win, &CreateGCAux::new().foreground(0).graphics_exposures(0))
            .map_err(|x| e(x.to_string()))?;
        let (mut w, mut h) = (0, 0);
        unsafe { dec_size(d, &mut w, &mut h) };
        if w < 16 || h < 16 {
            return Err("Can't read this video".into());
        }
        let root = c.setup().roots[n].root;
        let depth = c.setup().roots[n].root_depth;
        let mut o = Out { c, win, gc, d, src: (w, h), xv: None, bufs: vec![], cur: 0,
                          box_: (0, 0, 0, 0), area: (0, 0), depth };
        if std::env::var_os("MEHTUBE_NO_XV").is_none() {
            o.xv = o.find_xv(root);
        }
        if let Some(x) = &o.xv {
            let len = c_len(x, h);
            for _ in 0..2 {
                let b = Shm::new(&o.c, len)?;
                o.bufs.push((b, false));
            }
        }
        Ok(o)
    }

    fn find_xv(&self, root: u32) -> Option<Xv> {
        let c = &self.c;
        c.extension_information(xv::X11_EXTENSION_NAME).ok()??;
        c.xv_query_extension().ok()?.reply().ok()?;
        for a in c.xv_query_adaptors(root).ok()?.reply().ok()?.info {
            if !a.type_.contains(xv::Type::INPUT_MASK) || !a.type_.contains(xv::Type::IMAGE_MASK) {
                continue;
            }
            for port in a.base_id..a.base_id + a.num_ports as u32 {
                let Some(f) = c.xv_list_image_formats(port).ok()?.reply().ok() else { break };
                let Some(format) = [YV12, I420].into_iter().find(|w| f.format.iter().any(|x| x.id == *w))
                    else { break };
                let free = c.xv_grab_port(port, 0u32).ok()?.reply().ok()?.result;
                if free != xv::GrabPortStatus::SUCCESS {
                    continue;
                }
                let q = c.xv_query_image_attributes(port, format, self.src.0 as u16, self.src.1 as u16)
                    .ok()?.reply().ok()?;
                if q.pitches.len() < 3 || q.width < self.src.0 as u16 & !1 {
                    break;
                }
                let g = |v: &[u32]| [v[0] as i32, v[1] as i32, v[2] as i32];
                return Some(Xv { port, format, pitch: g(&q.pitches), off: g(&q.offsets),
                                 w: self.src.0 as u16, h: self.src.1 as u16 });
            }
        }
        None
    }

    pub fn name(&self) -> &'static str {
        if self.xv.is_some() { "Xv" } else { "no Xv" }
    }

    fn layout(&mut self, p: &Shared) {
        let area = (p.width.load(Relaxed).max(16), p.height.load(Relaxed).max(16));
        if area == self.area {
            return;
        }
        self.area = area;
        let (sw, sh) = self.src;
        let (mut w, mut h) = (area.0, area.0 * sh / sw);
        if h > area.1 {
            (w, h) = (area.1 * sw / sh, area.1);
        }
        self.box_ = ((area.0 - w) / 2, (area.1 - h) / 2, w.max(2), h.max(2));
        let (x, y, w, h) = self.box_;
        let r = |x: i32, y: i32, w: i32, h: i32| Rectangle { x: x as i16, y: y as i16, width: w.max(0) as u16, height: h.max(0) as u16 };
        let _ = self.c.poly_fill_rectangle(self.win, self.gc, &[
            r(0, 0, area.0, y), r(0, y + h, area.0, area.1 - y - h + 1),
            r(0, y, x, h), r(x + w, y, area.0 - x - w + 1, h)]);
        if self.xv.is_none() {
            self.wait(0);
            for (b, _) in std::mem::take(&mut self.bufs) {
                b.free(&self.c);
            }
            if let Ok(b) = Shm::new(&self.c, (w * h * 4) as usize) {
                self.bufs.push((b, false));
            }
            self.cur = 0;
        }
    }

    fn wait(&mut self, i: usize) {
        while self.bufs.get(i).is_some_and(|b| b.1) {
            match self.c.wait_for_event() {
                Ok(Event::ShmCompletion(e)) => {
                    for b in self.bufs.iter_mut().filter(|b| b.0.seg == e.shmseg) {
                        b.1 = false;
                    }
                }
                Ok(Event::Error(_)) | Err(_) => self.bufs.iter_mut().for_each(|b| b.1 = false),
                _ => {}
            }
        }
    }

    /// Copy the decoded picture over, so showing it later takes no time.
    pub fn prepare(&mut self, p: &Shared) {
        self.layout(p);
        if self.bufs.is_empty() {
            return;
        }
        self.cur = (self.cur + 1) % self.bufs.len();
        self.wait(self.cur);
        let ptr = self.bufs[self.cur].0.ptr;
        unsafe {
            match &self.xv {
                Some(x) => dec_planes(self.d, ptr, x.pitch.as_ptr(), x.off.as_ptr(), x.w as i32, x.h as i32,
                                      (x.format == YV12) as i32),
                None => dec_rgb(self.d, ptr as *mut u32, self.box_.2, self.box_.2, self.box_.3),
            }
        }
    }

    pub fn show(&mut self, p: &Shared) {
        let before = self.area;
        self.layout(p);
        if before != self.area && self.xv.is_none() {
            return self.redo(p);
        }
        let Some(b) = self.bufs.get(self.cur) else { return };
        let (seg, (x, y, w, h)) = (b.0.seg, self.box_);
        self.wait(self.cur);
        match &self.xv {
            Some(v) => {
                let _ = self.c.xv_shm_put_image(v.port, self.win, self.gc, seg, v.format, 0, 0, 0, v.w, v.h,
                    x as i16, y as i16, w as u16, h as u16, v.w, v.h, 1);
            }
            None => {
                let _ = self.c.shm_put_image(self.win, self.gc, w as u16, h as u16, 0, 0, w as u16, h as u16,
                    x as i16, y as i16, self.depth, ImageFormat::Z_PIXMAP.into(), true, seg, 0);
            }
        }
        self.bufs[self.cur].1 = true;
        let _ = self.c.flush();
    }

    fn redo(&mut self, p: &Shared) {
        self.prepare(p);
        self.show(p);
    }
}

fn c_len(x: &Xv, h: i32) -> usize {
    (0..3).map(|i| x.off[i] + x.pitch[i] * if i == 0 { h + 1 } else { h / 2 + 1 }).max().unwrap_or(0) as usize + 4096
}

impl Drop for Out {
    fn drop(&mut self) {
        for i in 0..self.bufs.len() {
            self.wait(i);
        }
        for (b, _) in std::mem::take(&mut self.bufs) {
            b.free(&self.c);
        }
        if let Some(x) = &self.xv {
            let _ = self.c.xv_stop_video(x.port, self.win);
            let _ = self.c.xv_ungrab_port(x.port, 0u32);
        }
        let _ = self.c.sync_();
    }
}

trait Sync_ {
    fn sync_(&self) -> Result<(), ()>;
}
impl Sync_ for RustConnection {
    fn sync_(&self) -> Result<(), ()> {
        self.get_input_focus().map_err(|_| ())?.reply().map(|_| ()).map_err(|_| ())
    }
}
