//! A very small HTTPS client: one kept-open connection per host, nothing else.
use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

type Tls = StreamOwned<ClientConnection, TcpStream>;

enum Pipe {
    Plain(TcpStream),
    Tls(Box<Tls>),
}

impl Read for Pipe {
    fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Pipe::Plain(s) => s.read(b),
            Pipe::Tls(s) => s.read(b),
        }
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
        Arc::new(
            ClientConfig::builder_with_provider(Arc::new(p))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_root_certificates(roots)
                .with_no_client_auth(),
        )
    })
    .clone()
}

/// Development only: send everything to a fake local YouTube.
pub fn test_host() -> Option<String> {
    std::env::var("MEHTUBE_TEST_HOST").ok()
}

#[derive(Default)]
pub struct Client {
    pipe: Option<Pipe>,
    host: String,
    buf: Vec<u8>,
    pos: usize,
    left: Body,
}

#[derive(Default, Clone, Copy, PartialEq)]
enum Body {
    #[default]
    Done,
    Len(u64),
    Chunk(u64),
    UntilClose,
}

pub struct Head {
    pub status: u16,
    pub total: Option<u64>, // from Content-Range
    pub location: Option<String>,
    gzip: bool,
}

fn split(url: &str) -> Option<(bool, &str, &str)> {
    let (tls, rest) = match url.strip_prefix("https://") {
        Some(r) => (true, r),
        None => (false, url.strip_prefix("http://")?),
    };
    let i = rest.find('/').unwrap_or(rest.len());
    Some((tls, &rest[..i], if i == rest.len() { "/" } else { &rest[i..] }))
}

type Res<T> = Result<T, String>;

impl Client {
    pub fn close(&mut self) {
        self.pipe = None;
        self.buf = Vec::new();
        self.pos = 0;
        self.left = Body::Done;
    }

    fn connect(&mut self, tls: bool, host: &str) -> Res<()> {
        self.close();
        let fail = |e: String| format!("Can't reach YouTube. Check the wifi. ({e})");
        let test = test_host();
        let proxy = std::env::var("https_proxy").ok().filter(|p| !p.is_empty() && tls);
        let port = if tls { ":443" } else { ":80" };
        let full = if host.contains(':') { host.to_string() } else { format!("{host}{port}") };
        let target = match (&test, &proxy) {
            (Some(t), _) => t.clone(),
            (_, Some(p)) => p.trim_start_matches("http://").trim_end_matches('/').to_string(),
            _ => full.clone(),
        };
        let mut last = String::from("no address");
        let addrs = target.to_socket_addrs().map_err(|e| fail(e.to_string()))?;
        let mut sock = None;
        for a in addrs {
            match TcpStream::connect_timeout(&a, Duration::from_secs(8)) {
                Ok(s) => {
                    sock = Some(s);
                    break;
                }
                Err(e) => last = e.to_string(),
            }
        }
        let mut s = sock.ok_or_else(|| fail(last))?;
        let _ = s.set_read_timeout(Some(Duration::from_secs(20)));
        let _ = s.set_write_timeout(Some(Duration::from_secs(20)));
        let _ = s.set_nodelay(true);
        if tls && test.is_none() {
            if proxy.is_some() {
                write!(s, "CONNECT {full} HTTP/1.1\r\nHost: {full}\r\n\r\n")
                    .map_err(|e| fail(e.to_string()))?;
                let mut got = Vec::new();
                let mut b = [0u8; 1];
                while !got.ends_with(b"\r\n\r\n") {
                    if s.read(&mut b).unwrap_or(0) == 0 {
                        return Err(fail("proxy".into()));
                    }
                    got.push(b[0]);
                }
                if !got.starts_with(b"HTTP/1.1 200") && !got.starts_with(b"HTTP/1.0 200") {
                    return Err(fail("proxy refused".into()));
                }
            }
            let name = ServerName::try_from(host.to_string()).map_err(|e| fail(e.to_string()))?;
            let c = ClientConnection::new(config(), name).map_err(|e| fail(e.to_string()))?;
            self.pipe = Some(Pipe::Tls(Box::new(StreamOwned::new(c, s))));
        } else {
            self.pipe = Some(Pipe::Plain(s));
        }
        self.host = host.to_string();
        Ok(())
    }

    fn fill(&mut self) -> std::io::Result<usize> {
        if self.pos == self.buf.len() {
            self.buf.clear();
            self.pos = 0;
        }
        let old = self.buf.len();
        self.buf.resize(old + 8192, 0);
        let n = match self.pipe.as_mut() {
            Some(p) => p.read(&mut self.buf[old..]),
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
            if self.buf.len() - self.pos > 65536 || self.fill()? == 0 {
                return Err(std::io::ErrorKind::UnexpectedEof.into());
            }
        }
    }

    fn exchange(&mut self, req: &[u8]) -> std::io::Result<Head> {
        match self.pipe.as_mut() {
            Some(Pipe::Plain(s)) => s.write_all(req)?,
            Some(Pipe::Tls(s)) => {
                s.write_all(req)?;
                s.flush()?
            }
            None => return Err(std::io::ErrorKind::NotConnected.into()),
        }
        let first = self.line()?;
        let status = first.split(' ').nth(1).and_then(|s| s.parse().ok()).unwrap_or(0);
        let mut h = Head { status, total: None, location: None, gzip: false };
        self.left = Body::UntilClose;
        loop {
            let l = self.line()?;
            if l.is_empty() {
                break;
            }
            let Some((k, v)) = l.split_once(':') else { continue };
            let v = v.trim();
            match k.to_ascii_lowercase().as_str() {
                "content-length" if self.left == Body::UntilClose => {
                    self.left = Body::Len(v.parse().unwrap_or(0))
                }
                "transfer-encoding" if v.contains("chunked") => self.left = Body::Chunk(0),
                "content-range" => h.total = v.rsplit('/').next().and_then(|t| t.parse().ok()),
                "content-encoding" => h.gzip = v.contains("gzip"),
                "location" => h.location = Some(v.to_string()),
                _ => {}
            }
        }
        if status == 204 || status == 304 {
            self.left = Body::Done;
        }
        Ok(h)
    }

    /// Send a request and read the headers. The body is read with `read`.
    pub fn send(&mut self, method: &str, url: &str, headers: &[(&str, &str)], body: &[u8]) -> Res<Head> {
        let (tls, host, path) = split(url).ok_or("Bad address")?;
        if self.left != Body::Done || self.host != host {
            self.close();
        }
        let mut req = format!("{method} {path} HTTP/1.1\r\nHost: {host}\r\n");
        for (k, v) in headers {
            req += &format!("{k}: {v}\r\n");
        }
        if method == "POST" {
            req += &format!("Content-Length: {}\r\n", body.len());
        }
        req += "\r\n";
        let mut req = req.into_bytes();
        req.extend_from_slice(body);
        for _ in 0..2 {
            let fresh = self.pipe.is_none();
            if fresh {
                self.connect(tls, host)?;
            }
            match self.exchange(&req) {
                Ok(h) => return Ok(h),
                Err(e) => {
                    self.close();
                    if fresh {
                        return Err(format!("Can't reach YouTube. Check the wifi. ({e})"));
                    }
                }
            }
        }
        Err("Can't reach YouTube. Check the wifi.".into())
    }

    pub fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
        if let Body::Chunk(0) = self.left {
            let mut l = self.line()?;
            if l.is_empty() {
                l = self.line()?;
            }
            let n = u64::from_str_radix(l.split(';').next().unwrap_or("").trim(), 16)
                .map_err(|_| std::io::Error::from(std::io::ErrorKind::InvalidData))?;
            if n == 0 {
                self.line()?;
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
        if self.pos == self.buf.len() && self.fill()? == 0 {
            if self.left == Body::UntilClose {
                self.close();
                return Ok(0);
            }
            return Err(std::io::ErrorKind::UnexpectedEof.into());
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

    /// Whole answer in memory, unpacked.
    pub fn fetch(&mut self, method: &str, url: &str, headers: &[(&str, &str)], body: &[u8]) -> Res<(u16, Vec<u8>)> {
        let mut h: Vec<(&str, &str)> = headers.to_vec();
        h.push(("Accept-Encoding", "gzip"));
        let head = self.send(method, url, &h, body)?;
        if let (301..=308, Some(to)) = (head.status, &head.location) {
            self.close();
            return self.fetch("GET", &to.clone(), headers, b"");
        }
        struct R<'a>(&'a mut Client);
        impl Read for R<'_> {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                self.0.read(b)
            }
        }
        let mut out = Vec::new();
        let r = if head.gzip {
            flate2::read::GzDecoder::new(R(self)).read_to_end(&mut out)
        } else {
            R(self).read_to_end(&mut out)
        };
        if r.is_err() {
            self.close();
            return Err("The connection broke off. Try again.".into());
        }
        let mut rest = [0u8; 64]; // so the connection can be used again
        while self.left != Body::Done && self.read(&mut rest).unwrap_or(0) > 0 {}
        Ok((head.status, out))
    }
}
