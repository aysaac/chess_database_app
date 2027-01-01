//! Opponents with a playing style (PLAY-05), on top of any engine that shows
//! several lines: Stockfish proposes moves, and [`Style::choose`] plays the
//! one that suits the opponent.
//!
//! **The rating stays the engine's.** An engine held to a rating
//! (`UCI_Elo`) picks a weaker move than its best on purpose. The style starts
//! from that pick, not from the best move: another move is played only if it
//! scores nearly the same, and every centipawn of difference counts against
//! it, better or worse. So a style changes which move is played much more
//! than how good it is. `examples/style_match.rs` measures both.
//!
//! What a style likes is in [`Taste`], in centipawns.

use std::collections::HashMap;
use std::sync::OnceLock;

use chess_core::position::{self, parse_uci};
use chess_core::shakmaty::{Bitboard, Chess, Color, File, Move, Piece, Position, Role, Square, attacks};

use crate::{Bound, Info, Score};

/// How many lines an engine is asked for when it plays in a style.
pub const LINES: u32 = 10;

/// The same when it's held to a rating. Stockfish then picks its weaker move
/// among as many lines as it shows, and never fewer than 4: asked for 10 it
/// played some 300 points below its rating.
pub const LINES_HELD_BACK: u32 = 4;

pub fn lines(held_back: bool) -> u32 {
    if held_back { LINES_HELD_BACK } else { LINES }
}

/// From here on a side is clearly better, in centipawns.
const ADVANTAGE: i32 = 100;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Style {
    Allrounder,
    Attacker,
    Swindler,
    Positional,
    Hypermodern,
    Timid,
    Endgame,
}

/// What a move is worth to a style beyond its score, in centipawns.
#[derive(Debug, Clone, Copy, Default)]
struct Taste {
    /// The most a move may differ from the engine's.
    window: i32,
    check: i32,
    capture: i32,
    /// A piece is traded for one of the same value, and once more for queens.
    trade: i32,
    /// Material is offered that the other side can take.
    sacrifice: i32,
    /// For each step a piece gets closer to the enemy king.
    king: i32,
    /// For each rank forward.
    forward: i32,
    /// A pawn or knight on d4, e4, d5 or e5.
    centre: i32,
    castle: i32,
    /// A bishop on the long diagonal, and the pawn move that lets it out.
    fianchetto: i32,
    /// A pawn left doubled or without neighbours.
    weak_pawn: i32,
}

impl Style {
    pub const ALL: [Style; 7] = [
        Style::Allrounder,
        Style::Attacker,
        Style::Swindler,
        Style::Positional,
        Style::Hypermodern,
        Style::Timid,
        Style::Endgame,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Style::Allrounder => "Allrounder",
            Style::Attacker => "Attacker",
            Style::Swindler => "Swindler",
            Style::Positional => "Positional",
            Style::Hypermodern => "Hypermodern",
            Style::Timid => "Timid",
            Style::Endgame => "Endgame",
        }
    }

    fn taste(self) -> Taste {
        let none = Taste::default();
        match self {
            Style::Allrounder => {
                Taste { window: 25, check: 5, capture: 5, forward: 2, centre: 8, castle: 15, ..none }
            }
            Style::Attacker => Taste {
                window: 90,
                check: 45,
                capture: 10,
                trade: -25,
                sacrifice: 40,
                king: 14,
                forward: 9,
                ..none
            },
            Style::Swindler => Taste {
                window: 140,
                check: 60,
                capture: 20,
                trade: -35,
                sacrifice: 90,
                king: 18,
                forward: 12,
                castle: -15,
                ..none
            },
            Style::Positional => Taste {
                window: 35,
                sacrifice: -40,
                forward: 1,
                centre: 15,
                castle: 30,
                fianchetto: 8,
                weak_pawn: -25,
                ..none
            },
            Style::Hypermodern => Taste { window: 60, centre: -25, castle: 15, fianchetto: 45, ..none },
            Style::Timid => Taste {
                window: 50,
                check: -30,
                capture: -10,
                sacrifice: -80,
                king: -8,
                forward: -12,
                castle: 40,
                ..none
            },
            Style::Endgame => Taste { window: 90, capture: 5, trade: 90, sacrifice: -40, ..none },
        }
    }

    /// The move this opponent plays instead of the engine's choice `best`,
    /// among `lines` (a move and its score for the side to move).
    pub fn choose(self, pos: &Chess, best: Move, lines: &[(Move, Score)]) -> Move {
        // A mate, for or against, is no matter of taste.
        let Some(&(_, Score::Cp(base))) = lines.iter().find(|l| l.0 == best) else { return best };
        let taste = self.taste();
        let rated = lines.iter().filter_map(|&(mv, score)| {
            let Score::Cp(cp) = score else { return None };
            let off = (cp - base).abs();
            // Nobody gives away more than half of a real advantage for style.
            let keeps = base < ADVANTAGE || cp * 2 >= base;
            (mv == best || (off <= taste.window && keeps)).then(|| (mv, taste.of(pos, mv) - off))
        });
        // The engine's own move wins a tie.
        rated.max_by_key(|&(mv, worth)| (worth, mv == best)).map_or(best, |(mv, _)| mv)
    }

    /// What [`Style::choose`] chooses among, from a search's `lines`: each
    /// move with its deepest score. Bounds are left out, as the real score can
    /// be far worse, and so is an older line of a move that has moved up.
    pub fn scored(pos: &Chess, lines: &[Info]) -> Vec<(Move, Score)> {
        let mut scored: Vec<(Move, Score, u32)> = Vec::new();
        for line in lines.iter().filter(|l| l.bound == Bound::Exact) {
            let mv = line.pv.first().and_then(|m| parse_uci(pos, m));
            let (Some(mv), Some(score)) = (mv, line.score) else { continue };
            let depth = line.depth.unwrap_or(0);
            match scored.iter_mut().find(|s| s.0 == mv) {
                Some(s) if depth > s.2 => *s = (mv, score, depth),
                Some(_) => {}
                None => scored.push((mv, score, depth)),
            }
        }
        scored.into_iter().map(|(mv, score, _)| (mv, score)).collect()
    }

    /// A move of the style's own openings, if the position is in them.
    /// `seed` picks among several.
    pub fn opening(self, pos: &Chess, seed: u64) -> Option<Move> {
        if self != Style::Hypermodern {
            return None;
        }
        static BOOK: OnceLock<HashMap<String, Vec<Move>>> = OnceLock::new();
        let moves = BOOK.get_or_init(hypermodern_book).get(&place(pos))?;
        moves.get((seed % moves.len() as u64) as usize).copied()
    }
}

impl Taste {
    fn of(&self, pos: &Chess, mv: Move) -> i32 {
        let us = pos.turn();
        let (Some(from), role) = (mv.from(), mv.role()) else { return 0 };
        let mut after = pos.clone();
        after.play_unchecked(mv);
        let to = mv.to();
        let mut worth = 0;
        if let Some(taken) = mv.capture() {
            worth += self.capture;
            // Equal, and it can be taken back: the piece is gone, so where it
            // went or that it gave check is no attack.
            if value(taken) == value(role) && role != Role::Pawn && !attackers(&after, to, !us).is_empty() {
                return worth + if role == Role::Queen { 2 * self.trade } else { self.trade };
            }
        }
        if after.is_check() {
            worth += self.check;
        }
        if mv.is_castle() {
            return worth + self.castle;
        }
        if offers(&after, mv, us) {
            worth += self.sacrifice;
        }
        let up = |s: Square| if us == Color::White { u32::from(s.rank()) } else { 7 - u32::from(s.rank()) };
        worth += self.forward * (up(to) as i32 - up(from) as i32).clamp(-3, 3);
        if let Some(king) = pos.board().king_of(!us).filter(|_| !matches!(role, Role::King | Role::Pawn)) {
            worth += self.king * (from.distance(king) as i32 - to.distance(king) as i32);
        }
        let centre = [Square::D4, Square::E4, Square::D5, Square::E5].contains(&to);
        if centre && matches!(role, Role::Pawn | Role::Knight) {
            worth += self.centre;
        }
        let beside = matches!(to.file(), File::B | File::G);
        let fianchetto = match role {
            Role::Bishop => beside && up(to) == 1,
            // Only while there's a bishop for it at home.
            Role::Pawn => {
                let home = Square::from_coords(if to.file() == File::B { File::C } else { File::F }, {
                    if us == Color::White { Square::A1.rank() } else { Square::A8.rank() }
                });
                beside
                    && up(to) == 2
                    && pos.board().piece_at(home) == Some(Piece { color: us, role: Role::Bishop })
            }
            _ => false,
        };
        if fianchetto {
            worth += self.fianchetto;
        }
        if role == Role::Pawn {
            worth += self.weak_pawn * (weak_pawns(&after, us) - weak_pawns(pos, us)).clamp(-1, 2);
        }
        worth
    }
}

fn value(role: Role) -> i32 {
    match role {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 100,
    }
}

fn attackers(pos: &Chess, sq: Square, by: Color) -> Bitboard {
    let board = pos.board();
    board.attacks_to(sq, by, board.occupied())
}

/// Whether the piece moved can be taken at a profit: nothing protects it, or
/// what takes it is worth less. What it took itself counts.
fn offers(after: &Chess, mv: Move, us: Color) -> bool {
    let (to, role) = (mv.to(), mv.promotion().unwrap_or(mv.role()));
    if role == Role::King || role == Role::Pawn {
        return false;
    }
    let won = mv.capture().map_or(0, value);
    let cheapest =
        attackers(after, to, !us).into_iter().filter_map(|s| after.board().role_at(s)).map(value).min();
    let Some(cheapest) = cheapest else { return false };
    let guarded = !attackers(after, to, us).is_empty();
    // A king can't take what's protected.
    if guarded && cheapest >= 100 {
        return false;
    }
    let back = if guarded { cheapest } else { 0 };
    value(role) - won - back >= 2
}

/// How many of a side's pawns are doubled or have no neighbours.
fn weak_pawns(pos: &Chess, side: Color) -> i32 {
    let pawns = pos.board().by_piece(Piece { color: side, role: Role::Pawn });
    let mut files = [0i32; 8];
    for sq in pawns {
        files[u32::from(sq.file()) as usize] += 1;
    }
    let on = |f: usize| files.get(f).copied().unwrap_or(0);
    (0..8)
        .map(|f| {
            let alone = on(f + 1) == 0 && (f == 0 || on(f - 1) == 0);
            (on(f) - 1).max(0) + if alone { on(f) } else { 0 }
        })
        .sum()
}

/// A position without its move counters, which don't matter in an opening.
fn place(pos: &Chess) -> String {
    position::to_fen(pos).split(' ').take(4).collect::<Vec<_>>().join(" ")
}

/// Openings that leave the centre to the other side at first. Only the moves
/// of the side named are played from them.
const HYPERMODERN: &[(Color, &str)] = &[
    // Réti
    (Color::White, "g1f3 d7d5 c2c4 e7e6 g2g3 g8f6 f1g2 f8e7 e1g1 e8g8 b2b3 c7c5 c1b2"),
    (Color::White, "g1f3 d7d5 c2c4 c7c6 b2b3 g8f6 g2g3 c8f5 f1g2 e7e6 c1b2 b8d7 e1g1"),
    (Color::White, "g1f3 d7d5 c2c4 d5d4 g2g3 b8c6 f1g2 e7e5 d2d3"),
    // King's Indian attack
    (Color::White, "g1f3 g8f6 g2g3 g7g6 f1g2 f8g7 e1g1 e8g8 d2d3"),
    (Color::White, "g1f3 d7d5 g2g3 g8f6 f1g2 e7e6 e1g1 f8e7 d2d3 e8g8 b1d2"),
    (Color::White, "g1f3 c7c5 g2g3 b8c6 f1g2 g7g6 e1g1 f8g7 d2d3"),
    // Nimzowitsch–Larsen
    (Color::White, "b2b3 e7e5 c1b2 b8c6 e2e3 g8f6 f1b5"),
    (Color::White, "b2b3 d7d5 c1b2 g8f6 e2e3"),
    // Alekhine
    (Color::Black, "e2e4 g8f6 e4e5 f6d5 d2d4 d7d6 g1f3 g7g6 f1c4 d5b6 c4b3 f8g7"),
    (Color::Black, "e2e4 g8f6 e4e5 f6d5 c2c4 d5b6 d2d4 d7d6"),
    // Pirc and Modern
    (Color::Black, "e2e4 d7d6 d2d4 g8f6 b1c3 g7g6 g1f3 f8g7 f1e2 e8g8"),
    (Color::Black, "e2e4 d7d6 d2d4 g8f6 b1c3 g7g6 f2f4 f8g7 g1f3 e8g8"),
    (Color::Black, "e2e4 g7g6 d2d4 f8g7 b1c3 d7d6"),
    // Grünfeld
    (
        Color::Black,
        "d2d4 g8f6 c2c4 g7g6 b1c3 d7d5 c4d5 f6d5 e2e4 d5c3 b2c3 f8g7 f1c4 c7c5 g1e2 b8c6 c1e3 e8g8",
    ),
    // King's Indian
    (Color::Black, "d2d4 g8f6 c2c4 g7g6 b1c3 f8g7 e2e4 d7d6 g1f3 e8g8 f1e2 e7e5"),
    (Color::Black, "d2d4 g8f6 g1f3 g7g6 c2c4 f8g7 b1c3 e8g8"),
    // Nimzo-Indian and Queen's Indian
    (Color::Black, "d2d4 g8f6 c2c4 e7e6 b1c3 f8b4 e2e3 b7b6"),
    (Color::Black, "d2d4 g8f6 c2c4 e7e6 g1f3 b7b6 g2g3 c8b7 f1g2 f8e7 e1g1 e8g8"),
    (Color::Black, "c2c4 g8f6 b1c3 g7g6"),
    (Color::Black, "g1f3 g8f6 c2c4 g7g6"),
];

fn hypermodern_book() -> HashMap<String, Vec<Move>> {
    let mut book: HashMap<String, Vec<Move>> = HashMap::new();
    for (side, line) in HYPERMODERN {
        let mut pos = Chess::default();
        for text in line.split(' ') {
            let Some(mv) = parse_uci(&pos, text) else {
                debug_assert!(false, "{text} can't be played in {line}");
                break;
            };
            if pos.turn() == *side {
                let moves = book.entry(place(&pos)).or_default();
                if !moves.contains(&mv) {
                    moves.push(mv);
                }
            }
            pos.play_unchecked(mv);
        }
    }
    book
}

/// Squares a side's pieces attack around the enemy king; the match example
/// measures with it.
pub fn king_pressure(pos: &Chess, side: Color) -> u32 {
    let Some(king) = pos.board().king_of(!side) else { return 0 };
    let zone = attacks::king_attacks(king) | Bitboard::from_square(king);
    zone.into_iter().map(|s| attackers(pos, s, side).count() as u32).sum()
}

#[cfg(test)]
mod tests {
    use chess_core::notation::uci;
    use chess_core::position::from_fen;

    use super::*;

    fn choose(style: Style, fen: &str, best: &str, lines: &[(&str, Score)]) -> String {
        let pos = from_fen(fen).unwrap();
        let mv = |t: &str| parse_uci(&pos, t).unwrap_or_else(|| panic!("{t} is legal"));
        let lines: Vec<_> = lines.iter().map(|&(t, s)| (mv(t), s)).collect();
        uci(style.choose(&pos, mv(best), &lines))
    }

    /// Italian, White to move: Bxf7+ gives up a bishop with check.
    const ITALIAN: &str = "r1bqk1nr/pppp1ppp/2n5/2b1p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 4 4";

    #[test]
    fn each_style_prefers_its_own_move() {
        let lines = [("c2c3", Score::Cp(20)), ("e1g1", Score::Cp(10)), ("c4f7", Score::Cp(-60))];
        assert_eq!(choose(Style::Swindler, ITALIAN, "c2c3", &lines), "c4f7");
        assert_eq!(choose(Style::Positional, ITALIAN, "c2c3", &lines), "e1g1");
        assert_eq!(choose(Style::Timid, ITALIAN, "c2c3", &lines), "e1g1");
    }

    #[test]
    fn a_style_stays_near_the_engines_choice() {
        // Too bad, and far better than what the rating allows: neither is played.
        let lines = [("d2d3", Score::Cp(-200)), ("c4f7", Score::Cp(-400)), ("e1g1", Score::Cp(40))];
        for style in Style::ALL {
            assert_eq!(choose(style, ITALIAN, "d2d3", &lines), "d2d3", "{style:?}");
        }
        // Mates are the engine's business, and so is a move it has no line for.
        let mates = [("c2c3", Score::Mate(3)), ("c4f7", Score::Cp(900))];
        assert_eq!(choose(Style::Swindler, ITALIAN, "c2c3", &mates), "c2c3");
        let walks_into_mate = [("c2c3", Score::Cp(0)), ("c4f7", Score::Mate(-4))];
        assert_eq!(choose(Style::Swindler, ITALIAN, "c2c3", &walks_into_mate), "c2c3");
        assert_eq!(choose(Style::Swindler, ITALIAN, "a2a3", &lines[1..2]), "a2a3");
        // Half of an advantage is kept.
        let ahead = [("c2c3", Score::Cp(150)), ("c4f7", Score::Cp(60))];
        assert_eq!(choose(Style::Swindler, ITALIAN, "c2c3", &ahead), "c2c3");
    }

    #[test]
    fn a_style_chooses_by_exact_and_newest_scores() {
        let pos = from_fen(ITALIAN).unwrap();
        let line = |first: &str, cp: i32, depth: u32| Info {
            pv: vec![first.into()],
            score: Some(Score::Cp(cp)),
            depth: Some(depth),
            ..Info::default()
        };
        let lines = [
            line("c2c3", 20, 9),
            line("e1g1", -300, 9),
            Info { bound: Bound::Upper, ..line("c4f7", -60, 9) },
            line("e1g1", 15, 8),
        ];
        let scored: Vec<_> = Style::scored(&pos, &lines).into_iter().map(|(m, s)| (uci(m), s)).collect();
        assert_eq!(scored, [("c2c3".into(), Score::Cp(20)), ("e1g1".into(), Score::Cp(-300))]);
    }

    #[test]
    fn the_endgame_player_swaps_queens_and_the_attacker_keeps_them() {
        let fen = "3qk3/3p4/8/8/8/8/3P4/3QK2R w K - 0 1";
        let fen = fen.replace("3p4", "8").replace("3P4", "8");
        let lines = [("d1e2", Score::Cp(300)), ("d1d8", Score::Cp(280))];
        assert_eq!(choose(Style::Endgame, &fen, "d1e2", &lines), "d1d8");
        assert_eq!(choose(Style::Attacker, &fen, "d1e2", &lines), "d1e2");
    }

    #[test]
    fn offered_material_is_what_can_be_taken() {
        let offered = |fen: &str, text: &str| {
            let pos = from_fen(fen).unwrap();
            let mv = parse_uci(&pos, text).unwrap();
            let mut after = pos.clone();
            after.play_unchecked(mv);
            offers(&after, mv, pos.turn())
        };
        assert!(offered(ITALIAN, "c4f7"), "a bishop for a pawn");
        assert!(offered(ITALIAN, "f3e5"), "a knight for a pawn");
        assert!(!offered(ITALIAN, "b1c3"), "nothing attacks it");
        // Rook takes a protected rook.
        assert!(!offered("3rk3/8/8/8/8/8/8/3RK3 w - - 0 1", "d1d8"));
    }

    #[test]
    fn weak_pawns_are_doubled_or_alone() {
        let count = |fen: &str| weak_pawns(&from_fen(fen).unwrap(), Color::White);
        assert_eq!(count("4k3/8/8/8/8/8/PPPPPPPP/4K3 w - - 0 1"), 0);
        assert_eq!(count("4k3/8/8/8/8/8/P1PP4/4K3 w - - 0 1"), 1);
        assert_eq!(count("4k3/8/8/8/8/2P5/1PP5/4K3 w - - 0 1"), 1);
    }

    #[test]
    fn the_hypermodern_openings_can_be_played() {
        for (_, line) in HYPERMODERN {
            let mut pos = Chess::default();
            for text in line.split(' ') {
                let mv = parse_uci(&pos, text).unwrap_or_else(|| panic!("{text} in {line}"));
                pos.play_unchecked(mv);
            }
        }
        let start = Chess::default();
        let firsts: Vec<String> =
            (0..8).filter_map(|n| Style::Hypermodern.opening(&start, n)).map(uci).collect();
        assert!(firsts.iter().all(|m| m == "g1f3" || m == "b2b3"), "{firsts:?}");
        assert!(firsts.contains(&"b2b3".into()) && firsts.contains(&"g1f3".into()));
        let mut e4 = start.clone();
        e4.play_unchecked(parse_uci(&start, "e2e4").unwrap());
        assert!(Style::Hypermodern.opening(&e4, 1).is_some());
        assert!(Style::Attacker.opening(&start, 0).is_none());
    }
}
