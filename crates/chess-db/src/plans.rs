//! The Plan Explorer (OPEN-16, ChessBase's Plan Explorer): where the pieces
//! go in the games that reach a position, whatever the order of the moves.
//!
//! A *plan* is the route of one piece from where it stands: `c2–c4`, then
//! `c4–d5`. [`plan_tree`] follows every piece of both sides through the next
//! moves of each game and counts the games behind each route, so a move
//! that comes three moves later counts as one played at once.
//! [`plan_games`] finds the strongest games with one plan.
//!
//! Both read the games' next moves, which the position index doesn't keep.

use std::collections::HashMap;
use std::sync::Mutex;

use chess_core::shakmaty::{CastlingSide, Chess, Color, Move, Position, Role, Square};

use crate::blob::{mainline_window, move_at};
use crate::positions::{PositionHits, RawGame, for_each_batch, for_each_game};
use crate::record::IndexRecord;
use crate::reference::{TopGame, reached_games, read_top_games, top_key};
use crate::{Database, DbError, GameId, NoProgress, Progress};

/// Moves of one piece followed at most (ChessBase's Move 1 to Move 5).
pub const PLAN_STEPS: usize = 5;
/// How many moves of each side to look ahead: the default and the most.
pub const DEFAULT_PLAN_MOVES: u16 = 10;
pub const MAX_PLAN_MOVES: u16 = 40;
/// Plans played in fewer games than this share (in percent) of the side's
/// most played plan are left out: the lowest threshold there is.
pub const MIN_PLAN_PERCENT: u64 = 1;

/// One plan, packed: the side, the piece and the squares it goes through.
/// From the highest bit used: colour (1 bit), role (3), steps (3), then the
/// start square and [`PLAN_STEPS`] squares (6 bits each, the first highest,
/// unused ones 0). 43 bits, so JavaScript can hold it as a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PlanKey(u64);

const SQUARE_BITS: usize = 6 * (PLAN_STEPS + 1);
const STEPS_SHIFT: usize = SQUARE_BITS;
const ROLE_SHIFT: usize = STEPS_SHIFT + 3;
const COLOR_SHIFT: usize = ROLE_SHIFT + 3;

impl PlanKey {
    /// A piece on `at` that hasn't moved yet.
    fn start(color: Color, role: Role, at: Square) -> PlanKey {
        let color = u64::from(color.is_white());
        PlanKey((color << COLOR_SHIFT) | ((role as u64) << ROLE_SHIFT) | ((at as u64) << (6 * PLAN_STEPS)))
    }

    pub fn steps(self) -> usize {
        ((self.0 >> STEPS_SHIFT) & 7) as usize
    }

    /// The plan going on to `to`; `None` past [`PLAN_STEPS`].
    fn then(self, to: Square) -> Option<PlanKey> {
        let steps = self.steps();
        (steps < PLAN_STEPS)
            .then(|| PlanKey((self.0 + (1 << STEPS_SHIFT)) | ((to as u64) << (6 * (PLAN_STEPS - 1 - steps)))))
    }

    /// The plan without its last step; `None` for a plan of one step.
    pub fn parent(self) -> Option<PlanKey> {
        let steps = self.steps();
        (steps > 1).then(|| {
            let last = 6 * (PLAN_STEPS - steps);
            PlanKey((self.0 - (1 << STEPS_SHIFT)) & !(63 << last))
        })
    }

    pub fn color(self) -> Color {
        Color::from_white((self.0 >> COLOR_SHIFT) & 1 == 1)
    }

    /// The piece as it starts (a promoted pawn's plan stays a pawn's).
    pub fn role(self) -> Role {
        Role::try_from(((self.0 >> ROLE_SHIFT) & 7) as u8).expect("a plan key holds a role")
    }

    /// The start square, then one per step.
    pub fn squares(self) -> Vec<Square> {
        (0..=self.steps()).map(|i| Square::new(((self.0 >> (6 * (PLAN_STEPS - i))) & 63) as u32)).collect()
    }

    pub fn to_u64(self) -> u64 {
        self.0
    }

    /// The key `raw` stands for, if it's one with at least a step.
    pub fn from_u64(raw: u64) -> Option<PlanKey> {
        let key = PlanKey(raw);
        let role = ((raw >> ROLE_SHIFT) & 7) as u8;
        ((1..=PLAN_STEPS).contains(&key.steps())
            && Role::try_from(role).is_ok()
            && raw >> (COLOR_SHIFT + 1) == 0)
            .then_some(key)
    }
}

/// The games behind a plan (or all of them) and how they ended.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PlanStats {
    pub games: u32,
    pub white_wins: u32,
    pub draws: u32,
    pub black_wins: u32,
}

impl PlanStats {
    /// `result` as in [`crate::GameStat`].
    fn add(&mut self, result: u8) {
        self.games += 1;
        match result {
            1 => self.white_wins += 1,
            2 => self.black_wins += 1,
            3 => self.draws += 1,
            _ => {}
        }
    }

    fn merge(&mut self, o: &PlanStats) {
        self.games += o.games;
        self.white_wins += o.white_wins;
        self.draws += o.draws;
        self.black_wins += o.black_wins;
    }
}

/// A plan and how the same piece went on, most games first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub key: PlanKey,
    pub stats: PlanStats,
    pub next: Vec<Plan>,
}

/// The plans from a position.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plans {
    /// Most games first, down to [`MIN_PLAN_PERCENT`] of the first.
    pub white: Vec<Plan>,
    pub black: Vec<Plan>,
    /// The games whose moves were read: those reaching the position,
    /// deleted ones left out.
    pub total: PlanStats,
}

/// Adds the plans in `moves` (move bytes) from `pos` to `out`, each once.
fn plans_of(pos: &Chess, moves: &[u8], out: &mut Vec<PlanKey>) {
    out.clear();
    let mut pos = pos.clone();
    // The plan of the piece on each square; `None` once it's past its last
    // step (or on an empty square).
    let mut on: [Option<PlanKey>; 64] = std::array::from_fn(|i| {
        let at = Square::new(i as u32);
        pos.board().piece_at(at).map(|p| PlanKey::start(p.color, p.role, at))
    });
    for &b in moves {
        // A hash collision could give an impossible move; stop there.
        let Some(m) = move_at(&pos, b) else { break };
        let (from, to, rook) = match m {
            Move::Castle { king, rook } => {
                let side = if rook > king { CastlingSide::KingSide } else { CastlingSide::QueenSide };
                (king, side.king_to(pos.turn()), Some((rook, side.rook_to(pos.turn()))))
            }
            _ => (m.from().expect("standard chess has no drops"), m.to(), None),
        };
        let plan = on[from as usize].take().and_then(|p| p.then(to));
        // Castling is the king's plan. The rook's starts where castling
        // puts it, so Rf1–e1 is one plan whenever the king castled.
        if let Some((rook_from, rook_to)) = rook {
            on[rook_from as usize] = None;
            on[rook_to as usize] = Some(PlanKey::start(pos.turn(), Role::Rook, rook_to));
        }
        on[to as usize] = plan;
        // Two rooks can share a plan (one leaves f1, castling puts the
        // other there): the game counts once.
        if let Some(p) = plan.filter(|p| !out.contains(p)) {
            out.push(p);
        }
        pos.play_unchecked(m);
    }
}

/// The plans of both sides in the next `moves` moves (of each side) of the
/// games `hits` found at `pos` (see [`crate::find_position`]). It reads
/// every game, so run it as a job for common positions.
pub fn plan_tree(
    db: &Mutex<Database>,
    pos: &Chess,
    hits: &PositionHits,
    moves: u16,
    progress: &dyn Progress,
) -> Result<Plans, DbError> {
    let games = reached_games(db, hits)?;
    let plies = window(moves);
    type Counts = (PlanStats, HashMap<PlanKey, PlanStats>);
    let work = |first: usize, batch: &[RawGame]| -> Counts {
        let mut counts = Counts::default();
        let (mut bytes, mut plans) = (Vec::new(), Vec::new());
        for (i, (id, _, blob)) in batch.iter().enumerate() {
            let i = first + i;
            bytes.clear();
            if let Err(e) = mainline_window(blob, usize::from(games.plies[i]), plies, &mut bytes) {
                log::warn!("plans: skipping game {id}: {e}");
                continue;
            }
            let result = games.stats[i].result;
            counts.0.add(result);
            plans_of(pos, &bytes, &mut plans);
            for &p in &plans {
                counts.1.entry(p).or_default().add(result);
            }
        }
        counts
    };
    let mut total = PlanStats::default();
    let mut counts: HashMap<PlanKey, PlanStats> = HashMap::new();
    for_each_batch(db, &games.ids, progress, &work, &mut |parts| {
        for (t, part) in parts {
            total.merge(&t);
            for (k, s) in part {
                counts.entry(k).or_default().merge(&s);
            }
        }
        Ok(())
    })?;
    let [white, black] = [Color::White, Color::Black].map(|c| build(&counts, c));
    Ok(Plans { white, black, total })
}

fn window(moves: u16) -> usize {
    usize::from(moves.clamp(1, MAX_PLAN_MOVES)) * 2
}

/// One side's plans as trees.
fn build(counts: &HashMap<PlanKey, PlanStats>, color: Color) -> Vec<Plan> {
    let most = counts.iter().filter(|(k, _)| k.color() == color).map(|(_, s)| s.games).max().unwrap_or(0);
    // A plan has at least the games of any that goes on from it, so a kept
    // plan's parent is kept too.
    let mut by_parent: HashMap<Option<PlanKey>, Vec<PlanKey>> = HashMap::new();
    for (k, s) in counts {
        if k.color() == color && u64::from(s.games) * 100 >= MIN_PLAN_PERCENT * u64::from(most) {
            by_parent.entry(k.parent()).or_default().push(*k);
        }
    }
    fn level(
        parent: Option<PlanKey>,
        by_parent: &HashMap<Option<PlanKey>, Vec<PlanKey>>,
        counts: &HashMap<PlanKey, PlanStats>,
    ) -> Vec<Plan> {
        let mut plans: Vec<Plan> = by_parent
            .get(&parent)
            .into_iter()
            .flatten()
            .map(|&key| Plan { key, stats: counts[&key], next: level(Some(key), by_parent, counts) })
            .collect();
        plans.sort_unstable_by_key(|p| (std::cmp::Reverse(p.stats.games), p.key));
        plans
    }
    level(None, &by_parent, counts)
}

/// The strongest `limit` games (as the Reference tab orders its top games)
/// among `hits` that have `plan` within `moves` moves of `pos`. It reads
/// the games strongest first and stops when it has enough. It still orders
/// every game of `hits` first, so at a common position of millions of games
/// a call takes a good fraction of a second and tens of bytes per game:
/// don't run many at once.
pub fn plan_games(
    db: &Mutex<Database>,
    pos: &Chess,
    hits: &PositionHits,
    moves: u16,
    plan: PlanKey,
    limit: usize,
) -> Result<Vec<TopGame>, DbError> {
    let games = reached_games(db, hits)?;
    let mut keys: Vec<u128> =
        (0..games.ids.len()).map(|i| top_key(&games.stats[i], games.ids[i], games.plies[i])).collect();
    keys.sort_unstable_by(|a, b| b.cmp(a));
    let plies = window(moves);
    let mut found: Vec<u128> = Vec::new();
    // Small reads first: a common plan is found in the first games.
    let (mut start, mut size) = (0, 512);
    while start < keys.len() && found.len() < limit {
        let part = &keys[start..keys.len().min(start + size)];
        let ids: Vec<GameId> = part.iter().map(|&k| (k >> 16) as GameId).collect();
        let ply_of: HashMap<GameId, u16> = ids.iter().copied().zip(part.iter().map(|&k| k as u16)).collect();
        let work = |id: GameId, _: &IndexRecord, blob: &[u8]| {
            let (mut bytes, mut plans) = (Vec::new(), Vec::new());
            if mainline_window(blob, usize::from(ply_of[&id]), plies, &mut bytes).is_err() {
                return false;
            }
            plans_of(pos, &bytes, &mut plans);
            plans.contains(&plan)
        };
        let mut next = part.iter();
        for_each_game(db, &ids, &NoProgress, &work, &mut |batch| {
            found.extend(next.by_ref().zip(batch).filter(|(_, hit)| *hit).map(|(&k, _)| k));
            Ok(())
        })?;
        start += size;
        size = (size * 4).min(32_768);
    }
    found.truncate(limit);
    read_top_games(&db.lock().expect("db lock"), &found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{find_position, update_position_index};
    use chess_core::pgn::read_pgn_str;
    use chess_core::position::parse_uci;

    fn db_of(pgn: &str) -> (tempfile::TempDir, Mutex<Database>) {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Plans")).unwrap();
        for g in read_pgn_str(pgn) {
            db.append(&g).unwrap();
        }
        let db = Mutex::new(db);
        update_position_index(&db, &NoProgress).unwrap();
        (dir, db)
    }

    fn after(ucis: &str) -> Chess {
        let mut pos = Chess::default();
        for u in ucis.split_whitespace() {
            let m = parse_uci(&pos, u).unwrap();
            pos.play_unchecked(m);
        }
        pos
    }

    fn name(k: PlanKey) -> String {
        let squares: Vec<String> = k.squares().iter().map(|s| s.to_string()).collect();
        format!("{}{}", k.role().upper_char(), squares.join("-"))
    }

    /// Every plan with its games, parents before what goes on from them.
    fn list(plans: &[Plan]) -> Vec<String> {
        plans
            .iter()
            .flat_map(|p| std::iter::once(format!("{}:{}", name(p.key), p.stats.games)).chain(list(&p.next)))
            .collect()
    }

    fn tree(db: &Mutex<Database>, pos: &Chess, moves: u16) -> Plans {
        plan_tree(db, pos, &find_position(db, pos).unwrap(), moves, &NoProgress).unwrap()
    }

    #[test]
    fn keys_pack_and_unpack() {
        let k = PlanKey::start(Color::White, Role::King, Square::H8);
        assert_eq!(k.steps(), 0);
        assert_eq!(PlanKey::from_u64(k.to_u64()), None, "no step, no plan");
        let mut k = k;
        for (i, to) in [Square::A1, Square::H8, Square::A1, Square::B2, Square::H8].into_iter().enumerate() {
            let next = k.then(to).unwrap();
            assert_eq!(next.steps(), i + 1);
            assert_eq!(next.parent(), (i > 0).then_some(k));
            assert_eq!(PlanKey::from_u64(next.to_u64()), Some(next));
            k = next;
        }
        assert_eq!(name(k), "Kh8-a1-h8-a1-b2-h8");
        assert_eq!((k.color(), k.role()), (Color::White, Role::King));
        assert_eq!(k.then(Square::A1), None, "past the last step");
        assert!(k.to_u64() < 1 << 53, "a JavaScript number holds it");
        assert_eq!(PlanKey::from_u64(u64::MAX), None);
        assert_eq!(PlanKey::from_u64(0), None);
    }

    #[test]
    fn a_plan_counts_whenever_it_is_played() {
        // d2-d4 at once, later, and never; the pawn that goes on to c5 or e5.
        let (_d, db) = db_of(
            "[Result \"1-0\"]\n1. d4 Nf6 2. c4 c5 3. dxc5 1-0\n\n\
             [Result \"0-1\"]\n1. Nf3 Nf6 2. c4 c5 3. d4 e6 4. dxc5 0-1\n\n\
             [Result \"1/2-1/2\"]\n1. e4 e5 2. Nf3 Nf6 1/2-1/2\n\n\
             [Result \"*\"]\n1. d4 e5 2. dxe5 *\n",
        );
        let plans = tree(&db, &Chess::default(), 10);
        assert_eq!(
            list(&plans.white),
            ["Pd2-d4:3", "Pd2-d4-c5:2", "Pd2-d4-e5:1", "Pc2-c4:2", "Ng1-f3:2", "Pe2-e4:1"]
        );
        assert_eq!(list(&plans.black), ["Ng8-f6:3", "Pc7-c5:2", "Pe7-e5:2", "Pe7-e6:1"]);
        assert_eq!(plans.total, PlanStats { games: 4, white_wins: 1, draws: 1, black_wins: 1 });
        assert_eq!(plans.white[0].stats, PlanStats { games: 3, white_wins: 1, draws: 0, black_wins: 1 });
    }

    #[test]
    fn looks_only_as_far_ahead_as_asked() {
        let (_d, db) = db_of("1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 *");
        assert_eq!(list(&tree(&db, &Chess::default(), 1).white), ["Pe2-e4:1"]);
        assert_eq!(list(&tree(&db, &Chess::default(), 2).black), ["Pe7-e5:1", "Nb8-c6:1"]);
        assert_eq!(tree(&db, &Chess::default(), 3).white.len(), 3);
        // From Black's move, two moves of each side still.
        let plans = tree(&db, &after("e2e4"), 2);
        assert_eq!(list(&plans.white), ["Ng1-f3:1", "Bf1-b5:1"]);
        assert_eq!(list(&plans.black), ["Pe7-e5:1", "Nb8-c6:1"]);
        // Out of range: the nearest that is.
        assert_eq!(tree(&db, &Chess::default(), 0), tree(&db, &Chess::default(), 1));
        assert_eq!(tree(&db, &Chess::default(), u16::MAX), tree(&db, &Chess::default(), 3));
    }

    #[test]
    fn castling_is_the_kings_and_the_rook_starts_from_there() {
        let (_d, db) = db_of("1. e4 e5 2. Nf3 Nc6 3. Bb5 Nf6 4. O-O Be7 5. Re1 O-O 6. Bf1 Re8 *");
        let plans = tree(&db, &Chess::default(), 10);
        let white = list(&plans.white);
        assert!(white.contains(&"Ke1-g1:1".to_owned()), "{white:?}");
        assert!(white.contains(&"Rf1-e1:1".to_owned()), "{white:?}");
        assert!(white.contains(&"Bf1-b5-f1:1".to_owned()), "{white:?}");
        assert!(!white.iter().any(|p| p.starts_with("Rh1")), "{white:?}");
        assert!(list(&plans.black).contains(&"Rf8-e8:1".to_owned()));
    }

    #[test]
    fn captured_pieces_stop_and_long_routes_are_cut() {
        // The knight goes b1-c3-d5-c7, takes a8 and is taken there.
        let (_d, db) = db_of(
            "1. Nc3 a6 2. Nd5 b6 3. Nxc7+ Qxc7 4. Nf3 Qd6 5. Ng1 Qe6 6. Nf3 Qf6 7. Ng1 Qg6 8. Nf3 Qh6 9. Ng1 *",
        );
        let plans = tree(&db, &Chess::default(), 20);
        let white = list(&plans.white);
        assert!(white.contains(&"Nb1-c3-d5-c7:1".to_owned()), "{white:?}");
        assert!(white.contains(&"Ng1-f3-g1-f3-g1-f3:1".to_owned()), "{white:?}");
        let longest = list(&plans.black).into_iter().max_by_key(String::len).unwrap();
        assert_eq!(longest, "Qd8-c7-d6-e6-f6-g6:1", "five steps at most");
    }

    #[test]
    fn a_promoted_pawn_keeps_its_plan() {
        let (_d, db) = db_of("[FEN \"8/P3k3/8/8/8/8/4K3/8 w - - 0 1\"]\n\n1. a8=Q Kd6 2. Qa1 *");
        let pos = chess_core::position::from_fen("8/P3k3/8/8/8/8/4K3/8 w - - 0 1").unwrap();
        assert_eq!(list(&tree(&db, &pos, 5).white), ["Pa7-a8:1", "Pa7-a8-a1:1"]);
    }

    #[test]
    fn deleted_games_do_not_count_and_rare_plans_are_left_out() {
        let mut pgn = "1. e4 e5 *\n\n".repeat(150);
        pgn += "1. a3 a6 *\n\n";
        pgn += &"1. h3 h6 *\n\n".repeat(2);
        let (_d, db) = db_of(&pgn);
        let start = Chess::default();
        // 1% of 150 is 1.5: one game is too few, two aren't.
        assert_eq!(list(&tree(&db, &start, 10).white), ["Pe2-e4:150", "Ph2-h3:2"]);
        db.lock().unwrap().set_deleted_many(&[0, 1], true).unwrap();
        let plans = tree(&db, &start, 10);
        assert_eq!((plans.total.games, plans.white[0].stats.games), (151, 148));
        assert_eq!(tree(&db, &after("d2d4"), 10), Plans::default(), "no game there");
    }

    #[test]
    fn a_plans_games_come_strongest_first() {
        let game =
            |elo: u16, moves: &str| format!("[WhiteElo \"{elo}\"]\n[BlackElo \"{elo}\"]\n\n{moves} *\n\n");
        let mut pgn = String::new();
        // 600 stronger games without the plan, past the first read.
        for _ in 0..600 {
            pgn += &game(2700, "1. e4 e5 2. Nf3");
        }
        pgn += &game(2100, "1. e4 e5 2. f4 exf4");
        pgn += &game(2500, "1. e4 e5 2. Nc3 Nc6 3. f4");
        pgn += &game(2300, "1. e4 e5 2. f4 d5");
        let (_d, db) = db_of(&pgn);
        let pos = after("e2e4 e7e5");
        let hits = find_position(&db, &pos).unwrap();
        let f4 = PlanKey::start(Color::White, Role::Pawn, Square::F2).then(Square::F4).unwrap();
        let ids = |moves, limit| -> Vec<GameId> {
            plan_games(&db, &pos, &hits, moves, f4, limit).unwrap().iter().map(|g| g.row.id).collect()
        };
        assert_eq!(ids(10, 100), [601, 602, 600]);
        assert_eq!(ids(10, 2), [601, 602]);
        assert_eq!(ids(1, 100), [602, 600], "only as far ahead as asked");
        assert_eq!(plan_games(&db, &pos, &hits, 10, f4, 1).unwrap()[0].ply, 2);
    }
}
