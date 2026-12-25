//! Material search (SRCH-06): which positions of a game have some material
//! ("rook and pawn against rook"), and for how long.
//!
//! The criteria come in two parts that don't know each other, so other
//! position searches can use the second one, and a combined search
//! (SRCH-12) can put several tests on the same position:
//!
//! - [`MaterialPattern`]: a test of one position's material (its signature,
//!   [`Material`], is what shakmaty counts on a board).
//! - [`Span`]: which positions of a game count, and how many in a row have
//!   to pass the test.
//!
//! [`MaterialQuery`] is both, and [`MaterialQuery::matches_line`] runs it
//! over a line, giving up as soon as the material can't come about any more.

use std::fmt;

use shakmaty::{ByColor, ByRole, Chess, Color, Move, Position};

/// The pieces of each side: the material signature of a position.
pub type Material = ByColor<ByRole<u8>>;

/// The material of `pos`.
pub fn material(pos: &Chess) -> Material {
    pos.board().material()
}

/// How many of a piece: `min..=max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct CountRange {
    pub min: u8,
    pub max: u8,
}

impl CountRange {
    pub const ANY: CountRange = CountRange { min: 0, max: u8::MAX };
    pub const NONE: CountRange = CountRange::exactly(0);

    pub const fn exactly(n: u8) -> CountRange {
        CountRange { min: n, max: n }
    }

    pub const fn new(min: u8, max: u8) -> CountRange {
        CountRange { min, max }
    }

    pub fn contains(self, n: u8) -> bool {
        (self.min..=self.max).contains(&n)
    }

    /// How many are missing.
    fn missing(self, n: u8) -> u8 {
        self.min.saturating_sub(n)
    }

    /// How many are too many.
    fn excess(self, n: u8) -> u8 {
        n.saturating_sub(self.max)
    }
}

impl Default for CountRange {
    fn default() -> CountRange {
        CountRange::ANY
    }
}

/// What one side has besides its king; by default anything.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct SideMaterial {
    pub queens: CountRange,
    pub rooks: CountRange,
    pub bishops: CountRange,
    pub knights: CountRange,
    /// Bishops and knights together, for "two minor pieces" of any kind.
    pub minors: CountRange,
    pub pawns: CountRange,
}

impl SideMaterial {
    /// No pieces: the king alone.
    pub const BARE_KING: SideMaterial = SideMaterial {
        queens: CountRange::NONE,
        rooks: CountRange::NONE,
        bishops: CountRange::NONE,
        knights: CountRange::NONE,
        minors: CountRange::ANY,
        pawns: CountRange::NONE,
    };

    pub fn matches(&self, have: &ByRole<u8>) -> bool {
        self.pawns.contains(have.pawn)
            && self.rooks.contains(have.rook)
            && self.queens.contains(have.queen)
            && self.bishops.contains(have.bishop)
            && self.knights.contains(have.knight)
            && self.minors.contains(have.bishop.saturating_add(have.knight))
    }

    /// At least how many of this side's men must still be captured before
    /// it can match, or `None` when it never can again: pieces only come
    /// back by promoting pawns. 0 when it matches now.
    fn captures_needed(&self, have: &ByRole<u8>) -> Option<u32> {
        let sum = |ns: &[u8]| ns.iter().map(|&n| u32::from(n)).sum::<u32>();
        let minors = have.bishop.saturating_add(have.knight);

        let missing_minors = sum(&[self.bishops.missing(have.bishop), self.knights.missing(have.knight)])
            .max(u32::from(self.minors.missing(minors)));
        let promotions =
            sum(&[self.queens.missing(have.queen), self.rooks.missing(have.rook)]) + missing_minors;
        if promotions + u32::from(self.pawns.min) > u32::from(have.pawn) {
            return None;
        }

        // Pieces go only by being captured; so do pawns, unless they promote,
        // which leaves the number of men as it is.
        let excess_minors = sum(&[self.bishops.excess(have.bishop), self.knights.excess(have.knight)])
            .max(u32::from(self.minors.excess(minors)));
        let pieces = sum(&[self.queens.excess(have.queen), self.rooks.excess(have.rook)]) + excess_minors;
        let most_minors = sum(&[self.bishops.max, self.knights.max]).min(u32::from(self.minors.max));
        let most = sum(&[self.queens.max, self.rooks.max, self.pawns.max]) + most_minors;
        let men = sum(&[have.queen, have.rook, have.pawn, have.bishop, have.knight]);
        Some(pieces.max(men.saturating_sub(most)))
    }
}

/// The material of both sides: a test of one position.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct MaterialPattern {
    pub white: SideMaterial,
    pub black: SideMaterial,
}

impl MaterialPattern {
    pub fn matches(&self, m: &Material) -> bool {
        self.white.matches(&m.white) && self.black.matches(&m.black)
    }

    /// The same with the colours the other way round.
    pub fn swapped(&self) -> MaterialPattern {
        MaterialPattern { white: self.black, black: self.white }
    }
}

/// Which positions of a game count, and how many in a row must pass a test
/// for the game to be found. By default any one position does.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Span {
    /// Only positions from this move number on (the position White has
    /// before that move is the first): 0 or 1 for the whole game. A game from
    /// a set-up position counts from its own move number.
    pub from_move: u32,
    /// At least this many positions in a row, so half-moves: 0 and 1 are
    /// the same, and 2 leaves out what is there only until the recapture.
    pub min_positions: u32,
    /// Only the last positions of the game.
    pub at_end: bool,
}

/// A material search: the games where the material comes about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct MaterialQuery {
    pub pattern: MaterialPattern,
    /// Also with the colours the other way round.
    pub either_color: bool,
    pub span: Span,
}

/// One way round of the pattern, followed through a game.
struct Track {
    pattern: MaterialPattern,
    /// Whether the material on the board matches.
    fits: bool,
    /// Captures needed of White's men and of Black's; `None`: out of reach.
    needed: Option<(u32, u32)>,
    /// Positions in a row, up to this one, that match and count.
    run: u32,
}

impl Track {
    fn new(pattern: MaterialPattern) -> Track {
        Track { pattern, fits: false, needed: None, run: 0 }
    }

    fn material_changed(&mut self, m: &Material) {
        self.fits = self.pattern.matches(m);
        self.needed =
            self.pattern.white.captures_needed(&m.white).zip(self.pattern.black.captures_needed(&m.black));
    }
}

impl MaterialQuery {
    /// Whether the line of `plies` moves from `start` has the material.
    /// `next` gives the move played at a ply (0 for the first) in the
    /// position before it; `None`, for one that can't be read, ends the
    /// search without a match. It isn't asked for moves that can't matter.
    pub fn matches_line(
        &self,
        start: Chess,
        plies: usize,
        mut next: impl FnMut(&Chess, usize) -> Option<Move>,
    ) -> bool {
        let want = self.span.min_positions.max(1);
        let swapped = self.pattern.swapped();
        let mut tracks = vec![Track::new(self.pattern)];
        if self.either_color && swapped != self.pattern {
            tracks.push(Track::new(swapped));
        }
        let mut pos = start;
        let start_material = material(&pos);
        tracks.iter_mut().for_each(|t| t.material_changed(&start_material));
        for ply in 0..=plies {
            let counts = pos.fullmoves().get() >= self.span.from_move;
            let left = u32::try_from(plies - ply).unwrap_or(u32::MAX);
            for t in &mut tracks {
                t.run = if t.fits && counts { t.run + 1 } else { 0 };
                if t.run >= want && (left == 0 || !self.span.at_end) {
                    return true;
                }
            }
            // A side's men are only captured by the other's moves.
            let (mover, other) = (left.div_ceil(2), left / 2);
            let (by_white, by_black) =
                if pos.turn() == Color::White { (mover, other) } else { (other, mover) };
            tracks.retain(|t| {
                t.needed.is_some_and(|(white, black)| white <= by_black && black <= by_white)
                    && t.run.saturating_add(left) >= want
            });
            if ply == plies || tracks.is_empty() {
                return false;
            }
            let Some(m) = next(&pos, ply) else { return false };
            let changes = m.is_capture() || m.is_promotion();
            pos.play_unchecked(m);
            if changes {
                let now = material(&pos);
                tracks.iter_mut().for_each(|t| t.material_changed(&now));
            }
        }
        false
    }
}

/// `R+P`, `2 minor pieces+≤3 P`, `Q+any R/B`; `bare king` for none.
impl fmt::Display for SideMaterial {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<String> = Vec::new();
        let mut any: Vec<&str> = Vec::new();
        let minors_say = self.minors != CountRange::ANY;
        let rows = [
            (self.queens, "Q", 10),
            (self.rooks, "R", 10),
            (self.bishops, "B", 10),
            (self.knights, "N", 10),
            (self.minors, "minor piece", 10),
            (self.pawns, "P", 8),
        ];
        for (range, name, most) in rows {
            let CountRange { min, max } = range;
            let plural = if name.len() > 1 && (min, max) != (1, 1) { "s" } else { "" };
            match (min, max) {
                (0, 0) => {}
                (0, m) if m >= most => {
                    // The minor pieces together say more than "any B/N".
                    if name.len() == 1 && !(minors_say && matches!(name, "B" | "N")) {
                        any.push(name);
                    }
                }
                (1, 1) => parts.push(name.to_owned()),
                (a, b) if a == b => parts.push(format!("{a} {name}{plural}")),
                (0, b) => parts.push(format!("≤{b} {name}{plural}")),
                (a, b) if b >= most => parts.push(format!("≥{a} {name}{plural}")),
                (a, b) => parts.push(format!("{a}–{b} {name}{plural}")),
            }
        }
        if !any.is_empty() {
            parts.push(if any.len() == 5 { "anything".to_owned() } else { format!("any {}", any.join("/")) });
        }
        if parts.is_empty() { f.write_str("bare king") } else { f.write_str(&parts.join("+")) }
    }
}

/// `R+P vs R (either colour), from move 40, at the end`.
impl fmt::Display for MaterialQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (white, black) = (&self.pattern.white, &self.pattern.black);
        if self.either_color {
            write!(f, "{white} vs {black} (either colour)")?;
        } else {
            write!(f, "White {white} vs Black {black}")?;
        }
        if self.span.from_move > 1 {
            write!(f, ", from move {}", self.span.from_move)?;
        }
        if self.span.min_positions > 1 {
            write!(f, ", for at least {} half-moves", self.span.min_positions)?;
        }
        if self.span.at_end {
            f.write_str(", at the end")?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::position::{from_fen, parse_uci};
    use proptest::prelude::*;

    const ANY: CountRange = CountRange::ANY;

    fn n(n: u8) -> CountRange {
        CountRange::exactly(n)
    }

    /// Rook and pawn against rook, White having the pawn.
    fn rook_ending() -> MaterialPattern {
        MaterialPattern {
            white: SideMaterial { rooks: n(1), pawns: n(1), ..SideMaterial::BARE_KING },
            black: SideMaterial { rooks: n(1), ..SideMaterial::BARE_KING },
        }
    }

    fn query(pattern: MaterialPattern) -> MaterialQuery {
        MaterialQuery { pattern, ..MaterialQuery::default() }
    }

    fn found(q: &MaterialQuery, fen: &str, ucis: &[&str]) -> bool {
        let start = from_fen(fen).unwrap();
        q.matches_line(start, ucis.len(), |pos, ply| Some(parse_uci(pos, ucis[ply]).expect(ucis[ply])))
    }

    #[test]
    fn a_side_is_tested_by_exact_counts_and_ranges() {
        let m = |fen: &str| material(&from_fen(fen).unwrap());
        let ending = m("4k3/8/8/8/8/8/r3P3/R3K3 w - - 0 1");
        assert!(rook_ending().matches(&ending));
        assert!(!rook_ending().swapped().matches(&ending));
        assert!(!rook_ending().matches(&m("4k3/8/8/8/8/5P2/r3P3/R3K3 w - - 0 1")), "a pawn too many");
        assert!(!rook_ending().matches(&m("4k2n/8/8/8/8/8/r3P3/R3K3 w - - 0 1")), "a knight besides");

        // Two minor pieces of any kind against a rook, with any pawns.
        let minors = MaterialPattern {
            white: SideMaterial {
                minors: n(2),
                bishops: ANY,
                knights: ANY,
                pawns: ANY,
                ..SideMaterial::BARE_KING
            },
            black: SideMaterial { rooks: n(1), pawns: ANY, ..SideMaterial::BARE_KING },
        };
        for (fen, yes) in [
            ("4k2r/pp6/8/8/8/8/PPP5/1NB1K3 w - - 0 1", true),
            ("4k2r/8/8/8/8/8/8/1NN1K3 w - - 0 1", true),
            ("4k2r/8/8/8/8/8/8/2B1KB2 w - - 0 1", true),
            ("4k2r/8/8/8/8/8/8/1NB1KB2 w - - 0 1", false),
            ("4k2r/8/8/8/8/8/8/2B1K3 w - - 0 1", false),
        ] {
            assert_eq!(minors.matches(&m(fen)), yes, "{fen}");
        }
        let few_pawns = SideMaterial { pawns: CountRange::new(1, 3), ..SideMaterial::default() };
        assert!(few_pawns.matches(&ByRole { pawn: 3, queen: 1, king: 1, ..ByRole::default() }));
        assert!(!few_pawns.matches(&ByRole { pawn: 4, king: 1, ..ByRole::default() }));
        assert!(!few_pawns.matches(&ByRole { king: 1, ..ByRole::default() }));
    }

    #[test]
    fn either_colour_finds_both_ways_round() {
        // Black has the pawn.
        let fen = "4k3/r3p3/8/8/8/8/8/R3K3 w - - 0 1";
        let mut q = query(rook_ending());
        assert!(!found(&q, fen, &[]));
        q.either_color = true;
        assert!(found(&q, fen, &[]));
    }

    #[test]
    fn the_span_says_which_positions_count() {
        // 1.Rxa7 leaves R+P vs nothing; before it R+P vs R stood for three
        // positions, the first of them after 1.Kxd2 took a knight.
        let fen = "4k3/r7/8/8/8/8/3nP3/R3K3 w - - 0 30";
        let moves = ["e1d2", "e8d8", "e2e4", "d8e8", "a1a7"];
        let with = |from_move, min_positions, at_end| MaterialQuery {
            span: Span { from_move, min_positions, at_end },
            ..query(rook_ending())
        };
        assert!(found(&with(0, 0, false), fen, &moves));
        assert!(found(&with(0, 4, false), fen, &moves));
        assert!(!found(&with(0, 5, false), fen, &moves), "four positions in a row, no more");
        assert!(found(&with(31, 0, false), fen, &moves));
        assert!(found(&with(32, 1, false), fen, &moves), "before 32.Rxa7 it's still there");
        assert!(!found(&with(32, 2, false), fen, &moves));
        assert!(!found(&with(33, 0, false), fen, &moves));
        assert!(!found(&with(0, 0, true), fen, &moves), "not at the end");
        assert!(found(&with(0, 4, true), fen, &moves[..4]));
        assert!(!found(&with(0, 5, true), fen, &moves[..4]));
        assert!(found(&with(32, 1, true), fen, &moves[..4]));
    }

    #[test]
    fn a_run_doesnt_mix_the_two_ways_round() {
        // A lone king fits both sides, so Black's promotion turns the way
        // round that fits: a pawn at most (as White), then a queen at most.
        let q = MaterialQuery {
            pattern: MaterialPattern {
                white: SideMaterial { pawns: CountRange::new(0, 1), ..SideMaterial::BARE_KING },
                black: SideMaterial { queens: CountRange::new(0, 1), ..SideMaterial::BARE_KING },
            },
            either_color: true,
            span: Span { min_positions: 2, ..Span::default() },
        };
        let fen = "4k3/8/8/8/8/K7/7p/8 b - - 0 1";
        assert!(!found(&q, fen, &["h2h1q"]), "each way round for one position");
        assert!(found(&q, fen, &["h2h1q", "a3a4"]));
    }

    #[test]
    fn promotions_and_en_passant_change_the_material() {
        let queen = query(MaterialPattern {
            white: SideMaterial { queens: n(1), ..SideMaterial::BARE_KING },
            black: SideMaterial::BARE_KING,
        });
        assert!(found(&queen, "8/P3k3/8/8/8/8/8/4K3 w - - 0 1", &["a7a8q"]));
        assert!(!found(&queen, "8/P3k3/8/8/8/8/8/4K3 w - - 0 1", &["a7a8r"]));
        let pawn = query(MaterialPattern {
            white: SideMaterial { pawns: n(1), ..SideMaterial::BARE_KING },
            black: SideMaterial::BARE_KING,
        });
        assert!(found(&pawn, "4k3/3p4/8/4P3/8/8/8/4K3 b - - 0 1", &["d7d5", "e5d6"]));
    }

    #[test]
    fn a_line_that_cant_get_there_isnt_read() {
        let mut asked = 0;
        let q = MaterialQuery { either_color: true, ..query(rook_ending()) };
        // 27 captures from the starting position to three men: not in 26 plies.
        assert!(!q.matches_line(Chess::default(), 26, |_, _| {
            asked += 1;
            None
        }));
        assert_eq!(asked, 0);
        // No pawns left to promote, and no rook.
        assert!(!q.matches_line(from_fen("4k3/8/8/8/8/8/8/Q3K2q w - - 0 1").unwrap(), 300, |_, _| {
            asked += 1;
            None
        }));
        assert_eq!(asked, 0);
        // A move that can't be read ends the search.
        assert!(!q.matches_line(Chess::default(), 300, |_, _| None));
    }

    #[test]
    fn searches_are_described() {
        let mut q = query(rook_ending());
        assert_eq!(q.to_string(), "White R+P vs Black R");
        q.either_color = true;
        q.span = Span { from_move: 40, min_positions: 6, at_end: true };
        assert_eq!(
            q.to_string(),
            "R+P vs R (either colour), from move 40, for at least 6 half-moves, at the end"
        );
        let side = |s: SideMaterial| s.to_string();
        assert_eq!(side(SideMaterial::default()), "anything");
        assert_eq!(side(SideMaterial::BARE_KING), "bare king");
        let two_minors = SideMaterial { minors: n(2), queens: n(0), rooks: n(0), ..SideMaterial::default() };
        assert_eq!(side(two_minors), "2 minor pieces+any P");
        assert_eq!(
            side(SideMaterial { rooks: n(2), pawns: CountRange::new(0, 8), ..SideMaterial::BARE_KING }),
            "2 R+any P"
        );
        assert_eq!(side(SideMaterial { pawns: CountRange::new(2, 8), ..SideMaterial::BARE_KING }), "≥2 P");
        assert_eq!(side(SideMaterial { pawns: CountRange::new(0, 3), ..SideMaterial::BARE_KING }), "≤3 P");
        assert_eq!(side(SideMaterial { pawns: CountRange::new(1, 3), ..SideMaterial::BARE_KING }), "1–3 P");
    }

    /// What [`MaterialQuery::matches_line`] must say, the slow way: every
    /// stretch of positions looked at, with no giving up early.
    fn by_definition(q: &MaterialQuery, positions: &[Chess]) -> bool {
        let want = q.span.min_positions.max(1) as usize;
        let mut ways = vec![q.pattern];
        if q.either_color {
            ways.push(q.pattern.swapped());
        }
        ways.iter().any(|p| {
            positions.windows(want).enumerate().any(|(i, w)| {
                (!q.span.at_end || i + want == positions.len())
                    && w.iter()
                        .all(|pos| pos.fullmoves().get() >= q.span.from_move && p.matches(&material(pos)))
            })
        })
    }

    /// A game from move choices, liking captures and promotions so that
    /// material comes and goes.
    fn play(start: &Chess, picks: &[u16]) -> (Vec<Chess>, Vec<Move>) {
        let mut positions = vec![start.clone()];
        let mut moves = Vec::new();
        for &pick in picks {
            let pos = positions.last().expect("the start").clone();
            let legal = pos.legal_moves();
            if legal.is_empty() {
                break;
            }
            let busy: Vec<Move> =
                legal.iter().copied().filter(|m| m.is_capture() || m.is_promotion()).collect();
            let from: &[Move] = if pick % 3 != 0 && !busy.is_empty() { &busy } else { &legal };
            let m = from[usize::from(pick / 3) % from.len()];
            positions.push(pos.play(m).expect("a legal move"));
            moves.push(m);
        }
        (positions, moves)
    }

    fn range() -> impl Strategy<Value = CountRange> {
        prop_oneof![
            3 => Just(ANY),
            2 => (0u8..3).prop_map(CountRange::exactly),
            2 => (0u8..3, 0u8..7).prop_map(|(a, b)| CountRange::new(a, a + b)),
        ]
    }

    fn side() -> impl Strategy<Value = SideMaterial> {
        (range(), range(), range(), range(), range(), range()).prop_map(
            |(queens, rooks, bishops, knights, minors, pawns)| SideMaterial {
                queens,
                rooks,
                bishops,
                knights,
                minors,
                pawns,
            },
        )
    }

    /// A side as it stands in some position, give or take: random ranges
    /// alone would hardly ever match.
    fn near(have: &ByRole<u8>, slack: u8) -> SideMaterial {
        let around = |n: u8| CountRange::new(n.saturating_sub(slack), n + slack);
        SideMaterial {
            queens: around(have.queen),
            rooks: around(have.rook),
            bishops: around(have.bishop),
            knights: around(have.knight),
            minors: around(have.bishop + have.knight),
            pawns: around(have.pawn),
        }
    }

    const STARTS: [&str; 4] = [
        "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
        "r3k2r/pp3ppp/2n2n2/8/8/2N2N2/PP3PPP/R3K2R b KQkq - 0 17",
        "4k3/PPP5/8/8/8/8/5ppp/4K3 w - - 0 40",
        "3rk3/3p1P2/8/8/8/8/2p1P3/4KR2 b - - 0 50",
    ];

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(400))]

        #[test]
        fn giving_up_early_never_misses_a_game(
            start in 0..STARTS.len(),
            picks in proptest::collection::vec(any::<u16>(), 0..90),
            sides in (side(), side()),
            like in proptest::option::weighted(0.7, (any::<proptest::sample::Index>(), 0u8..2)),
            either_color in any::<bool>(),
            swap in any::<bool>(),
            span in (0u32..60, 0u32..6, any::<bool>()),
        ) {
            let (positions, moves) = play(&from_fen(STARTS[start]).unwrap(), &picks);
            let mut pattern = match like {
                Some((at, slack)) => {
                    let m = material(at.get(&positions));
                    MaterialPattern { white: near(&m.white, slack), black: near(&m.black, slack) }
                }
                None => MaterialPattern { white: sides.0, black: sides.1 },
            };
            if swap {
                pattern = pattern.swapped();
            }
            let span = Span { from_move: span.0, min_positions: span.1, at_end: span.2 };
            let q = MaterialQuery { pattern, either_color, span };
            let got = q.matches_line(positions[0].clone(), moves.len(), |pos, ply| {
                assert_eq!(pos, &positions[ply]);
                Some(moves[ply])
            });
            prop_assert_eq!(got, by_definition(&q, &positions), "{}", q);
        }
    }
}
