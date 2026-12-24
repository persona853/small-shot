//! The built-in player: two download buffers, a sound thread and a picture thread.
//! Sound goes out through `aplay`, which every ALSA system has. The sound is the clock.
use crate::net::Client;
use crate::video::Out;
use std::io::Write;
use std::os::fd::AsRawFd;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{sleep, Builder, JoinHandle};
use std::time::{Duration, Instant};

pub enum Dec {}
#[allow(improper_ctypes)]
extern "C" {
    fn dec_open(stream: *const Stream, video: i32) -> *mut Dec;
    fn dec_close(d: *mut Dec);
    fn dec_duration(d: *mut Dec) -> f64;
    fn dec_next(d: *mut Dec, pts: *mut f64) -> i32;
    fn dec_seek(d: *mut Dec, t: f64) -> i32;
    fn dec_skip(d: *mut Dec, level: i32);
    fn dec_rate(d: *mut Dec) -> i32;
    fn dec_pcm(d: *mut Dec, out: *mut i16, max: i32) -> i32;
}

// ---------------------------------------------------------------- download buffer

const PIECE: u64 = 256 * 1024;
const BACK: u64 = 64 * 1024; // keep a little of what was already read

struct Ring {
    data: Vec<u8>,
    lo: u64, // file positions held: lo..hi, the next byte wanted is rd
    hi: u64,
    rd: u64,
    total: u64,
    moved: u32,
    stop: bool,
    error: Option<String>,
}

pub struct Stream {
    ring: Mutex<Ring>,
    cv: Condvar,
}

impl Stream {
    fn start(url: String, ua: String, size: usize) -> (Arc<Stream>, JoinHandle<()>) {
        let s = Arc::new(Stream {
            ring: Mutex::new(Ring {
                data: vec![0; size], lo: 0, hi: 0, rd: 0, total: u64::MAX, moved: 0, stop: false, error: None,
            }),
            cv: Condvar::new(),
        });
        let me = s.clone();
        let t = small_thread("net", move || me.fetch_loop(url, ua));
        (s, t)
    }

    fn stop(&self) {
        self.ring.lock().unwrap().stop = true;
        self.cv.notify_all();
    }

    fn fetch_loop(&self, mut url: String, ua: String) {
        let mut http = Client::default();
        let mut fails = 0;
        let mut chunk = vec![0u8; 16384];
        'request: loop {
            let (at, moved, total) = {
                let mut r = self.ring.lock().unwrap();
                loop {
                    if r.stop {
                        return;
                    }
                    let room = r.data.len() as u64 - (r.hi - r.rd.min(r.hi).saturating_sub(BACK).max(r.lo));
                    if r.hi < r.total && room >= (r.data.len() as u64 / 3).min(PIECE) {
                        break;
                    }
                    r = self.cv.wait(r).unwrap();
                }
                (r.hi, r.moved, r.total)
            };
            let range = format!("bytes={}-{}", at, (at + PIECE - 1).min(total.saturating_sub(1)));
            let res = http.send("GET", &url, &[("User-Agent", &ua), ("Range", &range)], b"");
            let why = match res {
                Ok(h) if h.status == 206 || (h.status == 200 && at == 0) => {
                    if let Some(t) = h.total {
                        self.ring.lock().unwrap().total = t;
                    }
                    loop {
                        match http.read(&mut chunk) {
                            Ok(0) => {
                                fails = 0;
                                if h.total.is_none() {
                                    let mut r = self.ring.lock().unwrap();
                                    r.total = r.hi;
                                    self.cv.notify_all();
                                }
                                continue 'request;
                            }
                            Ok(n) => {
                                if !self.push(&chunk[..n], moved) {
                                    continue 'request;
                                }
                            }
                            Err(e) => break e.to_string(),
                        }
                    }
                }
                Ok(h) if (301..=308).contains(&h.status) && h.location.is_some() => {
                    url = h.location.unwrap();
                    http.close();
                    fails += 1;
                    if fails < 6 { continue } else { "too many redirects".into() }
                }
                Ok(h) if h.status == 416 => {
                    let mut r = self.ring.lock().unwrap();
                    r.total = r.hi;
                    self.cv.notify_all();
                    continue;
                }
                Ok(h) => {
                    fails += 2;
                    format!("YouTube refused the video (error {})", h.status)
                }
                Err(e) => e,
            };
            http.close();
            fails += 1;
            let mut r = self.ring.lock().unwrap();
            if fails > 5 || (at == 0 && fails > 2) {
                r.error = Some(why);
                self.cv.notify_all();
                return;
            }
            let _ = self.cv.wait_timeout(r, Duration::from_millis(400 * fails)).unwrap();
        }
    }

    /// false = the reader jumped elsewhere, or it is time to stop
    fn push(&self, mut d: &[u8], moved: u32) -> bool {
        let mut r = self.ring.lock().unwrap();
        while !d.is_empty() {
            if r.stop || r.moved != moved {
                return false;
            }
            let cap = r.data.len() as u64;
            let keep = r.rd.saturating_sub(BACK).max(r.lo);
            let room = cap - (r.hi - keep);
            if room == 0 {
                r = self.cv.wait(r).unwrap();
                continue;
            }
            let at = (r.hi % cap) as usize;
            let n = d.len().min(room as usize).min(cap as usize - at);
            r.data[at..at + n].copy_from_slice(&d[..n]);
            r.hi += n as u64;
            r.lo = r.lo.max(r.hi.saturating_sub(cap));
            d = &d[n..];
            self.cv.notify_all();
        }
        true
    }

    fn read(&self, out: &mut [u8]) -> i32 {
        let mut r = self.ring.lock().unwrap();
        loop {
            if r.stop {
                return -1;
            }
            if r.rd >= r.total {
                return 0;
            }
            if r.rd < r.hi {
                let cap = r.data.len() as u64;
                let at = (r.rd % cap) as usize;
                let n = out.len().min((r.hi - r.rd) as usize).min(cap as usize - at);
                out[..n].copy_from_slice(&r.data[at..at + n]);
                r.rd += n as u64;
                self.cv.notify_all();
                return n as i32;
            }
            if r.error.is_some() {
                return -1;
            }
            r = self.cv.wait(r).unwrap();
        }
    }

    fn seek(&self, pos: u64) -> i64 {
        let mut r = self.ring.lock().unwrap();
        if pos < r.lo || pos > r.hi + 32768 {
            r.lo = pos;
            r.hi = pos;
            r.moved += 1;
        }
        r.rd = pos;
        self.cv.notify_all();
        pos as i64
    }

    fn size(&self) -> i64 {
        let mut r = self.ring.lock().unwrap();
        while r.total == u64::MAX && r.error.is_none() && !r.stop {
            r = self.cv.wait(r).unwrap();
        }
        if r.total == u64::MAX { -1 } else { r.total as i64 }
    }
}

#[no_mangle]
#[allow(improper_ctypes_definitions)]
extern "C" fn rs_read(s: *const Stream, buf: *mut u8, n: i32) -> i32 {
    unsafe { (*s).read(std::slice::from_raw_parts_mut(buf, n as usize)) }
}
#[no_mangle]
#[allow(improper_ctypes_definitions)]
extern "C" fn rs_seek(s: *const Stream, pos: i64, size: i32) -> i64 {
    unsafe { if size != 0 { (*s).size() } else { (*s).seek(pos.max(0) as u64) } }
}

// ---------------------------------------------------------------- clock

struct Clock {
    t: f64,
    at: Instant,
    limit: f64, // sound handed over so far, time can't pass this
}

pub struct Shared {
    clock: Mutex<Clock>,
    pub paused: AtomicBool,
    stop: AtomicBool,
    seek_to: Mutex<f64>,
    seeks: AtomicU32,
    video_ready: AtomicU32, // which seek the picture is ready for, plus one
    has_video: bool,
    pub no_sound: AtomicBool,
    pub started: AtomicBool,
    pub shown: AtomicU32,
    pub dropped: AtomicU32,
    pub duration: Mutex<f64>,
    pub how: Mutex<String>,
    pub error: Mutex<Option<String>>,
    pub ended: AtomicU32, // how many of the threads reached the end
    pub width: AtomicI32,
    pub height: AtomicI32,
    pub redraw: AtomicBool,
    aplay: Mutex<Option<Child>>,
}

impl Shared {
    pub fn now(&self) -> f64 {
        let c = self.clock.lock().unwrap();
        if self.paused.load(Relaxed) { c.t } else { (c.t + c.at.elapsed().as_secs_f64()).min(c.limit) }
    }
    fn set(&self, t: f64, limit: f64) {
        *self.clock.lock().unwrap() = Clock { t, at: Instant::now(), limit };
    }
    /// Follow the sound smoothly, jump only when far off.
    fn follow(&self, heard: f64, limit: f64) {
        let est = self.now();
        let d = heard - est;
        self.set(if d.abs() > 0.2 { heard } else { est + d * 0.1 }, limit);
    }
    fn fail(&self, s: &str) {
        self.error.lock().unwrap().get_or_insert(s.to_string());
    }
    fn quiet(&self) {
        if let Some(mut c) = self.aplay.lock().unwrap().take() {
            let _ = c.kill();
            let _ = c.wait();
        }
    }
    fn stopping(&self) -> bool {
        self.stop.load(Relaxed)
    }
}

pub fn small_thread<F: FnOnce() + Send + 'static>(name: &str, f: F) -> JoinHandle<()> {
    Builder::new().name(name.into()).stack_size(512 * 1024).spawn(f).expect("thread")
}

fn nice(n: i32) {
    unsafe {
        let tid = libc::syscall(libc::SYS_gettid) as u32;
        libc::setpriority(libc::PRIO_PROCESS, tid as _, n);
    }
}

// ---------------------------------------------------------------- sound

const ALSA: f64 = 0.3;

fn sound(p: &Shared, d: *mut Dec) {
    let rate = unsafe { dec_rate(d) }.max(8000);
    let bytes = rate as f64 * 4.0;
    let mut pcm = vec![0i16; 8192];
    let mut seek_seen = 0;
    let mut stdin = None;
    let (mut fed, mut skip_to) = (0u64, -1.0f64);
    let mut was_paused = false;
    let mut done = false;
    while !p.stopping() {
        let s = p.seeks.load(Relaxed);
        let paused = p.paused.load(Relaxed);
        if s != seek_seen || (was_paused && !paused) {
            let t = if s != seek_seen { *p.seek_to.lock().unwrap() } else { p.now() };
            seek_seen = s;
            p.quiet();
            stdin = None;
            unsafe { dec_seek(d, t) };
            skip_to = t;
            if done {
                p.ended.fetch_sub(1, Relaxed);
                done = false;
            }
        }
        if paused && !was_paused {
            p.quiet(); // silence at once, the resume picks up from the same spot
            stdin = None;
        }
        was_paused = paused;
        let waiting = p.has_video && p.video_ready.load(Relaxed) != s + 1;
        if paused || waiting || done {
            sleep(Duration::from_millis(15));
            continue;
        }
        let mut pts = 0.0;
        let r = unsafe { dec_next(d, &mut pts) };
        if r < 0 {
            if !p.stopping() && p.seeks.load(Relaxed) == seek_seen {
                p.fail("The connection to YouTube broke off");
            }
            return;
        }
        if r == 0 {
            // let the rest be heard
            let end = p.clock.lock().unwrap().limit;
            while p.now() < end - 0.05 && !p.stopping() && p.seeks.load(Relaxed) == seek_seen
                && !p.paused.load(Relaxed) {
                sleep(Duration::from_millis(30));
            }
            if p.paused.load(Relaxed) || p.seeks.load(Relaxed) != seek_seen {
                continue;
            }
            p.set(p.now(), f64::MAX); // the picture may run a little longer than the sound
            p.ended.fetch_add(1, Relaxed);
            done = true;
            continue;
        }
        let n = unsafe { dec_pcm(d, pcm.as_mut_ptr(), 4096) } as usize;
        let end = pts + n as f64 / rate as f64;
        if end < skip_to {
            continue;
        }
        if stdin.is_none() {
            let c = Command::new("aplay")
                .args(["-q", "-t", "raw", "-f", "S16_LE", "-c", "2", "-r", &rate.to_string(),
                       "--buffer-time=300000", "--period-time=60000", "-"])
                .stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
            match c {
                Ok(mut c) => {
                    let i = c.stdin.take().unwrap();
                    unsafe { libc::fcntl(i.as_raw_fd(), libc::F_SETPIPE_SZ, 16384) };
                    stdin = Some(i);
                    *p.aplay.lock().unwrap() = Some(c);
                    fed = 0;
                }
                Err(_) => {
                    p.no_sound.store(true, Relaxed);
                    if !p.has_video {
                        p.fail("aplay is missing. Install alsa-utils.");
                    }
                    return;
                }
            }
        }
        let raw = unsafe { std::slice::from_raw_parts(pcm.as_ptr() as *const u8, n * 4) };
        if fed == 0 {
            p.set(pts, end);
            p.started.store(true, Relaxed);
        }
        let pipe = stdin.as_mut().unwrap();
        if pipe.write_all(raw).is_err() {
            if p.stopping() || p.paused.load(Relaxed) || p.seeks.load(Relaxed) != seek_seen {
                continue;
            }
            // aplay gave up, for example because another program holds the sound card
            p.quiet();
            p.no_sound.store(true, Relaxed);
            p.set(p.now(), f64::MAX);
            if !p.has_video {
                p.fail("The sound card is busy");
            }
            return;
        }
        fed += raw.len() as u64;
        let mut queued = 0i32;
        unsafe { libc::ioctl(pipe.as_raw_fd(), libc::FIONREAD, &mut queued) };
        let inside = ((fed - queued as u64) as f64 / bytes).min(ALSA);
        if !p.paused.load(Relaxed) {
            p.follow(end - queued as f64 / bytes - inside, end);
        }
    }
}

// ---------------------------------------------------------------- picture

fn picture(p: &Shared, d: *mut Dec, window: u32) {
    nice(3); // sound must never wait for the picture
    let mut out = match Out::new(window, d) {
        Ok(o) => o,
        Err(e) => return p.fail(&e),
    };
    *p.how.lock().unwrap() = out.name().into();
    let mut seek_seen = 0;
    let mut skip_to = -1.0;
    let (mut level, mut calm, mut fresh, mut done) = (0, Instant::now(), true, false);
    while !p.stopping() {
        let s = p.seeks.load(Relaxed);
        if s != seek_seen {
            seek_seen = s;
            skip_to = *p.seek_to.lock().unwrap();
            unsafe { dec_seek(d, skip_to) };
            fresh = true;
            level = 0;
            if done {
                p.ended.fetch_sub(1, Relaxed);
                done = false;
            }
        }
        if done {
            if p.redraw.swap(false, Relaxed) {
                out.show(p);
            }
            sleep(Duration::from_millis(30));
            continue;
        }
        unsafe { dec_skip(d, if fresh && skip_to > 0.0 { 2 } else { level }) };
        let mut pts = 0.0;
        let r = unsafe { dec_next(d, &mut pts) };
        if r < 0 {
            if !p.stopping() && p.seeks.load(Relaxed) == seek_seen {
                p.fail("The connection to YouTube broke off");
            }
            return;
        }
        if r == 0 {
            p.ended.fetch_add(1, Relaxed);
            done = true;
            continue;
        }
        if fresh {
            if pts + 0.02 < skip_to {
                continue;
            }
            fresh = false;
            out.prepare(p);
            out.show(p);
            if p.no_sound.load(Relaxed) {
                p.set(pts, f64::MAX);
            }
            p.video_ready.store(seek_seen + 1, Relaxed);
            p.started.store(true, Relaxed);
            calm = Instant::now();
            // wait for the sound to begin, so the first pictures aren't rushed
            while !p.stopping() && p.seeks.load(Relaxed) == seek_seen && !p.no_sound.load(Relaxed)
                && p.clock.lock().unwrap().limit < 0.0 {
                sleep(Duration::from_millis(5));
            }
            continue;
        }
        let late = p.now() - pts;
        if late > 0.12 {
            p.dropped.fetch_add(1, Relaxed);
            calm = Instant::now();
            level = level.max(if late > 1.5 { 3 } else if late > 0.35 { 2 } else { 1 });
            continue;
        }
        if level > 0 && calm.elapsed() > Duration::from_secs(if level > 1 { 1 } else { 20 }) {
            level -= 1;
            calm = Instant::now();
        }
        out.prepare(p);
        loop {
            if p.stopping() || p.seeks.load(Relaxed) != seek_seen {
                break;
            }
            if p.redraw.swap(false, Relaxed) {
                out.prepare(p);
                out.show(p);
            }
            let wait = pts - p.now();
            if wait <= 0.002 && !p.paused.load(Relaxed) {
                out.show(p);
                p.shown.fetch_add(1, Relaxed);
                break;
            }
            sleep(Duration::from_secs_f64(wait.clamp(0.002, 0.03)));
        }
    }
}

// ---------------------------------------------------------------- outside

pub struct Player {
    pub s: Arc<Shared>,
    streams: Vec<Arc<Stream>>,
    threads: Vec<JoinHandle<()>>,
}

struct Handle(*mut Dec);
unsafe impl Send for Handle {}

impl Player {
    pub fn start(video: Option<String>, audio: Option<String>, ua: &str, from: f64, window: u32,
                 w: i32, h: i32) -> Player {
        let s = Arc::new(Shared {
            clock: Mutex::new(Clock { t: from, at: Instant::now(), limit: -1.0 }),
            paused: false.into(), stop: false.into(), seek_to: Mutex::new(from),
            seeks: (if from > 0.0 { 1 } else { 0 }).into(), video_ready: 0.into(),
            has_video: video.is_some(), no_sound: audio.is_none().into(), started: false.into(),
            shown: 0.into(), dropped: 0.into(), duration: Mutex::new(0.0), how: Mutex::default(),
            error: Mutex::new(None), ended: 0.into(), width: w.into(), height: h.into(),
            redraw: false.into(), aplay: Mutex::new(None),
        });
        let mut p = Player { s: s.clone(), streams: vec![], threads: vec![] };
        for (url, is_video, size) in [(video, true, 768 << 10), (audio, false, 128 << 10)] {
            let Some(url) = url else { continue };
            let (st, t) = Stream::start(url, ua.to_string(), size);
            p.streams.push(st.clone());
            p.threads.push(t);
            let s = s.clone();
            p.threads.push(small_thread(if is_video { "picture" } else { "sound" }, move || {
                let d = Handle(unsafe { dec_open(Arc::as_ptr(&st), is_video as i32) });
                if d.0.is_null() {
                    let why = st.ring.lock().unwrap().error.clone();
                    if !s.stopping() {
                        s.fail(&why.unwrap_or("Can't read this video".into()));
                    }
                    return;
                }
                let mut len = s.duration.lock().unwrap();
                *len = len.max(unsafe { dec_duration(d.0) });
                drop(len);
                if is_video { picture(&s, d.0, window) } else { sound(&s, d.0) }
                unsafe { dec_close(d.0) };
            }));
        }
        p
    }

    pub fn finished(&self) -> bool {
        let n = self.s.has_video as u32 + !self.s.no_sound.load(Relaxed) as u32;
        self.s.ended.load(Relaxed) >= n.max(1)
    }

    pub fn pause(&self) {
        let now = self.s.now();
        let was = self.s.paused.load(Relaxed);
        let mut c = self.s.clock.lock().unwrap();
        c.t = now;
        c.at = Instant::now();
        self.s.paused.store(!was, Relaxed);
        drop(c);
        if !was {
            self.s.quiet(); // also frees a sound thread that is waiting to write
        }
    }

    pub fn seek(&self, t: f64) {
        let len = *self.s.duration.lock().unwrap();
        let t = t.clamp(0.0, (len - 2.0).max(0.0));
        *self.s.seek_to.lock().unwrap() = t;
        self.s.set(t, if self.s.no_sound.load(Relaxed) { f64::MAX } else { -1.0 });
        self.s.clock.lock().unwrap().t = t;
        self.s.seeks.fetch_add(1, Relaxed);
        self.s.quiet();
    }

    pub fn aplay_pid(&self) -> Option<u32> {
        self.s.aplay.lock().unwrap().as_ref().map(|c| c.id())
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.s.stop.store(true, Relaxed);
        self.streams.iter().for_each(|s| s.stop());
        self.s.quiet();
        // Threads stuck in a slow network call end by themselves; don't freeze the window.
        let until = Instant::now() + Duration::from_millis(700);
        for t in self.threads.drain(..) {
            while !t.is_finished() && Instant::now() < until {
                self.s.quiet();
                sleep(Duration::from_millis(5));
            }
            if t.is_finished() {
                let _ = t.join();
            }
        }
    }
}
