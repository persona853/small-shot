//! Fetching: a small HTTP/1.1 client with kept-open connections, cookies, a disk cache,
//! a few worker threads and a list of advertising hosts that are never contacted.
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::Relaxed};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use url::Url;

pub const AGENT: &str = "Mozilla/5.0 (X11; Linux i686; rv:140.0) Gecko/20100101 MehBrowse/0.2";

type Res<T> = Result<T, String>;

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

pub fn data_dir() -> PathBuf {
    base("XDG_DATA_HOME", ".local/share")
}
pub fn cache_dir() -> PathBuf {
    base("XDG_CACHE_HOME", ".cache")
}
fn base(var: &str, or: &str) -> PathBuf {
    let b = std::env::var_os(var).map(PathBuf::from).filter(|p| p.is_absolute());
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or("/tmp".into())).join(or);
    b.unwrap_or_else(home).join("mehbrowse")
}

/// Write a file so that it's either the old one or the whole new one.
pub fn save(path: PathBuf, data: &[u8]) {
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = path.with_extension("new");
    if std::fs::write(&tmp, data).is_ok() {
        let _ = std::fs::rename(tmp, path);
    }
}

// ------------------------------------------------------------------ one connection

enum Pipe {
    Plain(TcpStream),
    Tls(Box<StreamOwned<ClientConnection, TcpStream>>),
}

/// Checks certificates, and remembers for half a day which ones were fine. The signatures of the
/// authorities take an old processor up to a tenth of a second, for each of a site's connections.
/// Every connection still has to prove that it owns the certificate.
#[derive(Debug)]
struct Checker {
    full: Arc<rustls::client::WebPkiServerVerifier>,
    fine: Mutex<Vec<([u8; 16], u64)>>, // fingerprint, good until
}

impl Checker {
    fn new(full: Arc<rustls::client::WebPkiServerVerifier>) -> Checker {
        let b = std::fs::read(cache_dir().join("certs")).unwrap_or_default();
        let l = b.chunks_exact(24).map(|c| (c[..16].try_into().unwrap(), u64::from_le_bytes(c[16..].try_into().unwrap()))).filter(|c| c.1 > now() && c.1 < now() + 50000);
        Checker { full, fine: Mutex::new(l.collect()) }
    }
}

/// When a certificate runs out, in seconds since 1970.
fn cert_end(der: &[u8]) -> Option<u64> {
    // the two dates stand next to each other: 30 1e 17 0d yymmddhhmmssZ 17 0d yymmddhhmmssZ
    let i = der.windows(4).position(|w| w == [0x30, 0x1e, 0x17, 0x0d])? + 17;
    if der.get(i..i + 2)? != [0x17, 0x0d] || der.get(i + 14) != Some(&b'Z') {
        return None;
    }
    let s = der.get(i + 2..i + 14)?;
    let n = |k: usize| Some(((s[k] as char).to_digit(10)? * 10 + (s[k + 1] as char).to_digit(10)?) as i64);
    let (y, m, d) = (n(0)?, n(2)?, n(4)?);
    let y = if y < 50 { 2000 + y } else { 1900 + y };
    // days since 1970, counting years from March on
    let (y2, m2) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    let days = y2 * 365 + y2 / 4 - y2 / 100 + y2 / 400 + (m2 * 153 + 2) / 5 + d - 1 - 719468;
    u64::try_from(days * 86400 + n(6)? * 3600 + n(8)? * 60 + n(10)?).ok()
}

impl rustls::client::danger::ServerCertVerifier for Checker {
    fn verify_server_cert(&self, end: &rustls::pki_types::CertificateDer<'_>, others: &[rustls::pki_types::CertificateDer<'_>], name: &ServerName<'_>, ocsp: &[u8], at: rustls::pki_types::UnixTime)
        -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        let mut h = ring::digest::Context::new(&ring::digest::SHA256);
        h.update(format!("{name:?} {}\0", others.len()).as_bytes());
        for c in std::iter::once(end).chain(others) {
            h.update(&(c.len() as u32).to_le_bytes());
            h.update(c);
        }
        let id: [u8; 16] = h.finish().as_ref()[..16].try_into().unwrap();
        let time = at.as_secs();
        if self.fine.lock().unwrap().iter().any(|f| f.0 == id && f.1 > time) {
            return Ok(rustls::client::danger::ServerCertVerified::assertion());
        }
        let r = self.full.verify_server_cert(end, others, name, ocsp, at)?;
        let ends = cert_end(end).map_or(0, |e| others.iter().filter_map(|c| cert_end(c)).fold(e, u64::min));
        let until = (time + 43200).min(ends);
        if until > time {
            let mut l = self.fine.lock().unwrap();
            l.retain(|f| f.0 != id && f.1 > time);
            if l.len() > 400 {
                l.remove(0);
            }
            l.push((id, until));
        }
        Ok(r)
    }
    fn verify_tls12_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, s: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.full.verify_tls12_signature(m, c, s)
    }
    fn verify_tls13_signature(&self, m: &[u8], c: &rustls::pki_types::CertificateDer<'_>, s: &rustls::DigitallySignedStruct) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        self.full.verify_tls13_signature(m, c, s)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.full.supported_verify_schemes()
    }
}

static CHECKER: OnceLock<Arc<Checker>> = OnceLock::new();

pub fn forget_certs() {
    if let Some(c) = CHECKER.get() {
        c.fine.lock().unwrap().clear();
    }
    let _ = std::fs::remove_file(cache_dir().join("certs"));
}

pub fn save_certs() {
    if let Some(c) = CHECKER.get() {
        let l = c.fine.lock().unwrap();
        save(cache_dir().join("certs"), &l.iter().flat_map(|f| f.0.into_iter().chain(f.1.to_le_bytes())).collect::<Vec<u8>>());
    }
}

fn config() -> Arc<ClientConfig> {
    static C: OnceLock<Arc<ClientConfig>> = OnceLock::new();
    C.get_or_init(|| {
        let mut roots = RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        if let Some(f) = std::env::var_os("SSL_CERT_FILE") {
            if let Ok(pem) = std::fs::read(f) {
                for c in rustls_pemfile::certs(&mut &pem[..]).flatten() {
                    let _ = roots.add(c);
                }
            }
        }
        #[allow(deprecated)]
        let mut p = rustls::crypto::ring::default_provider();
        // Without AES instructions ChaCha20 is much faster, so offer it first.
        p.cipher_suites.sort_by_key(|s| !format!("{:?}", s.suite()).contains("CHACHA20"));
        let p = Arc::new(p);
        let full = rustls::client::WebPkiServerVerifier::builder_with_provider(Arc::new(roots), p.clone()).build().unwrap();
        let checker = CHECKER.get_or_init(|| Arc::new(Checker::new(full))).clone();
        Arc::new(
            ClientConfig::builder_with_provider(p)
                .with_safe_default_protocol_versions()
                .unwrap()
                .dangerous() // that's what rustls calls every checker that isn't its own
                .with_custom_certificate_verifier(checker)
                .with_no_client_auth(),
        )
    })
    .clone()
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Body {
    #[default]
    Done,
    Len(u64),
    Chunk(u64),
    UntilClose,
}

#[derive(Default)]
struct Client {
    pipe: Option<Pipe>,
    buf: Vec<u8>,
    pos: usize,
    left: Body,
    close: bool,
}

struct Head {
    status: u16,
    headers: Vec<(String, String)>,
}

pub fn header<'a>(h: &'a [(String, String)], name: &str) -> Option<&'a str> {
    h.iter().find(|x| x.0 == name).map(|x| x.1.as_str())
}

impl Client {
    fn connect(url: &Url) -> Res<Client> {
        let tls = url.scheme() == "https";
        let host = url.host_str().ok_or("This address has no site in it.")?.trim_matches(['[', ']']);
        let port = url.port_or_known_default().unwrap_or(80);
        let proxy = std::env::var(if tls { "https_proxy" } else { "http_proxy" }).ok()
            .filter(|p| !p.is_empty() && host != "127.0.0.1" && host != "localhost");
        let fail = |e: String| format!("Can't reach {host}. ({e})");
        let known = PLACES.lock().unwrap().iter().find(|p| p.0 == host && p.1 == port && p.3.elapsed() < Duration::from_secs(300)).map(|p| p.2.clone());
        let addrs = match (&proxy, known) {
            (None, Some(l)) => l,
            _ => {
                let l: Vec<_> = match &proxy {
                    Some(p) => p.trim_start_matches("http://").trim_end_matches('/').to_socket_addrs(),
                    None => (host, port).to_socket_addrs(),
                }
                .map_err(|_| format!("Can't find {host}. Check the address and the wifi."))?.collect();
                if proxy.is_none() {
                    let mut p = PLACES.lock().unwrap();
                    p.retain(|p| !(p.0 == host && p.1 == port));
                    if p.len() > 100 {
                        p.remove(0);
                    }
                    p.push((host.to_string(), port, l.clone(), Instant::now()));
                }
                l
            }
        };
        let mut last = String::from("no address");
        let mut sock = None;
        // the older kind of address first: some home networks have a broken new one
        for a in addrs.iter().filter(|a| a.is_ipv4()).chain(addrs.iter().filter(|a| a.is_ipv6())).take(4) {
            match TcpStream::connect_timeout(a, Duration::from_secs(8)) {
                Ok(s) => {
                    sock = Some(s);
                    break;
                }
                Err(e) => last = e.to_string(),
            }
        }
        if sock.is_none() {
            PLACES.lock().unwrap().retain(|p| p.0 != host);
        }
        let mut s = sock.ok_or_else(|| fail(last))?;
        let _ = s.set_read_timeout(Some(Duration::from_secs(25)));
        let _ = s.set_write_timeout(Some(Duration::from_secs(25)));
        let _ = s.set_nodelay(true);
        let mut c = Client::default();
        if !tls {
            c.pipe = Some(Pipe::Plain(s));
            return Ok(c);
        }
        if proxy.is_some() {
            write!(s, "CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n").map_err(|e| fail(e.to_string()))?;
            let mut got = Vec::new();
            let mut b = [0u8; 1];
            while !got.ends_with(b"\r\n\r\n") {
                if s.read(&mut b).unwrap_or(0) == 0 {
                    return Err(fail("the proxy hung up".into()));
                }
                got.push(b[0]);
            }
            if got.get(9..12) != Some(b"200") {
                return Err(fail("the proxy refused".into()));
            }
        }
        let name = ServerName::try_from(host.to_string()).map_err(|e| fail(e.to_string()))?;
        let conn = ClientConnection::new(config(), name).map_err(|e| fail(e.to_string()))?;
        let mut t = StreamOwned::new(conn, s);
        while t.conn.is_handshaking() {
            t.conn.complete_io(&mut t.sock).map_err(|e| {
                if e.to_string().contains("certificate") {
                    format!("{host} can't prove it's the real one, so MehBrowse didn't open it. If Meh's clock is wrong, fix that first. ({e})")
                } else {
                    fail(e.to_string())
                }
            })?;
        }
        c.pipe = Some(Pipe::Tls(Box::new(t)));
        Ok(c)
    }

    fn fill(&mut self) -> std::io::Result<usize> {
        if self.pos == self.buf.len() {
            self.buf.clear();
            self.pos = 0;
        }
        let old = self.buf.len();
        self.buf.resize(old + 8192, 0);
        let n = match self.pipe.as_mut() {
            Some(Pipe::Plain(s)) => s.read(&mut self.buf[old..]),
            Some(Pipe::Tls(s)) => s.read(&mut self.buf[old..]),
            None => Ok(0),
        };
        self.buf.truncate(old + *n.as_ref().unwrap_or(&0));
        n
    }

    fn line(&mut self) -> std::io::Result<String> {
        loop {
            if let Some(i) = self.buf[self.pos..].iter().position(|&c| c == b'\n') {
                let l = String::from_utf8_lossy(&self.buf[self.pos..self.pos + i]).trim().to_string();
                self.pos += i + 1;
                return Ok(l);
            }
            if self.buf.len() - self.pos > 131072 || self.fill()? == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
        }
    }

    fn exchange(&mut self, req: &[u8], head_only: bool) -> std::io::Result<Head> {
        match self.pipe.as_mut() {
            Some(Pipe::Plain(s)) => s.write_all(req)?,
            Some(Pipe::Tls(s)) => {
                s.write_all(req)?;
                s.flush()?
            }
            None => return Err(std::io::ErrorKind::NotConnected.into()),
        }
        loop {
            let first = self.line()?;
            let status = first.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
            let mut h = Head { status, headers: vec![] };
            self.left = Body::UntilClose;
            self.close = first.starts_with("HTTP/1.0");
            loop {
                let l = self.line()?;
                if l.is_empty() {
                    break;
                }
                let Some((k, v)) = l.split_once(':') else { continue };
                let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
                match k.as_str() {
                    "content-length" if self.left == Body::UntilClose => self.left = Body::Len(v.parse().unwrap_or(0)),
                    "transfer-encoding" if v.contains("chunked") => self.left = Body::Chunk(0),
                    "connection" if v.eq_ignore_ascii_case("close") => self.close = true,
                    _ => {}
                }
                h.headers.push((k, v.to_string()));
            }
            if (100..200).contains(&status) && status != 101 {
                continue;
            }
            if status == 204 || status == 304 || head_only {
                self.left = Body::Done;
            }
            return Ok(h);
        }
    }
}

impl Read for Client {
    fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if let Body::Chunk(0) = self.left {
            let mut l = self.line()?;
            if l.is_empty() {
                l = self.line()?;
            }
            let n = u64::from_str_radix(l.split(';').next().unwrap_or("").trim(), 16)
                .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidData))?;
            if n == 0 {
                while !self.line()?.is_empty() {}
                self.left = Body::Done;
                return Ok(0);
            }
            self.left = Body::Chunk(n);
        }
        let want = match self.left {
            Body::Done | Body::Len(0) => {
                self.left = Body::Done;
                return Ok(0);
            }
            Body::Len(n) | Body::Chunk(n) => n.min(out.len() as u64) as usize,
            Body::UntilClose => out.len(),
        };
        if self.pos == self.buf.len() {
            let got = self.fill();
            if self.left == Body::UntilClose && !matches!(got, Ok(1..)) {
                self.left = Body::Done;
                self.close = true;
                return Ok(0);
            }
            if got? == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
        }
        let n = want.min(self.buf.len() - self.pos);
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        self.left = match self.left {
            Body::Len(l) if l == n as u64 => Body::Done,
            Body::Len(l) => Body::Len(l - n as u64),
            Body::Chunk(l) => Body::Chunk(l - n as u64),
            b => b,
        };
        Ok(n)
    }
}

// ------------------------------------------------------------------ sites and cookies

/// "news.bbc.co.uk" -> "bbc.co.uk": what belongs to one owner, roughly.
pub fn site(host: &str) -> &str {
    if host.parse::<std::net::IpAddr>().is_ok() {
        return host;
    }
    let dots: Vec<usize> = host.rmatch_indices('.').map(|m| m.0).collect();
    let two = |i: usize| dots.get(i).map_or(host, |d| &host[d + 1..]);
    let tail = two(1);
    let shared = ["github.io", "gitlab.io", "pages.dev", "workers.dev", "netlify.app", "vercel.app", "web.app",
        "blogspot.com", "herokuapp.com", "neocities.org", "altervista.org", "cloudfront.net"];
    let second = tail.split('.').next().unwrap_or("");
    let country = tail.rsplit('.').next().unwrap_or("").len() == 2;
    let generic = ["co", "com", "org", "net", "ac", "gov", "edu", "gob", "or", "ne", "go", "gouv", "govt"];
    if shared.contains(&tail) || country && generic.contains(&second) {
        return two(2);
    }
    tail
}

#[derive(Clone)]
struct Cookie {
    name: String,
    value: String,
    domain: String,
    path: String,
    host_only: bool,
    secure: bool,
    http: bool,
    until: u64, // 0: until the browser closes
}

static JAR: Mutex<Vec<Cookie>> = Mutex::new(Vec::new());

fn month(s: &str) -> Option<u64> {
    ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"]
        .iter().position(|m| s.to_ascii_lowercase().starts_with(m)).map(|m| m as u64 + 1)
}

/// "Wed, 21 Oct 2026 07:28:00 GMT" and its relatives.
pub fn http_date(s: &str) -> Option<u64> {
    let p: Vec<&str> = s.split([' ', '-', ',']).filter(|x| !x.is_empty()).collect();
    let i = p.iter().position(|x| month(x).is_some() && x.len() == 3)?;
    let day: u64 = p.get(i.checked_sub(1)?)?.parse().ok()?;
    let mut y: u64 = p.get(i + 1)?.parse().ok()?;
    if y < 100 {
        y += if y < 70 { 2000 } else { 1900 };
    }
    let t: Vec<u64> = p.get(i + 2)?.split(':').filter_map(|x| x.parse().ok()).collect();
    let m = month(p[i])?;
    let (y2, m2) = if m <= 2 { (y - 1, m + 9) } else { (y, m - 3) };
    let days = 365 * y2 + y2 / 4 - y2 / 100 + y2 / 400 + (153 * m2 + 2) / 5 + day - 1;
    let days = days.checked_sub(719_468)?;
    Some(days * 86400 + t.first()? * 3600 + t.get(1)? * 60 + t.get(2).unwrap_or(&0))
}

pub fn set_cookie(url: &Url, line: &str, from_script: bool) {
    let Some(host) = url.host_str() else { return };
    let mut parts = line.split(';');
    let first = parts.next().unwrap_or("").trim();
    let (name, value) = first.split_once('=').unwrap_or(("", first));
    if line.len() > 5000 {
        return;
    }
    let dir = url.path().rfind('/').filter(|&i| i > 0).map_or("/", |i| &url.path()[..i]);
    let mut c = Cookie {
        name: name.trim().into(), value: value.trim().into(), domain: host.into(), path: dir.into(),
        host_only: true, secure: false, http: false, until: 0,
    };
    let mut age = None;
    for p in parts {
        let (k, v) = p.split_once('=').unwrap_or((p, ""));
        let v = v.trim();
        match k.trim().to_ascii_lowercase().as_str() {
            "domain" if !v.is_empty() => {
                let d = v.trim_start_matches('.').to_ascii_lowercase();
                if d != host && (!host.ends_with(&format!(".{d}")) || !d.contains('.') || site(&d) != site(host) || d.len() < site(host).len()) {
                    return;
                }
                c.domain = d;
                c.host_only = false;
            }
            "path" if v.starts_with('/') => c.path = v.into(),
            "secure" => c.secure = true,
            "httponly" => c.http = true,
            "max-age" => age = v.parse::<i64>().ok(),
            "expires" => c.until = http_date(v).map_or(0, |t| t.max(1)),
            _ => {}
        }
    }
    if let Some(a) = age {
        c.until = if a <= 0 { 1 } else { now() + a as u64 };
    }
    if from_script && c.http || c.secure && url.scheme() != "https" {
        return;
    }
    let mut jar = JAR.lock().unwrap();
    let same = |o: &Cookie| o.name == c.name && o.domain == c.domain && o.path == c.path;
    if from_script && jar.iter().any(|o| same(o) && o.http) {
        return;
    }
    jar.retain(|o| !same(o));
    if c.until == 0 || c.until > now() {
        if jar.len() > 1500 {
            jar.remove(0);
        }
        jar.push(c);
    }
}

pub fn cookies(url: &Url, for_script: bool) -> String {
    let (Some(host), path, t) = (url.host_str(), url.path(), now()) else { return String::new() };
    let mut jar = JAR.lock().unwrap();
    jar.retain(|c| c.until == 0 || c.until > t);
    let mut l: Vec<&Cookie> = jar.iter().filter(|c| {
        (c.domain == host || !c.host_only && host.ends_with(&c.domain) && host[..host.len() - c.domain.len()].ends_with('.'))
            && (path.starts_with(&c.path) && (c.path.ends_with('/') || path.len() == c.path.len() || path.as_bytes()[c.path.len()] == b'/'))
            && (!c.secure || url.scheme() == "https") && !(for_script && c.http)
    }).collect();
    l.sort_by_key(|c| std::cmp::Reverse(c.path.len()));
    l.iter().map(|c| if c.name.is_empty() { c.value.clone() } else { format!("{}={}", c.name, c.value) }).collect::<Vec<_>>().join("; ")
}

pub fn load_cookies() {
    let Ok(s) = std::fs::read_to_string(data_dir().join("cookies")) else { return };
    let mut jar = JAR.lock().unwrap();
    for l in s.lines() {
        let p: Vec<&str> = l.split('\t').collect();
        if let [domain, path, name, value, until, flags] = p[..] {
            jar.push(Cookie {
                name: name.into(), value: value.into(), domain: domain.into(), path: path.into(), until: until.parse().unwrap_or(1),
                host_only: flags.contains('h'), secure: flags.contains('s'), http: flags.contains('o'),
            });
        }
    }
}

pub fn save_cookies() {
    let mut s = String::new();
    for c in JAR.lock().unwrap().iter().filter(|c| c.until > 0 && !c.value.contains('\t')) {
        let f = |on, ch| if on { ch } else { "" };
        s += &format!("{}\t{}\t{}\t{}\t{}\t-{}{}{}\n", c.domain, c.path, c.name, c.value, c.until, f(c.host_only, "h"), f(c.secure, "s"), f(c.http, "o"));
    }
    let p = data_dir().join("cookies");
    save(p.clone(), s.as_bytes());
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(p, std::fs::Permissions::from_mode(0o600));
}

pub fn forget_cookies() {
    JAR.lock().unwrap().clear();
    let _ = std::fs::remove_file(data_dir().join("cookies"));
}

// ------------------------------------------------------------------ advertising

pub static BLOCK: AtomicBool = AtomicBool::new(true);
pub static BLOCKED: AtomicUsize = AtomicUsize::new(0);

pub fn blocked(url: &Url, page: Option<&Url>) -> bool {
    static L: OnceLock<std::collections::HashSet<&'static str>> = OnceLock::new();
    let l = L.get_or_init(|| include_str!("../assets/block.txt").split_whitespace().collect());
    let Some(host) = url.host_str() else { return false };
    if !BLOCK.load(Relaxed) || page.and_then(|p| p.host_str()).is_some_and(|p| site(p) == site(host)) {
        return false;
    }
    let mut h = host;
    loop {
        if l.contains(h) {
            return true;
        }
        match h.split_once('.') {
            Some((_, r)) if r.contains('.') => h = r,
            _ => return false,
        }
    }
}

// ------------------------------------------------------------------ requests

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Kind {
    Page,
    Css,
    Script,
    Fetch,
    Font,
    Image,
}

pub struct Ask {
    pub kind: Kind,
    pub method: String,
    pub url: Url,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    pub page: Option<Url>,
    pub cancel: Arc<AtomicBool>,
}

impl Ask {
    pub fn get(kind: Kind, url: Url, page: Option<Url>, cancel: Arc<AtomicBool>) -> Ask {
        Ask { kind, method: "GET".into(), url, headers: vec![], body: vec![], page, cancel }
    }
}

pub struct Reply {
    pub status: u16,
    pub url: Url,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn kind(&self) -> &str {
        header(&self.headers, "content-type").unwrap_or("").split(';').next().unwrap().trim()
    }
    /// The body as text, in whatever encoding the site uses.
    pub fn text(&self) -> String {
        let b = &self.body;
        let from_header = header(&self.headers, "content-type").and_then(|c| {
            let c = c.to_ascii_lowercase();
            let i = c.find("charset=")? + 8;
            encoding_rs::Encoding::for_label(c[i..].split(';').next()?.trim_matches(['"', '\'', ' ']).as_bytes())
        });
        let from_page = || {
            let head = String::from_utf8_lossy(&b[..b.len().min(2048)]).to_ascii_lowercase();
            let i = head.find("charset=")? + 8;
            let l: String = head[i..].trim_start_matches(['"', '\'']).chars().take_while(|c| c.is_ascii_alphanumeric() || "-_".contains(*c)).collect();
            encoding_rs::Encoding::for_label(l.as_bytes())
        };
        let guess = || std::str::from_utf8(b).is_err().then_some(encoding_rs::WINDOWS_1252);
        let html = self.kind().contains("html");
        let e = from_header.or_else(|| if html { from_page().or_else(guess) } else { None }).unwrap_or(encoding_rs::UTF_8);
        e.decode(b).0.into_owned()
    }
}

static POOL: Mutex<Vec<(String, Client, Instant)>> = Mutex::new(Vec::new());
/// Where sites live: name, port, addresses, since when.
static PLACES: Mutex<Vec<(String, u16, Vec<std::net::SocketAddr>, Instant)>> = Mutex::new(Vec::new());

/// Close connections nobody used for a while. True when some are still open.
pub fn sweep() -> bool {
    let mut p = POOL.lock().unwrap();
    p.retain(|c| c.2.elapsed() < Duration::from_secs(20));
    !p.is_empty()
}

fn once(a: &Ask, url: &Url, method: &str, body: &[u8], extra: &[(&str, String)]) -> Res<(Client, Head, String)> {
    let host = url.host_str().ok_or("This address has no site in it.")?;
    let host = url.port().map_or(host.to_string(), |p| format!("{host}:{p}"));
    let key = format!("{}://{host}", url.scheme());
    let mut path = url.path().to_string();
    if let Some(q) = url.query() {
        path = format!("{path}?{q}");
    }
    let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: {AGENT}\r\n");
    let accept = match a.kind {
        Kind::Page => "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8",
        Kind::Css => "text/css,*/*;q=0.1",
        Kind::Image => "image/webp,image/png,image/jpeg,image/svg+xml,image/gif,*/*;q=0.5",
        _ => "*/*",
    };
    let given = |k: &str| a.headers.iter().any(|h| h.0.eq_ignore_ascii_case(k));
    let lang = std::env::var("LANG").unwrap_or_default();
    let lang = lang.split('.').next().unwrap_or("").replace('_', "-");
    let lang = if lang.len() < 2 || lang == "C" || lang.starts_with("en") { "en-US,en;q=0.7".into() } else { format!("{lang},{};q=0.8,en;q=0.5", &lang[..2]) };
    for (k, v) in [("Accept", accept), ("Accept-Language", lang.as_str()), ("Accept-Encoding", "gzip, deflate")] {
        if !given(k) {
            req += &format!("{k}: {v}\r\n");
        }
    }
    let own = a.page.as_ref().is_none_or(|p| p.host_str().map(site) == url.host_str().map(site));
    if let Some(p) = &a.page {
        if !(p.scheme() == "https" && url.scheme() == "http") {
            let same = p.origin() == url.origin();
            let mut r = p.clone();
            r.set_fragment(None);
            req += &format!("Referer: {}\r\n", if same { r.to_string() } else { format!("{}/", p.origin().ascii_serialization()) });
        }
        if a.kind == Kind::Fetch && (p.origin() != url.origin() || method != "GET") || a.kind == Kind::Page && method != "GET" {
            req += &format!("Origin: {}\r\n", p.origin().ascii_serialization());
        }
    }
    if a.kind == Kind::Page {
        req += "Upgrade-Insecure-Requests: 1\r\n";
    }
    let bare = a.headers.iter().any(|h| h.0 == "x-meh-no-cookies");
    if !bare && (a.kind == Kind::Page || own) {
        let c = cookies(url, false);
        if !c.is_empty() {
            req += &format!("Cookie: {c}\r\n");
        }
    }
    for (k, v) in a.headers.iter().map(|(k, v)| (k.as_str(), v)).chain(extra.iter().map(|(k, v)| (*k, v))) {
        if k != "x-meh-no-cookies" && !v.contains(['\r', '\n']) && !k.contains(['\r', '\n', ':', ' ']) {
            req += &format!("{k}: {v}\r\n");
        }
    }
    if !body.is_empty() || !matches!(method, "GET" | "HEAD") {
        req += &format!("Content-Length: {}\r\n", body.len());
    }
    req += "\r\n";
    let mut req = req.into_bytes();
    req.extend_from_slice(body);
    let old = {
        let mut p = POOL.lock().unwrap();
        p.iter().rposition(|c| c.0 == key).map(|i| p.remove(i).1)
    };
    if let Some(mut c) = old {
        if let Ok(h) = c.exchange(&req, method == "HEAD") {
            return Ok((c, h, key));
        }
    }
    let mut c = Client::connect(url)?;
    let h = c.exchange(&req, method == "HEAD").map_err(|e| format!("{host} hung up without an answer. ({e})"))?;
    Ok((c, h, key))
}

fn body(c: &mut Client, h: &Head, a: &Ask) -> Res<Vec<u8>> {
    struct Watch<'a>(&'a mut Client, &'a AtomicBool);
    impl Read for Watch<'_> {
        fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
            if self.1.load(Relaxed) {
                return Err(std::io::ErrorKind::ConnectionAborted.into());
            }
            self.0.read(b)
        }
    }
    let max = if a.kind == Kind::Image { 12 << 20 } else { 24 << 20 };
    let mut out = Vec::new();
    let coded = header(&h.headers, "content-encoding").unwrap_or("").to_ascii_lowercase();
    let mut w = Watch(c, &a.cancel);
    let r = match coded.as_str() {
        "gzip" | "x-gzip" => flate2::read::MultiGzDecoder::new(&mut w).take(max).read_to_end(&mut out),
        "deflate" => {
            let mut raw = Vec::new();
            w.take(max).read_to_end(&mut raw).and_then(|_| {
                if flate2::read::ZlibDecoder::new(&raw[..]).take(max).read_to_end(&mut out).is_ok() {
                    return Ok(0);
                }
                out.clear();
                flate2::read::DeflateDecoder::new(&raw[..]).take(max).read_to_end(&mut out)
            })
        }
        "br" | "zstd" => return Err("The site packed its answer in a way MehBrowse can't unpack.".into()),
        _ => w.take(max).read_to_end(&mut out),
    };
    let done = c.left == Body::Done || { let mut b = [0u8; 64]; c.read(&mut b).unwrap_or(1) == 0 && c.left == Body::Done };
    c.close |= !done;
    match r {
        Err(e) if out.is_empty() || a.kind == Kind::Script => Err(format!("The connection broke off. ({e})")),
        _ if !done && a.kind == Kind::Script => Err("The connection broke off.".into()),
        _ => Ok(out),
    }
}

pub fn fetch(a: &Ask) -> Res<Reply> {
    if a.url.scheme() == "data" {
        return data_url(&a.url);
    }
    if a.url.scheme() == "file" && a.page.as_ref().is_none_or(|p| p.scheme() == "file") {
        let p = a.url.to_file_path().map_err(|_| "Bad file name")?;
        let b = std::fs::read(&p).map_err(|e| format!("Can't open {}. ({e})", p.display()))?;
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
        let t = match ext.as_str() { "html" | "htm" | "xhtml" => "text/html", "css" => "text/css", "js" | "mjs" => "text/javascript",
            "png" => "image/png", "jpg" | "jpeg" => "image/jpeg", "gif" => "image/gif", "webp" => "image/webp", "svg" => "image/svg+xml", _ => "text/plain" };
        return Ok(Reply { status: 200, url: a.url.clone(), headers: vec![("content-type".into(), t.into())], body: b });
    }
    let mut url = a.url.clone();
    let (mut method, mut data) = (a.method.clone(), a.body.clone());
    for _ in 0..12 {
        if !matches!(url.scheme(), "http" | "https") {
            return Err(format!("MehBrowse can't open \"{}\" addresses.", url.scheme()));
        }
        if a.kind != Kind::Page && blocked(&url, a.page.as_ref()) {
            BLOCKED.fetch_add(1, Relaxed);
            return Err("blocked".into());
        }
        if a.cancel.load(Relaxed) {
            return Err("stopped".into());
        }
        let keep = method == "GET" && matches!(a.kind, Kind::Css | Kind::Script | Kind::Image | Kind::Font);
        let old = if keep { cache_get(&url) } else { None };
        let mut extra = vec![];
        if let Some(o) = &old {
            if o.fresh {
                return Ok(Reply { status: 200, url, headers: vec![("content-type".into(), o.kind.clone())], body: o.body()? });
            }
            if let Some(d) = o.etag.strip_prefix("since ") {
                extra.push(("If-Modified-Since", d.to_string()));
            } else if !o.etag.is_empty() {
                extra.push(("If-None-Match", o.etag.clone()));
            }
        }
        let (mut c, h, key) = once(a, &url, &method, &data, &extra)?;
        if a.kind == Kind::Page || a.page.as_ref().is_none_or(|p| p.host_str().map(site) == url.host_str().map(site)) {
            for (k, v) in &h.headers {
                if k == "set-cookie" {
                    set_cookie(&url, v, false);
                }
            }
        }
        let b = body(&mut c, &h, a);
        if !c.close && c.left == Body::Done && b.is_ok() {
            c.buf = Vec::new();
            c.pos = 0;
            let mut p = POOL.lock().unwrap();
            if p.len() >= 16 {
                p.remove(0);
            }
            p.push((key, c, Instant::now()));
        }
        let b = b?;
        if let (301 | 302 | 303 | 307 | 308, Some(to)) = (h.status, header(&h.headers, "location")) {
            let frag = url.fragment().map(String::from);
            let mut to = url.join(to).map_err(|_| "The site sent MehBrowse to a broken address.")?;
            if to.fragment().is_none() {
                to.set_fragment(frag.as_deref());
            }
            if h.status == 303 || method == "POST" && h.status < 303 {
                method = "GET".into();
                data.clear();
            }
            url = to;
            continue;
        }
        if h.status == 304 {
            if let Some(o) = old {
                let (kind, body) = (o.kind.clone(), o.body()?);
                cache_put(&url, &h.headers, &kind, &body, &o.etag);
                return Ok(Reply { status: 200, url, headers: vec![("content-type".into(), kind)], body });
            }
        }
        if keep && h.status == 200 {
            let kind = header(&h.headers, "content-type").unwrap_or("").to_string();
            cache_put(&url, &h.headers, &kind, &b, "");
        }
        return Ok(Reply { status: h.status, url, headers: h.headers, body: b });
    }
    Err("The site keeps sending MehBrowse in circles.".into())
}

fn data_url(url: &Url) -> Res<Reply> {
    let s = &url.as_str()[5..];
    let (meta, data) = s.split_once(',').ok_or("Broken data address")?;
    let raw: Vec<u8> = percent(data.as_bytes());
    let body = if meta.trim_end().ends_with(";base64") { base64(&raw) } else { raw };
    let kind = meta.trim_end().trim_end_matches(";base64");
    let kind = if kind.is_empty() { "text/plain;charset=US-ASCII" } else { kind };
    Ok(Reply { status: 200, url: url.clone(), headers: vec![("content-type".into(), kind.into())], body })
}

pub fn percent(s: &[u8]) -> Vec<u8> {
    let hex = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = Vec::with_capacity(s.len());
    let mut i = 0;
    while i < s.len() {
        if let (b'%', Some(a), Some(b)) = (s[i], s.get(i + 1).and_then(|&c| hex(c)), s.get(i + 2).and_then(|&c| hex(c))) {
            out.push(a << 4 | b);
            i += 3;
        } else {
            out.push(s[i]);
            i += 1;
        }
    }
    out
}

pub fn base64(s: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut v, mut n) = (0u32, 0);
    for &c in s {
        let d = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => continue,
        };
        v = v << 6 | d as u32;
        n += 6;
        if n >= 8 {
            n -= 8;
            out.push((v >> n) as u8);
        }
    }
    out
}

// ------------------------------------------------------------------ disk cache

const CACHE_MAX: u64 = 48 << 20;

struct Old {
    path: PathBuf,
    kind: String,
    etag: String,
    fresh: bool,
    skip: usize,
}

impl Old {
    fn body(&self) -> Res<Vec<u8>> {
        let mut b = std::fs::read(&self.path).map_err(|e| e.to_string())?;
        b.drain(..self.skip);
        Ok(b)
    }
}

fn cache_path(url: &Url) -> PathBuf {
    let (mut a, mut b) = (0xcbf2_9ce4_8422_2325u64, 0x8422_2325_cbf2_9ce4u64);
    for c in url.as_str().bytes() {
        a = (a ^ c as u64).wrapping_mul(0x100_0000_01b3);
        b = (b.rotate_left(5) ^ c as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
    cache_dir().join("web").join(format!("{a:016x}{b:016x}"))
}

/// Files start with one line: until when it's good, the kind, the etag, the address.
fn cache_get(url: &Url) -> Option<Old> {
    let path = cache_path(url);
    let mut f = std::fs::File::open(&path).ok()?;
    let mut b = [0u8; 4096];
    let n = f.read(&mut b).ok()?;
    let i = b[..n].iter().position(|&c| c == b'\n')?;
    let l = std::str::from_utf8(&b[..i]).ok()?;
    let p: Vec<&str> = l.splitn(4, '\t').collect();
    if p.len() != 4 || p[3] != url.as_str() {
        return None;
    }
    Some(Old { fresh: p[0].parse::<u64>().ok()? > now(), kind: p[1].into(), etag: p[2].into(), skip: i + 1, path })
}

fn cache_put(url: &Url, h: &[(String, String)], kind: &str, body: &[u8], etag: &str) {
    let cc = header(h, "cache-control").unwrap_or("").to_ascii_lowercase();
    let age = if cc.contains("no-cache") { 0 } else {
        cc.split(',').find_map(|p| p.trim().strip_prefix("max-age=").and_then(|v| v.parse::<u64>().ok()))
            .or_else(|| http_date(header(h, "expires")?).map(|t| t.saturating_sub(now())))
            // nothing said: what hasn't changed for long probably won't change today
            .or_else(|| http_date(header(h, "last-modified")?).map(|t| (now().saturating_sub(t) / 10).clamp(300, 86400))).unwrap_or(0)
    };
    let since = header(h, "last-modified").map(|d| format!("since {d}"));
    let etag = header(h, "etag").or(since.as_deref()).unwrap_or(etag);
    if cc.contains("no-store") || age == 0 && etag.is_empty() || body.len() > 3 << 20 || url.as_str().len() > 2500 || kind.contains('\t') {
        return;
    }
    let mut out = format!("{}\t{kind}\t{etag}\t{url}\n", now() + age).into_bytes();
    out.extend_from_slice(body);
    save(cache_path(url), &out);
}

/// Throw out the oldest files when the cache is too big.
pub fn trim_cache(max: Option<u64>) {
    trim_dir("web", max.unwrap_or(CACHE_MAX));
}

pub fn trim_dir(name: &str, max: u64) {
    let Ok(d) = std::fs::read_dir(cache_dir().join(name)) else { return };
    let mut l: Vec<_> = d.flatten().filter_map(|e| {
        let m = e.metadata().ok()?;
        Some((m.modified().ok()?, m.len(), e.path()))
    }).collect();
    let mut total: u64 = l.iter().map(|x| x.1).sum();
    l.sort();
    for (_, len, p) in l {
        if total <= max {
            break;
        }
        if std::fs::remove_file(p).is_ok() {
            total -= len;
        }
    }
}

// ------------------------------------------------------------------ workers

pub type Done = Box<dyn FnOnce(Res<Reply>) + Send>;
type Job = Box<dyn FnOnce() + Send>;

#[derive(Default)]
struct Queue {
    jobs: Mutex<Jobs>,
    bell: Condvar,
}

fn queue() -> &'static Queue {
    static Q: OnceLock<Queue> = OnceLock::new();
    Q.get_or_init(Default::default)
}

pub static BUSY: AtomicUsize = AtomicUsize::new(0);

#[derive(Default)]
struct Jobs {
    list: Vec<(Kind, u64, String, Job)>, // what for, number, site, the work
    count: u64,
    at_work: HashMap<String, usize>, // requests per site
}

impl Jobs {
    fn next(&mut self) -> Option<(String, Job)> {
        let free = |s: &String| s.is_empty() || self.at_work.get(s).is_none_or(|&n| n < 6);
        let i = (0..self.list.len()).filter(|&i| free(&self.list[i].2)).min_by_key(|&i| (self.list[i].0, self.list[i].1))?;
        let (_, _, site, job) = self.list.swap_remove(i);
        *self.at_work.entry(site.clone()).or_default() += 1;
        Some((site, job))
    }
    fn done(&mut self, site: &str) {
        if let Some(n) = self.at_work.get_mut(site) {
            *n -= 1;
            if *n == 0 {
                self.at_work.remove(site);
            }
        }
    }
}

pub fn start() {
    for i in 0..12 {
        let _ = std::thread::Builder::new().name(format!("net{i}")).stack_size(4 << 20).spawn(|| {
            unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 2) }; // the window goes first
            loop {
                let (site, job) = {
                    let q = queue();
                    let mut j = q.jobs.lock().unwrap();
                    loop {
                        if let Some(x) = j.next() {
                            break x;
                        }
                        j = q.bell.wait(j).unwrap();
                    }
                };
                job();
                BUSY.fetch_sub(1, Relaxed);
                let q = queue();
                q.jobs.lock().unwrap().done(&site);
                q.bell.notify_one();
            }
        });
    }
}

/// Do something on a background thread. Pages go first, pictures last.
pub fn later(kind: Kind, site: String, job: Job) {
    BUSY.fetch_add(1, Relaxed);
    let q = queue();
    let mut j = q.jobs.lock().unwrap();
    j.count += 1;
    let n = j.count;
    j.list.push((kind, n, site, job));
    q.bell.notify_one();
}

pub fn send(ask: Ask, done: Done) {
    let site = ask.url.host_str().unwrap_or("").to_string();
    later(ask.kind, site, Box::new(move || {
        let r = if ask.cancel.load(Relaxed) { Err("stopped".into()) } else { fetch(&ask) };
        if let (Err(e), true) = (&r, std::env::var_os("MEHBROWSE_LOG").is_some()) {
            eprintln!("net: {} {e}", &ask.url.as_str()[..ask.url.as_str().len().min(150)]);
        }
        done(r)
    }));
}

/// Name to value pairs, for whoever needs a small map of headers.
#[cfg(test)]
pub fn as_map(h: &[(String, String)]) -> HashMap<&str, &str> {
    h.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dates() {
        assert_eq!(http_date("Wed, 21 Oct 2015 07:28:00 GMT"), Some(1445412480));
        assert_eq!(http_date("Thu, 01-Jan-1970 00:00:10 GMT"), Some(10));
    }
    #[test]
    fn sites() {
        assert_eq!(site("news.bbc.co.uk"), "bbc.co.uk");
        assert_eq!(site("a.b.example.com"), "example.com");
        assert_eq!(site("me.github.io"), "me.github.io");
        assert_eq!(site("localhost"), "localhost");
        assert_eq!(site("www.repubblica.it"), "repubblica.it");
    }
}

/// Prints when the certificates (DER files) in a folder run out.
#[cfg(feature = "check")]
pub fn cert_dates(dir: &str) {
    for f in std::fs::read_dir(dir).unwrap().flatten() {
        println!("{} {:?}", f.path().display(), cert_end(&std::fs::read(f.path()).unwrap()));
    }
}
