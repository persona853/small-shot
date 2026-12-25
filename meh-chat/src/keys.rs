//! What a key means: goes through the keyboard map of the X server (so the Italian one works too).

use x11rb::connection::Connection;
use x11rb::protocol::xproto::*;
use x11rb::rust_connection::RustConnection;

#[derive(PartialEq, Clone, Copy, Debug)]
pub enum Key {
    Char(char),
    Enter,
    Back,
    Delete,
    Left,
    Right,
    Up,
    Down,
    Home,
    End,
    PageUp,
    PageDown,
    Esc,
    Tab,
    Nothing,
}

pub struct Keys {
    first: u8,
    per: usize,
    all: Vec<u32>,
    accent: Option<usize>,
}

const ACCENTS: [&str; 5] = ["aàeèiìoòuùAÀEÈIÌOÒUÙ", "aáeéiíoóuúAÁEÉIÍOÓUÚyýcć", "aâeêiîoôuûAÂEÊIÎOÔUÛ", "aãnñoõAÃNÑOÕ", "aäeëiïoöuüAÄEËIÏOÖUÜ"];
const ALONE: [char; 5] = ['`', '\'', '^', '~', '"'];

impl Keys {
    pub fn new() -> Keys {
        Keys { first: 8, per: 1, all: vec![], accent: None }
    }

    pub fn load(&mut self, c: &RustConnection) {
        let s = c.setup();
        if let Some(m) = c.get_keyboard_mapping(s.min_keycode, s.max_keycode - s.min_keycode + 1).ok().and_then(|r| r.reply().ok()) {
            (self.first, self.per, self.all) = (s.min_keycode, m.keysyms_per_keycode as usize, m.keysyms);
        }
    }

    pub fn key(&mut self, code: u8, state: u16) -> Key {
        let at = (code.saturating_sub(self.first)) as usize * self.per;
        let sym = |i: usize| if i < self.per { self.all.get(at + i).copied().unwrap_or(0) } else { 0 };
        let shift = state & 1 != 0;
        let (caps, num, altgr) = (state & 2 != 0, state & 16 != 0, state & 128 != 0);
        let group = if state >> 13 & 3 == 1 && sym(2) != 0 { 2 } else { 0 };
        let pad = (0xff80..=0xffbd).contains(&sym(group + 1));
        let mut k = if pad { sym(group + (num != shift) as usize) } else if altgr && sym(4) != 0 { sym(4 + (shift && sym(5) != 0) as usize) } else { sym(group + shift as usize) };
        if k == 0 {
            k = sym(group);
        }
        let ch = match k {
            0xfe50..=0xfe53 | 0xfe57 => {
                let a = if k == 0xfe57 { 4 } else { (k - 0xfe50) as usize };
                if self.accent.take() == Some(a) {
                    return Key::Char(ALONE[a]);
                }
                self.accent = Some(a);
                return Key::Nothing;
            }
            0xff0d | 0xff8d => return Key::Enter,
            0xff08 => return Key::Back,
            0xffff | 0xff9f => return Key::Delete,
            0xff51 | 0xff96 => return Key::Left,
            0xff52 | 0xff97 => return Key::Up,
            0xff53 | 0xff98 => return Key::Right,
            0xff54 | 0xff99 => return Key::Down,
            0xff50 | 0xff95 => return Key::Home,
            0xff57 | 0xff9c => return Key::End,
            0xff55 | 0xff9a => return Key::PageUp,
            0xff56 | 0xff9b => return Key::PageDown,
            0xff1b => return Key::Esc,
            0xff09 | 0xfe20 => return Key::Tab,
            0xffaa..=0xffb9 => char::from_u32(k - 0xff80),
            0x20..=0x7e | 0xa0..=0xff => char::from_u32(k),
            0x20ac => Some('€'),
            0x0100_0000..=0x0110_ffff => char::from_u32(k - 0x0100_0000),
            _ => None,
        };
        let Some(mut ch) = ch else { return Key::Nothing };
        if caps && ch.is_alphabetic() {
            ch = if shift { ch.to_lowercase().next() } else { ch.to_uppercase().next() }.unwrap_or(ch);
        }
        if let Some(a) = self.accent.take() {
            let list: Vec<char> = ACCENTS[a].chars().collect();
            ch = list.chunks(2).find(|p| p[0] == ch).map_or(if ch == ' ' { ALONE[a] } else { ch }, |p| p[1]);
        }
        Key::Char(ch)
    }
}
