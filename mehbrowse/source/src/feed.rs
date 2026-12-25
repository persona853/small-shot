//! Reads the text of a page in pieces, so that the top of a long page is on the screen before the
//! rest of it has been read.
use blitz_dom::{BaseDocument, DocumentMutator};
use blitz_html::DocumentHtmlParser;
use html5ever::tendril::{StrTendril, TendrilSink};
use html5ever::tree_builder::{QuirksMode, TreeBuilderOpts};
use html5ever::{ParseOpts, Parser};
use std::mem::MaybeUninit;
use std::time::{Duration, Instant};

pub struct Feeder {
    // The parser keeps a pointer to 'mutr'. That place stays the same, and holds something only
    // while a piece is being read.
    parser: Option<Parser<DocumentHtmlParser<'static, 'static>>>,
    mutr: Box<MaybeUninit<DocumentMutator<'static>>>,
    html: String,
    at: usize,
    /// Up to here in the first go.
    pub first: usize,
}

const FIRST: usize = 64 << 10;

impl Feeder {
    pub fn new(doc: &mut BaseDocument, html: String) -> Feeder {
        let mut mutr: Box<MaybeUninit<DocumentMutator<'static>>> = Box::new(MaybeUninit::uninit());
        // the size of the page's visible part is what counts, not of what's in its head
        let body = html.as_bytes().windows(5).position(|w| w.eq_ignore_ascii_case(b"<body")).unwrap_or(FIRST / 2);
        let in_one_go = std::env::var_os("MEHBROWSE_WHOLE").is_some(); // for measuring
        let first = if html.len() > body + FIRST * 7 / 4 && !in_one_go { body + FIRST } else { html.len() };
        let opts = ParseOpts {
            tree_builder: TreeBuilderOpts { scripting_enabled: false, drop_doctype: true, quirks_mode: QuirksMode::NoQuirks, ..Default::default() },
            ..Default::default()
        };
        let parser = unsafe {
            mutr.write(std::mem::transmute::<DocumentMutator<'_>, DocumentMutator<'static>>(doc.mutate()));
            let m: &'static mut DocumentMutator<'static> = &mut *mutr.as_mut_ptr();
            let p = html5ever::parse_document(DocumentHtmlParser::new(m), opts);
            mutr.assume_init_drop();
            p
        };
        Feeder { parser: Some(parser), mutr, html, at: 0, first }
    }

    pub fn done(&self) -> bool {
        self.parser.is_none()
    }

    pub fn at_first(&self) -> bool {
        self.at >= self.first
    }

    /// Read on, at most up to 'to' and for about as long as 'time'.
    pub fn feed(&mut self, doc: &mut BaseDocument, to: usize, time: Duration) {
        let Some(p) = &mut self.parser else { return };
        let (t, len) = (Instant::now(), self.html.len());
        unsafe {
            self.mutr.write(std::mem::transmute::<DocumentMutator<'_>, DocumentMutator<'static>>(doc.mutate()));
            while self.at < to.min(len) && t.elapsed() < time {
                let mut e = (self.at + (16 << 10)).min(len);
                // a style sheet is taken in as a whole
                let open = |e: usize| {
                    let b = &self.html.as_bytes()[self.at..e];
                    let last = |w: &[u8]| memchr::memmem::rfind(b, w);
                    last(b"<style").is_some_and(|s| last(b"</style").is_none_or(|c| c < s))
                };
                if e < len && open(e) {
                    e = memchr::memmem::find(&self.html.as_bytes()[e..], b"</style>").map_or(len, |k| e + k + 8);
                }
                while !self.html.is_char_boundary(e) {
                    e += 1;
                }
                p.process(StrTendril::from_slice(&self.html[self.at..e]));
                self.at = e;
            }
            if self.at >= len {
                self.parser.take().unwrap().finish();
                self.html = String::new();
            }
            self.mutr.assume_init_drop();
        }
    }

    /// The addresses of scripts further down, which can already be fetched: address, is it a module.
    pub fn scripts(&self) -> Vec<(String, bool)> {
        let mut out = vec![];
        let mut rest = &self.html[self.at.min(self.html.len())..];
        while let Some(i) = rest.find("<script") {
            rest = &rest[i + 7..];
            let Some(e) = rest.find('>') else { break };
            let tag = &rest[..e];
            let attr = |k: &str| {
                let i = tag.find(k).filter(|&i| i > 0 && tag.as_bytes()[i - 1].is_ascii_whitespace())?;
                let v = &tag[i + k.len()..];
                match v.as_bytes().first() {
                    Some(&q @ (b'"' | b'\'')) => v[1..].split(q as char).next(),
                    _ => v.split_ascii_whitespace().next(),
                }
            };
            if let (Some(src), false) = (attr("src="), tag.contains("nomodule")) {
                out.push((src.replace("&amp;", "&"), attr("type=") == Some("module")));
            }
            rest = &rest[e..];
            // what's inside a script isn't markup
            if let Some(c) = rest.find("</script") {
                rest = &rest[c..];
            }
            if out.len() >= 40 {
                break;
            }
        }
        out
    }
}
