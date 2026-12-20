//! Stockfish in a Web Worker. No threads on the web, so jobs queue here and `poll` advances them.
use crate::review::REVIEW_CONFIG;
use eframe::egui::Context;
use shakmaty::{fen::Fen, CastlingMode, Chess, Color, Position};
use std::{cell::RefCell, collections::VecDeque, rc::Rc};
use wasm_bindgen::{closure::Closure, JsCast, JsValue};
use web_sys::{MessageEvent, Worker};

#[derive(Clone, Default)]
pub struct An {
    pub cp: i32,
    pub mate: Option<i32>,
    pub best: Option<String>,
    pub cp2: Option<i32>,
}
pub enum Job {
    Eval(u64, String),
    Play(u64, String, i32),
    Review(u64, Vec<String>, u32),
}
pub enum Ev {
    Ready(String),
    Eval(u64, An),
    Move(u64, String),
    An(u64, usize, An),
    Err(String),
}

enum Kind {
    Eval,
    Play(i32),
    Review(usize, u32),
}
struct Task {
    gen: u64,
    fen: String,
    kind: Kind,
}
struct Search {
    task: Task,
    sign: i32,
    lines: [Option<(i32, Option<i32>)>; 3],
    pv: Option<String>,
}

pub struct Engine {
    worker: Option<Worker>,
    inbox: Rc<RefCell<Vec<String>>>,
    queue: VecDeque<Task>,
    busy: Option<Search>,
    out: Vec<Ev>,
    gen: u64,
    ready: bool,
    name: String,
}

fn spawn(inbox: Rc<RefCell<Vec<String>>>, ctx: Context) -> Result<Worker, JsValue> {
    let w = Worker::new("engine/stockfish.js")?;
    let (i, c) = (inbox.clone(), ctx.clone());
    let on_msg = Closure::<dyn FnMut(MessageEvent)>::new(move |e: MessageEvent| {
        if let Some(s) = e.data().as_string() {
            i.borrow_mut().extend(s.lines().map(String::from));
            c.request_repaint();
        }
    });
    w.set_onmessage(Some(on_msg.as_ref().unchecked_ref()));
    on_msg.forget();
    let on_err = Closure::<dyn FnMut(web_sys::Event)>::new(move |_| {
        inbox.borrow_mut().push("error".into());
        ctx.request_repaint();
    });
    w.set_onerror(Some(on_err.as_ref().unchecked_ref()));
    on_err.forget();
    w.post_message(&"uci".into())?;
    Ok(w)
}

impl Engine {
    pub fn new(ctx: Context) -> Self {
        let inbox = Rc::new(RefCell::new(vec![]));
        let worker = spawn(inbox.clone(), ctx);
        let out = if worker.is_err() {
            vec![Ev::Err("Engine: cannot start worker".into())]
        } else {
            vec![]
        };
        Self {
            worker: worker.ok(),
            inbox,
            queue: VecDeque::new(),
            busy: None,
            out,
            gen: 0,
            ready: false,
            name: "Stockfish".into(),
        }
    }

    fn tx(&self, s: &str) {
        if let Some(w) = &self.worker {
            let _ = w.post_message(&s.into());
        }
    }

    /// Newer generation: drop queued work and interrupt the running search.
    pub fn set_gen(&mut self, gen: u64) {
        self.gen = gen;
        self.queue.clear();
        if self.busy.is_some() {
            self.tx("stop")
        }
    }

    pub fn send(&mut self, job: Job) {
        match job {
            Job::Eval(gen, fen) => self.queue.push_back(Task {
                gen,
                fen,
                kind: Kind::Eval,
            }),
            Job::Play(gen, fen, elo) => self.queue.push_back(Task {
                gen,
                fen,
                kind: Kind::Play(elo),
            }),
            Job::Review(gen, fens, depth) => {
                self.queue
                    .extend(fens.into_iter().enumerate().map(|(i, fen)| Task {
                        gen,
                        fen,
                        kind: Kind::Review(i, depth),
                    }))
            }
        }
        self.next();
    }

    pub fn poll(&mut self) -> Vec<Ev> {
        let lines = std::mem::take(&mut *self.inbox.borrow_mut());
        for l in lines {
            self.line(l.trim())
        }
        self.next();
        std::mem::take(&mut self.out)
    }

    fn line(&mut self, t: &str) {
        if t == "error" {
            (self.ready, self.busy) = (false, None);
            self.queue.clear();
            self.out
                .push(Ev::Err("Engine stopped - reload the page".into()));
        } else if let Some(x) = t.strip_prefix("id name ") {
            self.name = x.into();
        } else if t == "uciok" {
            self.tx("setoption name Hash value 64");
            self.tx("isready");
        } else if t == "readyok" && !self.ready {
            self.ready = true;
            self.out.push(Ev::Ready(self.name.clone()));
        } else if let Some(s) = self.busy.as_mut() {
            let w: Vec<&str> = t.split_whitespace().collect();
            let g = |k: &str| w.iter().position(|x| *x == k);
            match w.first() {
                Some(&"info") => {
                    if w.contains(&"lowerbound") || w.contains(&"upperbound") {
                        return;
                    }
                    let Some(at) = g("score") else { return };
                    let (Some(unit), Some(v)) = (
                        w.get(at + 1),
                        w.get(at + 2).and_then(|v| v.parse::<i32>().ok()),
                    ) else {
                        return;
                    };
                    let k = g("multipv")
                        .and_then(|i| w.get(i + 1)?.parse().ok())
                        .unwrap_or(1usize)
                        .clamp(1, 3)
                        - 1;
                    let sg = s.sign;
                    s.lines[k] = Some(if *unit == "mate" {
                        (
                            sg * if v > 0 { 10000 - v } else { -10000 - v },
                            Some(sg * v),
                        )
                    } else {
                        (sg * v, None)
                    });
                    if k == 0 {
                        s.pv = g("pv").and_then(|i| w.get(i + 1)).map(|s| s.to_string())
                    }
                }
                Some(&"bestmove") => {
                    let Some(s) = self.busy.take() else { return };
                    if s.task.gen != self.gen {
                        return;
                    }
                    match s.task.kind {
                        Kind::Play(_) => {
                            if let Some(m) = w.get(1) {
                                self.out.push(Ev::Move(s.task.gen, m.to_string()))
                            }
                        }
                        kind => {
                            if let Some(a) = s.lines[0] {
                                self.emit(
                                    s.task.gen,
                                    kind,
                                    An {
                                        cp: a.0,
                                        mate: a.1,
                                        best: s.pv,
                                        cp2: s.lines[1].map(|x| x.0),
                                    },
                                )
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn emit(&mut self, gen: u64, kind: Kind, a: An) {
        self.out.push(match kind {
            Kind::Review(i, _) => Ev::An(gen, i, a),
            _ => Ev::Eval(gen, a),
        });
    }

    fn next(&mut self) {
        while self.ready && self.busy.is_none() {
            let Some(task) = self.queue.pop_front() else {
                return;
            };
            if task.gen != self.gen {
                continue;
            }
            let Some(pos) = Fen::from_ascii(task.fen.as_bytes())
                .ok()
                .and_then(|f| f.into_position::<Chess>(CastlingMode::Standard).ok())
            else {
                continue;
            };
            // finished positions are scored here; the engine has nothing to search
            if pos.is_game_over() {
                let m = pos.is_checkmate();
                let cp = if !m {
                    0
                } else if pos.turn() == Color::White {
                    -10000
                } else {
                    10000
                };
                if !matches!(task.kind, Kind::Play(_)) {
                    self.emit(
                        task.gen,
                        task.kind,
                        An {
                            cp,
                            mate: m.then_some(0),
                            ..Default::default()
                        },
                    )
                }
                continue;
            }
            let (limit, mpv, depth, ms) = match task.kind {
                Kind::Play(_) => (true, 1, 18, 1000),
                Kind::Eval => (false, 1, 18, 1000),
                Kind::Review(_, depth) => (
                    false,
                    REVIEW_CONFIG.multipv,
                    depth,
                    if depth <= 14 { 500 } else { 2500 },
                ),
            };
            self.tx(&format!("setoption name UCI_LimitStrength value {limit}"));
            if let Kind::Play(elo) = task.kind {
                self.tx(&format!("setoption name UCI_Elo value {elo}"))
            }
            self.tx(&format!("setoption name MultiPV value {mpv}"));
            self.tx(&format!("position fen {}", task.fen));
            self.tx(&if limit {
                format!("go movetime {ms}")
            } else {
                format!("go depth {depth} movetime {ms}")
            });
            let sign = if pos.turn() == Color::White { 1 } else { -1 };
            self.busy = Some(Search {
                task,
                sign,
                lines: [None; 3],
                pv: None,
            });
        }
    }
}
