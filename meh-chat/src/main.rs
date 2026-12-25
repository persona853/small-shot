//! MEH CHAT. A very old laptop with a very small brain and a very big ego.
//!
//!     mehchat              the window
//!     mehchat --install    put it on the desktop and in the menu
//!     mehchat --remove     take it off the desktop and the menu again
//!     mehchat --terminal   talk to him without a window
//!     mehchat --draw "a cat with a crown" 512    a picture, the number is the size
//!     mehchat --speed      how fast is he on this pc
//!     mehchat --look "how is your battery"    what he really gets to read

mod art;
mod brain;
mod facts;
mod head;
mod keys;
mod math;
mod paint;
mod settings;
mod studio;
mod talk;
mod window;

use brain::Brain;
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::channel;
use talk::{Next, Talk};

const LINES: &str = concat!(include_str!("../lines/1-himself.txt"), include_str!("../lines/2-life.txt"), include_str!("../lines/3-knows.txt"), include_str!("../lines/4-facts.txt"), include_str!("../lines/5-chats.txt"), include_str!("../lines/6-anything.txt"));

fn main() {
    let mut a: Vec<String> = std::env::args().collect();
    let exe = std::env::current_exe().unwrap_or_else(|_| PathBuf::from(&a[0]));
    let folder = exe.parent().unwrap_or(Path::new(".")).to_path_buf();
    // another brain can come first:  mehchat other.meh --terminal
    let model = if a.get(1).map_or(false, |m| m.ends_with(".meh")) { PathBuf::from(a.remove(1)) } else { folder.join("model.meh") };
    let r = match a.get(1).map(|s| s.as_str()) {
        Some("--install") => install(&exe, &folder),
        Some("--remove") => remove(),
        Some("--terminal") => terminal(&folder, model),
        Some("--speed") => speed(&model),
        Some("--draw") => {
            let side = a.get(3).and_then(|s| s.parse().ok()).unwrap_or(settings::Settings::load(&folder).quick);
            draw(&folder, a.get(2).map_or("a cat with a crown", |s| s), side).map(|f| println!("{}", f.display()))
        }
        Some("--ids") => open(&model).map(|b| println!("{}", b.encode(a.get(2).map_or("", |s| s)).iter().map(|v| v.to_string()).collect::<Vec<_>>().join(" "))),
        Some("--look") => {
            let mut f = facts::Facts::new(&folder);
            for t in &a[2..] {
                let r = f.look(t);
                println!("{t} | {} | {} | {}", r.send.unwrap_or_default(), r.must.unwrap_or_default(), r.sure);
            }
            Ok(())
        }
        Some("--logits") => logits(&model, &a[2..]),
        Some(o) => Err(format!("I Do Not Know {o}. Try --install, --remove, --terminal or --speed.")),
        None => window(folder, model),
    };
    if let Err(e) = r {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

fn open(model: &Path) -> Result<Brain, String> {
    Brain::open(model, LINES)
}

fn window(folder: PathBuf, model: PathBuf) -> Result<(), String> {
    use std::os::linux::net::SocketAddrExt;
    use std::os::unix::net::{SocketAddr, UnixDatagram};
    let name = SocketAddr::from_abstract_name(format!("mehchat-{}", unsafe { libc::getuid() })).map_err(|e| e.to_string())?;
    match UnixDatagram::bind_addr(&name) {
        Ok(door) => window::open(folder, model, door).map_err(|e| format!("The window does not open: {e}")),
        Err(_) => {
            window::knock(&name);
            Ok(())
        }
    }
}

// ---------------------------------------------------------------- without a window

fn terminal(folder: &Path, model: PathBuf) -> Result<(), String> {
    let mut facts = facts::Facts::new(folder);
    let s = settings::Settings::load(folder);
    let heat = std::env::var("MEH_HEAT").ok().and_then(|h| h.parse().ok()).unwrap_or(s.heat);
    let (to, rx) = channel();
    let (tx, news) = channel();
    std::thread::spawn(move || head::run(model, heat, rx, tx, || {}));
    println!("Meh is waking up. An empty line ends it, /new starts again.");
    match news.recv() {
        Ok(head::News::Broken(e)) => return Err(e),
        _ => {}
    }
    let by_hand = unsafe { libc::isatty(0) } == 1;
    let (stdin, mut out) = (std::io::stdin(), std::io::stdout());
    loop {
        print!("\nyou: ");
        let _ = out.flush();
        let mut text = String::new();
        if stdin.lock().read_line(&mut text).unwrap_or(0) == 0 || text.trim().is_empty() {
            return Ok(());
        }
        if !by_hand {
            print!("{text}");
        }
        if text.trim() == "/new" {
            let _ = to.send(head::To::New);
            continue;
        }
        if let Some(what) = studio::wanted(text.trim()).filter(|_| !facts::dark(&text.to_lowercase())) {
            match draw(folder, &what, s.quick) {
                Ok(f) => println!("meh: Done. It Hangs In {}", f.display()),
                Err(e) => println!("meh: {e}"),
            }
            continue;
        }
        // "how is your battery [battery 8%]" with the brackets already in it is for the exam
        let fact = if text.contains(" [") { facts::Fact { send: Some(text.trim().into()), must: None, sure: String::new() } } else { facts.look(text.trim()) };
        let mut t = Talk::new(text.trim(), fact);
        print!("meh: ");
        let Some(send) = t.fact.send.clone() else {
            println!("{}", t.fact.sure);
            continue;
        };
        let _ = to.send(head::To::Say(0, send));
        let mut shown = 0;
        loop {
            let _ = out.flush();
            match news.recv() {
                Ok(head::News::Word(_, w)) => {
                    t.bytes.extend(w);
                    let now = t.text();
                    if t.live() && now.len() > shown {
                        print!("{}", &now[shown..]);
                        shown = now.len();
                    }
                }
                Ok(head::News::End { pieces, reading, talking, .. }) => {
                    match t.end() {
                        Next::Again => {
                            let _ = to.send(head::To::Again);
                            continue;
                        }
                        Next::Instead(s) => {
                            let _ = to.send(head::To::Instead(s.clone()));
                            println!("{s}");
                        }
                        Next::Done(s) => println!("{}", if t.live() { "" } else { &s }),
                    }
                    if std::env::var_os("MEH_TIMES").is_some() {
                        println!("     ({pieces} pieces, read {reading:.2} s, said {talking:.2} s)");
                    }
                    break;
                }
                _ => return Err("He fell over.".into()),
            }
        }
    }
}

/// Draws with a counter in the terminal
fn draw(folder: &Path, what: &str, side: usize) -> Result<PathBuf, String> {
    let w = studio::Work::start(folder, what, settings::side(side), || {});
    let r = loop {
        match w.out.recv_timeout(std::time::Duration::from_millis(500)) {
            Ok(r) => break r,
            Err(_) => eprint!("\r{:3.0}%  {}      ", w.done() * 100.0, w.left().map_or(String::new(), |l| format!("{} left", studio::time(l)))),
        }
    };
    eprintln!("\r100%  {}                ", studio::time(w.from.elapsed()));
    match r {
        studio::Drawn::Done(p) => Ok(p.file),
        studio::Drawn::No => Err("I Do Not Draw That.".into()),
        studio::Drawn::Broken(e) => Err(e),
        studio::Drawn::Stopped => Err("Stopped.".into()),
    }
}

fn speed(model: &Path) -> Result<(), String> {
    println!("Waking him up...");
    let t = std::time::Instant::now();
    let mut b = open(model)?;
    println!("Awake after {:.1} s", t.elapsed().as_secs_f32());
    let layer = b.big_table();
    let ways = b.math.pick(&layer);
    let list: Vec<String> = ways.iter().map(|(w, ms)| format!("{w:?} {ms:.2}")).collect();
    println!("Ways to do the math (ms per million): {}", list.join(", "));
    println!("Best here: {:?}", b.math.way);
    let run = |b: &mut Brain, speak: bool, from: usize| {
        let (t, mut n) = (std::time::Instant::now(), 0);
        while t.elapsed().as_secs_f32() < 5.0 && from + n < b.c.ctx {
            b.step(1000 + n as u32, from + n, speak);
            n += 1;
        }
        n as f32 / t.elapsed().as_secs_f32()
    };
    println!("He may say {} of {} pieces", b.may.len(), b.c.vocab);
    println!("Reading {:.1} pieces a second", run(&mut b, false, 0));
    println!("Talking {:.1} pieces a second (a word is about 1.6 pieces)", run(&mut b, true, 40));
    println!("Memory  {} MB", facts::own_memory());
    Ok(())
}

/// For the check in school/check.py
fn logits(model: &Path, ids: &[String]) -> Result<(), String> {
    let mut b = open(model)?;
    if let Some(w) = std::env::var("MEH_WAY").ok().and_then(|w| w.parse::<usize>().ok()) {
        b.math.way = math::WAYS[w % math::WAYS.len()];
    }
    b.may = (0..b.c.vocab as u32).collect();
    for (i, t) in ids.iter().enumerate() {
        b.step(t.parse().map_err(|_| "numbers please")?, i, i + 1 == ids.len());
    }
    let s: Vec<u8> = b.scores.iter().flat_map(|v| v.to_le_bytes()).collect();
    std::io::stdout().write_all(&s).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- desktop and menu

fn quietly(cmd: &str, a: &[&str]) -> String {
    let o = Command::new(cmd).args(a).stdin(Stdio::null()).stderr(Stdio::null()).output();
    o.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default()
}

fn places() -> [PathBuf; 2] {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or("/".into()));
    let asked = PathBuf::from(quietly("xdg-user-dir", &["DESKTOP"]));
    let desktop = if asked.is_dir() && asked != home { asked } else { home.join("Desktop") };
    [home.join(".local/share/applications/mehchat.desktop"), desktop.join("mehchat.desktop")]
}

fn install(exe: &Path, folder: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    let bad = |e: std::io::Error| e.to_string();
    let icon = folder.join("icon.png");
    if !icon.exists() {
        std::fs::write(&icon, include_bytes!("../assets/icon.png")).map_err(bad)?;
    }
    let text = format!("[Desktop Entry]\nType=Application\nName=Meh Chat\nComment=An old laptop with a big ego\nExec=\"{}\"\nIcon={}\nPath={}\nTerminal=false\nCategories=Utility;\nStartupWMClass=Mehchat\n", exe.display(), icon.display(), folder.display());
    let p = places();
    for f in &p {
        std::fs::create_dir_all(f.parent().unwrap()).map_err(bad)?;
        std::fs::write(f, &text).map_err(bad)?;
        std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o755)).map_err(bad)?;
    }
    quietly("desktop-menu", &["--write-out"]);
    quietly("update-desktop-database", &[&p[0].parent().unwrap().to_string_lossy()]);
    println!("Done. Meh Chat is on the desktop and in the menu.");
    if !folder.join("art.meh").exists() {
        println!("He has no paint yet, so he cannot draw. If you want that, get the new installer:");
        println!("  wget -O install.sh github.com/persona853/small-shot/raw/main/meh-chat/install.sh");
        println!("  sh install.sh");
    }
    Ok(())
}

fn remove() -> Result<(), String> {
    for f in places() {
        let _ = std::fs::remove_file(f);
    }
    println!("Gone from the desktop and the menu. The folder is still here.");
    Ok(())
}
