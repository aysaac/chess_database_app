//! Replay training (TRN-03): the rules of guessing a game's moves. What a
//! guess is worth, which moves count as the game's, hints, the preview of a
//! later position (the "radar board"), and putting the guesses into the
//! notation. No engine runs here: the caller brings the evaluations.
//!
//! **Scoring** works on winning chances (Lichess's model, as in the blunder
//! check), so half a pawn costs less in a won position than in a level one.
//! A guess is compared with the engine's best move and with the game's own:
//! the game's move, or one that loses hardly more, always gets full points.

use std::collections::HashSet;

use chess_core::game::{Game, Nag, NodeId};
use chess_core::notation::san;
use chess_core::openings;
use chess_core::position::{self, castle_king_target};
use chess_core::shakmaty::{Chess, Color, Move, Position, Role, Square};

use crate::Score;
use crate::review::{Judgement, chances};

/// Points for a guess that's as good as the game's move.
pub const FULL_POINTS: u32 = 10;
/// How much worse than the best move (winning chances, −1…+1) still gets
/// full points: about a third of a pawn in a level position. It also hides
/// the noise between two short searches.
const TOLERANCE: f64 = 0.06;
/// From here on a guess is a mistake: no points, and another try.
const MISTAKE: f64 = 0.2;
/// The best move is this much better than any other: a tactical moment.
const TACTICAL_GAP: f64 = 0.3;
/// How the comment on a saved guess starts. It outlives the training: a
/// repertoire opened again must not take the guess for one of its moves.
const GUESS_MARK: &str = "Guessed in training";
/// The comment where a saved line of analysis leaves the game, as lasting.
const LINE_MARK: &str = "Analysed in training";
/// How the comment starts that holds a line going on where the game's ends.
const END_MARK: &str = "Training analysis";
/// Half moves the radar board looks ahead.
pub const RADAR_PLIES: usize = 6;

/// How a guess compares, from best to worst.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The move played in the game (or one of the repertoire's).
    Game,
    /// Another move, as good as the game's or close to the best.
    Good,
    /// Playable, but the best move is better: a few points.
    Inaccurate,
    /// A sound move that isn't in the repertoire: no points there.
    OffRepertoire,
    /// No engine to say how good it is: not counted.
    Unjudged,
    /// Try again, or see the game's move.
    Mistake,
    Blunder,
}

impl Verdict {
    /// Whether the move is bad, not just another one.
    pub fn is_mistake(self) -> bool {
        matches!(self, Verdict::Mistake | Verdict::Blunder)
    }

    /// Whether the board goes back for another try: after a mistake, and in
    /// a repertoire after any move that isn't in it.
    pub fn stops(self) -> bool {
        self.is_mistake() || self == Verdict::OffRepertoire
    }

    /// The move symbol for the guess in the notation.
    pub fn nag(self) -> Option<Nag> {
        match self {
            Verdict::Inaccurate => Some(Judgement::Inaccuracy.nag()),
            Verdict::Mistake => Some(Judgement::Mistake.nag()),
            Verdict::Blunder => Some(Judgement::Blunder.nag()),
            _ => None,
        }
    }
}

/// Evaluations of one position's moves, from the mover's point of view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Evals {
    pub yours: Score,
    pub game: Score,
    pub best: Score,
}

/// What a guess other than the game's move is worth: the verdict and its
/// points.
pub fn judge(e: &Evals) -> (Verdict, u32) {
    let yours = chances(e.yours);
    let loss = chances(e.best) - yours;
    if loss <= TOLERANCE || yours >= chances(e.game) - TOLERANCE {
        return (Verdict::Good, FULL_POINTS);
    }
    if loss >= MISTAKE {
        let blunder = loss >= 0.3;
        return (if blunder { Verdict::Blunder } else { Verdict::Mistake }, 0);
    }
    let share = (MISTAKE - loss) / (MISTAKE - TOLERANCE);
    let points = ((share * f64::from(FULL_POINTS)).round() as u32).clamp(1, FULL_POINTS - 1);
    (Verdict::Inaccurate, points)
}

/// Whether a guess turned a game that wasn't lost into a lost one.
pub fn is_losing(best: Score, yours: Score) -> bool {
    best.win_chance() >= 0.4 && yours.win_chance() <= 0.25
}

/// Whether the position `pos` has one move far better than all others (the
/// two best lines' scores, for the side to move) that isn't just taking
/// back on `last_to`.
pub fn is_tactical(
    pos: &Chess,
    best: Move,
    best_score: Score,
    second: Option<Score>,
    last_to: Option<Square>,
) -> bool {
    let Some(second) = second else { return false };
    let recapture = best.is_capture() && last_to == Some(best.to());
    pos.legal_moves().len() > 1 && !recapture && chances(best_score) - chances(second) >= TACTICAL_GAP
}

// ---- which moves are the game's ---------------------------------------------

/// The moves of the game at `at` that a guess may match: the main
/// continuation, or with `repertoire` every one. Moves put there by the
/// training itself (`added`, or by an earlier one, which their comments
/// tell) or marked `?!`, `?` or `??` aren't the repertoire's.
pub fn answers(game: &Game, at: NodeId, repertoire: bool, added: &HashSet<NodeId>) -> Vec<NodeId> {
    let own = game.node(at).children.iter().copied().filter(|c| !added.contains(c));
    if !repertoire {
        return own.take(1).collect();
    }
    let wrong = |id: &NodeId| {
        let node = game.node(*id);
        node.nags.iter().any(|n| matches!(n.0, 2 | 4 | 6))
            || node.comment_after.starts_with(GUESS_MARK)
            || node.comment_after.starts_with(LINE_MARK)
    };
    own.filter(|c| !wrong(c)).collect()
}

/// (moves in the subtree at `id` not in `seen`, all its moves).
fn weigh(game: &Game, id: NodeId, added: &HashSet<NodeId>, seen: &HashSet<NodeId>) -> (usize, usize) {
    let (mut new, mut all) = (0, 0);
    let mut stack = vec![id];
    while let Some(n) = stack.pop() {
        all += 1;
        new += usize::from(!seen.contains(&n));
        stack.extend(answers(game, n, true, added));
    }
    (new, all)
}

/// The move that training plays at `at`: the game's, or in a repertoire
/// the one with the most moves behind it that weren't trained yet (`seen`),
/// so going through it again takes other lines.
pub fn next_move(
    game: &Game,
    at: NodeId,
    repertoire: bool,
    added: &HashSet<NodeId>,
    seen: &HashSet<NodeId>,
) -> Option<NodeId> {
    let options = answers(game, at, repertoire, added);
    if options.len() < 2 {
        return options.first().copied();
    }
    // `max_by_key` takes the last of equals; the first (the main line) counts here.
    options.into_iter().rev().max_by_key(|&id| weigh(game, id, added, seen))
}

/// How many of a repertoire's moves were trained, and how many it has.
pub fn progress(game: &Game, added: &HashSet<NodeId>, seen: &HashSet<NodeId>) -> (usize, usize) {
    let (new, all) = answers(game, NodeId::ROOT, true, added)
        .into_iter()
        .map(|id| weigh(game, id, added, seen))
        .fold((0, 0), |(a, b), (n, m)| (a + n, b + m));
    (all - new, all)
}

/// The position a few moves after `at`, or the last one if the game ends
/// before; None at the end.
pub fn radar(
    game: &Game,
    at: NodeId,
    repertoire: bool,
    added: &HashSet<NodeId>,
    seen: &HashSet<NodeId>,
) -> Option<Chess> {
    let mut cur = at;
    for _ in 0..RADAR_PLIES {
        match next_move(game, cur, repertoire, added, seen) {
            Some(next) => cur = next,
            None => break,
        }
    }
    (cur != at).then(|| game.position_at(cur))
}

/// Whether known theory goes on after `at`: the line from there still
/// reaches a named opening position (OPEN-11).
pub fn in_theory(game: &Game, at: NodeId, repertoire: bool, added: &HashSet<NodeId>) -> bool {
    let seen = HashSet::new();
    let mut cur = at;
    let mut pos = game.position_at(at);
    for _ in game.path(at).len()..openings::CLASSIFY_PLIES {
        let Some(next) = next_move(game, cur, repertoire, added, &seen) else { return false };
        pos.play_unchecked(game.node(next).mv.expect("non-root node has a move"));
        if openings::at_position(&pos).is_some() {
            return true;
        }
        cur = next;
    }
    false
}

// ---- hints ------------------------------------------------------------------

/// The hints to find a move, each saying more than the last. The final two
/// also mark a square on the board.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hint {
    pub text: String,
    pub square: Option<Square>,
}

fn piece_name(role: Role) -> &'static str {
    match role {
        Role::Pawn => "pawn",
        Role::Knight => "knight",
        Role::Bishop => "bishop",
        Role::Rook => "rook",
        Role::Queen => "queen",
        Role::King => "king",
    }
}

/// Which part of the board a square is on, by file.
fn wing(sq: Square) -> &'static str {
    match sq.file() as u32 {
        0..=2 => "on the queenside",
        3 | 4 => "in the centre",
        _ => "on the kingside",
    }
}

/// Hints for `mv` in `pos`, vague ones first.
pub fn hints(pos: &Chess, mv: Move) -> Vec<Hint> {
    let from = mv.from().expect("standard chess moves have an origin");
    let to = castle_king_target(mv).unwrap_or(mv.to());
    let piece = piece_name(mv.role());
    let mut after = pos.clone();
    after.play_unchecked(mv);

    let idea = if mv.is_castle() {
        "Think about your king's safety".to_owned()
    } else if mv.is_promotion() {
        "A pawn is ready to promote".to_owned()
    } else if mv.role() == Role::Pawn && !mv.is_capture() {
        format!("Make a pawn move {}", wing(from))
    } else {
        format!("Move a {piece}").replace("a king", "your king")
    };
    let forcing = match (after.is_check(), mv.capture()) {
        (true, Some(_)) => Some("Look for a capture that gives check".to_owned()),
        (true, None) => Some("Look for a check".to_owned()),
        (false, Some(role)) => Some(format!("You can take a {}", piece_name(role))),
        (false, None) => None,
    };
    let mut out = vec![Hint { text: idea, square: None }];
    out.extend(forcing.map(|text| Hint { text, square: None }));
    out.push(Hint { text: format!("Move the {piece} on {from}"), square: Some(from) });
    out.push(Hint { text: format!("It goes to {to}"), square: Some(to) });
    out
}

// ---- saving -----------------------------------------------------------------

/// A guess to put into the notation.
#[derive(Debug, Clone)]
pub struct SavedGuess {
    /// The move before the guess.
    pub at: NodeId,
    pub mv: Move,
    pub verdict: Verdict,
    /// The answer to it, for a mistake.
    pub refutation: Vec<Move>,
    pub comment: String,
}

/// What saving did.
#[derive(Debug, Default)]
pub struct Saved {
    /// The moves added.
    pub added: Vec<NodeId>,
    /// Anything at all: a line at the end of the game only adds a comment.
    pub changed: bool,
}

/// Adds the guesses that weren't the game's moves as variations, with a
/// symbol and a comment, and the analysed lines (each a game set up at the
/// position after its node). Everything already in the game stays: a move
/// that has comments or symbols keeps them, and the game's own lines get no
/// longer, as their moves are the ones to guess: a line that goes on where
/// one ends becomes a comment there. `earlier`: the moves added by saves
/// before this one, which may grow.
pub fn save_into(
    game: &mut Game,
    guesses: &[SavedGuess],
    lines: &[(NodeId, Game)],
    earlier: &HashSet<NodeId>,
) -> Saved {
    let mut ours = earlier.clone();
    let mut out = Saved::default();
    for g in guesses {
        if !game.is_attached(g.at) || !game.position_at(g.at).is_legal(g.mv) {
            continue;
        }
        let mut cur = match game.find_child(g.at, g.mv) {
            // The game's own variation, with what it says about the move.
            Some(id) if !ours.contains(&id) => continue,
            Some(id) => id,
            None => {
                let id = game.add_child(g.at, g.mv);
                let node = game.node_mut(id);
                node.comment_after = g.comment.clone();
                node.nags.extend(g.verdict.nag());
                ours.insert(id);
                out.added.push(id);
                id
            }
        };
        for &mv in &g.refutation {
            if !game.position_at(cur).is_legal(mv) {
                break;
            }
            cur = game.find_child(cur, mv).unwrap_or_else(|| {
                let id = game.add_child(cur, mv);
                ours.insert(id);
                out.added.push(id);
                id
            });
        }
    }
    for (at, line) in lines {
        if !game.is_attached(*at)
            || position::hash(&game.position_at(*at)) != position::hash(&line.start_position())
        {
            continue;
        }
        let mut stack = vec![(NodeId::ROOT, *at)];
        while let Some((from, to)) = stack.pop() {
            if line.node(from).children.is_empty() {
                continue;
            }
            if game.node(to).children.is_empty() && !ours.contains(&to) {
                let text = format!("{END_MARK}: {}", line_text(line, from));
                let comment = &mut game.node_mut(to).comment_after;
                if !comment.contains(&text) {
                    if !comment.is_empty() {
                        comment.push(' ');
                    }
                    comment.push_str(&text);
                    out.changed = true;
                }
                continue;
            }
            for &child in &line.node(from).children {
                let mv = line.node(child).mv.expect("non-root node has a move");
                let id = game.find_child(to, mv).unwrap_or_else(|| {
                    let id = game.add_child(to, mv);
                    if !ours.contains(&to) {
                        game.node_mut(id).comment_after = LINE_MARK.to_owned();
                    }
                    ours.insert(id);
                    out.added.push(id);
                    id
                });
                stack.push((child, id));
            }
        }
    }
    out.changed |= !out.added.is_empty();
    out
}

/// The lines after `from`, each to its end: `2... Nc6 3. Bb5; 2... d6`.
fn line_text(line: &Game, from: NodeId) -> String {
    let mut out = Vec::new();
    let mut stack = vec![(from, String::new())];
    while let Some((at, text)) = stack.pop() {
        let children = &line.node(at).children;
        if children.is_empty() {
            out.push(text);
            continue;
        }
        let pos = line.position_at(at);
        for &child in children.iter().rev() {
            let mv = line.node(child).mv.expect("non-root node has a move");
            let n = pos.fullmoves();
            let number = match (pos.turn(), text.is_empty()) {
                (Color::White, true) => format!("{n}. "),
                (Color::White, false) => format!(" {n}. "),
                (Color::Black, true) => format!("{n}... "),
                (Color::Black, false) => " ".to_owned(),
            };
            stack.push((child, format!("{text}{number}{}", san(&pos, mv))));
        }
    }
    out.join("; ")
}

/// The comment on a saved guess:
/// `Guessed in training: +0.12. Best was Nbd2: +0.35`,
/// from White's point of view.
pub fn saved_comment(pos: &Chess, evals: Option<&Evals>, best: Option<Move>) -> String {
    let Some(e) = evals else { return GUESS_MARK.to_owned() };
    let white = pos.turn() == Color::White;
    let show = |s: Score| s.for_white(white).display();
    let mut out = format!("{GUESS_MARK}: {}", show(e.yours));
    if let Some(best) = best {
        out.push_str(&format!(". Best was {}: {}", san(pos, best), show(e.best)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use chess_core::notation::uci;
    use chess_core::pgn::read_pgn_str;
    use chess_core::position::{from_fen, parse_uci};

    fn cp(yours: i32, game: i32, best: i32) -> Evals {
        Evals { yours: Score::Cp(yours), game: Score::Cp(game), best: Score::Cp(best) }
    }

    fn none() -> HashSet<NodeId> {
        HashSet::new()
    }

    fn move_of(game: &Game, id: NodeId) -> String {
        uci(game.node(id).mv.unwrap())
    }

    #[test]
    fn points_follow_the_winning_chances_lost() {
        assert_eq!(judge(&cp(20, 10, 35)), (Verdict::Good, 10), "close to the best");
        assert_eq!(judge(&cp(-90, -90, 40)), (Verdict::Good, 10), "no worse than the game's move");
        assert_eq!(judge(&cp(-75, -70, 40)), (Verdict::Good, 10), "hardly worse than the game's move");
        let (v, p) = judge(&cp(-40, 30, 30));
        assert_eq!(v, Verdict::Inaccurate);
        assert!((1..10).contains(&p), "{p}");
        assert_eq!(judge(&cp(-90, 40, 40)), (Verdict::Mistake, 0));
        assert_eq!(judge(&cp(-400, 40, 40)), (Verdict::Blunder, 0));
        // The same pawn matters less in a won position.
        assert_eq!(judge(&cp(900, 1000, 1000)).1, 10);
        let mate = Evals { yours: Score::Cp(200), game: Score::Mate(3), best: Score::Mate(3) };
        assert!(judge(&mate).0.stops());
    }

    #[test]
    fn losing_mistakes_and_tactical_moments() {
        assert!(is_losing(Score::Cp(0), Score::Cp(-500)));
        assert!(!is_losing(Score::Cp(-600), Score::Cp(-900)), "it was lost already");
        assert!(!is_losing(Score::Cp(500), Score::Cp(100)));

        // 1.e4 e5 2.Bc4 Nc6 3.Qh5 Nf6: Qxf7# or nothing.
        let pos = from_fen("r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4").unwrap();
        let mate = parse_uci(&pos, "h5f7").unwrap();
        assert!(is_tactical(&pos, mate, Score::Mate(1), Some(Score::Cp(20)), Some(Square::F6)));
        assert!(!is_tactical(&pos, mate, Score::Cp(40), Some(Score::Cp(20)), None));
        assert!(!is_tactical(&pos, mate, Score::Mate(1), None, None), "nothing to compare with");
        assert!(
            !is_tactical(&pos, mate, Score::Cp(500), Some(Score::Cp(0)), Some(Square::F7)),
            "taking back isn't a tactic"
        );
    }

    #[test]
    fn a_repertoire_counts_variations_and_goes_through_all_of_them() {
        let game =
            read_pgn_str("1. e4 e5 (1... c5 2. Nf3 d6 3. d4 (3. Bb5+)) (1... f6 $4) 2. Nf3 *").remove(0);
        let e4 = answers(&game, NodeId::ROOT, false, &none())[0];
        assert_eq!(answers(&game, e4, false, &none()).len(), 1);
        let replies = answers(&game, e4, true, &none());
        assert_eq!(replies.iter().map(|&n| move_of(&game, n)).collect::<Vec<_>>(), ["e7e5", "c7c5"]);
        assert_eq!(
            answers(&game, e4, true, &HashSet::from([replies[1]])).len(),
            1,
            "saved guesses don't count"
        );

        // More moves behind 1...c5; once they're seen, 1...e5.
        assert_eq!(next_move(&game, e4, false, &none(), &none()), Some(replies[0]));
        assert_eq!(next_move(&game, e4, true, &none(), &none()), Some(replies[1]));
        let mut seen = none();
        for start in [NodeId::ROOT; 3] {
            let mut at = start;
            while let Some(n) = next_move(&game, at, true, &none(), &seen) {
                seen.insert(n);
                at = n;
            }
        }
        assert_eq!(progress(&game, &none(), &none()), (0, 8));
        assert_eq!(progress(&game, &none(), &seen), (8, 8), "three runs cover the three lines");
    }

    #[test]
    fn radar_and_theory() {
        let game = read_pgn_str("1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. h4 h5 5. a4 *").remove(0);
        let ahead = radar(&game, NodeId::ROOT, false, &none(), &none()).unwrap();
        assert_eq!(
            position::to_fen(&ahead),
            "r1bqkbnr/1ppp1ppp/p1n5/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 0 4"
        );
        let end = game.line_end(NodeId::ROOT);
        let path = game.path(end);
        assert_eq!(radar(&game, path[7], false, &none(), &none()), Some(game.position_at(end)), "to the end");
        assert_eq!(radar(&game, end, false, &none(), &none()), None);
        assert!(in_theory(&game, NodeId::ROOT, false, &none()));
        assert!(in_theory(&game, path[4], false, &none()), "3...a6 has a name");
        assert!(!in_theory(&game, path[5], false, &none()));
    }

    #[test]
    fn hints_say_more_each_time() {
        let texts = |fen: &str, mv: &str| {
            let pos = from_fen(fen).unwrap();
            hints(&pos, parse_uci(&pos, mv).unwrap()).into_iter().map(|h| h.text).collect::<Vec<_>>()
        };
        let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        assert_eq!(
            texts(start, "h2h3"),
            ["Make a pawn move on the kingside", "Move the pawn on h2", "It goes to h3"]
        );
        let mate = "r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4";
        assert_eq!(texts(mate, "h5f7")[..2], ["Move a queen", "Look for a capture that gives check"]);
        let castle = "4k3/8/8/8/8/8/8/4K2R w K - 0 1";
        assert_eq!(texts(castle, "e1g1").last().unwrap(), "It goes to g1");
        assert_eq!(texts(castle, "e1e2")[0], "Move your king");
    }

    #[test]
    fn guesses_and_analysis_become_variations_and_nothing_is_lost() {
        let mut game = read_pgn_str("1. e4 {best} e5 (1... c5 {sharp}) 2. Nf3 *").remove(0);
        let e4 = game.root().children[0];
        let pos = game.position_at(e4);
        let guess = |mv: &str, verdict| SavedGuess {
            at: e4,
            mv: parse_uci(&pos, mv).unwrap(),
            verdict,
            refutation: Vec::new(),
            comment: saved_comment(&pos, None, None),
        };
        let mut f6 = guess("f7f6", Verdict::Mistake);
        let mut after = pos.clone();
        after.play_unchecked(f6.mv);
        f6.refutation = vec![parse_uci(&after, "d2d4").unwrap()];
        let mut line = Game::new(Default::default(), Some(pos.clone()));
        let d5 = line.add_child(NodeId::ROOT, parse_uci(&pos, "d7d5").unwrap());
        let take = parse_uci(&line.position_at(d5), "e4d5").unwrap();
        line.add_child(d5, take);

        let guesses = [f6, guess("c7c5", Verdict::Good)];
        let added = save_into(&mut game, &guesses, &[(e4, line.clone())], &none()).added;
        assert_eq!(added.len(), 4, "f6 d4, d5 exd5; c5 was there");
        let pgn = chess_core::pgn::write_game(&game).split_whitespace().collect::<Vec<_>>().join(" ");
        for part in [
            "{best}",
            "{sharp}",
            "1... f6 $2 {Guessed in training} 2. d4",
            "1... d5 {Analysed in training} 2. exd5",
        ] {
            assert!(pgn.contains(part), "{part} in {pgn}");
        }
        let ours = HashSet::from_iter(added);
        assert_eq!(answers(&game, e4, true, &ours).len(), 2, "the game's own");
        assert_eq!(answers(&game, e4, true, &none()).len(), 2, "also once the game is opened again");
        assert!(!save_into(&mut game, &guesses, &[(e4, line)], &ours).changed, "saving again adds nothing");
    }

    #[test]
    fn a_line_where_the_game_ends_doesnt_make_it_longer() {
        let mut game = read_pgn_str("1. e4 e5 {solid} *").remove(0);
        let e5 = game.line_end(NodeId::ROOT);
        let e4 = game.node(e5).parent.unwrap();
        // From before the last move, through it and past it.
        let mut line = Game::new(Default::default(), Some(game.position_at(e4)));
        let mut at = NodeId::ROOT;
        for mv in ["e7e5", "g1f3", "b8c6"] {
            at = line.add_child(at, parse_uci(&line.position_at(at), mv).unwrap());
        }
        let nf3 = line.node(at).parent.unwrap();
        line.add_child(nf3, parse_uci(&line.position_at(nf3), "d7d6").unwrap());
        let saved = save_into(&mut game, &[], &[(e4, line.clone())], &none());
        assert!(saved.changed && saved.added.is_empty());
        assert_eq!(game.line_end(NodeId::ROOT), e5);
        assert_eq!(game.node(e5).comment_after, "solid Training analysis: 2. Nf3 Nc6; 2. Nf3 d6");
        assert_eq!(answers(&game, e4, true, &none()), [e5], "still a move of the repertoire");
        assert!(!save_into(&mut game, &[], &[(e4, line)], &none()).changed, "saving again adds nothing");
    }

    #[test]
    fn comments_are_from_whites_side() {
        let pos = from_fen("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1").unwrap();
        let best = parse_uci(&pos, "g8f6").unwrap();
        assert_eq!(
            saved_comment(&pos, Some(&cp(-80, -20, -20)), Some(best)),
            "Guessed in training: +0.80. Best was Nf6: +0.20"
        );
        assert_eq!(saved_comment(&pos, None, None), "Guessed in training");
    }
}
