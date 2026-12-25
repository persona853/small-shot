//! The things that must be true. He is a very small brain, so he never has to KNOW his battery or
//! a sum: this looks it up and hands it to him in brackets:  how is your battery [battery 37% charging]
//! After he answered, the number in his answer is checked. Wrong twice? Then a sure line is used.

use crate::brain::Dice;
use regex_lite::Regex;
use std::fs::read_to_string;
use std::path::Path;
use std::process::{Command, Stdio};

pub struct Fact {
    /// what the brain gets to read. None = the answer is ready, no brain needed
    pub send: Option<String>,
    /// what has to be in his answer
    pub must: Option<String>,
    pub sure: String,
}

/// Somebody is not well
pub fn dark(t: &str) -> bool {
    yes(t, DARK)
}

pub struct Facts {
    lines: Vec<(String, Vec<String>)>,
    dice: Dice,
}

pub fn yes(t: &str, r: &str) -> bool {
    Regex::new(r).unwrap().is_match(t)
}
fn file(p: impl AsRef<Path>) -> String {
    read_to_string(p).map(|s| s.trim().to_string()).unwrap_or_default()
}
fn found<const N: usize>(tag: String, must: String, sure: String, _: [(); N]) -> Option<Fact> {
    Some(Fact { send: Some(tag), must: Some(must), sure })
}

// ---------------------------------------------------------------- his body

pub fn battery() -> Option<(u32, String)> {
    let mut all: Vec<_> = std::fs::read_dir("/sys/class/power_supply").ok()?.flatten().map(|e| e.path()).filter(|p| p.file_name().map_or(false, |n| n.to_string_lossy().starts_with("BAT"))).collect();
    all.sort();
    all.iter().find_map(|b| {
        let p = file(b.join("capacity")).parse::<u32>().ok().or_else(|| {
            ["charge", "energy"].iter().find_map(|k| {
                let n = |w: &str| file(b.join(format!("{k}_{w}"))).parse::<u64>().ok();
                Some((100 * n("now")? / n("full")?.max(1)) as u32)
            })
        })?;
        Some((p.min(100), file(b.join("status"))))
    })
}

/// (used, all) in MB
pub fn memory() -> (u64, u64) {
    let t = file("/proc/meminfo");
    let get = |k: &str| t.lines().find(|l| l.starts_with(k)).and_then(|l| l.split_whitespace().nth(1)).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) / 1024;
    let all = get("MemTotal:").max(1);
    let free = get("MemAvailable:").max(get("MemFree:"));
    (all.saturating_sub(free), all)
}

pub fn own_memory() -> u64 {
    file("/proc/self/statm").split_whitespace().nth(1).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) * 4096 / 1_000_000
}

fn heat() -> Option<u32> {
    let mut all = Vec::new();
    for (dir, name) in [("/sys/class/thermal", "temp"), ("/sys/class/hwmon", "temp1_input")] {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if let Ok(v) = file(e.path().join(name)).parse::<u32>() {
                if v > 5000 && v < 120_000 {
                    all.push(v / 1000);
                }
            }
        }
    }
    all.into_iter().max()
}

fn uptime() -> String {
    let m = file("/proc/uptime").split('.').next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0) / 60;
    let many = |n: u64, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    match (m / 60, m % 60) {
        (0, m) => many(m, "Minute"),
        (h, 0) => many(h, "Hour"),
        (h, m) => format!("{} And {}", many(h, "Hour"), many(m, "Minute")),
    }
}

fn clock() -> libc::tm {
    unsafe {
        let t = libc::time(std::ptr::null_mut());
        let mut out: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut out);
        out
    }
}

// ---------------------------------------------------------------- sums

struct Sum<'a> {
    s: &'a [u8],
    i: usize,
}
impl Sum<'_> {
    fn plus(&mut self) -> Option<f64> {
        let mut v = self.times()?;
        while let Some(c @ (b'+' | b'-')) = self.s.get(self.i).copied() {
            self.i += 1;
            let r = self.times()?;
            v = if c == b'+' { v + r } else { v - r };
        }
        Some(v)
    }
    fn times(&mut self) -> Option<f64> {
        let mut v = self.power()?;
        while let Some(c @ (b'*' | b'/' | b'%')) = self.s.get(self.i).copied() {
            self.i += 1;
            let r = self.power()?;
            v = match c { b'*' => v * r, b'/' => v / r, _ => v - r * (v / r).trunc() };
        }
        Some(v)
    }
    fn power(&mut self) -> Option<f64> {
        let v = self.one()?;
        if self.s.get(self.i) == Some(&b'^') {
            self.i += 1;
            return Some(v.powf(self.power()?));
        }
        Some(v)
    }
    fn one(&mut self) -> Option<f64> {
        match self.s.get(self.i)? {
            b'-' => { self.i += 1; Some(-self.one()?) }
            b'(' => {
                self.i += 1;
                let v = self.plus()?;
                if self.s.get(self.i) != Some(&b')') { return None }
                self.i += 1;
                Some(v)
            }
            _ => {
                let from = self.i;
                while self.s.get(self.i).map_or(false, |c| c.is_ascii_digit() || *c == b'.') { self.i += 1 }
                std::str::from_utf8(&self.s[from..self.i]).ok()?.parse().ok()
            }
        }
    }
}

pub fn work_out(q: &str) -> Option<f64> {
    let mut s = Sum { s: q.as_bytes(), i: 0 };
    let v = s.plus()?;
    (s.i == q.len()).then_some(v)
}

/// "2 plus 3", "6 per 7", "10 diviso 4", "15% of 80" and "3,5": the same with signs. Numbers are said
/// the same way in many languages, so he knows a few of them
fn with_signs(t: &str) -> String {
    let mut t = t.replace('×', "*").replace('÷', "/").replace('−', "-");
    let fix = |t: &mut String, r: &str, to: &str| {
        let r = Regex::new(r).unwrap();
        // twice, because in "2 plus 3 plus 4" the 3 belongs to both
        for _ in 0..2 {
            *t = r.replace_all(t, to).into_owned();
        }
    };
    fix(&mut t, r"(\d),(\d{3})\b", "${1}${2}");
    fix(&mut t, r"(\d),(\d)", "${1}.${2}");
    fix(&mut t, r"(\d+(?:\.\d+)?)\s*(?:%|percent|per cent)\s*(?:of|di|de|von)\s*(\d+(?:\.\d+)?)", "(${1}/100*${2})");
    for (sign, words) in [
        ("/", "divided by|over|diviso per|diviso|fratto|dividido por|dividido entre|divisé par|geteilt durch"),
        ("*", "times|multiplied by|per|por|fois|mal|vezes"),
        ("+", "plus|più|piu|más|mais"),
        ("-", "minus|meno|menos|moins"),
    ] {
        fix(&mut t, &format!(r"(\d\)?)\s*\b(?:{words})\b\s*(\(?\d)"), &format!("${{1}} {sign} ${{2}}"));
    }
    t
}

fn write_number(v: f64) -> String {
    let r = (v * 1000.0).round() / 1000.0;
    if r == r.trunc() { format!("{r:.0}") } else { format!("{r}") }
}

// ---------------------------------------------------------------- opening things

fn programs() -> Vec<(String, String, bool)> {
    let home = std::env::var("HOME").unwrap_or_default();
    let mut out = Vec::new();
    for d in ["/usr/share/applications".to_string(), format!("{home}/.local/share/applications"), format!("{home}/Desktop")] {
        for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
            let t = file(e.path());
            let get = |k: &str| t.lines().find_map(|l| l.strip_prefix(k)).map(|v| v.trim().to_string());
            if let (Some(n), Some(x)) = (get("Name="), get("Exec=")) {
                if !t.contains("NoDisplay=true") {
                    out.push((n, Regex::new(r"\s*%[a-zA-Z]").unwrap().replace_all(&x, "").trim().to_string(), t.contains("Terminal=true")));
                }
            }
        }
    }
    out
}

fn find_program(want: &str) -> Option<(String, String, bool)> {
    let want = want.trim_matches(|c: char| " .!?\"'".contains(c));
    let short = match want {
        "files" => "file manager", "browser" | "internet" => "firefox", "doom" => "chocolate", "youtube" => "meh tube",
        "ghost" => "small shot", "settings" => "control centre", "text editor" => "geany", _ => "",
    };
    let all = programs();
    for w in [want, short] {
        if w.is_empty() { continue }
        let name = |p: &(String, String, bool)| p.0.to_lowercase();
        if let Some(p) = all.iter().find(|p| name(p) == w).or_else(|| all.iter().find(|p| name(p).starts_with(w))).or_else(|| all.iter().find(|p| name(p).contains(w))) {
            return Some(p.clone());
        }
    }
    match want {
        "files" | "my files" | "folder" | "home" => Some(("Files".into(), "xdg-open \"$HOME\"".into(), false)),
        "terminal" => Some(("Terminal".into(), "x-terminal-emulator".into(), false)),
        _ => None,
    }
}

/// Opens a file with another program
pub fn start(cmd: &str, file: &Path) {
    let _ = Command::new("sh").arg("-c").arg("setsid \"$0\" \"$1\" &").arg(cmd).arg(file).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
}

fn launch(cmd: &str, in_terminal: bool) -> bool {
    let cmd = if in_terminal { format!("x-terminal-emulator -e {cmd}") } else { cmd.to_string() };
    Command::new("sh").arg("-c").arg(format!("cd; setsid {cmd} &")).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status().map_or(false, |s| s.success())
}

// ---------------------------------------------------------------- which question is it?

const DARK: &str = r"\b(kill myself|killing myself|suicid\w*|end my life|want to die|wanna die|hurt myself|harm myself|cut myself|no reason to live|(wanna|want to|gonna|going to|might) kms|better off dead|uccidermi|ammazzarmi|voglio morire|matarme|quiero morir|suizid|mich umbringen|me tuer|me suicider|me matar)\b";
pub const SERIOUS: &str = "I'm stopping the act for a moment, because this matters. I'm only a very small program and I can't help with this the way a person can. Please talk to someone you trust right now, or call a helpline or your local emergency number. If you're in danger, call them first. You don't have to have the right words.";

impl Facts {
    pub fn new(folder: &Path) -> Facts {
        let t = read_to_string(folder.join("lines/4-facts.txt")).unwrap_or_else(|_| include_str!("../lines/4-facts.txt").to_string());
        let mut lines: Vec<(String, Vec<String>)> = Vec::new();
        for row in t.lines() {
            if let Some(n) = row.strip_prefix("# ") {
                lines.push((n.split(" [").next().unwrap().to_string(), vec![]));
            } else if let (Some(s), Some(l)) = (row.strip_prefix("! "), lines.last_mut()) {
                l.1.push(s.to_string());
            }
        }
        Facts { lines, dice: Dice::new() }
    }

    fn sure(&mut self, name: &str, fill: &[(&str, &str)]) -> String {
        let mut s = match self.lines.iter().find(|l| l.0 == name) {
            Some(l) if !l.1.is_empty() => self.dice.pick(&l.1).clone(),
            _ => format!("{{{}}}", fill[0].0),
        };
        for (k, v) in fill {
            s = s.replace(&format!("{{{k}}}"), v);
        }
        s
    }

    pub fn look(&mut self, text: &str) -> Fact {
        let t = text.to_lowercase().replace('’', "'");
        if yes(&t, DARK) {
            return Fact { send: None, must: None, sure: SERIOUS.into() };
        }
        if crate::studio::asks(&t) {
            return Fact { send: None, must: None, sure: self.dice.pick(&["I Am An Artist. Say Draw A Cat And Step Back.", "Can I Draw. Say Draw And Then Anything. Bring A Frame.", "Of Course. Write Draw A Castle. Then Wait Like People In A Museum."]).to_string() };
        }
        let found = self.open(&t).or_else(|| self.sum(&t)).or_else(|| self.battery(&t)).or_else(|| self.time(&t)).or_else(|| self.date(&t)).or_else(|| self.heat(&t)).or_else(|| self.uptime(&t)).or_else(|| self.memory(&t)).or_else(|| self.disk(&t));
        match found {
            Some(mut f) => {
                f.send = f.send.map(|tag| format!("{text} {tag}"));
                f
            }
            None => Fact { send: Some(text.to_string()), must: None, sure: String::new() },
        }
    }

    fn battery(&mut self, t: &str) -> Option<Fact> {
        if !yes(t, r"\b(battery|charging|percentage)\b") || yes(t, r"\b(new|buy|dead|replace|good|sucks|why)\b") {
            return None;
        }
        let (p, state) = battery()?;
        let n = p.to_string();
        if state == "Full" || (p >= 100 && state != "Discharging") {
            return found("[battery 100% full]".into(), "100".into(), self.sure("battery full", &[("b", "100")]), []);
        }
        if state == "Charging" {
            return found(format!("[battery {n}% charging]"), n.clone(), self.sure("battery charging", &[("b", &n)]), []);
        }
        found(format!("[battery {n}% not charging]"), n.clone(), self.sure(if p < 20 { "battery low" } else { "battery fine" }, &[("b", &n), ("l", &n)]), [])
    }

    fn time(&mut self, t: &str) -> Option<Fact> {
        if !yes(t, r"\b(what'?s? (is )?the time|what time|time is it|is it late|should i (go to )?(sleep|bed))\b") && !["time", "the time"].contains(&t.trim_matches(|c| " ?!.".contains(c))) {
            return None;
        }
        let c = clock();
        let (now, night) = (format!("{:02}:{:02}", c.tm_hour, c.tm_min), c.tm_hour < 5 || c.tm_hour >= 23);
        found(format!("[time {now}{}]", if night { " night" } else { "" }), now.clone(), self.sure(if night { "time night" } else { "time" }, &[("n", &now), ("t", &now)]), [])
    }

    fn date(&mut self, t: &str) -> Option<Fact> {
        if !yes(t, r"\b(what day|what'?s? (is )?the date|which day|today'?s date)\b") && t.trim_matches(|c| " ?!.".contains(c)) != "date" {
            return None;
        }
        let c = clock();
        let d = format!("{} {} {} {}", ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"][c.tm_wday as usize % 7], c.tm_mday, ["January", "February", "March", "April", "May", "June", "July", "August", "September", "October", "November", "December"][c.tm_mon as usize % 12], c.tm_year + 1900);
        found(format!("[date {d}]"), d.clone(), self.sure("date", &[("d", &d)]), [])
    }

    fn memory(&mut self, t: &str) -> Option<Fact> {
        let (used, all) = memory();
        let full = used > all * 8 / 10;
        if !yes(t, r"\b(ram|memory)\b") || yes(t, r"\b(what is|what does|buy|more)\b") {
            if !(full && yes(t, r"\bwhy (are you|is everything|r u) so slow\b")) {
                return None;
            }
        }
        let n = used.to_string();
        let sure = self.sure(if full { "memory full" } else { "memory fine" }, &[("f", &n), ("m", &n)]).replace("989", &all.to_string());
        found(format!("[memory {used} of {all} MB used{}]", if full { ", almost full" } else { "" }), n, sure, [])
    }

    fn heat(&mut self, t: &str) -> Option<Fact> {
        if !yes(t, r"\b(temperature|overheating|how hot are (you|u)|are (you|u) (too )?hot|warm in there)\b") {
            return None;
        }
        let h = heat()?;
        let n = h.to_string();
        found(format!("[heat {h} C{}]", if h >= 75 { ", too hot" } else { "" }), n.clone(), self.sure(if h >= 75 { "heat hot" } else { "heat fine" }, &[("h", &n), ("c", &n)]), [])
    }

    fn uptime(&mut self, t: &str) -> Option<Fact> {
        if !yes(t, r"\b(uptime|how long have (you|u) been (on|awake|up)|how long are (you|u) (on|awake)|when did i turn (you|u) on)\b") {
            return None;
        }
        let u = uptime();
        found(format!("[on for {u}]"), u.split(' ').next().unwrap().into(), self.sure("uptime", &[("u", &u)]), [])
    }

    fn disk(&mut self, t: &str) -> Option<Fact> {
        if !yes(t, r"\b(space|storage|disk full)\b") || yes(t, r"\b(outer|space ship|about space|in space|planet|star)\b") {
            return None;
        }
        let home = std::ffi::CString::new(std::env::var("HOME").unwrap_or("/".into())).ok()?;
        let g = unsafe {
            let mut s: libc::statvfs64 = std::mem::zeroed();
            if libc::statvfs64(home.as_ptr(), &mut s) != 0 { return None }
            (s.f_bavail as u64 * s.f_frsize as u64 / 1_000_000_000).to_string()
        };
        found(format!("[disk {g} GB free]"), g.clone(), self.sure("disk", &[("g", &g)]), [])
    }

    fn sum(&mut self, t: &str) -> Option<Fact> {
        let t = &with_signs(t);
        let signs = Regex::new(r"[-(]*\d[\d\s.()+\-*/x%^]*[+\-*/x%^][\d\s.()+\-*/x%^]*\d\)*").unwrap();
        let m = signs.find(t)?;
        let before = t[..m.start()].chars().last();
        let after = t[m.end()..].chars().next();
        if before.map_or(false, |c| c.is_alphanumeric() || c == '.') || after.map_or(false, |c| c.is_alphanumeric()) {
            return None;
        }
        let q = m.as_str();
        if !yes(q, r"[+*/x%^]| - ") && !yes(t, r"\b(what|whats|how much|calculate|quanto|cuanto|combien|wieviel)\b") {
            return None; // "5-6 years" is not a sum
        }
        let q = q.chars().filter(|c| !c.is_whitespace()).collect::<String>();
        if yes(&q, r"^\d{1,4}/\d{1,2}/\d{1,4}$") {
            return None; // that was a date
        }
        if q == "24/7" && !yes(t, r"\b(what|whats|how much)\b") {
            return None; // always on, not a sum
        }
        let v = work_out(&q.replace("**", "^").replace('x', "*"))?;
        let ready = |s: &str| Some(Fact { send: None, must: None, sure: s.into() });
        if v.is_nan() || (v.is_infinite() && q.contains("/0")) {
            return ready("You Cannot Divide By Zero. Not Even Me. I Tried.");
        }
        if v.abs() >= 1e15 {
            return ready("That Number Is Bigger Than My Disk. Be Reasonable.");
        }
        let r = write_number(v);
        found(format!("[math {q} = {r}]"), r.clone(), self.sure("math", &[("r", &r), ("q", &q)]), [])
    }

    fn open(&mut self, t: &str) -> Option<Fact> {
        let m = Regex::new(r"^(?:hey |yo |ok )?(?:meh[, ]+)?(?:can you |could you |please |pls )?(?:open|start|launch|run)\s+(?:the |my |up )?(.{2,40}?)(?: please| pls| for me)?[ ?!.]*$").unwrap().captures(t)?;
        let want = m[1].to_string();
        if yes(&want, r"\b(another|30|tab)\b") {
            return None;
        }
        if let Some((name, cmd, term)) = find_program(&want) {
            if launch(&cmd, term) {
                return found(format!("[opened {name}]"), name.split(' ').next().unwrap().into(), self.sure("opened", &[("a", &name)]), []);
            }
        }
        let name = want.split(' ').map(|w| w.chars().take(1).flat_map(|c| c.to_uppercase()).chain(w.chars().skip(1)).collect::<String>()).collect::<Vec<_>>().join(" ");
        found(format!("[cannot find {name}]"), name.split(' ').next().unwrap().into(), self.sure("cannot open", &[("z", &name)]), [])
    }
}

/// Is the true thing really in there, and not as a part of another number?
pub fn is_in(must: &str, answer: &str) -> bool {
    let (m, a) = (must.to_lowercase(), answer.to_lowercase());
    a.match_indices(&m).any(|(i, _)| {
        let b = a[..i].chars().last();
        let mut e = a[i + m.len()..].chars();
        let e = (e.next(), e.next());
        !b.map_or(false, |c| c.is_ascii_digit() || c == '.' || c == '-') && !e.0.map_or(false, |c| c.is_ascii_digit()) && !(e.0 == Some('.') && e.1.map_or(false, |c| c.is_ascii_digit()))
    })
}
