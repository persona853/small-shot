//! Gets scripts ready in a thread of their own: finds their imports, compiles them and keeps the
//! compiled form on the disk. The window stays usable meanwhile, and the second visit to a page
//! compiles nothing at all.
use crate::lexer::scan;
use crate::{host, net};
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::module::Declared;
use rquickjs::{qjs, Context, Ctx, Module, Runtime, Value};
use std::ffi::{c_char, CString};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

extern "C" {
    /// From our patch of the engine: the text that functions in compiled code point into.
    fn meh_set_source(ctx: *mut qjs::JSContext, text: *const c_char, len: usize);
}

/// The browser side of JavaScript.
const DOM: &str = concat!(include_str!("js/1.js"), include_str!("js/2.js"), include_str!("js/3.js"), include_str!("js/4.js"), include_str!("js/5.js"));

/// Smaller scripts are compiled where they run.
pub const WORTH: usize = 6000;
/// From this size on the compiled form goes to the disk.
const KEEP: usize = 12000;
const MAGIC: &[u8] = b"mehcode1";

#[derive(Default)]
pub struct Code {
    pub name: String,
    pub text: String,
    pub made: Option<Vec<u8>>,
}

pub enum Step {
    /// What a module imports, known before it's compiled.
    Needs(Vec<String>),
    Done(Code, Vec<String>),
}

struct Job {
    module: bool,
    name: String,
    base: String,
    text: Box<dyn FnOnce() -> String + Send>,
    cancel: Arc<AtomicBool>,
    tell: Box<dyn Fn(Step) + Send>,
}

fn log(s: &str) {
    if std::env::var_os("MEHBROWSE_LOG").is_some() {
        eprintln!("cook: {s}");
    }
}

/// Compiled code only fits the build of the program that made it.
fn build() -> &'static [u8] {
    static B: OnceLock<Vec<u8>> = OnceLock::new();
    B.get_or_init(|| {
        use std::os::unix::fs::MetadataExt;
        std::env::current_exe().and_then(|p| p.metadata()).map_or(vec![], |m| format!("{} {} {}", m.len(), m.mtime(), m.mtime_nsec()).into_bytes())
    })
}

/// A secret of this computer, so that no site can make a script that is taken for another one.
fn key() -> &'static ring::aead::LessSafeKey {
    static K: OnceLock<ring::aead::LessSafeKey> = OnceLock::new();
    K.get_or_init(|| {
        let p = net::data_dir().join("key");
        let mut k = std::fs::read(&p).unwrap_or_default();
        if k.len() != 32 {
            k = vec![0; 32];
            let _ = ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut k);
            net::save(p, &k);
        }
        ring::aead::LessSafeKey::new(ring::aead::UnboundKey::new(&ring::aead::CHACHA20_POLY1305, &k).unwrap())
    })
}

/// Where the compiled form of exactly this text is kept. The authentication code of a cipher is
/// used as a fast fingerprint.
fn file(module: bool, name: &str, text: &str) -> PathBuf {
    let mark = |s: &[u8], n: u8| {
        let mut nonce = [0u8; 12];
        nonce[0] = n;
        let t = key().seal_in_place_separate_tag(ring::aead::Nonce::assume_unique_for_key(nonce), ring::aead::Aad::from(s), &mut []);
        t.map_or([0u8; 16], |t| t.as_ref().try_into().unwrap())
    };
    let mut head = mark(text.as_bytes(), 1).to_vec();
    head.extend_from_slice(build());
    head.push(module as u8);
    head.extend_from_slice(name.as_bytes());
    let hex: String = mark(&head, 2).iter().map(|b| format!("{b:02x}")).collect();
    net::cache_dir().join("code").join(hex)
}

fn sum(b: &[u8]) -> [u8; 4] {
    let mut c = flate2::Crc::new();
    c.update(b);
    c.sum().to_le_bytes()
}

fn load(p: &PathBuf) -> Option<Vec<u8>> {
    let mut b = std::fs::read(p).ok()?;
    let n = MAGIC.len() + 4;
    if b.len() < n || !b.starts_with(MAGIC) || b[MAGIC.len()..n] != sum(&b[n..]) {
        return None;
    }
    b.drain(..n);
    // the oldest files are thrown out first, so note that this one is still in use
    if let Ok(f) = std::fs::File::open(p) {
        if f.metadata().and_then(|m| m.modified()).is_ok_and(|t| t.elapsed().is_ok_and(|e| e > Duration::from_secs(80000))) {
            let _ = f.set_modified(std::time::SystemTime::now());
        }
    }
    Some(b)
}

fn store(p: PathBuf, code: &[u8]) {
    let mut b = Vec::with_capacity(code.len() + 12);
    b.extend_from_slice(MAGIC);
    b.extend_from_slice(&sum(code));
    b.extend_from_slice(code);
    net::save(p, &b);
}

/// Compile without running. None when that doesn't work, for example because of a typing error in the script.
fn compile(rt: &Runtime, module: bool, name: &str, text: &str) -> Option<Vec<u8>> {
    let mut src = Vec::with_capacity(text.len() + 1);
    src.extend_from_slice(text.as_bytes());
    src.push(0);
    let name = CString::new(name).ok()?;
    let kind = if module { qjs::JS_EVAL_TYPE_MODULE | qjs::JS_EVAL_FLAG_STRICT } else { qjs::JS_EVAL_TYPE_GLOBAL };
    let ctx = Context::full(rt).ok()?;
    ctx.with(|ctx| unsafe {
        let c = ctx.as_raw().as_ptr();
        let v = qjs::JS_Eval(c, src.as_ptr() as *const c_char, text.len() as _, name.as_ptr(), (kind | qjs::JS_EVAL_FLAG_COMPILE_ONLY) as i32);
        if qjs::JS_IsException(v) {
            ctx.catch();
            return None;
        }
        let mut n = 0;
        let p = qjs::JS_WriteObject(c, &mut n, v, qjs::JS_WRITE_OBJ_BYTECODE as i32);
        qjs::JS_FreeValue(c, v);
        if p.is_null() {
            ctx.catch();
            return None;
        }
        let out = std::slice::from_raw_parts(p, n as usize).to_vec();
        qjs::js_free(c, p as *mut _);
        Some(out)
    })
}

/// While compiling, every import is an empty module.
struct Any;
impl Resolver for Any {
    fn resolve<'js>(&mut self, _: &Ctx<'js>, _: &str, name: &str, _: Option<ImportAttributes<'js>>) -> rquickjs::Result<String> {
        Ok(name.into())
    }
}
impl Loader for Any {
    fn load<'js>(&mut self, ctx: &Ctx<'js>, name: &str, _: Option<ImportAttributes<'js>>) -> rquickjs::Result<Module<'js, Declared>> {
        Module::declare(ctx.clone(), name, "")
    }
}

fn kitchen(stack: usize) -> Option<Runtime> {
    let rt = Runtime::new().ok()?;
    rt.set_max_stack_size(stack);
    rt.set_gc_threshold(64 << 20);
    rt.set_loader(Any, Any);
    Some(rt)
}

/// The compiled browser side of JavaScript.
pub fn prelude() -> &'static [u8] {
    static P: OnceLock<Vec<u8>> = OnceLock::new();
    P.get_or_init(|| {
        let f = file(false, "mehbrowse", DOM);
        load(&f).unwrap_or_else(|| {
            let c = kitchen(3 << 20).and_then(|rt| compile(&rt, false, "mehbrowse", DOM)).unwrap_or_default();
            store(f, &c);
            c
        })
    })
}

fn shop() -> Sender<Job> {
    static S: OnceLock<Mutex<Sender<Job>>> = OnceLock::new();
    S.get_or_init(|| {
        let (tx, rx) = channel::<Job>();
        let _ = std::thread::Builder::new().name("cook".into()).stack_size(10 << 20).spawn(move || {
            unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 4) }; // the window goes first
            prelude();
            let mut rt: Option<Runtime> = None;
            loop {
                match rx.recv_timeout(Duration::from_secs(if rt.is_some() { 8 } else { 3600 })) {
                    Ok(j) => cook(j, &mut rt),
                    Err(RecvTimeoutError::Timeout) => rt = None,
                    Err(_) => return,
                }
            }
        });
        Mutex::new(tx)
    }).lock().unwrap().clone()
}

/// Get going before the first page needs it.
pub fn start() {
    shop();
}

fn cook(j: Job, rt: &mut Option<Runtime>) {
    if j.cancel.load(Relaxed) {
        return;
    }
    let t = Instant::now();
    let text = (j.text)();
    let (needs, new) = scan(&text, &j.base);
    let text = new.unwrap_or(text);
    if j.module && !needs.is_empty() {
        (j.tell)(Step::Needs(needs.clone()));
    }
    let mut made = None;
    if text.len() >= WORTH {
        let f = (text.len() >= KEEP).then(|| file(j.module, &j.name, &text));
        made = f.as_ref().and_then(load);
        let old = made.is_some();
        if !old {
            if rt.is_none() {
                *rt = kitchen(8 << 20);
            }
            made = rt.as_ref().and_then(|rt| compile(rt, j.module, &j.name, &text));
        }
        let done = t.elapsed();
        if let (Some(f), Some(m), false) = (f, &made, old) {
            store(f, m);
        }
        log(&format!("{} {} KB in {done:.1?} {}", if old { "found" } else { "made" }, text.len() >> 10, &j.name[..j.name.len().min(90)]));
    }
    (j.tell)(Step::Done(Code { name: j.name, text, made }, needs));
}

/// Hand a script to the cook. 'base' is JavaScript for the address its imports are relative to.
pub fn prepare(module: bool, name: String, base: String, text: Box<dyn FnOnce() -> String + Send>, cancel: Arc<AtomicBool>, tell: Box<dyn Fn(Step) + Send>) {
    let _ = shop().send(Job { module, name, base, text, cancel, tell });
}

/// Load compiled code. None when it can't be used.
fn read<'js>(ctx: &Ctx<'js>, code: &[u8], text: &str) -> Option<qjs::JSValue> {
    unsafe {
        let c = ctx.as_raw().as_ptr();
        if !text.is_empty() {
            meh_set_source(c, text.as_ptr() as *const c_char, text.len());
        }
        let v = qjs::JS_ReadObject(c, code.as_ptr(), code.len() as _, qjs::JS_READ_OBJ_BYTECODE as i32);
        meh_set_source(c, std::ptr::null(), 0);
        if qjs::JS_IsException(v) {
            ctx.catch();
            return None;
        }
        Some(v)
    }
}

fn start_code<'js>(ctx: &Ctx<'js>, v: qjs::JSValue) -> rquickjs::Result<Value<'js>> {
    unsafe {
        let r = qjs::JS_EvalFunction(ctx.as_raw().as_ptr(), v);
        if qjs::JS_IsException(r) {
            return Err(rquickjs::Error::Exception);
        }
        Ok(Value::from_raw(ctx.clone(), r))
    }
}

/// Run a classic script.
pub fn run<'js>(ctx: &Ctx<'js>, code: Code) -> rquickjs::Result<Value<'js>> {
    if let Some(m) = &code.made {
        if let Some(v) = read(ctx, m, &code.text) {
            drop(code);
            return start_code(ctx, v);
        }
    }
    host::run(ctx, &code.text, &code.name)
}

/// The function that sets up window, document and all the rest.
pub fn run_prelude<'js>(ctx: &Ctx<'js>) -> rquickjs::Result<Value<'js>> {
    // without its text, so that its functions look like built-in ones to the scripts of a page
    match read(ctx, prelude(), "") {
        Some(v) => start_code(ctx, v),
        None => host::run(ctx, DOM, "mehbrowse"),
    }
}

/// Load a module, without running it yet.
pub fn module<'js>(ctx: &Ctx<'js>, code: Code) -> rquickjs::Result<Module<'js, Declared>> {
    if let Some(m) = &code.made {
        unsafe {
            let c = ctx.as_raw().as_ptr();
            meh_set_source(c, code.text.as_ptr() as *const c_char, code.text.len());
            let r = Module::load(ctx.clone(), m);
            meh_set_source(c, std::ptr::null(), 0);
            match r {
                Ok(m) => return Ok(m),
                Err(_) => { ctx.catch(); }
            }
        }
    }
    Module::declare(ctx.clone(), code.name, code.text)
}

/// Throw out the oldest files.
pub fn trim(all: bool) {
    net::trim_dir("code", if all { 0 } else { 32 << 20 });
}
