//! His thoughts run in their own thread, so the window never waits for them.
//! While you are still typing he already reads what is there. If you change it, he just forgets that
//! part again. So when you press Enter he usually knows it all and starts to talk.

use crate::brain::{Brain, Dice, MAX_REPLY};
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, TryRecvError};
use std::time::Instant;

pub enum To {
    /// what is in the box right now
    Typed(String),
    /// a number for the question, so old words are never mixed up with new ones
    Say(u32, String),
    /// the last answer was wrong, once more
    Again,
    /// the last answer was wrong, he said this instead
    Instead(String),
    Past(Vec<(String, String)>),
    Stop,
    New,
    Bye,
}

pub enum News {
    Ready,
    Word(u32, Vec<u8>),
    End { turn: u32, pieces: usize, reading: f32, talking: f32 },
    Broken(String),
}

struct Head {
    b: Brain,
    dice: Dice,
    heat: f32,
    /// every token in his memory
    fed: Vec<u32>,
    /// up to here it is settled, after that it may change
    fixed: usize,
    /// where the last question began
    before: usize,
    question: Vec<u32>,
    said: Vec<u32>,
}

impl Head {
    fn turn(&self, text: &str, done: bool) -> Vec<u32> {
        let mut t = Vec::new();
        if self.fixed > 0 {
            t.push(self.b.c.im_end);
            t.extend(self.b.encode("\n"));
        }
        t.push(self.b.c.im_start);
        t.extend(self.b.encode("user\n"));
        let mut words = self.b.encode(text);
        words.truncate(self.b.c.ctx / 2);
        t.extend(words);
        if done {
            t.push(self.b.c.im_end);
            t.extend(self.b.encode("\n"));
            t.push(self.b.c.im_start);
            t.extend(self.b.encode("assistant\n"));
        }
        t
    }

    /// The part of an unfinished message he can already read: only whole words, the last may still grow
    fn early(&self, typed: &str, busy: bool) -> Vec<u32> {
        let t = typed.trim_start();
        if t.is_empty() || busy {
            return vec![];
        }
        let e = self.turn(t.rfind(' ').map_or("", |i| t[..i].trim_end()), false);
        if self.fixed + e.len() + MAX_REPLY + 40 >= self.b.c.ctx { vec![] } else { e }
    }

    fn room(&mut self, n: usize) {
        if self.fixed + n + MAX_REPLY >= self.b.c.ctx {
            self.fixed = 0;
            self.fed.clear();
            self.said.clear();
        }
    }

    /// Forgets what doesn't fit to this any more. Returns how much of it he already knows
    fn keep(&mut self, want: &[u32]) -> usize {
        let same = self.fed[self.fixed..].iter().zip(want).take_while(|(a, b)| a == b).count();
        self.fed.truncate(self.fixed + same);
        same
    }

    fn feed(&mut self, t: u32, speak: bool) {
        self.b.step(t, self.fed.len(), speak);
        self.fed.push(t);
    }
}

pub fn run(path: PathBuf, heat: f32, rx: Receiver<To>, tx: Sender<News>, ring: impl Fn()) {
    let send = |n: News| {
        let _ = tx.send(n);
        ring();
    };
    // the window goes first when both want the processor
    unsafe { libc::setpriority(libc::PRIO_PROCESS, 0, 4) };
    let b = match Brain::open(&path, crate::LINES) {
        Ok(b) => b,
        Err(e) => return send(News::Broken(e)),
    };
    let mut h = Head { b, dice: Dice::new(), heat, fed: vec![], fixed: 0, before: 0, question: vec![], said: vec![] };
    send(News::Ready);
    let mut old: VecDeque<(String, String)> = VecDeque::new(); // chats from last time he still has to read
    let mut now: Vec<u32> = Vec::new(); // the one of those he is reading
    let mut typed = String::new();
    let mut early: Vec<u32> = Vec::new(); // what he reads while you type
    let mut waiting: Option<To> = None;
    let mut turn = 0;
    loop {
        if !now.is_empty() && h.fed.len() >= h.fixed + now.len() {
            h.fixed = h.fed.len();
            now.clear();
            early = h.early(&typed, !old.is_empty());
        }
        if now.is_empty() {
            if let Some((you, him)) = old.pop_front() {
                now = h.turn(&you, true);
                now.extend(h.b.encode(&him));
                if h.fixed + now.len() + MAX_REPLY * 2 >= h.b.c.ctx {
                    now.clear();
                    old.clear();
                }
                early = h.early(&typed, !now.is_empty());
            }
        }
        let msg = match waiting.take() {
            Some(m) => Some(m),
            None if h.fed.len() < h.fixed + now.len().max(early.len()) => match rx.try_recv() {
                Ok(m) => Some(m),
                Err(TryRecvError::Empty) => None,
                Err(_) => return,
            },
            None => match rx.recv() {
                Ok(m) => Some(m),
                Err(_) => return,
            },
        };
        let Some(msg) = msg else {
            let at = h.fed.len() - h.fixed;
            if now.is_empty() {
                h.feed(early[at], false);
                continue;
            }
            h.feed(now[at], false);
            continue;
        };
        match msg {
            To::Bye => return,
            To::Stop => {}
            To::New => {
                h.fixed = 0;
                h.fed.clear();
                h.said.clear();
                early.clear();
                now.clear();
                old.clear();
            }
            To::Typed(t) => {
                typed = t;
                early = h.early(&typed, !now.is_empty() || !old.is_empty());
                if now.is_empty() {
                    h.keep(&early);
                }
            }
            To::Past(all) => old = all.into(),
            To::Instead(text) => {
                h.fixed = h.before;
                now = h.question.clone();
                now.extend(h.b.encode(&text));
                h.keep(&now);
                early.clear();
            }
            To::Say(..) | To::Again => {
                early.clear();
                typed.clear();
                // you are faster than his memories? Then he forgets the rest of them
                if !now.is_empty() {
                    h.fed.truncate(h.fixed);
                }
                now.clear();
                old.clear();
                if let To::Say(number, text) = msg {
                    turn = number;
                    let n = h.turn(&text, true).len();
                    h.room(n);
                    h.question = h.turn(&text, true);
                    h.before = h.fixed;
                } else {
                    h.fixed = h.before;
                }
                let (start, q) = (Instant::now(), h.question.clone());
                let known = h.keep(&q).min(q.len() - 1);
                h.fed.truncate(h.fixed + known);
                let mut quit = false;
                let mut look = |quit: &mut bool| match rx.try_recv() {
                    Ok(To::Stop) | Err(TryRecvError::Disconnected) => *quit = true,
                    Ok(m @ (To::Bye | To::New)) => {
                        *quit = true;
                        waiting = Some(m);
                    }
                    Ok(m) => waiting = Some(m),
                    Err(_) => {}
                };
                for i in known..q.len() {
                    h.feed(q[i], i + 1 == q.len());
                    look(&mut quit);
                    if quit {
                        break;
                    }
                }
                let (reading, start) = (start.elapsed().as_secs_f32(), Instant::now());
                let mut pieces = 0;
                while !quit && pieces < MAX_REPLY {
                    let id = h.b.choose(&h.said, h.heat, &mut h.dice);
                    if id == h.b.c.im_end || h.b.words[id as usize].is_empty() {
                        break;
                    }
                    send(News::Word(turn, h.b.words[id as usize].to_vec()));
                    h.said.push(id);
                    pieces += 1;
                    h.feed(id, true);
                    look(&mut quit);
                }
                if pieces == 0 {
                    h.fed.truncate(h.before); // he was stopped before he said a word
                }
                h.fixed = h.fed.len();
                if h.said.len() > 400 {
                    h.said.drain(..200);
                }
                send(News::End { turn, pieces, reading, talking: start.elapsed().as_secs_f32() });
            }
        }
    }
}
