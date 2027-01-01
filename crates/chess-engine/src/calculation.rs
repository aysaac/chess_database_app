//! Assisted calculation (TRN-08): variations worked out from a position
//! while the pieces stand still, and what they're worth.
//!
//! **Illegal moves are kept.** Calculating blind, one moves a piece that's
//! gone or in the way without noticing, and being told at once would do the
//! seeing for the player. Such a move is carried out as imagined and marked;
//! what follows it in the line can't be judged.
//!
//! **Points**, by what a move loses against the best one: as in Fritz 21's
//! Rated Calculation, with 10 centipawns of tolerance for an equal move. Both
//! sides' moves count, as finding the opponent's best is half the work.

use chess_core::notation::{san, uci};
use chess_core::position::find_move;
use chess_core::shakmaty::{Board, Chess, File, Move, Piece, Position, Rank, Role, Square};

use crate::Score;

/// A move that loses no more than this is as good as the best.
const EQUAL_CP: i32 = 10;
const CORRECT_CP: i32 = 40;
const IMPRECISE_CP: i32 = 80;
const BLUNDER_CP: i32 = 150;
/// Beyond ten pawns (or a mate) it's all the same.
const DECIDED_CP: i32 = 1000;

/// How good a calculated move is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grade {
    Best,
    Correct,
    Imprecise,
    Blunder,
    BigBlunder,
}

pub const MAX_POINTS: i32 = 3;

impl Grade {
    pub fn points(self) -> i32 {
        match self {
            Grade::Best => MAX_POINTS,
            Grade::Correct => 2,
            Grade::Imprecise => 1,
            Grade::Blunder => -1,
            Grade::BigBlunder => -2,
        }
    }

    fn is_blunder(self) -> bool {
        self.points() < 0
    }

    /// By the scores of the best move and of this one, for who makes it.
    fn of(best: Score, played: Score) -> Grade {
        let cp = |s: Score| s.sort_key().clamp(-DECIDED_CP, DECIDED_CP);
        let lost = cp(best) - cp(played);
        if lost <= EQUAL_CP {
            Grade::Best
        } else if lost <= CORRECT_CP {
            Grade::Correct
        } else if lost <= IMPRECISE_CP {
            Grade::Imprecise
        } else if lost <= BLUNDER_CP {
            Grade::Blunder
        } else {
            Grade::BigBlunder
        }
    }
}

/// What the engine makes of a position: its best lines' first moves with
/// their scores for the side to move, the best first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Look {
    pub lines: Vec<(Move, Score)>,
}

impl Look {
    /// The moves about as good as the best.
    pub fn candidates(&self) -> impl Iterator<Item = Move> {
        let best = self.lines.first().map(|l| l.1);
        let good =
            move |s: Score| best.is_some_and(|b| matches!(Grade::of(b, s), Grade::Best | Grade::Correct));
        self.lines.iter().filter(move |l| good(l.1)).map(|l| l.0)
    }
}

/// Whether a move can be played where it was calculated.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Validity {
    Legal(Move),
    Illegal,
    /// It comes after an illegal one, so nothing can be said.
    Unknown,
}

#[derive(Debug, Clone)]
pub struct Step {
    /// 0 is the start.
    pub parent: usize,
    from: Square,
    to: Square,
    promotion: Option<Role>,
    pub validity: Validity,
    /// The move as it was imagined, without telling if it's legal: "Nxe5".
    text: String,
    /// The pieces after it, as imagined.
    board: Board,
    /// The position after it, if the line is legal so far.
    pub position: Option<Chess>,
    look: Option<Look>,
    deleted: bool,
}

/// A tree of calculated moves. Steps are numbered from 1; 0 is the start.
#[derive(Debug, Clone)]
pub struct Calculation {
    steps: Vec<Step>,
}

/// What came of a calculated move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Verdict {
    pub grade: Grade,
    /// The answer to a blunder, and the best one: a point more.
    pub punishes: bool,
    /// The best move there, if this isn't as good.
    pub better: Option<Move>,
}

impl Verdict {
    pub fn points(&self) -> i32 {
        self.grade.points() + i32::from(self.punishes)
    }
}

impl Calculation {
    pub fn new(start: Chess) -> Calculation {
        let root = Step {
            parent: 0,
            from: Square::A1,
            to: Square::A1,
            promotion: None,
            validity: Validity::Unknown,
            text: String::new(),
            board: start.board().clone(),
            position: Some(start),
            look: None,
            deleted: false,
        };
        Calculation { steps: vec![root] }
    }

    pub fn start(&self) -> &Chess {
        self.steps[0].position.as_ref().expect("the start is a position")
    }

    /// The moves entered, in the order they were.
    pub fn steps(&self) -> impl Iterator<Item = (usize, &Step)> {
        self.steps.iter().enumerate().skip(1).filter(|(_, s)| !s.deleted)
    }

    pub fn step(&self, id: usize) -> Option<&Step> {
        self.steps.get(id).filter(|s| !s.deleted)
    }

    pub fn is_empty(&self) -> bool {
        self.steps().next().is_none()
    }

    pub fn children(&self, id: usize) -> impl Iterator<Item = (usize, &Step)> {
        self.steps().filter(move |(_, s)| s.parent == id)
    }

    /// How many moves lead to `id`.
    pub fn depth(&self, id: usize) -> usize {
        std::iter::successors(Some(id), |&i| Some(self.steps[i].parent)).take_while(|&i| i != 0).count()
    }

    /// The move number of step `id`, and whether it's White's.
    pub fn number(&self, id: usize) -> (u32, bool) {
        let black = u32::from(self.start().turn().is_black());
        let ply = black + self.depth(id) as u32 - 1;
        (self.start().fullmoves().get() + ply / 2, ply.is_multiple_of(2))
    }

    /// The pieces after `id` as they were imagined, as in a FEN.
    pub fn placement(&self, id: usize) -> String {
        self.steps[id].board.to_string()
    }

    /// Whether a pawn is moved to the last rank there, so a piece is to be chosen.
    pub fn is_promotion(&self, at: usize, from: Square, to: Square) -> bool {
        self.steps[at].board.piece_at(from).is_some_and(|p| {
            let (before, last) = if p.color.is_white() { (6, 7) } else { (1, 0) };
            p.role == Role::Pawn && (u32::from(from.rank()), u32::from(to.rank())) == (before, last)
        })
    }

    /// Enters a move after step `at`; its number. The same move again is the
    /// one that's there.
    pub fn enter(&mut self, at: usize, from: Square, to: Square, promotion: Option<Role>) -> usize {
        let same = |s: &Step| (s.from, s.to, s.promotion) == (from, to, promotion);
        if let Some((id, _)) = self.children(at).find(|(_, s)| same(s)) {
            return id;
        }
        let parent = &self.steps[at];
        let text = imagined(&parent.board, from, to, promotion);
        let legal = parent.position.as_ref().and_then(|p| find_move(p, from, to, promotion));
        // Castling has two ways to be entered: to the king's square and the rook's.
        if let Some(mv) = legal
            && let Some((id, _)) = self.children(at).find(|(_, s)| s.validity == Validity::Legal(mv))
        {
            return id;
        }
        let (validity, position, board) = match (&parent.position, legal) {
            (Some(pos), Some(mv)) => {
                let mut after = pos.clone();
                after.play_unchecked(mv);
                let board = after.board().clone();
                (Validity::Legal(mv), Some(after), board)
            }
            (known, _) => {
                let board = imagine(&parent.board, from, to, promotion);
                (if known.is_some() { Validity::Illegal } else { Validity::Unknown }, None, board)
            }
        };
        self.steps.push(Step {
            parent: at,
            from,
            to,
            promotion,
            validity,
            text,
            board,
            position,
            look: None,
            deleted: false,
        });
        self.steps.len() - 1
    }

    /// Takes step `id` out with all that follows it.
    pub fn delete(&mut self, id: usize) {
        if id == 0 || id >= self.steps.len() {
            return;
        }
        self.steps[id].deleted = true;
        // What follows a step was entered after it.
        for i in id + 1..self.steps.len() {
            let parent = self.steps[i].parent;
            self.steps[i].deleted |= parent != 0 && self.steps[parent].deleted;
        }
    }

    /// The move as it was imagined, or, `told`, as it's written.
    pub fn text(&self, id: usize, told: bool) -> String {
        let s = &self.steps[id];
        match (s.validity, &self.steps[s.parent].position) {
            (Validity::Legal(mv), Some(pos)) if told => san(pos, mv),
            _ => s.text.clone(),
        }
    }

    /// The legal moves up to `id` for an engine; None if one isn't.
    pub fn moves_to(&self, id: usize) -> Option<Vec<String>> {
        let mut moves = Vec::new();
        let mut at = id;
        while at != 0 {
            let Validity::Legal(mv) = self.steps[at].validity else { return None };
            moves.push(uci(mv));
            at = self.steps[at].parent;
        }
        moves.reverse();
        Some(moves)
    }

    // ---- scoring ---------------------------------------------------------------

    /// The next step whose position the engine has to look at to judge the
    /// moves; None: all is known.
    pub fn to_look_at(&self) -> Option<usize> {
        let ids = std::iter::once(0).chain(self.steps().map(|(id, _)| id));
        ids.into_iter().find(|&id| {
            let s = &self.steps[id];
            if playable(s).is_none() {
                return false;
            }
            let goes_on = self.children(id).any(|(_, c)| matches!(c.validity, Validity::Legal(_)));
            // The best move is as good as the position before it.
            s.look.is_none() && (goes_on || id != 0 && !self.is_best(id))
        })
    }

    pub fn looked(&mut self, id: usize, look: Look) {
        self.steps[id].look = Some(look);
    }

    fn is_best(&self, id: usize) -> bool {
        let s = &self.steps[id];
        let best = self.steps[s.parent].look.as_ref().and_then(|l| l.lines.first());
        matches!((s.validity, best), (Validity::Legal(mv), Some(b)) if b.0 == mv)
    }

    /// What step `id`'s move is worth; None if it isn't legal or not known yet.
    pub fn verdict(&self, id: usize) -> Option<Verdict> {
        let grade = self.grade(id)?;
        let parent = self.steps[id].parent;
        let punishes =
            grade == Grade::Best && parent != 0 && self.grade(parent).is_some_and(Grade::is_blunder);
        let best = self.steps[parent].look.as_ref()?.lines.first()?.0;
        Some(Verdict { grade, punishes, better: (grade != Grade::Best).then_some(best) })
    }

    fn grade(&self, id: usize) -> Option<Grade> {
        let s = &self.steps[id];
        let Validity::Legal(_) = s.validity else { return None };
        let best = self.steps[s.parent].look.as_ref()?.lines.first()?.1;
        if self.is_best(id) {
            return Some(Grade::Best);
        }
        let pos = s.position.as_ref()?;
        let played = if pos.is_checkmate() {
            return Some(Grade::Best);
        } else if pos.is_game_over() {
            Score::Cp(0)
        } else {
            s.look.as_ref()?.lines.first()?.1.flip()
        };
        Some(Grade::of(best, played))
    }

    /// The points of all moves, and how many the best ones would get.
    pub fn points(&self) -> (i32, i32) {
        let known = self.steps().filter_map(|(id, _)| self.verdict(id));
        known.fold((0, 0), |(got, most), v| (got + v.points(), most + MAX_POINTS))
    }

    /// Good moves at the start that weren't looked at.
    pub fn missed(&self) -> Vec<Move> {
        let Some(look) = &self.steps[0].look else { return Vec::new() };
        self.not_entered(0, look)
    }

    /// The good moves of `look` that aren't among those entered after `id`.
    pub fn not_entered(&self, id: usize, look: &Look) -> Vec<Move> {
        let entered: Vec<Validity> = self.children(id).map(|(_, s)| s.validity).collect();
        look.candidates().filter(|&m| !entered.contains(&Validity::Legal(m))).collect()
    }
}

/// A move by its squares, as one would say it, right or wrong.
fn imagined(board: &Board, from: Square, to: Square, promotion: Option<Role>) -> String {
    let Some(piece) = board.piece_at(from) else { return format!("{from}–{to}") };
    let takes = if board.piece_at(to).is_some() { "x" } else { "" };
    let files = i32::from(to.file()) - i32::from(from.file());
    match piece.role {
        Role::King if files.abs() == 2 => if files > 0 { "O-O" } else { "O-O-O" }.to_owned(),
        Role::Pawn => {
            let file = if files == 0 { String::new() } else { format!("{}x", from.file().char()) };
            let becomes = promotion.map(|r| format!("={}", r.upper_char())).unwrap_or_default();
            format!("{file}{to}{becomes}")
        }
        role => format!("{}{takes}{to}", role.upper_char()),
    }
}

/// The pieces after a move that isn't known to be legal. Castling and en
/// passant are carried out as in a legal line, or the board would tell.
fn imagine(board: &Board, from: Square, to: Square, promotion: Option<Role>) -> Board {
    let mut board = board.clone();
    let Some(piece) = board.remove_piece_at(from) else { return board };
    let files = i32::from(to.file()) - i32::from(from.file());
    let same_rank = from.rank() == to.rank();
    if piece.role == Role::King && files.abs() == 2 && same_rank {
        let (corner, beside) = if files > 0 { (File::H, File::F) } else { (File::A, File::D) };
        let corner = Square::from_coords(corner, from.rank());
        let rook = Piece { role: Role::Rook, color: piece.color };
        if from.file() == File::E && board.piece_at(corner) == Some(rook) {
            board.discard_piece_at(corner);
            board.set_piece_at(Square::from_coords(beside, from.rank()), rook);
        }
    }
    if piece.role == Role::Pawn && files.abs() == 1 && board.piece_at(to).is_none() {
        let passed = Square::from_coords(to.file(), from.rank());
        let fifth = if piece.color.is_white() { Rank::Fifth } else { Rank::Fourth };
        if from.rank() == fifth
            && board.piece_at(passed) == Some(Piece { role: Role::Pawn, color: !piece.color })
        {
            board.discard_piece_at(passed);
        }
    }
    board.set_piece_at(to, Piece { role: promotion.unwrap_or(piece.role), ..piece });
    board
}

/// The move's squares, which say nothing about what stands there: "e2e4".
pub fn squares(step: &Step) -> String {
    let promotion = step.promotion.map(|r| r.char().to_string()).unwrap_or_default();
    format!("{}{}{promotion}", step.from, step.to)
}

/// A move that can't be played: its squares say what was meant.
pub fn meant(step: &Step) -> String {
    format!("{} ({}–{})", step.text, step.from, step.to)
}

/// The position after `id` can be looked at by an engine.
pub fn playable(step: &Step) -> Option<&Chess> {
    step.position.as_ref().filter(|p| !p.is_game_over())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chess_core::position::{self, parse_uci};

    fn enter(c: &mut Calculation, at: usize, text: &str) -> usize {
        c.enter(at, text[..2].parse().unwrap(), text[2..4].parse().unwrap(), None)
    }

    fn look(c: &Calculation, at: usize, lines: &[(&str, i32)]) -> Look {
        let pos = c.steps[at].position.as_ref().unwrap();
        Look { lines: lines.iter().map(|(m, s)| (parse_uci(pos, m).unwrap(), Score::Cp(*s))).collect() }
    }

    #[test]
    fn illegal_moves_are_kept_and_end_what_can_be_judged() {
        let mut c = Calculation::new(Chess::default());
        let e4 = enter(&mut c, 0, "e2e4");
        let e5 = enter(&mut c, e4, "e7e5");
        // The bishop jumps over its own pawn.
        let ba6 = enter(&mut c, e5, "c1a3");
        let nc6 = enter(&mut c, ba6, "b8c6");
        assert_eq!(c.step(ba6).unwrap().validity, Validity::Illegal);
        assert_eq!(c.step(nc6).unwrap().validity, Validity::Unknown);
        assert_eq!((c.text(ba6, true), c.text(nc6, true)), ("Ba3".into(), "Nc6".into()));
        assert!(c.placement(nc6).starts_with("r1bqkbnr/pppp1ppp/2n5/4p3/4P3/B7/"), "{}", c.placement(nc6));
        assert_eq!((c.moves_to(e5).unwrap().len(), c.moves_to(ba6)), (2, None));
        assert_eq!((c.number(e4), c.number(e5), c.number(ba6)), ((1, true), (1, false), (2, true)));
        // From an empty square, and the wrong side's piece.
        let gone = enter(&mut c, e4, "e2e3");
        assert_eq!(
            (c.text(gone, false), c.step(gone).unwrap().validity),
            ("e2–e3".into(), Validity::Illegal)
        );
        let twice = enter(&mut c, e4, "d2d4");
        assert_eq!(c.step(twice).unwrap().validity, Validity::Illegal);
        assert_eq!(enter(&mut c, 0, "e2e4"), e4, "the same move again");
        c.delete(e5);
        assert_eq!(c.steps().map(|(id, _)| id).collect::<Vec<_>>(), [e4, gone, twice]);
    }

    #[test]
    fn castling_and_en_passant_are_imagined_whole() {
        let fen = "r3k2r/8/8/3pP3/8/8/8/R3K2R w KQkq d6 0 1";
        let mut c = Calculation::new(position::from_fen(fen).unwrap());
        assert_eq!(enter(&mut c, 0, "e1g1"), enter(&mut c, 0, "e1h1"), "one castling");
        let illegal = enter(&mut c, 0, "a1b8");
        let castled = enter(&mut c, illegal, "e8c8");
        assert_eq!(c.step(castled).unwrap().validity, Validity::Unknown);
        assert_eq!(c.placement(castled), "1Rkr3r/8/8/3pP3/8/8/8/4K2R");
        let taken = enter(&mut c, castled, "e5d6");
        assert_eq!(c.placement(taken), "1Rkr3r/8/3P4/8/8/8/8/4K2R");
    }

    #[test]
    fn moves_are_scored_by_what_they_lose() {
        let mut c = Calculation::new(Chess::default());
        let e4 = enter(&mut c, 0, "e2e4");
        let f6 = enter(&mut c, e4, "f7f6");
        let d4 = enter(&mut c, f6, "d2d4");
        let a4 = enter(&mut c, 0, "a2a4");
        let bad = enter(&mut c, 0, "a1a5");
        assert_eq!(c.to_look_at(), Some(0));
        c.looked(0, look(&c, 0, &[("e2e4", 30), ("d2d4", 28), ("a2a4", -20)]));
        assert_eq!(c.to_look_at(), Some(e4));
        c.looked(e4, look(&c, e4, &[("e7e5", -30)]));
        c.looked(f6, look(&c, f6, &[("d2d4", 150)]));
        // d4 was the best there, so only a4 is left.
        assert_eq!(c.to_look_at(), Some(a4));
        c.looked(a4, look(&c, a4, &[("e7e5", 25)]));
        assert_eq!(c.to_look_at(), None);
        let v = |id| c.verdict(id).unwrap();
        assert_eq!((v(e4).grade, v(f6).grade, v(a4).grade), (Grade::Best, Grade::Blunder, Grade::Imprecise));
        assert!(v(d4).punishes && v(f6).better.is_some() && v(d4).better.is_none());
        assert_eq!(c.verdict(bad), None);
        assert_eq!(c.points(), (3 - 1 + 4 + 1, 12));
        assert_eq!(c.missed().iter().map(|&m| uci(m)).collect::<Vec<_>>(), ["d2d4"]);
    }

    #[test]
    fn the_game_can_end_in_a_line() {
        let pos = position::from_fen("6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1").unwrap();
        let mut c = Calculation::new(pos);
        let mate = enter(&mut c, 0, "a1a8");
        c.looked(0, look(&c, 0, &[("a1b1", 500)]));
        assert_eq!((c.to_look_at(), c.verdict(mate).unwrap().grade), (None, Grade::Best));
        assert_eq!((c.text(mate, false), c.text(mate, true)), ("Ra8".into(), "Ra8#".into()));
        let castled = position::from_fen("4k3/P7/8/8/8/8/8/4K2R w K - 0 1").unwrap();
        let mut c = Calculation::new(castled);
        assert!(c.is_promotion(0, Square::A7, Square::A8) && !c.is_promotion(0, Square::H1, Square::H8));
        let short = enter(&mut c, 0, "e1g1");
        assert!(c.placement(short).ends_with("/5RK1"), "{}", c.placement(short));
        assert_eq!(c.text(short, false), "O-O");
        assert_eq!(Grade::of(Score::Mate(3), Score::Mate(9)), Grade::Best);
        assert_eq!(Grade::of(Score::Mate(3), Score::Cp(200)), Grade::BigBlunder);
    }
}
