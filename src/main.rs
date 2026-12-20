#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code, unused_imports))]

mod engine;
use eframe::egui::*;
use engine::{An, Engine, Ev, Job};
use pgn_reader::{BufferedReader, RawHeader, Skip, Visitor};
use shakmaty::{
    fen::Fen, san::SanPlus, uci::UciMove as Uci, Bitboard, Board, CastlingMode, Chess, Color,
    EnPassantMode, FromSetup, Move, Piece, Position, Role, Square,
};
use std::{
    str::FromStr,
    sync::mpsc::{channel, Receiver, Sender},
};
use wasm_bindgen::JsCast;

const FONT: &[u8] = include_bytes!("../assets/DejaVuSans.ttf");
const CLS: [(&str, Color32, &str); 11] = [
    ("!!", Color32::from_rgb(27, 172, 166), "Brilliant"),
    ("!", Color32::from_rgb(92, 139, 176), "Great"),
    ("★", Color32::from_rgb(150, 188, 75), "Best"),
    ("👍", Color32::from_rgb(150, 188, 75), "Excellent"),
    ("✓", Color32::from_rgb(165, 183, 135), "Good"),
    ("📖", Color32::from_rgb(168, 136, 101), "Book"),
    ("?!", Color32::from_rgb(247, 198, 49), "Inaccuracy"),
    ("✗", Color32::from_rgb(238, 107, 85), "Miss"),
    ("?", Color32::from_rgb(229, 143, 42), "Mistake"),
    ("??", Color32::from_rgb(202, 52, 49), "Blunder"),
    ("!?", Color32::from_rgb(150, 100, 200), "Tricky"),
];
const BOOK_CLASS: usize = 5;
const BOOK_PLIES: usize = 6;
const TRICKY_SAC_GAIN: i32 = 2;
const TRICKY_FORK_TARGETS: usize = 2;
const LIGHT: Color32 = Color32::from_rgb(238, 238, 210);
const DARK: Color32 = Color32::from_rgb(118, 150, 86);

// ---------- chess maths ----------
fn win_pct(cp: f64) -> f64 {
    50.0 + 50.0 * (2.0 / (1.0 + (-0.00368208 * cp).exp()) - 1.0)
}
fn move_accuracy(win_loss: f64) -> f64 {
    (103.1668 * (-0.04354 * win_loss.max(0.0)).exp() - 3.1669).clamp(0.0, 100.0)
}
fn caps2_accuracy(scores: &[f64]) -> Option<f64> {
    if scores.is_empty() {
        return None;
    }
    let n = scores.len() as f64;
    let arithmetic_mean = scores.iter().sum::<f64>() / n;
    let harmonic_mean = n / scores
        .iter()
        .map(|score| 1.0 / score.max(0.01))
        .sum::<f64>();
    Some(0.50 * arithmetic_mean + 0.50 * harmonic_mean)
}
fn loss_class(win_loss: f64, best: bool) -> usize {
    if best {
        2
    } else if win_loss <= 2.0 {
        3
    } else if win_loss <= 5.0 {
        4
    } else if win_loss <= 10.0 {
        6
    } else if win_loss <= 20.0 {
        8
    } else {
        9
    }
}
fn opening(sans: &[String]) -> Option<(&'static str, &'static str)> {
    const LINES: &[(&[&str], &str, &str)] = &[
        (&["e4", "e5", "Nf3", "Nc6", "Bb5"], "C60", "Ruy Lopez"),
        (&["e4", "e5", "Nf3", "Nc6", "Bc4"], "C50", "Italian Game"),
        (&["e4", "e5", "Nf3", "Nc6", "d4"], "C44", "Scotch Game"),
        (&["e4", "e5", "Nf3", "Nf6"], "C42", "Petrov Defense"),
        (&["e4", "e5", "f4"], "C30", "King's Gambit"),
        (&["e4", "c5"], "B20", "Sicilian Defense"),
        (&["e4", "c5", "Nf3", "d6", "d4"], "B50", "Open Sicilian"),
        (&["e4", "c6"], "B10", "Caro-Kann Defense"),
        (&["e4", "e6"], "C00", "French Defense"),
        (&["e4", "d5"], "B01", "Scandinavian Defense"),
        (&["e4", "d6"], "B07", "Pirc Defense"),
        (&["e4", "Nf6"], "B02", "Alekhine Defense"),
        (&["d4", "d5", "c4"], "D06", "Queen's Gambit"),
        (&["d4", "Nf6", "c4", "g6"], "E60", "King's Indian Defense"),
        (
            &["d4", "Nf6", "c4", "e6", "Nc3", "Bb4"],
            "E20",
            "Nimzo-Indian Defense",
        ),
        (
            &["d4", "Nf6", "c4", "e6", "Nf3", "b6"],
            "E12",
            "Queen's Indian Defense",
        ),
        (&["d4", "Nf6", "c4", "c5"], "A60", "Benoni Defense"),
        (&["d4", "f5"], "A80", "Dutch Defense"),
        (&["d4", "d5", "c4", "e6"], "D30", "Queen's Gambit Declined"),
        (&["d4", "d5", "c4", "c6"], "D10", "Slav Defense"),
        (&["c4"], "A10", "English Opening"),
        (&["Nf3", "d5"], "A06", "Réti Opening"),
        (&["e4", "e5", "Nf3", "Nc6"], "C44", "Open Game"),
    ];
    LINES
        .iter()
        .filter(|(line, _, _)| {
            line.len() <= sans.len() && line.iter().zip(sans).all(|(a, b)| *a == b)
        })
        .max_by_key(|(line, _, _)| line.len())
        .map(|(_, eco, name)| (*eco, *name))
}
fn game_rating(accuracy: f64) -> i32 {
    (1000.0 + (accuracy - 50.0) * 30.0)
        .round()
        .clamp(100.0, 3000.0) as i32
}
fn sv(r: Role) -> i32 {
    match r {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 100,
    }
}
fn mat(b: &Board, c: Color) -> i32 {
    Role::ALL
        .iter()
        .map(|&r| {
            if r == Role::King {
                0
            } else {
                sv(r) * (b.by_color(c) & b.by_role(r)).count() as i32
            }
        })
        .sum()
}
fn caps(b: &Board, c: Color) -> Vec<Role> {
    let mut v = vec![];
    for (r, n) in [
        (Role::Queen, 1),
        (Role::Rook, 2),
        (Role::Bishop, 2),
        (Role::Knight, 2),
        (Role::Pawn, 8),
    ] {
        for _ in (b.by_color(c) & b.by_role(r)).count()..n {
            v.push(r)
        }
    }
    v
}
fn ft(m: &Move) -> (Square, Square, Option<Role>) {
    match m.to_uci(CastlingMode::Standard) {
        Uci::Normal {
            from,
            to,
            promotion,
        } => (from, to, promotion),
        _ => unreachable!(),
    }
}
fn us(m: &Move) -> String {
    m.to_uci(CastlingMode::Standard).to_string()
}
/// Repetition key: board, turn, castling, en passant.
fn key(p: &Chess) -> String {
    fen(p)
        .rsplitn(3, ' ')
        .last()
        .map(String::from)
        .unwrap_or_default()
}
fn fen(p: &Chess) -> String {
    Fen::from_position(p.clone(), EnPassantMode::Legal).to_string()
}
fn etext(cp: i32, m: Option<i32>) -> String {
    match m {
        Some(0) => "#".into(),
        Some(m) => format!("{}M{}", if m < 0 { "-" } else { "" }, m.abs()),
        None => format!("{:+.1}", cp as f32 / 100.),
    }
}
fn kind(a: &Chess, m: &Move, b: &Chess) -> usize {
    let _ = a;
    if b.is_game_over() {
        4
    } else if b.is_check() {
        2
    } else if m.is_castle() {
        3
    } else if m.is_capture() {
        1
    } else {
        0
    }
}

/// Static exchange: max material the side to move gains by capturing on `sq`. Legal moves only, so pinned pieces don't count.
fn see(p: &Chess, sq: Square) -> i32 {
    let Some(m) = p
        .legal_moves()
        .into_iter()
        .filter(|m| m.to() == sq && m.is_capture())
        .min_by_key(|m| sv(m.role()))
    else {
        return 0;
    };
    let Ok(n) = p.clone().play(&m) else { return 0 };
    (m.capture().map_or(0, sv) - see(&n, sq)).max(0)
}
fn sac(pos: &Chess, m: &Move, prev: Option<Square>) -> bool {
    let (_, t, pr) = ft(m);
    if matches!(m.role(), Role::Pawn | Role::King)
        || pr.is_some()
        || (prev == Some(t) && m.is_capture())
    {
        return false;
    }
    let Ok(n) = pos.clone().play(m) else {
        return false;
    };
    see(&n, t) - m.capture().map_or(0, sv) >= TRICKY_SAC_GAIN
}
/// Chess.com "Tricky" threat: sacrifice, mate threat, or fork (check counts as a target). Retreats, promotions and recaptures never count.
fn threat(pos: &Chess, m: &Move, prev: Option<Square>) -> bool {
    let (f, t, pr) = ft(m);
    let me = pos.turn();
    let back = |s: Square| {
        if me == Color::White {
            s.rank() as i32
        } else {
            7 - s.rank() as i32
        }
    };
    if pr.is_some() || (prev == Some(t) && m.is_capture()) || (!m.is_capture() && back(t) < back(f))
    {
        return false;
    }
    if sac(pos, m, prev) {
        return true;
    }
    let Ok(n) = pos.clone().play(m) else {
        return false;
    };
    let (b, occ) = (n.board(), n.board().occupied());
    let hit = (b.attacks_from(t) & b.by_color(!me))
        .into_iter()
        .filter(|&s| {
            let r = b.role_at(s).unwrap();
            r != Role::King
                && (sv(r) > sv(m.role())
                    || (b.attacks_to(s, !me, occ) & !Bitboard::from_square(s)).is_empty())
        })
        .count();
    if hit + n.is_check() as usize >= TRICKY_FORK_TARGETS {
        return true;
    }
    if n.is_check() || mate1(pos) {
        return false;
    }
    let mut st = n.into_setup(EnPassantMode::Legal);
    (st.turn, st.ep_square) = (me, None);
    Chess::from_setup(st, CastlingMode::Standard).is_ok_and(|s| mate1(&s))
}
fn mate1(p: &Chess) -> bool {
    p.legal_moves()
        .iter()
        .any(|x| p.clone().play(x).is_ok_and(|q| q.is_checkmate()))
}
/// Tricky: the move is a threat the engine's best move is not.
fn tricky(pos: &Chess, m: &Move, prev: Option<Square>, best: Option<&str>) -> bool {
    threat(pos, m, prev)
        && !best
            .and_then(|u| Uci::from_str(u).ok())
            .and_then(|u| u.to_move(pos).ok())
            .is_some_and(|b| threat(pos, &b, prev))
}

// ---------- sound ----------
fn synth(k: usize) -> Vec<f32> {
    let sr = 44100.;
    let p: &[(f32, f32, f32, f32)] = match k {
        // start, freq (0 = noise), duration, gain
        0 => &[(0., 180., 0.09, 1.), (0., 0., 0.03, 0.8)],
        1 => &[(0., 140., 0.14, 1.), (0., 0., 0.08, 1.2)],
        2 => &[
            (0., 180., 0.09, 0.9),
            (0., 0., 0.03, 0.7),
            (0.06, 880., 0.14, 0.6),
            (0.15, 1318., 0.2, 0.5),
        ],
        3 => &[
            (0., 180., 0.09, 1.),
            (0., 0., 0.03, 0.8),
            (0.12, 180., 0.09, 1.),
            (0.12, 0., 0.03, 0.8),
        ],
        _ => &[
            (0., 523., 0.55, 0.8),
            (0.12, 659., 0.55, 0.8),
            (0.24, 784., 0.55, 0.8),
            (0.36, 1047., 0.7, 0.9),
        ],
    };
    let mut b = vec![
        0f32;
        p.iter()
            .map(|x| ((x.0 + x.2) * sr) as usize + 1)
            .max()
            .unwrap()
    ];
    let mut s = 1u32;
    for &(t0, f, d, g) in p {
        let (m, o) = ((d * sr) as usize, (t0 * sr) as usize);
        for i in 0..m {
            let t = i as f32 / sr;
            let v = if f > 0. {
                (std::f32::consts::TAU * f * t).sin()
                    + 0.35 * (2.0 * std::f32::consts::TAU * f * t).sin()
            } else {
                s = s.wrapping_mul(1664525).wrapping_add(1013904223);
                (s >> 16) as f32 / 32768. - 1.
            };
            b[o + i] += v * g * 0.3 * (-7. * i as f32 / m as f32).exp();
        }
    }
    b
}

// ---------- games ----------
const IMMORTAL_PGN: &[u8] = include_bytes!("immortal.pgn");
// Pre-computed Stockfish 19 analysis, one line per position: "cp mate best cp2" (White's view, "-" = none).
const IMMORTAL_EVAL: &str = include_str!("immortal.eval");

struct MoveLoss {
    before: f64,
    after: f64,
    win_loss: f64,
}

fn immortal_eval() -> Vec<An> {
    IMMORTAL_EVAL
        .lines()
        .map(|l| {
            let w: Vec<&str> = l.split_whitespace().collect();
            An {
                cp: w[0].parse().unwrap(),
                mate: w[1].parse().ok(),
                best: (w[2] != "-").then(|| w[2].into()),
                cp2: w[3].parse().ok(),
            }
        })
        .collect()
}

/// Main line of the first game; empty move list if nothing is playable.
fn read_pgn(d: &[u8]) -> (Vec<Chess>, Vec<Move>) {
    struct V(Vec<Chess>, Vec<Move>, bool); // positions, moves, bad FEN
    impl Visitor for V {
        type Result = ();
        fn header(&mut self, key: &[u8], value: RawHeader<'_>) {
            if key != b"FEN" {
                return;
            }
            match Fen::from_ascii(&value.decode())
                .ok()
                .and_then(|f| f.into_position(CastlingMode::Standard).ok())
            {
                Some(p) => self.0[0] = p,
                None => self.2 = true,
            }
        }
        fn begin_variation(&mut self) -> Skip {
            Skip(true)
        }
        fn san(&mut self, s: SanPlus) {
            if let Ok(m) = s.san.to_move(self.0.last().unwrap()) {
                if let Ok(n) = self.0.last().unwrap().clone().play(&m) {
                    self.0.push(n);
                    self.1.push(m);
                }
            }
        }
        fn end_game(&mut self) {}
    }
    let mut v = V(vec![Chess::default()], vec![], false);
    let _ = BufferedReader::new_cursor(d).read_game(&mut v);
    if v.2 {
        v.1.clear()
    } // never replay a custom game from the normal setup
    (v.0, v.1)
}

/// Today (local) as PGN "YYYY.MM.DD".
fn today() -> String {
    let d = js_sys::Date::new_0();
    format!(
        "{}.{:02}.{:02}",
        d.get_full_year(),
        d.get_month() + 1,
        d.get_date()
    )
}

/// `elo`: White's and Black's engine strength; `None` = human.
fn to_pgn(
    start: &Chess,
    sans: &[String],
    result: &str,
    elo: [Option<i32>; 2],
    date: &str,
) -> String {
    let [w, b] = elo.map(|e| if e.is_some() { "Stockfish" } else { "Player" });
    let ev = if elo.iter().all(Option::is_some) {
        "Stockfish Duel"
    } else {
        "Play vs Stockfish"
    };
    let mut s = format!("[Event \"{ev}\"]\n[Site \"Chess Studio\"]\n[Date \"{date}\"]\n[Round \"-\"]\n[White \"{w}\"]\n[Black \"{b}\"]\n[Result \"{result}\"]\n");
    for (tag, e) in [("WhiteElo", elo[0]), ("BlackElo", elo[1])] {
        if let Some(e) = e {
            s += &format!("[{tag} \"{e}\"]\n");
        }
    }
    if *start != Chess::default() {
        s += &format!("[SetUp \"1\"]\n[FEN \"{}\"]\n", fen(start));
    }
    s += "\n";
    let (mut n, mut white) = (start.fullmoves().get(), start.turn() == Color::White);
    for (i, san) in sans.iter().enumerate() {
        if white {
            s += &format!("{n}. ");
        } else if i == 0 {
            s += &format!("{n}... ");
        }
        s += san;
        s += " ";
        if !white {
            n += 1
        }
        white = !white;
    }
    s + result + "\n"
}

/// Plies to keep so that it is `me` to move again; `None` if `me` has not moved yet.
fn takeback(boards: &[Chess], me: Color) -> Option<usize> {
    boards[..boards.len() - 1]
        .iter()
        .rposition(|p| p.turn() == me)
}

/// First Miss/Mistake/Blunder at or after `from`, wrapping around.
fn next_mistake(cls: &[Option<usize>], from: usize) -> Option<usize> {
    (from..cls.len())
        .chain(0..from.min(cls.len()))
        .find(|&i| cls[i].is_some_and(|c| (7..=9).contains(&c)))
}

// ---------- UI ----------
fn glyph(r: Role) -> char {
    match r {
        Role::King => '♚',
        Role::Queen => '♛',
        Role::Rook => '♜',
        Role::Bishop => '♝',
        Role::Knight => '♞',
        Role::Pawn => '♟',
    }
}
fn pf(s: f32) -> FontId {
    FontId::new(s, FontFamily::Name("pc".into()))
}
fn piece(p: &Painter, c: Pos2, s: f32, pc: Piece) {
    let (fi, ed) = if pc.color == Color::White {
        (Color32::WHITE, Color32::BLACK)
    } else {
        (Color32::from_gray(40), Color32::from_gray(225))
    };
    for (x, y) in [
        (-1.5, 0.),
        (1.5, 0.),
        (0., -1.5),
        (0., 1.5),
        (-1., -1.),
        (1., 1.),
        (-1., 1.),
        (1., -1.),
    ] {
        p.text(
            c + vec2(x, y),
            Align2::CENTER_CENTER,
            glyph(pc.role),
            pf(s),
            ed,
        );
    }
    p.text(c, Align2::CENTER_CENTER, glyph(pc.role), pf(s), fi);
}
fn storage() -> Option<web_sys::Storage> {
    web_sys::window()?.local_storage().ok()?
}
const KEY: &str = "chess_studio.cfg";

struct App {
    eng: Engine,
    pgn_tx: Sender<Vec<u8>>,
    pgn_rx: Receiver<Vec<u8>>,
    cfg: String,
    gen: u64,
    ready: bool,
    loading: bool,
    thinking: bool,
    ename: String,
    err: String,
    note: String,
    elo: i32,
    elo_b: i32,
    duel: bool,
    draw: bool,
    white: bool,
    mute: bool,
    hint: bool,
    flip: bool,
    sc: bool,
    boards: Vec<Chess>,
    mv: Vec<Move>,
    sans: Vec<String>,
    eval: Option<(i32, Option<i32>)>,
    ebest: Option<String>,
    sel: Option<Square>,
    drag: bool,
    promo: Option<(Square, Square)>,
    bar: f32,
    fen_dlg: Option<String>,
    rev: bool,
    an: Vec<Option<An>>,
    cls: Vec<Option<usize>>,
    acc: Vec<Option<f64>>,
    ply: usize,
    arrow2: bool,
    prog: usize,
    resigned: bool,
    game_pgn: String,
    light: bool,
    quiz: bool,
    deep: bool,
    review_cancelled: bool,
    snd: Option<web_sys::AudioContext>,
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        let mut fo = FontDefinitions::default();
        let mut v = fo.families[&FontFamily::Proportional].clone();
        fo.font_data
            .insert("sym".into(), FontData::from_static(FONT));
        v.insert(0, "sym".into());
        fo.families.insert(FontFamily::Name("pc".into()), v);
        cc.egui_ctx.set_fonts(fo);
        let (pgn_tx, pgn_rx) = channel();
        let s = storage()
            .and_then(|x| x.get_item(KEY).ok()?)
            .unwrap_or_default();
        let v: Vec<&str> = s.split(',').collect();
        let light = v.get(3) == Some(&"l");
        // always set it: otherwise the OS theme (e.g. light Windows) wins
        cc.egui_ctx
            .set_theme(if light { Theme::Light } else { Theme::Dark });
        let mut a = Self {
            light,
            eng: Engine::new(cc.egui_ctx.clone()),
            pgn_tx,
            pgn_rx,
            cfg: s.clone(),
            gen: 0,
            ready: false,
            loading: false,
            thinking: false,
            ename: String::new(),
            err: String::new(),
            note: String::new(),
            elo: v
                .first()
                .and_then(|x| x.parse().ok())
                .unwrap_or(1500)
                .clamp(1320, 3190),
            elo_b: 3100,
            duel: false,
            draw: false,
            white: v.get(1) != Some(&"b"),
            mute: v.get(2) == Some(&"m"),
            hint: false,
            flip: false,
            sc: false,
            boards: vec![],
            mv: vec![],
            sans: vec![],
            eval: None,
            ebest: None,
            sel: None,
            drag: false,
            promo: None,
            bar: 50.,
            fen_dlg: None,
            rev: false,
            an: vec![],
            cls: vec![],
            acc: vec![],
            ply: 0,
            arrow2: false,
            prog: 0,
            resigned: false,
            game_pgn: String::new(),
            quiz: false,
            deep: v.get(4) == Some(&"deep"),
            review_cancelled: false,
            snd: web_sys::AudioContext::new().ok(),
        };
        a.new_game(Chess::default());
        a.loading = true;
        a
    }
    fn my(&self) -> Color {
        if self.white {
            Color::White
        } else {
            Color::Black
        }
    }
    fn elo_now(&self) -> i32 {
        if self.duel && self.cur().turn() == Color::Black {
            self.elo_b
        } else {
            self.elo
        }
    }
    fn over(&self) -> bool {
        self.boards.last().unwrap().is_game_over() || self.draw
    }
    fn cur(&self) -> &Chess {
        if self.rev {
            &self.boards[self.ply]
        } else {
            self.boards.last().unwrap()
        }
    }
    fn bump(&mut self) {
        self.gen += 1;
        self.eng.set_gen(self.gen);
        self.thinking = false
    }
    fn play(&self, k: usize) {
        let (false, Some(c)) = (self.mute, &self.snd) else {
            return;
        };
        let _ = c.resume(); // browsers start audio suspended until a user gesture
        let data = synth(k);
        let Ok(buf) = c.create_buffer(1, data.len() as u32, 44100.) else {
            return;
        };
        let _ = buf.copy_to_channel(&data, 0);
        let Ok(src) = c.create_buffer_source() else {
            return;
        };
        src.set_buffer(Some(&buf));
        let _ = src.connect_with_audio_node(&c.destination());
        let _ = src.start();
    }
    fn kick(&mut self) {
        if !self.ready || self.rev || self.resigned {
            return;
        }
        let f = fen(self.cur());
        self.eng.send(Job::Eval(self.gen, f.clone()));
        if !self.thinking && (self.duel || self.cur().turn() != self.my()) && !self.over() {
            self.thinking = true;
            self.eng.send(Job::Play(self.gen, f, self.elo_now()));
        }
    }
    fn new_game(&mut self, p: Chess) {
        self.bump();
        (self.rev, self.quiz) = (false, false);
        (self.boards, self.mv, self.sans, self.an, self.cls, self.acc) =
            (vec![p], vec![], vec![], vec![], vec![], vec![]);
        (
            self.sel, self.promo, self.drag, self.eval, self.ebest, self.flip,
        ) = (None, None, false, None, None, !self.white);
        (self.resigned, self.draw, self.err, self.note) =
            (false, false, String::new(), String::new());
        self.game_pgn.clear();
        self.kick();
    }
    fn ended(&self) -> bool {
        !self.rev && (self.resigned || self.over())
    }
    fn resign(&mut self) {
        if self.rev || self.ended() {
            return;
        }
        self.bump();
        (self.resigned, self.sel, self.promo, self.drag, self.ebest) =
            (true, None, None, false, None);
        self.play(4);
        self.finish();
    }
    /// Keeps the PGN of the game just played, so it survives switching to review.
    fn finish(&mut self) {
        if self.mv.is_empty() || !self.ended() {
            return;
        }
        let p = self.boards.last().unwrap();
        let winner = if self.resigned {
            Some(!self.my())
        } else if p.is_checkmate() {
            Some(!p.turn())
        } else {
            None
        };
        let result = match winner {
            Some(Color::White) => "1-0",
            Some(Color::Black) => "0-1",
            None => "1/2-1/2",
        };
        let elo = if self.duel {
            [Some(self.elo), Some(self.elo_b)]
        } else if self.white {
            [None, Some(self.elo)]
        } else {
            [Some(self.elo), None]
        };
        self.game_pgn = to_pgn(&self.boards[0], &self.sans, result, elo, &today());
    }
    fn review_game(&mut self) {
        if self.mv.is_empty() {
            self.err = "No moves to review".into();
            return;
        }
        self.bump();
        (self.rev, self.ply, self.sel, self.promo, self.drag, self.sc) =
            (true, 0, None, None, false, true);
        (self.quiz, self.review_cancelled) = (false, false);
        (self.an, self.cls, self.acc, self.prog) = (
            vec![None; self.boards.len()],
            vec![None; self.mv.len()],
            vec![None; self.mv.len()],
            0,
        );
        self.err.clear();
        self.note.clear();
        self.review();
    }
    fn load_fen(&mut self, s: &str) {
        match Fen::from_ascii(s.trim().as_bytes())
            .ok()
            .and_then(|f| f.into_position::<Chess>(CastlingMode::Standard).ok())
        {
            Some(p) => {
                self.white = p.turn() == Color::White;
                self.new_game(p);
                self.note = "FEN loaded".into();
            }
            None => self.err = "Invalid or illegal FEN".into(),
        }
    }
    fn undo(&mut self) {
        let Some(n) = takeback(&self.boards, self.my()) else {
            return;
        };
        self.bump();
        self.boards.truncate(n + 1);
        self.mv.truncate(n);
        self.sans.truncate(n);
        (
            self.sel,
            self.promo,
            self.drag,
            self.ebest,
            self.resigned,
            self.draw,
            self.sc,
        ) = (None, None, false, None, false, false, true);
        self.game_pgn.clear();
        self.kick();
    }
    fn play_from_here(&mut self) {
        let p = self.cur().clone();
        (self.duel, self.white) = (false, p.turn() == Color::White);
        self.new_game(p);
    }
    fn retry_mistake(&mut self) {
        // while a puzzle is open, the button skips to the next one
        let Some(i) = next_mistake(&self.cls, self.ply + usize::from(self.quiz)) else {
            return;
        };
        (
            self.ply, self.quiz, self.sel, self.promo, self.drag, self.sc,
        ) = (i, true, None, None, false, true);
        self.flip = self.boards[i].turn() == Color::Black;
        self.note = format!("You played {}. Find the best move.", self.sans[i]);
    }
    fn guess(&mut self, m: Move) {
        self.sel = None;
        if self.an[self.ply].as_ref().and_then(|a| a.best.as_deref()) == Some(us(&m).as_str()) {
            self.quiz = false;
            self.note = "Correct!".into();
        } else {
            self.note = "Not the best move, try again.".into();
        }
    }
    fn load_text(&mut self, s: &str) {
        if Fen::from_ascii(s.trim().as_bytes()).is_ok() {
            return self.load_fen(s);
        }
        if self.open_pgn(s.trim().as_bytes()) {
            self.review()
        }
    }
    fn push_move(&mut self, m: Move) {
        if self.rev {
            return self.guess(m);
        }
        let p = self.cur().clone();
        let Ok(n) = p.clone().play(&m) else { return };
        self.sans
            .push(SanPlus::from_move(p.clone(), &m).to_string());
        self.play(kind(&p, &m, &n));
        self.boards.push(n);
        self.mv.push(m);
        let l = self.boards.last().unwrap();
        let k = key(l);
        self.draw = l.halfmoves() >= 100 || self.boards.iter().filter(|x| key(x) == k).count() >= 3;
        (self.sel, self.thinking, self.ebest, self.sc) = (None, false, None, true);
        self.finish();
        self.kick();
    }
    fn try_move(&mut self, f: Square, t: Square) {
        let ms: Vec<Move> = self
            .cur()
            .legal_moves()
            .iter()
            .filter(|m| {
                let x = ft(m);
                x.0 == f && x.1 == t
            })
            .cloned()
            .collect();
        match ms.len() {
            0 => {}
            1 => self.push_move(ms[0].clone()),
            _ => self.promo = Some((f, t)),
        }
    }
    fn tg(&self, s: Square) -> Vec<Square> {
        self.cur()
            .legal_moves()
            .iter()
            .map(ft)
            .filter(|x| x.0 == s)
            .map(|x| x.1)
            .collect()
    }
    fn own(&self, s: Square) -> bool {
        self.cur().board().color_at(s) == Some(self.cur().turn())
    }
    fn toggle_arrow(&mut self) {
        if self.rev {
            self.arrow2 = !self.arrow2
        } else {
            self.hint = !self.hint
        }
    }

    fn load_pgn(&mut self, d: &[u8]) {
        if self.open_pgn(d) {
            self.review()
        }
    }
    /// Puts the game on the board in review mode, without analysis.
    fn open_pgn(&mut self, d: &[u8]) -> bool {
        let (boards, mv) = read_pgn(d);
        if mv.is_empty() {
            self.err = "No playable game found in PGN".into();
            return false;
        }
        self.bump();
        self.sans = (0..mv.len())
            .map(|i| SanPlus::from_move(boards[i].clone(), &mv[i]).to_string())
            .collect();
        (
            self.boards,
            self.mv,
            self.rev,
            self.ply,
            self.flip,
            self.sel,
            self.promo,
            self.sc,
        ) = (boards, mv, true, 0, false, None, None, true);
        (self.an, self.cls, self.acc, self.prog) = (
            vec![None; self.boards.len()],
            vec![None; self.mv.len()],
            vec![None; self.mv.len()],
            0,
        );
        self.err.clear();
        self.note.clear();
        self.game_pgn.clear();
        self.quiz = false;
        self.review_cancelled = false;
        true
    }
    fn load_immortal(&mut self) {
        if !self.open_pgn(IMMORTAL_PGN) {
            return;
        }
        self.an = immortal_eval().into_iter().map(Some).collect();
        for i in 0..self.mv.len() {
            self.classify(i)
        }
        self.prog = self.boards.len();
        self.note = "SefaBurnaz1082 vs Azami - 1-0".into();
    }
    fn review(&mut self) {
        if !self.ready {
            self.err = "Analysis starts once Stockfish is loaded".into();
            return;
        }
        self.prog = 0;
        self.review_cancelled = false;
        let depth = if self.deep { 22 } else { 14 };
        self.eng.send(Job::Review(
            self.gen,
            self.boards.iter().map(fen).collect(),
            depth,
        ));
    }
    fn cancel_review(&mut self) {
        self.bump();
        self.review_cancelled = true;
        self.note = "Analysis cancelled".into();
    }
    /// Win% and centipawn loss for the side that played move `i`.
    fn loss(&self, i: usize) -> Option<MoveLoss> {
        let (a, b) = (self.an.get(i)?.as_ref()?, self.an.get(i + 1)?.as_ref()?);
        let sg = if self.boards[i].turn() == Color::White {
            1.
        } else {
            -1.
        };
        let (bf, af) = (win_pct(a.cp as f64 * sg), win_pct(b.cp as f64 * sg));
        Some(MoveLoss {
            before: bf,
            after: af,
            win_loss: (bf - af).max(0.),
        })
    }
    fn classify(&mut self, i: usize) {
        let Some(scored) = self.loss(i) else { return };
        let MoveLoss {
            before: bf,
            after: af,
            win_loss,
        } = scored;
        let (a, bd, m) = (self.an[i].as_ref().unwrap(), &self.boards[i], &self.mv[i]);
        let sg = if bd.turn() == Color::White { 1. } else { -1. };
        let best = a.best.as_deref() == Some(us(m).as_str());
        let recapture = m.is_capture()
            && i.checked_sub(1)
                .is_some_and(|j| self.mv[j].is_capture() && ft(&self.mv[j]).1 == ft(m).1);
        let previous_mistake = i
            .checked_sub(1)
            .and_then(|j| self.cls[j])
            .is_some_and(|c| (7..=9).contains(&c));
        // no opening book: early, balanced, near-perfect moves that follow book moves
        let book = i < BOOK_PLIES
            && opening(&self.sans).is_some()
            && win_loss <= 2.
            && (40. ..=60.).contains(&bf);
        let second_best_gap = a.cp2.map(|c2| bf - win_pct(c2 as f64 * sg));
        let missed = !best
            && (a.mate.is_some_and(|mate| mate as f64 * sg > 0.0)
                || previous_mistake && win_loss > 2.0);
        let c = if book {
            BOOK_CLASS
        } else if best
            && win_loss <= 2.0
            && bf >= 45.0
            && af >= 45.0
            && sac(bd, m, i.checked_sub(1).map(|j| ft(&self.mv[j]).1))
        {
            0
        } else if best
            && (second_best_gap.is_some_and(|gap| gap >= 16.8) || bf < 70.0 && af >= 80.0)
            && bf < 93.0
            && af >= 55.0
            && !recapture
            && bd.legal_moves().len() > 2
        {
            1
        } else if missed {
            7
        } else {
            loss_class(win_loss, best)
        };
        let c = if matches!(c, 4 | 6)
            && tricky(
                bd,
                m,
                i.checked_sub(1).map(|j| ft(&self.mv[j]).1),
                a.best.as_deref(),
            ) {
            10
        } else {
            c
        };
        (self.acc[i], self.cls[i]) = (
            Some(if c == BOOK_CLASS {
                100.0
            } else {
                move_accuracy(win_loss)
            }),
            Some(c),
        );
    }
    /// Win-chance graph; click or drag to jump to a move.
    fn graph(&mut self, ui: &mut Ui) {
        let (r, resp) =
            ui.allocate_exact_size(vec2(ui.available_width(), 70.), Sense::click_and_drag());
        let n = (self.boards.len() - 1).max(1);
        let x = |k: usize| r.min.x + r.width() * k as f32 / n as f32;
        let p = ui.painter_at(r);
        p.rect_filled(r, 3., Color32::from_rgb(64, 61, 57));
        let pts: Vec<(f32, f32)> = self
            .an
            .iter()
            .enumerate()
            .filter_map(|(k, a)| {
                a.as_ref().map(|a| {
                    (
                        x(k),
                        r.max.y - r.height() * win_pct(a.cp as f64) as f32 / 100.,
                    )
                })
            })
            .collect();
        for w in pts.windows(2) {
            p.add(Shape::convex_polygon(
                vec![
                    pos2(w[0].0, r.max.y),
                    pos2(w[0].0, w[0].1),
                    pos2(w[1].0, w[1].1),
                    pos2(w[1].0, r.max.y),
                ],
                Color32::from_gray(240),
                Stroke::NONE,
            ));
        }
        for (i, class) in self.cls.iter().enumerate() {
            if let Some(c) = *class {
                if c >= 6 {
                    if let Some(a) = self.an.get(i + 1).and_then(Option::as_ref) {
                        p.circle_filled(
                            pos2(
                                x(i + 1),
                                r.max.y - r.height() * win_pct(a.cp as f64) as f32 / 100.,
                            ),
                            4.,
                            CLS[c].1,
                        );
                    }
                }
            }
        }
        p.hline(
            r.x_range(),
            r.center().y,
            Stroke::new(1.0_f32, Color32::from_gray(120)),
        );
        p.vline(
            x(self.ply),
            r.y_range(),
            Stroke::new(2.0_f32, Color32::from_rgb(246, 200, 50)),
        );
        if resp.clicked() || resp.dragged() {
            if let Some(q) = resp.interact_pointer_pos() {
                self.set_ply(
                    (((q.x - r.min.x) / r.width()).clamp(0., 1.) * n as f32).round() as usize,
                )
            }
        }
    }
    fn accu(&self, c: Color) -> Option<f64> {
        let v: Vec<f64> = (0..self.acc.len())
            .filter(|&i| self.boards[i].turn() == c)
            .filter_map(|i| self.acc[i])
            .collect();
        caps2_accuracy(&v)
    }
    fn set_ply(&mut self, n: usize) {
        let n = n.min(self.mv.len());
        if n != self.ply {
            if self.quiz || self.note == "Correct!" {
                self.note.clear()
            }
            (
                self.ply, self.sc, self.quiz, self.sel, self.promo, self.drag,
            ) = (n, true, false, None, None, false);
            if n > 0 {
                self.play(kind(&self.boards[n - 1], &self.mv[n - 1], &self.boards[n]))
            }
        }
    }
    fn best_san(&self, i: usize) -> String {
        self.an[i]
            .as_ref()
            .and_then(|a| a.best.as_ref())
            .and_then(|u| Uci::from_str(u).ok())
            .and_then(|u| u.to_move(&self.boards[i]).ok())
            .map_or(String::new(), |m| {
                SanPlus::from_move(self.boards[i].clone(), &m).to_string()
            })
    }
    fn poll(&mut self) {
        if let Ok(d) = self.pgn_rx.try_recv() {
            self.load_pgn(&d)
        }
        for e in self.eng.poll() {
            match e {
                Ev::Ready(n) => {
                    (self.ready, self.loading, self.ename) = (true, false, n);
                    if self.rev && self.prog < self.boards.len() && !self.review_cancelled {
                        self.review()
                    } else {
                        self.kick()
                    }
                }
                Ev::Err(s) => {
                    (self.err, self.loading, self.thinking, self.ready) = (s, false, false, false)
                }
                Ev::Eval(g, a) if g == self.gen && !self.rev => {
                    (self.eval, self.ebest) = (Some((a.cp, a.mate)), a.best)
                }
                Ev::Move(g, m) if g == self.gen && !self.rev => {
                    self.thinking = false;
                    if let Some(m) = Uci::from_str(&m)
                        .ok()
                        .and_then(|u| u.to_move(self.cur()).ok())
                    {
                        self.push_move(m)
                    }
                }
                Ev::An(g, i, a) if g == self.gen && self.rev => {
                    self.an[i] = Some(a);
                    self.prog = i + 1;
                    if i > 0 {
                        self.classify(i - 1)
                    }
                }
                _ => {}
            }
        }
    }
    fn ev(&self) -> Option<(i32, Option<i32>)> {
        if self.rev {
            self.an[self.ply].as_ref().map(|a| (a.cp, a.mate))
        } else {
            self.eval
        }
    }
    fn status(&self) -> String {
        let p = self.cur();
        let s = if self.rev {
            format!("Review - move {}/{}", self.ply, self.mv.len())
        } else if self.resigned {
            format!(
                "You resigned - {} wins",
                if self.white { "Black" } else { "White" }
            )
        } else if p.is_checkmate() {
            format!(
                "Checkmate - {} wins",
                if p.turn() == Color::White {
                    "Black"
                } else {
                    "White"
                }
            )
        } else if self.over() {
            "Draw".into()
        } else if !self.ready {
            if self.loading {
                "Loading Stockfish...".into()
            } else {
                "Engine unavailable - reload the page".into()
            }
        } else if self.thinking {
            if self.duel {
                format!(
                    "{} ({}) is thinking...",
                    if p.turn() == Color::White {
                        "White"
                    } else {
                        "Black"
                    },
                    self.elo_now()
                )
            } else {
                "Stockfish is thinking...".into()
            }
        } else if p.turn() == self.my() {
            "Your move".into()
        } else {
            "Waiting for Stockfish...".into()
        };
        match self.ev() {
            Some((c, m)) => format!("{s}   [{}]", etext(c, m)),
            None => s,
        }
    }
    fn caps_row(&self, ui: &mut Ui, c: Color) {
        let (b, o) = (self.cur().board(), !c);
        ui.horizontal(|ui| {
            ui.add_space(34.);
            let t: String = caps(b, o).into_iter().map(glyph).collect();
            ui.label(RichText::new(t).font(pf(20.)).color(Color32::from_gray(
                match (o == Color::White, ui.visuals().dark_mode) {
                    (true, true) => 235,
                    (true, false) => 150,
                    (false, true) => 120,
                    (false, false) => 40,
                },
            )));
            let d = mat(b, c) - mat(b, o);
            if d > 0 {
                ui.label(format!("+{d}"));
            }
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &Context, _: &mut eframe::Frame) {
        self.poll();
        let cfg = format!(
            "{},{},{},{},{}",
            self.elo,
            if self.white { "w" } else { "b" },
            if self.mute { "m" } else { "u" },
            if self.light { "l" } else { "d" },
            if self.deep { "deep" } else { "quick" }
        );
        if cfg != self.cfg {
            if let Some(x) = storage() {
                let _ = x.set_item(KEY, &cfg);
            }
            self.cfg = cfg;
        }
        if !ctx.wants_keyboard_input() {
            let k = ctx.input(|i| {
                [
                    Key::F,
                    Key::M,
                    Key::H,
                    Key::Escape,
                    Key::ArrowLeft,
                    Key::ArrowRight,
                    Key::Home,
                    Key::End,
                ]
                .map(|k| i.key_pressed(k))
            });
            if k[0] {
                self.flip = !self.flip
            }
            if k[1] {
                self.mute = !self.mute
            }
            if k[2] {
                self.toggle_arrow()
            }
            if k[3] {
                (self.sel, self.promo, self.drag) = (None, None, false)
            }
            if self.rev {
                if k[4] && self.ply > 0 {
                    self.set_ply(self.ply - 1)
                }
                if k[5] {
                    self.set_ply(self.ply + 1)
                }
                if k[6] {
                    self.set_ply(0)
                }
                if k[7] {
                    self.set_ply(self.mv.len())
                }
            }
        }
        TopBottomPanel::bottom("b").show(ctx, |ui| {
            if !self.err.is_empty() {
                ui.colored_label(Color32::from_rgb(230, 100, 90), &self.err);
            } else {
                ui.colored_label(Color32::from_rgb(150, 210, 120), &self.note);
            }
        });
        SidePanel::right("p").exact_width(290.).show(ctx, |ui| {
            ui.heading("Chess Studio");
            ui.label(
                RichText::new(if self.ready {
                    self.ename.as_str()
                } else if self.loading {
                    "Loading engine…"
                } else {
                    "No engine"
                })
                .weak(),
            );
            if self.duel {
                ui.add(Slider::new(&mut self.elo, 1320..=3190).text("White ELO"));
                ui.add(Slider::new(&mut self.elo_b, 1320..=3190).text("Black ELO"));
            } else {
                ui.add(Slider::new(&mut self.elo, 1320..=3190).text("ELO"));
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!self.duel, SelectableLabel::new(self.white, "Play White"))
                    .clicked()
                {
                    self.white = true;
                    self.new_game(Chess::default())
                }
                if ui
                    .add_enabled(!self.duel, SelectableLabel::new(!self.white, "Play Black"))
                    .clicked()
                {
                    self.white = false;
                    self.new_game(Chess::default())
                }
            });
            if ui.selectable_label(self.duel, "SF vs SF Duel").clicked() {
                self.duel = !self.duel;
                self.new_game(Chess::default())
            }
            ui.horizontal(|ui| {
                ui.label("Review depth");
                if ui.selectable_label(!self.deep, "Quick").clicked() {
                    self.deep = false
                }
                if ui.selectable_label(self.deep, "Deep").clicked() {
                    self.deep = true
                }
            });
            ui.horizontal(|ui| {
                if ui.button("New Game").clicked() {
                    self.new_game(Chess::default())
                }
                if ui.button("Flip Board (F)").clicked() {
                    self.flip = !self.flip
                }
                if ui
                    .button(if self.light {
                        "Dark Theme"
                    } else {
                        "Light Theme"
                    })
                    .clicked()
                {
                    self.light = !self.light;
                    ui.ctx().set_theme(if self.light {
                        Theme::Light
                    } else {
                        Theme::Dark
                    });
                }
            });
            if ui.button("Load PGN & Analyze…").clicked() {
                let (tx, ctx) = (self.pgn_tx.clone(), ui.ctx().clone());
                wasm_bindgen_futures::spawn_local(async move {
                    if let Some(f) = rfd::AsyncFileDialog::new()
                        .add_filter("PGN", &["pgn"])
                        .pick_file()
                        .await
                    {
                        let _ = tx.send(f.read().await);
                        ctx.request_repaint();
                    }
                });
            }
            if ui
                .button(
                    RichText::new("★ Sefanın ölümsüz maçını incele").color(if self.light {
                        Color32::from_rgb(150, 110, 0)
                    } else {
                        Color32::from_rgb(240, 205, 70)
                    }),
                )
                .clicked()
            {
                self.load_immortal()
            }
            ui.horizontal(|ui| {
                if ui.button("Copy FEN").clicked() {
                    let f = fen(self.cur());
                    ui.ctx().copy_text(f);
                    self.note = "FEN copied to clipboard".into();
                }
                if ui.button("Paste FEN / PGN…").clicked() {
                    self.fen_dlg = Some(String::new())
                }
            });
            ui.horizontal(|ui| {
                if ui
                    .selectable_label(
                        !self.mute,
                        if self.mute {
                            "Sound: Off (M)"
                        } else {
                            "Sound: On (M)"
                        },
                    )
                    .clicked()
                {
                    self.mute = !self.mute
                }
                let l = if self.rev {
                    if self.arrow2 {
                        "Suggested move: played-position"
                    } else {
                        "Suggested move: current-position"
                    }
                } else if self.hint {
                    "Hint: On (H)"
                } else {
                    "Hint: Off (H)"
                };
                if ui.selectable_label(self.hint && !self.rev, l).clicked() {
                    self.toggle_arrow()
                }
            });
            ui.separator();
            if self.rev {
                let n = self.boards.len();
                if self.prog < n && !self.review_cancelled {
                    ui.horizontal(|ui| {
                        ui.add(
                            ProgressBar::new(self.prog as f32 / n as f32)
                                .text(format!("Analyzing {}/{}", self.prog, n)),
                        );
                        if ui.small_button("Cancel").clicked() {
                            self.cancel_review()
                        }
                    });
                } else if self.review_cancelled {
                    ui.label("Analysis cancelled");
                } else {
                    ui.label("Analysis complete");
                }
                if self.ply > 0 {
                    let i = self.ply - 1;
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!(
                                "{}{} {}",
                                self.boards[i].fullmoves(),
                                if self.boards[i].turn() == Color::White {
                                    "."
                                } else {
                                    "..."
                                },
                                self.sans[i]
                            ))
                            .size(15.),
                        );
                        if let Some(&Some(c)) = self.cls.get(i) {
                            ui.label(
                                RichText::new(format!("{}  {}", CLS[c].0, CLS[c].2))
                                    .font(pf(15.))
                                    .color(CLS[c].1),
                            );
                        }
                    });
                    if let Some(&Some(c)) = self.cls.get(i) {
                        if c >= 6
                            && self.an[i].as_ref().and_then(|a| a.best.as_deref())
                                != Some(us(&self.mv[i]).as_str())
                        {
                            ui.colored_label(
                                Color32::from_rgb(150, 210, 120),
                                format!("Best was: {}", self.best_san(i)),
                            );
                        }
                    }
                }
                ui.horizontal(|ui| {
                    if next_mistake(&self.cls, 0).is_some() && ui.button("Retry Mistakes").clicked()
                    {
                        self.retry_mistake()
                    }
                    if !self.cur().is_game_over() && ui.button("Play From Here").clicked() {
                        self.play_from_here()
                    }
                });
                let f = |c| self.accu(c).map_or("-".to_string(), |a| format!("{a:.1}%"));
                ui.horizontal(|ui| {
                    for (c, l) in [(Color::White, "White"), (Color::Black, "Black")] {
                        ui.vertical(|ui| {
                            ui.label(l);
                            ui.label(RichText::new(f(c)).size(24.).strong());
                            if let Some(a) = self.accu(c) {
                                ui.weak(format!("Game rating ~{}", game_rating(a)));
                            }
                        });
                        ui.add_space(24.);
                    }
                });
                ui.weak(opening(&self.sans).map_or_else(
                    || "Opening: —".into(),
                    |(eco, name)| format!("Opening: {name} ({eco})"),
                ));
                self.graph(ui);
                Grid::new("cls")
                    .num_columns(3)
                    .spacing([18., 2.])
                    .show(ui, |ui| {
                        ui.label("");
                        ui.label("White");
                        ui.label("Black");
                        ui.end_row();
                        for (k, c) in CLS.iter().enumerate() {
                            ui.label(
                                RichText::new(format!("{} {}", c.0, c.2))
                                    .font(pf(13.))
                                    .color(c.1),
                            );
                            for w in [Color::White, Color::Black] {
                                ui.label(
                                    (0..self.cls.len())
                                        .filter(|&i| {
                                            self.cls[i] == Some(k) && self.boards[i].turn() == w
                                        })
                                        .count()
                                        .to_string(),
                                );
                            }
                            ui.end_row();
                        }
                    });
            } else if self.duel {
                ui.label(format!(
                    "Stockfish {} vs Stockfish {}",
                    self.elo, self.elo_b
                ));
                if self.ended() && !self.mv.is_empty() && ui.button("Review Game").clicked() {
                    self.review_game()
                }
            } else {
                ui.label(format!(
                    "You play {}",
                    if self.white { "White" } else { "Black" }
                ));
                ui.weak("Drag or click a piece");
                if takeback(&self.boards, self.my()).is_some() && ui.button("Undo").clicked() {
                    self.undo()
                }
                if self.ended() {
                    if !self.mv.is_empty() && ui.button("Review Game").clicked() {
                        self.review_game()
                    }
                } else if ui.button("Resign").clicked() {
                    self.resign()
                }
            }
            if !self.game_pgn.is_empty() && ui.button("Download PGN").clicked() {
                let pgn = self.game_pgn.clone();
                wasm_bindgen_futures::spawn_local(async move {
                    if let Some(f) = rfd::AsyncFileDialog::new()
                        .set_file_name("chess-studio.pgn")
                        .save_file()
                        .await
                    {
                        let _ = f.write(pgn.as_bytes()).await;
                    }
                });
            }
            ui.separator();
            let (n, off) = (
                self.mv.len(),
                if self.boards[0].turn() == Color::White {
                    0
                } else {
                    1
                },
            );
            let cur = if self.rev {
                self.ply as isize - 1
            } else {
                n as isize - 1
            };
            let start = self.boards[0].fullmoves().get() as usize;
            let mut goto = None;
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for r in 0..(n + off).div_ceil(2) {
                        ui.horizontal(|ui| {
                            ui.label(format!("{}.", start + r));
                            for c in 0..2 {
                                let k = (r * 2 + c) as isize - off as isize;
                                if k < 0 {
                                    ui.add_space(60.);
                                    continue;
                                }
                                if k >= n as isize {
                                    continue;
                                }
                                let k = k as usize;
                                let rs = ui.selectable_label(k as isize == cur, &self.sans[k]);
                                if let Some(&Some(ci)) = self.cls.get(k) {
                                    ui.label(
                                        RichText::new(CLS[ci].0).font(pf(13.)).color(CLS[ci].1),
                                    );
                                }
                                if self.rev {
                                    if let Some(a) = self.an.get(k + 1).and_then(Option::as_ref) {
                                        ui.weak(etext(a.cp, a.mate));
                                    }
                                }
                                if self.rev && rs.clicked() {
                                    goto = Some(k + 1)
                                }
                                if self.sc && k as isize == cur {
                                    rs.scroll_to_me(None)
                                }
                            }
                        });
                    }
                });
            self.sc = false;
            if let Some(p) = goto {
                self.set_ply(p)
            }
        });
        CentralPanel::default().show(ctx, |ui| {
            let a = ui.available_size();
            let sq = ((a.x - 50.).min(a.y - 100.) / 8.).floor().max(20.);
            ui.label(RichText::new(self.status()).size(16.));
            self.caps_row(
                ui,
                if self.flip {
                    Color::White
                } else {
                    Color::Black
                },
            );
            ui.horizontal(|ui| {
                let (bar, _) = ui.allocate_exact_size(vec2(26., 8. * sq), Sense::hover());
                let (r, resp) =
                    ui.allocate_exact_size(vec2(8. * sq, 8. * sq), Sense::click_and_drag());
                let tgt = self.ev().map_or(50., |(c, _)| win_pct(c as f64) as f32);
                self.bar += (tgt - self.bar) * 0.15;
                if (tgt - self.bar).abs() > 0.1 {
                    ctx.request_repaint()
                }
                let p = ui.painter();
                p.rect_filled(bar, 0., Color32::from_rgb(64, 61, 57));
                let wh = bar.height() * self.bar / 100.;
                p.rect_filled(
                    if self.flip {
                        Rect::from_min_size(bar.min, vec2(26., wh))
                    } else {
                        Rect::from_min_size(pos2(bar.min.x, bar.max.y - wh), vec2(26., wh))
                    },
                    0.,
                    Color32::from_gray(235),
                );
                if let Some((c, m)) = self.ev() {
                    let bot = (c >= 0) != self.flip;
                    p.text(
                        pos2(
                            bar.center().x,
                            if bot { bar.max.y - 2. } else { bar.min.y + 2. },
                        ),
                        if bot {
                            Align2::CENTER_BOTTOM
                        } else {
                            Align2::CENTER_TOP
                        },
                        etext(c, m).trim_start_matches(['+', '-']),
                        FontId::proportional(10.),
                        Color32::from_gray(if c >= 0 { 40 } else { 235 }),
                    );
                }
                // geometry
                let flip = self.flip;
                let cell = move |s: Square| {
                    let (f, k) = (u32::from(s) % 8, u32::from(s) / 8);
                    if flip {
                        (7 - f, k)
                    } else {
                        (f, 7 - k)
                    }
                };
                let xy = move |s: Square| {
                    let (c, w) = cell(s);
                    r.min + vec2(c as f32 * sq, w as f32 * sq)
                };
                let cen = move |s: Square| xy(s) + vec2(sq / 2., sq / 2.);
                let sqat = move |q: Pos2| -> Option<Square> {
                    if !r.contains(q) {
                        return None;
                    }
                    let (c, w) = (
                        (((q.x - r.min.x) / sq) as u32).min(7),
                        (((q.y - r.min.y) / sq) as u32).min(7),
                    );
                    let (f, k) = if flip { (7 - c, w) } else { (c, 7 - w) };
                    Some(Square::new(k * 8 + f))
                };
                // input
                let can = (self.quiz
                    || (!self.duel
                        && !self.rev
                        && !self.resigned
                        && self.cur().turn() == self.my()
                        && !self.thinking))
                    && !self.cur().is_game_over()
                    && self.promo.is_none();
                let q = resp.interact_pointer_pos().and_then(sqat);
                if can {
                    if resp.drag_started() {
                        if let Some(q) = q {
                            if self.own(q) {
                                self.sel = Some(q);
                                self.drag = true
                            }
                        }
                    }
                    if resp.drag_stopped() {
                        if let (true, Some(s), Some(q)) = (self.drag, self.sel, q) {
                            if q != s {
                                self.try_move(s, q);
                                self.sel = None
                            }
                        }
                        self.drag = false;
                    }
                    if resp.clicked() {
                        if let Some(q) = q {
                            match self.sel {
                                Some(s) if self.tg(s).contains(&q) => self.try_move(s, q),
                                _ => self.sel = if self.own(q) { Some(q) } else { None },
                            }
                        }
                    }
                }
                // draw board
                let pos = self.cur().clone();
                let last = {
                    let n = if self.rev { self.ply } else { self.mv.len() };
                    n.checked_sub(1).map(|i| {
                        let x = ft(&self.mv[i]);
                        (x.0, x.1)
                    })
                };
                let chk = if pos.is_check() {
                    pos.board().king_of(pos.turn())
                } else {
                    None
                };
                let hide = if self.drag { self.sel } else { None };
                let p = ui.painter_at(r);
                if self.rev && self.ply > 0 {
                    let (from, to, _) = ft(&self.mv[self.ply - 1]);
                    p.arrow(
                        cen(from),
                        cen(to) - cen(from),
                        Stroke::new(sq / 9., Color32::from_rgba_unmultiplied(235, 170, 45, 180)),
                    );
                }
                for i in 0..64u32 {
                    let s = Square::new(i);
                    let (f, k) = (i % 8, i / 8);
                    let rc = Rect::from_min_size(xy(s), vec2(sq, sq));
                    p.rect_filled(rc, 0., if (f + k) % 2 == 1 { LIGHT } else { DARK });
                    if last.is_some_and(|(a, b)| s == a || s == b) {
                        p.rect_filled(rc, 0., Color32::from_rgba_unmultiplied(255, 255, 51, 110));
                    }
                    if Some(s) == self.sel && (!self.rev || self.quiz) {
                        p.rect_filled(rc, 0., Color32::from_rgba_unmultiplied(255, 255, 51, 130));
                    }
                    if Some(s) == chk {
                        p.rect_filled(rc, 0., Color32::from_rgba_unmultiplied(255, 30, 30, 140));
                    }
                    let (c, w) = cell(s);
                    let lc = if (f + k) % 2 == 1 { DARK } else { LIGHT };
                    if w == 7 {
                        p.text(
                            rc.right_bottom() - vec2(3., 2.),
                            Align2::RIGHT_BOTTOM,
                            (b'a' + f as u8) as char,
                            FontId::proportional(12.),
                            lc,
                        );
                    }
                    if c == 0 {
                        p.text(
                            rc.left_top() + vec2(3., 2.),
                            Align2::LEFT_TOP,
                            k + 1,
                            FontId::proportional(12.),
                            lc,
                        );
                    }
                    if let Some(pc) = pos.board().piece_at(s) {
                        if Some(s) != hide {
                            piece(&p, rc.center() + vec2(0., 2.), sq * 0.78, pc)
                        }
                    }
                }
                if let (true, Some(s)) = (!self.rev || self.quiz, self.sel) {
                    for t in self.tg(s) {
                        if pos.board().piece_at(t).is_some() {
                            p.circle_stroke(
                                cen(t),
                                sq / 2. - 3.,
                                Stroke::new(6f32, Color32::from_black_alpha(70)),
                            );
                        } else {
                            p.circle_filled(cen(t), sq / 6., Color32::from_black_alpha(70));
                        }
                    }
                }
                let arrow = if self.quiz {
                    None
                } else if self.rev {
                    (if self.arrow2 {
                        self.ply.checked_sub(1).and_then(|i| self.an[i].as_ref())
                    } else {
                        self.an[self.ply].as_ref()
                    })
                    .and_then(|a| a.best.clone())
                } else if self.hint && pos.turn() == self.my() && self.promo.is_none() {
                    self.ebest.clone()
                } else {
                    None
                };
                if let Some(u) = arrow.filter(|u| u.len() >= 4) {
                    if let (Ok(a), Ok(b)) = (
                        Square::from_ascii(&u.as_bytes()[0..2]),
                        Square::from_ascii(&u.as_bytes()[2..4]),
                    ) {
                        p.arrow(
                            cen(a),
                            cen(b) - cen(a),
                            Stroke::new(
                                sq / 7.,
                                Color32::from_rgba_unmultiplied(110, 190, 80, 190),
                            ),
                        );
                    }
                }
                if self.rev && self.ply > 0 {
                    if let Some(Some(c)) = self.cls.get(self.ply - 1) {
                        let ctr = xy(ft(&self.mv[self.ply - 1]).1) + vec2(sq - 13., 13.);
                        p.circle_filled(ctr, 12., Color32::WHITE);
                        p.circle_filled(ctr, 10., CLS[*c].1);
                        p.text(
                            ctr,
                            Align2::CENTER_CENTER,
                            CLS[*c].0,
                            pf(14.),
                            Color32::WHITE,
                        );
                    }
                }
                if let (true, Some(s), Some(q)) = (self.drag, self.sel, ctx.pointer_latest_pos()) {
                    if let Some(pc) = pos.board().piece_at(s) {
                        piece(
                            &ctx.layer_painter(LayerId::new(Order::Foreground, Id::new("drag"))),
                            q,
                            sq * 0.78,
                            pc,
                        )
                    }
                }
            });
            self.caps_row(
                ui,
                if self.flip {
                    Color::Black
                } else {
                    Color::White
                },
            );
        });
        if let Some((f, t)) = self.promo {
            let mut pick = None;
            Window::new("Promote to")
                .collapsible(false)
                .resizable(false)
                .anchor(Align2::CENTER_CENTER, [0., 0.])
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        for r in [Role::Queen, Role::Rook, Role::Bishop, Role::Knight] {
                            if ui
                                .button(RichText::new(glyph(r).to_string()).font(pf(40.)))
                                .clicked()
                            {
                                pick = Some(r)
                            }
                        }
                    });
                });
            if let Some(r) = pick {
                self.promo = None;
                if let Some(m) = self
                    .cur()
                    .legal_moves()
                    .iter()
                    .find(|m| ft(m) == (f, t, Some(r)))
                    .cloned()
                {
                    self.push_move(m)
                }
            }
        }
        if let Some(mut s) = self.fen_dlg.take() {
            let (mut open, mut go) = (true, false);
            Window::new("Paste FEN or PGN")
                .open(&mut open)
                .collapsible(false)
                .show(ctx, |ui| {
                    ScrollArea::vertical().max_height(200.).show(ui, |ui| {
                        ui.add(
                            TextEdit::multiline(&mut s)
                                .desired_width(420.)
                                .desired_rows(6),
                        )
                    });
                    go = ui.button("Load").clicked();
                });
            if go {
                self.load_text(&s)
            } else if open {
                self.fen_dlg = Some(s)
            }
        }
    }
}

#[cfg(target_arch = "wasm32")]
fn main() {
    wasm_bindgen_futures::spawn_local(async {
        let canvas = web_sys::window()
            .and_then(|w| w.document())
            .and_then(|d| d.get_element_by_id("app"))
            .and_then(|e| e.dyn_into::<web_sys::HtmlCanvasElement>().ok())
            .expect("no #app canvas");
        eframe::WebRunner::new()
            .start(
                canvas,
                Default::default(),
                Box::new(|cc| Ok(Box::new(App::new(cc)))),
            )
            .await
            .expect("cannot start");
    });
}

#[cfg(not(target_arch = "wasm32"))]
fn main() {}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn move_accuracy_softens_small_losses_and_amplifies_large_ones() {
        let accuracy = |loss: f64| (103.1668 * (-0.04354 * loss).exp() - 3.1669).clamp(0.0, 100.0);
        assert_eq!(move_accuracy(4.0), accuracy(4.0));
        assert_eq!(move_accuracy(8.0), accuracy(8.0));
        assert_eq!(move_accuracy(12.0), accuracy(12.0));
        assert_eq!(move_accuracy(200.0), 0.0);
    }
    #[test]
    fn accuracy_blends_arithmetic_and_harmonic_means() {
        let scores = [100.0, 20.0];
        let arithmetic = 60.0;
        let harmonic = 2.0 / (1.0 / 100.0 + 1.0 / 20.0);
        assert_eq!(caps2_accuracy(&[]), None);
        assert!(
            (caps2_accuracy(&scores).unwrap() - (0.50 * arithmetic + 0.50 * harmonic)).abs()
                < 1e-10
        );
        assert!((caps2_accuracy(&[100.0]).unwrap() - 100.0).abs() < 1e-10);
    }
    #[test]
    fn win_percentage_and_classification_thresholds() {
        assert_eq!(win_pct(0.0), 50.0);
        assert!(win_pct(100.0) > win_pct(0.0));
        assert!(win_pct(-100.0) < win_pct(0.0));
        assert_eq!(
            [2.0, 2.01, 5.0, 5.01, 10.0, 10.01, 20.0, 20.01].map(|loss| loss_class(loss, false)),
            [3, 4, 4, 6, 6, 8, 8, 9]
        );
        assert_eq!(loss_class(25.0, true), 2);
    }
    #[test]
    fn opening_names_choose_the_longest_matching_line() {
        let (boards, moves) = read_pgn(b"1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 *");
        let sans: Vec<String> = (0..moves.len())
            .map(|i| SanPlus::from_move(boards[i].clone(), &moves[i]).to_string())
            .collect();
        assert_eq!(opening(&sans), Some(("C60", "Ruy Lopez")));
        assert!(game_rating(100.0) > game_rating(50.0));
    }
    #[test]
    fn pinned_defender_is_not_a_sacrifice() {
        let (boards, mv) = read_pgn(IMMORTAL_PGN);
        let is_sac = |i: usize| sac(&boards[i], &mv[i], Some(ft(&mv[i - 1]).1));
        assert!(!is_sac(64)); // 33.Be6: the g5 knight is pinned to the king
        assert!(is_sac(40) && is_sac(46) && is_sac(58)); // 21.Rxh5, 24.Ndf5+, 30.Nxf7
    }
    #[test]
    fn exported_pgn_loads_back() {
        let (boards, mv) = read_pgn(IMMORTAL_PGN);
        let sans: Vec<String> = (0..mv.len())
            .map(|i| SanPlus::from_move(boards[i].clone(), &mv[i]).to_string())
            .collect();
        let pgn = to_pgn(&boards[0], &sans, "1-0", [None, Some(2600)], "2024.01.01");
        assert!(pgn.contains("[BlackElo \"2600\"]") && pgn.ends_with("46. Qeh5# 1-0\n"));
        assert_eq!(read_pgn(pgn.as_bytes()).1, mv);
        assert!(
            to_pgn(&boards[1], &sans[1..3], "*", [None, Some(1500)], "?")
                .ends_with("1... c5 2. Nc3 *\n")
        );
    }
    #[test]
    fn takeback_and_mistakes() {
        let (boards, _) = read_pgn(b"1. e4 e5 2. Nf3 *");
        assert_eq!(takeback(&boards, Color::White), Some(2));
        assert_eq!(takeback(&boards, Color::Black), Some(1));
        assert_eq!(takeback(&boards[..2], Color::Black), None);
        let cls = [Some(2), Some(9), None, Some(7)];
        assert_eq!(
            (
                next_mistake(&cls, 0),
                next_mistake(&cls, 2),
                next_mistake(&cls, 4)
            ),
            (Some(1), Some(3), Some(1))
        );
        assert_eq!(next_mistake(&[Some(6)], 0), None);
    }
    #[test]
    fn duel_pgn_and_repetition_key() {
        let p = Chess::default();
        let pgn = to_pgn(&p, &[], "1/2-1/2", [Some(3200), Some(3100)], "?");
        assert!(
            pgn.contains("[Event \"Stockfish Duel\"]")
                && pgn.contains("[WhiteElo \"3200\"]")
                && pgn.contains("[BlackElo \"3100\"]")
        );
        let moved: Chess =
            Fen::from_ascii(b"rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 5 9")
                .unwrap()
                .into_position(CastlingMode::Standard)
                .unwrap();
        assert_eq!(key(&p), key(&moved)); // move counters are not part of the position
    }
    #[test]
    fn pgn_with_fen_starts_from_that_position() {
        let start = "4k3/8/8/8/8/8/4P3/4K3 b - - 0 7";
        let p: Chess = Fen::from_ascii(start.as_bytes())
            .unwrap()
            .into_position(CastlingMode::Standard)
            .unwrap();
        let pgn = to_pgn(
            &p,
            &["Kd7".into(), "e4".into()],
            "*",
            [None, Some(1500)],
            "?",
        );
        let (boards, mv) = read_pgn(pgn.as_bytes());
        assert_eq!((fen(&boards[0]), mv.len()), (start.to_string(), 2));
        assert!(read_pgn(b"[FEN \"bozuk\"]\n\n1. e4 *").1.is_empty());
    }
    #[test]
    fn immortal_game_matches_its_analysis() {
        let (boards, mv) = read_pgn(IMMORTAL_PGN);
        let an = immortal_eval();
        assert_eq!((mv.len(), boards.len(), an.len()), (91, 92, 92));
        assert!(boards[91].is_checkmate());
        for (p, a) in boards.iter().zip(&an) {
            if let Some(b) = &a.best {
                assert!(Uci::from_str(b).unwrap().to_move(p).is_ok())
            }
        }
    }
}
