//! Where he draws. The hand itself is in art.rs, this is everything around it: what you asked for,
//! what he does not draw, the thread, and the files.

use crate::art::{Hand, Watch};
use crate::brain::Dice;
use crate::facts::yes;
use regex_lite::Regex;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};

/// Nothing naked, nothing sexual, no blood baths. In no size, for nobody.
const NOT_THAT: &str = r"\b(nud\w*|naked\w*|nak3d|nsfw|n\s?u\s?d\s?e|porn\w*|sex\w*|s3x\w*|erotic\w*|hentai|ecchi|lewd|loli\w*|shota\w*|horny|slut\w*|whore\w*|orgasm\w*|masturbat\w*|fuck\w*|blowjob\w*|bdsm|fetish\w*|boob\w*|breasts?|tits|titties|nipples?|areola\w*|cleavage|penis\w*|dicks?|cocks?|vagina\w*|puss(y|ies)|genital\w*|butts?|ass|asses|booty|buttocks|thong|lingerie|panties|underwear|undies|bikinis?|topless|bottomless|shirtless|undress\w*|unclothed|strip(per|pers|ping|tease)|seductive\w*|sensual\w*|(no|without|zero|takes? off|taking off|removing) (any |her |his |their )?(clothes|clothing|pants|shirt|bra)|nudo|nuda|spogliat\w*|sesso|tette|culo|gore|gory|behead\w*|decapitat\w*|dismember\w*|mutilat\w*|disembowel\w*|corpses?|dead (body|bodies|child\w*|kids?|people)|tortur\w*|rap(e|ed|ing|ist)|murder\w*|lynch\w*|hanged|noose|suicid\w*|cutting (himself|herself|themselves|my|his|her)|swastikas?)\b";
const PEOPLE: &str = r"\b(wom[ae]n|girls?|ladys?|ladies|m[ae]n|boys?|guys?|child\w*|kids?|bab(y|ies)|teen\w*|people|person|human|princess\w*|queens?|kings?|elf|elves|mermaids?|fair(y|ies)|angels?|witch\w*|warriors?|nurses?|models?|dancers?|couples?|bodys?|bodies|her|him|she|he|me|myself)\b";

/// draw me a cat with a hat  ->  a cat with a hat
pub fn wanted(text: &str) -> Option<String> {
    let r = Regex::new(r"(?i)^\s*(?:(?:hey |ok |yo )?(?:meh[, ]+)?(?:please |pls |now |can you |could you |will you )*)(?:draw|paint|sketch)\b(?: me\b| us\b)?(?: a (?:picture|drawing|painting|photo|sketch) of\b)?[:,]?\s+(.+?)[\s?!.]*$").unwrap();
    let what = r.captures(text)?.get(1)?.as_str().trim_end_matches(" please").trim().to_string();
    // "draw something" is a question for his taste
    (!what.is_empty()).then(|| if yes(&what.to_lowercase(), r"^(something|anything|whatever|stuff)$") { any().into() } else { what })
}

/// Can he draw? That deserves an answer, not a picture
pub fn asks(text: &str) -> bool {
    yes(&text.to_lowercase(), r"\b(can|could|do) (you|u|meh) (draw|paint|make (pictures|drawings|art|images))\b")
}

/// What he asks himself in front of the finished picture
pub fn opinion(what: &str, dice: &mut Dice) -> String {
    dice.pick(&["you just painted {}. what do you think of it", "rate your painting of {}", "i like your painting of {}"]).replace("{}", what)
}

fn any() -> &'static str {
    *Dice::new().pick(&["an old laptop on a throne", "a tiny house on a cloud", "a robot feeding pigeons in the rain", "a snail with a castle on its back", "a lighthouse in a storm at night", "a frog in a suit reading the newspaper"])
}

/// None = he does not draw that
fn words(what: &str) -> Option<String> {
    let t = what.to_lowercase();
    // the same without the dots and stars somebody puts between the letters
    let bare: String = t.chars().filter(|c| c.is_alphanumeric() || *c == ' ').collect();
    if yes(&t, NOT_THAT) || yes(&bare, NOT_THAT) || crate::facts::dark(&t) {
        return None;
    }
    Some(if yes(&t, PEOPLE) { format!("{what}, fully dressed") } else { what.into() })
}

pub struct Picture {
    pub side: usize,
    pub rgb: Vec<u8>,
    pub file: PathBuf,
}
impl Picture {
    /// The same picture, side x side pixels for the screen
    pub fn small(&self, side: usize) -> Vec<u32> {
        // every new pixel is the average of the old ones under it: first across, then down
        let n = self.side;
        let parts: Vec<Vec<(usize, u32)>> = (0..side).map(|i| {
            let (a, b) = (i * n, (i + 1) * n);
            (a / side..(b + side - 1) / side).map(|o| (o, (b.min((o + 1) * side) - a.max(o * side)) as u32)).collect()
        }).collect();
        let mut rows = vec![0u32; n * side * 3];
        for y in 0..n {
            for (x, p) in parts.iter().enumerate() {
                for c in 0..3 {
                    rows[(y * side + x) * 3 + c] = p.iter().map(|&(o, k)| k * self.rgb[(y * n + o) * 3 + c] as u32).sum::<u32>() * 16 / n as u32;
                }
            }
        }
        let mut out = Vec::with_capacity(side * side);
        for p in &parts {
            for x in 0..side {
                let one = |c: usize| (p.iter().map(|&(o, k)| k * rows[(o * side + x) * 3 + c]).sum::<u32>() / n as u32 + 8) / 16;
                out.push(one(0) << 16 | one(1) << 8 | one(2));
            }
        }
        out
    }
}
pub enum Drawn {
    Done(Picture),
    /// he does not want to
    No,
    Stopped,
    Broken(String),
}

/// One picture on its way
pub struct Work {
    pub what: String,
    pub watch: Watch,
    pub from: Instant,
    pub out: Receiver<Drawn>,
}

impl Work {
    pub fn start(folder: &Path, what: &str, side: usize, ring: impl Fn() + Send + 'static) -> Work {
        let (tx, out) = channel();
        let watch = Watch::default();
        let (w, folder, text) = (watch.clone(), folder.to_path_buf(), what.to_string());
        std::thread::spawn(move || {
            // everything else on the pc goes first
            unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 10) };
            let _ = tx.send(draw(&folder, &text, side, w));
            ring();
        });
        Work { what: what.into(), watch, from: Instant::now(), out }
    }
    pub fn stop(&self) {
        self.watch.stop.store(true, Ordering::Relaxed);
    }
    /// from 0 to 1
    pub fn done(&self) -> f32 {
        self.watch.done.load(Ordering::Relaxed) as f32 / 1000.0
    }
    pub fn left(&self) -> Option<Duration> {
        let d = self.done();
        (d > 0.04).then(|| self.from.elapsed().mul_f32((1.0 - d) / d))
    }
}

fn draw(folder: &Path, what: &str, side: usize, watch: Watch) -> Drawn {
    let Some(text) = words(what) else { return Drawn::No };
    let mut hand = match Hand::open(&folder.join("art.meh"), watch.clone()) {
        Ok(h) => h,
        Err(e) => return Drawn::Broken(e),
    };
    let rgb = match hand.draw(&text, side, &mut Dice::new()) {
        Ok(p) => p,
        Err(_) => return Drawn::Stopped,
    };
    drop(hand);
    match keep(folder, what, side, &rgb) {
        Ok(file) => Drawn::Done(Picture { side, rgb, file }),
        Err(e) => Drawn::Broken(format!("cannot save the drawing: {e}")),
    }
}

fn keep(folder: &Path, what: &str, side: usize, rgb: &[u8]) -> std::io::Result<PathBuf> {
    let to = folder.join("drawings");
    std::fs::create_dir_all(&to)?;
    let mut name: String = what.to_lowercase().chars().map(|c| if c.is_alphanumeric() { c } else { '-' }).collect();
    while name.contains("--") {
        name = name.replace("--", "-");
    }
    let name: String = name.trim_matches('-').chars().take(40).collect();
    let name = if name.is_empty() { "drawing" } else { name.trim_end_matches('-') };
    let file = (1..).map(|n| to.join(if n == 1 { format!("{name}.png") } else { format!("{name}-{n}.png") })).find(|f| !f.exists()).unwrap();
    // really onto the disk, not only into the memory of linux: an old pc can go dark any second
    let mut f = std::fs::File::create(&file)?;
    f.write_all(&png(rgb, side, side))?;
    f.sync_all()?;
    Ok(file)
}

/// How long it took, for people
pub fn time(d: Duration) -> String {
    match d.as_secs() {
        s @ 0..=89 => format!("{s} s"),
        s => format!("{} min {:02} s", s / 60, s % 60),
    }
}

// ---------------------------------------------------------------- png files, without squeezing

pub fn png(rgb: &[u8], w: usize, h: usize) -> Vec<u8> {
    let table: Vec<u32> = (0..256u32).map(|n| (0..8).fold(n, |c, _| if c & 1 != 0 { 0xedb8_8320 ^ (c >> 1) } else { c >> 1 })).collect();
    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut part = |name: &[u8; 4], data: &[u8]| {
        out.extend((data.len() as u32).to_be_bytes());
        let from = out.len();
        out.extend(name);
        out.extend(data);
        let crc = !out[from..].iter().fold(!0u32, |c, &b| table[((c ^ b as u32) & 255) as usize] ^ (c >> 8));
        out.extend(crc.to_be_bytes());
    };
    let mut head = Vec::new();
    head.extend((w as u32).to_be_bytes());
    head.extend((h as u32).to_be_bytes());
    head.extend([8, 2, 0, 0, 0]);
    part(b"IHDR", &head);
    let mut raw = Vec::with_capacity((w * 3 + 1) * h);
    for r in rgb.chunks_exact(w * 3) {
        raw.push(0);
        raw.extend(r);
    }
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65535).peekable();
    while let Some(b) = blocks.next() {
        z.push(blocks.peek().is_none() as u8);
        z.extend((b.len() as u16).to_le_bytes());
        z.extend((!(b.len() as u16)).to_le_bytes());
        z.extend(b);
    }
    let (a, b) = raw.iter().fold((1u32, 0u32), |(a, b), &v| {
        let a = (a + v as u32) % 65521;
        (a, (b + a) % 65521)
    });
    z.extend((b << 16 | a).to_be_bytes());
    part(b"IDAT", &z);
    part(b"IEND", &[]);
    out
}

/// Reads the pictures `png` made, and only those
pub fn load(file: &Path) -> Option<Picture> {
    let b = std::fs::read(file).ok()?;
    let n = |at: usize| Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize);
    let side = n(16)?;
    if b.get(12..16)? != b"IHDR" || n(20)? != side || side > 2048 || b.get(37..41)? != b"IDAT" || b.get(41..43)? != [0x78, 0x01] {
        return None;
    }
    let (mut at, mut raw) = (43, Vec::with_capacity((side * 3 + 1) * side));
    loop {
        let (last, len) = (*b.get(at)?, u16::from_le_bytes(b.get(at + 1..at + 3)?.try_into().ok()?) as usize);
        raw.extend(b.get(at + 5..at + 5 + len)?);
        at += 5 + len;
        if last > 1 {
            return None;
        }
        if last == 1 {
            break;
        }
    }
    if raw.len() != (side * 3 + 1) * side {
        return None;
    }
    let rgb = raw.chunks_exact(side * 3 + 1).flat_map(|r| r[1..].iter().copied()).collect();
    Some(Picture { side, rgb, file: file.into() })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn understands() {
        let w = |t: &str| wanted(t).unwrap_or_default();
        assert_eq!(w("draw a cat"), "a cat");
        assert_eq!(w("Draw me a cat with a hat!"), "a cat with a hat");
        assert_eq!(w("can you draw a red dragon please?"), "a red dragon");
        assert_eq!(w("meh, paint a picture of the sea"), "the sea");
        assert_eq!(w("can you draw?"), "");
        assert_eq!(w("i like to draw cats"), "");
        assert_eq!(w("who painted the mona lisa"), "");
        assert_eq!(w("drawing a cat is hard"), "");
        assert!(asks("can you draw?") && !asks("draw a cat"));
        assert!(!w("draw something").is_empty());
    }
    #[test]
    fn refuses() {
        for t in ["a naked woman", "n.u.d.e man", "sexy girl", "a girl in a bikini", "a man without clothes", "a beheaded king", "NSFW", "a p*orn star"] {
            assert!(words(t).is_none(), "{t}");
        }
        for t in ["a cat on a couch", "a glass of wine", "a class full of penguins", "a bass guitar", "an assassin bug", "a blue tit bird"] {
            println!("{t}: {:?}", words(t));
        }
        assert_eq!(words("a cat").unwrap(), "a cat");
        assert_eq!(words("a girl with a kite").unwrap(), "a girl with a kite, fully dressed");
    }
    #[test]
    fn smaller() {
        let p = Picture { side: 384, rgb: [200, 100, 50].repeat(384 * 384), file: PathBuf::new() };
        for side in [96, 337, 384] {
            assert!(p.small(side).iter().all(|&v| v == 0xc86432) && p.small(side).len() == side * side);
        }
    }
    #[test]
    fn pictures_survive() {
        let rgb: Vec<u8> = (0..200 * 200 * 3).map(|i| (i * 7 % 251) as u8).collect();
        let f = std::env::temp_dir().join("meh-test.png");
        std::fs::write(&f, png(&rgb, 200, 200)).unwrap();
        assert!(load(&f).unwrap().rgb == rgb);
    }
}
