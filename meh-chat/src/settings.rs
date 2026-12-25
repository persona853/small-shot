//! settings.txt, one "name = value" per line. What's missing there is taken from here.

use std::path::Path;

pub struct Settings {
    pub name: String,
    pub heat: f32,
    pub remember: bool,
    pub look_back: usize,
    pub quick: usize,
    pub big: usize,
    pub width: i32,
    pub height: i32,
    pub font_size: f32,
    pub back: u32,
    pub field: u32,
    pub mine: u32,
    pub his: u32,
    pub text: u32,
    pub quiet: u32,
    pub light: u32,
}

impl Settings {
    pub fn load(folder: &Path) -> Settings {
        let mut s = Settings { name: "meh".into(), heat: 0.7, remember: true, look_back: 2, quick: 384, big: 512, width: 440, height: 500, font_size: 13.5, back: 0x15171c, field: 0x1f232b, mine: 0x2b3a55, his: 0x262a33, text: 0xeceff4, quiet: 0x8a93a3, light: 0xff9f43 };
        for row in std::fs::read_to_string(folder.join("settings.txt")).unwrap_or_default().lines() {
            let Some((k, v)) = row.split_once('=') else { continue };
            let v = v.split("  ").next().unwrap_or("").trim();
            let color = |old: u32| u32::from_str_radix(v.trim_start_matches('#'), 16).unwrap_or(old);
            match k.trim() {
                "name" => s.name = v.to_string(),
                "heat" => s.heat = v.parse().unwrap_or(s.heat),
                "remember" => s.remember = v != "no",
                "look_back" => s.look_back = v.parse().unwrap_or(s.look_back),
                "quick_drawing" => s.quick = side(v.parse().unwrap_or(s.quick)),
                "big_drawing" => s.big = side(v.parse().unwrap_or(s.big)),
                "width" => s.width = v.parse().unwrap_or(s.width).clamp(300, 4000),
                "height" => s.height = v.parse().unwrap_or(s.height).clamp(260, 4000),
                "font_size" => s.font_size = v.parse::<f32>().unwrap_or(s.font_size).clamp(8.0, 48.0),
                "back" => s.back = color(s.back),
                "field" => s.field = color(s.field),
                "mine" => s.mine = color(s.mine),
                "his" => s.his = color(s.his),
                "text" => s.text = color(s.text),
                "quiet" => s.quiet = color(s.quiet),
                "light" => s.light = color(s.light),
                _ => {}
            }
        }
        s
    }
}

/// He can only draw in steps of 32 pixels
pub fn side(n: usize) -> usize {
    (n.clamp(128, 768) + 16) / 32 * 32
}
