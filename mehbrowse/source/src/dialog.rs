//! A small window for questions from scripts. It has its own connection, so it works while a script waits.
use crate::gfx::{rect, Face, Gfx};
use crate::shm::Shm;
use x11rb::connection::Connection;
use x11rb::protocol::shm::ConnectionExt as _;
use x11rb::protocol::xproto::*;
use x11rb::protocol::Event;
use x11rb::wrapper::ConnectionExt as _;

/// The main window.
pub static OWNER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

/// kind: 0 a message, 1 yes or no, 2 a line of text. None when cancelled.
pub fn ask(text: &str, kind: i32, first: &str) -> Option<String> {
    window("The page asks", text, kind, first).unwrap_or(None)
}

/// The same, asked by the program itself.
pub fn own(text: &str, kind: i32, first: &str) -> Option<String> {
    window("MehLaunch", text, kind, first).unwrap_or(None)
}

fn window(title: &str, text: &str, kind: i32, first: &str) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let (c, n) = x11rb::connect(None)?;
    let s = &c.setup().roots[n];
    let mut g = Gfx::new();
    let f = Face(false, 14);
    let w = 460;
    let lines: Vec<String> = text.lines().flat_map(|l| if l.trim().is_empty() { vec![String::new()] } else { g.fit(f, l, w - 40, 8) }).take(14).collect();
    let mut y = 20 + lines.len() as i32 * 21 + 14;
    let field = y;
    if kind == 2 {
        y += 44;
    }
    let h = y + 48;
    let (win, gc) = (c.generate_id()?, c.generate_id()?);
    let (x0, y0) = ((s.width_in_pixels as i32 - w) / 2, (s.height_in_pixels as i32 - h) / 3);
    c.create_window(s.root_depth, win, s.root, x0 as i16, y0 as i16, w as u16, h as u16, 0, WindowClass::INPUT_OUTPUT, 0,
        &CreateWindowAux::new().event_mask(EventMask::EXPOSURE | EventMask::KEY_PRESS | EventMask::BUTTON_PRESS))?;
    c.create_gc(gc, win, &CreateGCAux::new().graphics_exposures(0))?;
    c.change_property8(PropMode::REPLACE, win, AtomEnum::WM_NAME, AtomEnum::STRING, title.as_bytes())?;
    c.change_property8(PropMode::REPLACE, win, AtomEnum::WM_CLASS, AtomEnum::STRING, b"mehbrowse\0MehBrowse\0")?;
    // in the middle of the screen and above the window it belongs to
    let mut hints = x11rb::properties::WmSizeHints::new();
    hints.position = Some((x11rb::properties::WmSizeHintsSpecification::UserSpecified, x0, y0));
    hints.size = Some((x11rb::properties::WmSizeHintsSpecification::UserSpecified, w, h));
    hints.set_normal_hints(&c, win)?;
    let owner = OWNER.load(std::sync::atomic::Ordering::Relaxed);
    c.change_property32(PropMode::REPLACE, win, AtomEnum::WM_TRANSIENT_FOR, AtomEnum::WINDOW, &[owner])?;
    let (kind_of, dialog) = (c.intern_atom(false, b"_NET_WM_WINDOW_TYPE")?.reply()?.atom, c.intern_atom(false, b"_NET_WM_WINDOW_TYPE_DIALOG")?.reply()?.atom);
    c.change_property32(PropMode::REPLACE, win, kind_of, AtomEnum::ATOM, &[dialog])?;
    let (p, d) = (c.intern_atom(false, b"WM_PROTOCOLS")?.reply()?.atom, c.intern_atom(false, b"WM_DELETE_WINDOW")?.reply()?.atom);
    c.change_property32(PropMode::REPLACE, win, p, AtomEnum::ATOM, &[d])?;
    let shm = Shm::new(&c, (w * h * 4) as usize)?;
    (g.px, g.w, g.h) = (shm.ptr as *mut u32, w, h);
    g.clip = rect(0, 0, w, h);
    c.map_window(win)?;
    let min = c.setup().min_keycode;
    let keys = c.get_keyboard_mapping(min, c.setup().max_keycode - min + 1)?.reply()?;
    let mut value = first.to_string();
    let ok = rect(w - 110, y, 90, 32);
    let no = rect(w - 210, y, 90, 32);
    loop {
        g.fill(rect(0, 0, w, h), 0xff2c2538);
        for (i, l) in lines.iter().enumerate() {
            g.text(f, 20, 20 + i as i32 * 21, l, 0xfff1ecf6);
        }
        if kind == 2 {
            g.fill(rect(20, field, w - 40, 32), 0xff3a3149);
            let e = g.text(f, 28, field + 7, &value, 0xfff1ecf6);
            g.fill(rect(e + 1, field + 7, 1, 18), 0xfff2b632);
        }
        g.fill(ok, 0xfff2b632);
        let t = g.width(f, "OK");
        g.text(f, ok.x + (ok.w - t) / 2, ok.y + 7, "OK", 0xff201b29);
        if kind > 0 {
            g.fill(no, 0xff3a3149);
            let t = g.width(f, "Cancel");
            g.text(f, no.x + (no.w - t) / 2, no.y + 7, "Cancel", 0xfff1ecf6);
        }
        c.shm_put_image(win, gc, w as u16, h as u16, 0, 0, w as u16, h as u16, 0, 0, s.root_depth, ImageFormat::Z_PIXMAP.into(), false, shm.seg, 0)?;
        c.get_input_focus()?.reply()?;
        let done = match c.wait_for_event()? {
            Event::ButtonPress(e) if ok.has(e.event_x as i32, e.event_y as i32) => Some(Some(value.clone())),
            Event::ButtonPress(e) if kind > 0 && no.has(e.event_x as i32, e.event_y as i32) => Some(None),
            Event::ClientMessage(_) => Some(None),
            Event::KeyPress(e) => {
                let n = keys.keysyms_per_keycode as usize;
                let shift = (u16::from(e.state) & 1) as usize;
                let at = (e.detail - min) as usize * n;
                match keys.keysyms.get(at + shift).copied().filter(|&k| k != 0).or(keys.keysyms.get(at).copied()).unwrap_or(0) {
                    0xff0d | 0xff8d => Some(Some(value.clone())),
                    0xff1b => Some(None),
                    0xff08 => { value.pop(); None }
                    k @ (0x20..=0x7e | 0xa0..=0xff) if kind == 2 => { value.extend(char::from_u32(k)); None }
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(r) = done {
            shm.free(&c);
            c.destroy_window(win)?;
            c.flush()?;
            return Ok(r);
        }
    }
}
