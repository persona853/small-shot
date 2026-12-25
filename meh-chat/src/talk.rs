//! One question and its answer, and the chat that stays for next time.

use crate::facts::{is_in, Fact};
use std::path::Path;

pub struct Talk {
    pub you: String,
    pub fact: Fact,
    pub bytes: Vec<u8>,
    tries: u32,
    pub stopped: bool,
}

pub enum Next {
    Done(String),
    /// that number was wrong, ask him once more
    Again,
    /// wrong again, this is what he should have said
    Instead(String),
}

impl Talk {
    pub fn new(you: &str, fact: Fact) -> Talk {
        Talk { you: you.into(), fact, bytes: vec![], tries: 0, stopped: false }
    }

    /// What he said so far. An accented letter can come in two halves, a half one waits
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).trim_start().trim_end_matches('\u{fffd}').to_string()
    }

    /// Answers with a true number are shown when they are checked, all others word by word
    pub fn live(&self) -> bool {
        self.fact.must.is_none()
    }

    pub fn end(&mut self) -> Next {
        let t = self.text().trim_end().to_string();
        self.tries += 1;
        match &self.fact.must {
            Some(m) if !is_in(m, &t) => {
                if self.tries < 2 && !self.stopped {
                    self.bytes.clear();
                    return Next::Again;
                }
                Next::Instead(self.fact.sure.clone())
            }
            _ if t.is_empty() => Next::Done("...".into()),
            _ => Next::Done(t),
        }
    }
}

// ---------------------------------------------------------------- chat.json:  [["you", "him"], ...]

pub type Pairs = Vec<(String, String)>;

pub fn load(file: &Path) -> Pairs {
    let t = std::fs::read_to_string(file).unwrap_or_default();
    let (mut all, mut c) = (Vec::new(), t.chars());
    while let Some(ch) = c.next() {
        if ch != '"' {
            continue;
        }
        let mut s: Vec<u16> = Vec::new();
        loop {
            match c.next() {
                None => return pairs(all),
                Some('"') => break,
                Some('\\') => match c.next() {
                    Some('n') => s.push(10),
                    Some('t') => s.push(9),
                    Some('r') => s.push(13),
                    Some('u') => s.push(u16::from_str_radix(&c.by_ref().take(4).collect::<String>(), 16).unwrap_or(0xfffd)),
                    Some(o) => s.extend(o.encode_utf16(&mut [0; 2]).iter()),
                    None => return pairs(all),
                },
                Some(o) => s.extend(o.encode_utf16(&mut [0; 2]).iter()),
            }
        }
        all.push(String::from_utf16_lossy(&s));
    }
    pairs(all)
}

fn pairs(all: Vec<String>) -> Pairs {
    all.chunks_exact(2).map(|p| (p[0].clone(), p[1].clone())).collect()
}

pub fn save(file: &Path, chat: &[(String, String)]) {
    let q = |s: &str| {
        let mut o = String::from("\"");
        for c in s.chars() {
            match c {
                '"' | '\\' => o.extend(['\\', c]),
                '\n' => o.push_str("\\n"),
                c if (c as u32) < 32 => o.push_str(&format!("\\u{:04x}", c as u32)),
                c => o.push(c),
            }
        }
        o + "\""
    };
    let rows: Vec<String> = chat[chat.len().saturating_sub(300)..].iter().map(|(a, b)| format!("[{}, {}]", q(a), q(b))).collect();
    let new = file.with_extension("json.new");
    // first a new file, then swap, so a power cut can't break the old one
    if std::fs::write(&new, format!("[{}]\n", rows.join(",\n"))).is_ok() {
        let _ = std::fs::rename(new, file);
    }
}
