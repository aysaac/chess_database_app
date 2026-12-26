//! The player dossier (REF-01): one player's results with each colour,
//! score by year, opponents and best games ([`player_dossier`]), and what
//! they play and meet at a position with one colour ([`player_tree`]).
//!
//! The dossier reads every game's record to find the player's (the names
//! have no index of their own), so it runs as a job on a big database. The
//! tree then only looks at those games: the position index (SRCH-04) says
//! which of them reach a position, and where it can't, the player's own
//! games are replayed.

use std::cmp::Reverse;
use std::collections::HashMap;
use std::sync::Mutex;

use chess_core::position;
use chess_core::shakmaty::{Chess, Move};

use crate::crosstable::{Outcome, Who, outcome, performance, rounded_mean};
use crate::positions::{
    NO_MOVE, PosEntry, TreeStats, find_position, for_each_game, game_entries, ranked_moves,
};
use crate::record::{FLAG_SETUP, IndexRecord};
use crate::reference::{TopGame, top_games, top_key};
use crate::{Database, DbError, GameId, GameSet, GameStat, NameKind, NoProgress, Progress};

/// From about this many games in the database, finding a player's takes
/// long enough (some 20 ms with the records cached, more from a slow disk)
/// to run as a job with progress and Cancel.
pub const DOSSIER_JOB_GAMES: u32 = 1_000_000;
/// Opponents listed, most games first.
pub const OPPONENTS: usize = 100;
/// Best games listed.
pub const BEST_GAMES: usize = 100;
/// The player's games replayed at most for a position the index can't
/// answer; beyond that the tree is marked partial.
const REPLAY_LIMIT: usize = 20_000;
/// Records read at a time while looking for the player's games.
const CHUNK: u32 = 64 * 1024;

/// Results from the player's side.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tally {
    pub games: u32,
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    /// Games without a result; they don't count for the score.
    pub unfinished: u32,
    /// Games with a result against an opponent with an Elo, forfeits left
    /// out: those the performance is over, as in the cross-tables (DB-16).
    pub rated: u32,
    rated_half_points: u32,
    opponent_elo_sum: u64,
}

impl Tally {
    fn add(&mut self, g: &Seen) {
        self.games += 1;
        match g.outcome {
            Outcome::Win => self.wins += 1,
            Outcome::Draw => self.draws += 1,
            Outcome::Loss => self.losses += 1,
            Outcome::Unfinished => self.unfinished += 1,
        }
        if let Some(half) = g.outcome.half_points()
            && g.opponent_elo != 0
            && !g.forfeit
        {
            self.rated += 1;
            self.rated_half_points += half;
            self.opponent_elo_sum += u64::from(g.opponent_elo);
        }
    }

    /// Points per game with a result, 0…1.
    pub fn score(&self) -> Option<f64> {
        let decided = self.wins + self.draws + self.losses;
        (decided > 0).then(|| (f64::from(self.wins) + 0.5 * f64::from(self.draws)) / f64::from(decided))
    }

    /// Average Elo of the opponents in the [`rated`](Self::rated) games.
    pub fn average_opponent(&self) -> Option<u16> {
        (self.rated > 0).then(|| rounded_mean(self.opponent_elo_sum, u64::from(self.rated)) as u16)
    }

    /// FIDE performance rating over the [`rated`](Self::rated) games.
    pub fn performance(&self) -> Option<i32> {
        performance(self.average_opponent()?, self.rated_half_points, self.rated)
    }
}

/// A game as the player saw it.
struct Seen {
    white: bool,
    outcome: Outcome,
    /// Decided without a move played.
    forfeit: bool,
    own_elo: u16,
    opponent: u32,
    opponent_elo: u16,
    date: u32,
}

impl Seen {
    fn of(r: &IndexRecord, player: u32) -> Seen {
        let white = r.white == player;
        let outcome = outcome(r.result, white);
        let (own_elo, opponent, opponent_elo) =
            if white { (r.white_elo, r.black, r.black_elo) } else { (r.black_elo, r.white, r.white_elo) };
        Seen {
            white,
            outcome,
            forfeit: matches!(outcome, Outcome::Win | Outcome::Loss)
                && r.plies == 0
                && r.flags & FLAG_SETUP == 0,
            own_elo,
            opponent,
            opponent_elo,
            date: r.date,
        }
    }

    fn year(&self) -> u16 {
        (self.date >> 9) as u16
    }
}

/// The score of one year.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct YearScore {
    /// 0: the games without a year.
    pub year: u16,
    pub tally: Tally,
    elo_sum: u64,
    elo_count: u32,
}

impl YearScore {
    /// The player's average Elo in the year's games.
    pub fn average_elo(&self) -> Option<u16> {
        (self.elo_count > 0).then(|| rounded_mean(self.elo_sum, u64::from(self.elo_count)) as u16)
    }
}

/// The score against one opponent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opponent {
    pub name: String,
    pub tally: Tally,
    /// Latest year they met (0 = unknown).
    pub last_year: u16,
}

/// A player's games with each colour, ascending, deleted ones left out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlayerGames {
    pub white: Vec<GameId>,
    pub black: Vec<GameId>,
    /// [`Database::compactions`] when they were found: another number means
    /// other games have these ids now.
    compactions: u64,
}

impl PlayerGames {
    pub fn with(&self, white: bool) -> &[GameId] {
        if white { &self.white } else { &self.black }
    }

    /// The [`Database::compactions`] these games, and everything else in the
    /// dossier, were found at.
    pub fn compactions(&self) -> u64 {
        self.compactions
    }
}

/// Everything about a player but the openings (see [`player_tree`]).
#[derive(Debug, Clone, Default)]
pub struct Dossier {
    pub name: String,
    pub white: Tally,
    pub black: Tally,
    pub all: Tally,
    /// Newest first; the games without a year last.
    pub years: Vec<YearScore>,
    /// Most games first, then the last met, then by name; at most
    /// [`OPPONENTS`]. Unnamed opponents ("?", a bye) aren't listed.
    pub opponents: Vec<Opponent>,
    /// How many different opponents there are.
    pub opponent_count: u32,
    /// Wins, against the strongest opponent first, then the newest; at most
    /// [`BEST_GAMES`]. Forfeits aren't listed: there's no game to see.
    pub best_games: Vec<TopGame>,
    /// Wins `best_games` was taken from.
    pub win_count: u32,
    /// The player's Elo in their latest game with one, and the game's year.
    pub elo: Option<(u16, u16)>,
    /// Their highest Elo, and the first year they had it.
    pub peak_elo: Option<(u16, u16)>,
    pub games: PlayerGames,
}

/// A player's id and the records of their games, from the database as it was
/// after this many compactions.
struct Records {
    player: u32,
    games: Vec<(GameId, IndexRecord)>,
    compactions: u64,
}

/// The records of `name`'s games, deleted ones and games against themself
/// left out. A compaction during the scan starts it over.
fn records_of(db: &Mutex<Database>, name: &str, progress: &dyn Progress) -> Result<Records, DbError> {
    if Who::of(name) != Who::Player {
        return Err(DbError::Invalid("A dossier needs a player's name.".into()));
    }
    'scan: loop {
        let (player, count, compactions) = {
            let db = db.lock().expect("db lock");
            let id = db.names(NameKind::Player).id_of(name);
            let id = id.ok_or_else(|| {
                DbError::Invalid(format!("There is no player called “{name}” in {}.", db.name()))
            })?;
            (id, db.count(), db.compactions())
        };
        let mut games = Vec::new();
        let mut start = 0;
        while start < count {
            progress.check_cancelled()?;
            let records = {
                let db = db.lock().expect("db lock");
                if db.compactions() != compactions {
                    continue 'scan;
                }
                db.records(start, CHUNK)?
            };
            games.extend(
                (start..)
                    .zip(records)
                    .filter(|(_, r)| (r.white == player) != (r.black == player) && !r.is_deleted()),
            );
            start = start.saturating_add(CHUNK);
            progress.report(u64::from(start.min(count)), u64::from(count));
        }
        return Ok(Records { player, games, compactions });
    }
}

fn split(records: &Records) -> PlayerGames {
    let player = records.player;
    let ids = |white: bool| {
        records.games.iter().filter(|(_, r)| (r.white == player) == white).map(|&(id, _)| id).collect()
    };
    PlayerGames { white: ids(true), black: ids(false), compactions: records.compactions }
}

/// The dossier of the player called `name`, exactly as the database spells
/// it. Reads every game's record: from [`DOSSIER_JOB_GAMES`] games on, run
/// it as a job.
pub fn player_dossier(db: &Mutex<Database>, name: &str, progress: &dyn Progress) -> Result<Dossier, DbError> {
    loop {
        let records = records_of(db, name, progress)?;
        let guard = db.lock().expect("db lock");
        // Names and games are read below by the ids found: they must still
        // mean the same.
        if guard.compactions() == records.compactions {
            return build(&guard, name, &records);
        }
    }
}

fn build(db: &Database, name: &str, records: &Records) -> Result<Dossier, DbError> {
    let mut d = Dossier { name: name.to_owned(), games: split(records), ..Dossier::default() };
    let mut years: HashMap<u16, YearScore> = HashMap::new();
    let mut opponents: HashMap<u32, (Tally, u16)> = HashMap::new();
    let mut wins: Vec<(Reverse<u16>, Reverse<u32>, Reverse<GameId>)> = Vec::new();
    // (date, game, Elo) of the latest game with an Elo.
    let mut latest: Option<(u32, GameId, u16)> = None;
    for (id, r) in &records.games {
        let g = Seen::of(r, records.player);
        let year = g.year();
        d.all.add(&g);
        if g.white {
            d.white.add(&g)
        } else {
            d.black.add(&g)
        }
        let y = years.entry(year).or_default();
        y.year = year;
        y.tally.add(&g);
        if g.own_elo != 0 {
            y.elo_sum += u64::from(g.own_elo);
            y.elo_count += 1;
            latest = latest.max(Some((g.date, *id, g.own_elo)));
            // The first year of a tie; one without a year only if no other has it.
            let earlier = |old: u16| year != 0 && (old == 0 || year < old);
            if d.peak_elo.is_none_or(|(elo, y)| g.own_elo > elo || g.own_elo == elo && earlier(y)) {
                d.peak_elo = Some((g.own_elo, year));
            }
        }
        let o = opponents.entry(g.opponent).or_default();
        o.0.add(&g);
        o.1 = o.1.max(year);
        if g.outcome == Outcome::Win && !g.forfeit {
            wins.push((Reverse(g.opponent_elo), Reverse(g.date), Reverse(*id)));
        }
    }
    d.elo = latest.map(|(date, _, elo)| (elo, (date >> 9) as u16));

    d.years = years.into_values().collect();
    d.years.sort_unstable_by_key(|y| Reverse(y.year));

    let names = db.names(NameKind::Player);
    let mut opponents: Vec<(&str, Tally, u16)> = opponents
        .into_iter()
        .map(|(id, (tally, last))| (names.get(id), tally, last))
        .filter(|(name, _, _)| Who::of(name) == Who::Player)
        .collect();
    d.opponent_count = opponents.len() as u32;
    opponents.sort_unstable_by_key(|(name, t, last)| (Reverse(t.games), Reverse(*last), *name));
    opponents.truncate(OPPONENTS);
    d.opponents = opponents
        .into_iter()
        .map(|(name, tally, last_year)| Opponent { name: name.to_owned(), tally, last_year })
        .collect();

    d.win_count = wins.len() as u32;
    wins.sort_unstable();
    wins.truncate(BEST_GAMES);
    d.best_games = wins
        .into_iter()
        .map(|(_, _, Reverse(id))| Ok(TopGame { row: db.row(id)?, ply: 0 }))
        .collect::<Result<_, DbError>>()?;
    Ok(d)
}

/// What a player plays, and meets, at a position with one colour. The
/// stats' Elos are the player's and the opponents', whoever is to move; the
/// opponents' are counted as in a [`Tally`], over the same games.
#[derive(Debug, Clone, Default)]
pub struct PlayerTree {
    pub total: TreeStats,
    /// In the opening tree's order; `None`: games that ended here.
    pub moves: Vec<(Option<Move>, TreeStats)>,
    /// The strongest of the games, as in the Reference tab.
    pub top_games: Vec<TopGame>,
    /// Some games couldn't be checked: the index doesn't cover the position
    /// or them, and the player has too many to replay.
    pub partial: bool,
}

/// The player's games with one colour (`games`, see [`player_dossier`])
/// reaching `pos`, `ply` plies into a game from the usual start. `None` if
/// the database was compacted since `games` were found: make the dossier
/// again.
pub fn player_tree(
    db: &Mutex<Database>,
    games: &PlayerGames,
    white: bool,
    pos: &Chess,
    ply: usize,
) -> Result<Option<PlayerTree>, DbError> {
    let ids = games.with(white);
    let current = |db: &Database| db.compactions() == games.compactions;
    let hits = find_position(db, pos)?;
    let covered = !hits.partial && ply <= usize::from(hits.max_ply);
    let partial = !covered && ids.len() > REPLAY_LIMIT;
    let entries = if covered || partial {
        let own = GameSet::from_ids(ids);
        hits.entries.into_iter().filter(|e| own.contains(e.game)).collect()
    } else {
        if !current(&db.lock().expect("db lock")) {
            return Ok(None);
        }
        match replay(db, ids, pos) {
            Ok(entries) => entries,
            // The ids may have run past the end of a compacted database.
            Err(_) if !current(&db.lock().expect("db lock")) => return Ok(None),
            Err(e) => return Err(e),
        }
    };

    let mut db = db.lock().expect("db lock");
    if !current(&db) {
        return Ok(None);
    }
    db.game_stats()?;
    let db: &Database = &db;
    let stats: &[GameStat] = db.loaded_stats();
    let mut total = TreeStats::default();
    let mut by_move: [TreeStats; 256] = std::array::from_fn(|_| TreeStats::default());
    let mut top = Vec::with_capacity(entries.len());
    for e in &entries {
        let Some(g) = stats.get(e.game as usize).filter(|g| !g.deleted) else { continue };
        // The same games as in `Tally::add`: only one that ends at the start
        // position has no moves.
        let forfeit = matches!(g.result, 1 | 2) && e.ply == 0 && e.next == NO_MOVE;
        let mut counted = *g;
        if g.result == 0 || forfeit {
            *(if white { &mut counted.black_elo } else { &mut counted.white_elo }) = 0;
        }
        total.add(&counted, white);
        by_move[usize::from(e.next)].add(&counted, white);
        top.push(top_key(g, e.game, e.ply));
    }
    let moves = ranked_moves(pos, &by_move).into_iter().map(|(next, m)| (m, by_move[next].clone())).collect();
    Ok(Some(PlayerTree { total, moves, top_games: top_games(db, top)?, partial }))
}

/// Where each of `ids` first reaches `pos`, from its moves.
fn replay(db: &Mutex<Database>, ids: &[GameId], pos: &Chess) -> Result<Vec<PosEntry>, DbError> {
    let key = position::hash(pos);
    let work = |id: GameId, rec: &IndexRecord, blob: &[u8]| {
        let mut entries = Vec::new();
        match game_entries(id, rec, blob, None, &mut entries) {
            Ok(_) => entries.into_iter().find(|e| e.key == key),
            Err(e) => {
                log::warn!("player tree: skipping game {id}: {e}");
                None
            }
        }
    };
    let mut out = Vec::new();
    for_each_game(db, ids, &NoProgress, &work, &mut |batch| {
        out.extend(batch.into_iter().flatten());
        Ok(())
    })?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::update_position_index;
    use chess_core::notation::san;
    use chess_core::pgn::read_pgn_str;
    use chess_core::position::parse_uci;
    use chess_core::shakmaty::Position;

    /// Also what `scripts/smoke/dossier.js` counts on.
    const PGN: &str = include_str!("../../../testdata/pgn/dossier.pgn");

    /// The fixture, with Tal's 1.h4 game (the ninth) deleted.
    fn db() -> (tempfile::TempDir, Mutex<Database>) {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Tal")).unwrap();
        for g in read_pgn_str(PGN) {
            db.append(&g).unwrap();
        }
        assert_eq!(db.count(), 10);
        db.set_deleted(8, true).unwrap();
        (dir, Mutex::new(db))
    }

    const TAL: &str = "Tal, Mikhail";

    fn wdlu(t: &Tally) -> (u32, u32, u32, u32, u32) {
        (t.games, t.wins, t.draws, t.losses, t.unfinished)
    }

    fn after(ucis: &[&str]) -> Chess {
        let mut pos = Chess::default();
        for u in ucis {
            let m = parse_uci(&pos, u).unwrap();
            pos.play_unchecked(m);
        }
        pos
    }

    fn moves(pos: &Chess, t: &PlayerTree) -> Vec<String> {
        t.moves
            .iter()
            .map(|(m, s)| format!("{}:{}", m.map_or("end".into(), |m| san(pos, m)), s.games))
            .collect()
    }

    #[test]
    fn results_by_colour_and_year() {
        let (_d, db) = db();
        let d = player_dossier(&db, TAL, &NoProgress).unwrap();
        // The deleted game and the one against himself don't count.
        assert_eq!((&d.games.white[..], &d.games.black[..]), (&[0, 2, 3, 4][..], &[1, 5, 6][..]));
        assert_eq!(wdlu(&d.white), (4, 3, 0, 1, 0));
        assert_eq!(wdlu(&d.black), (3, 1, 1, 0, 1));
        assert_eq!(wdlu(&d.all), (7, 4, 1, 1, 1));
        assert_eq!(d.all.score(), Some(0.75), "4½ of 6: the unfinished game doesn't count");
        // White: beat 2720, lost to 2740. The win over an unrated player and
        // the forfeit aren't in the performance.
        assert_eq!((d.white.rated, d.white.average_opponent()), (2, Some(2730)));
        assert_eq!(d.white.performance(), Some(2730));
        let years: Vec<_> = d.years.iter().map(|y| (y.year, y.tally.games, y.average_elo())).collect();
        assert_eq!(
            years,
            [(1961, 3, Some(2650)), (1960, 2, Some(2700)), (1959, 1, Some(2690)), (0, 1, Some(2700))]
        );
        assert_eq!(d.elo, Some((2650, 1961)), "from the latest game with an Elo");
        assert_eq!(d.peak_elo, Some((2700, 1960)));
    }

    #[test]
    fn opponents_and_best_games() {
        let (_d, db) = db();
        let d = player_dossier(&db, TAL, &NoProgress).unwrap();
        let list: Vec<_> =
            d.opponents.iter().map(|o| (o.name.as_str(), o.tally.games, o.last_year)).collect();
        // "?" isn't listed; Smyslov's three first.
        assert_eq!(
            list,
            [("Smyslov, Vassily", 3, 1961), ("Botvinnik, Mikhail", 2, 1960), ("Amateur", 1, 1961)]
        );
        assert_eq!(d.opponent_count, 3);
        // Wins by the opponent's Elo, the unrated one last; no forfeit.
        assert_eq!(d.best_games.iter().map(|g| g.row.id).collect::<Vec<_>>(), [0, 6, 3]);
        assert_eq!(d.win_count, 3);
    }

    #[test]
    fn unknown_and_unnamed_players() {
        let (_d, db) = db();
        for name in ["Tal", "tal, mikhail", "?", "", "bye"] {
            assert!(matches!(player_dossier(&db, name, &NoProgress), Err(DbError::Invalid(_))), "{name}");
        }
        // A name whose games are all deleted has an empty dossier.
        db.lock().unwrap().set_deleted_many(&[3], true).unwrap();
        let d = player_dossier(&db, "Amateur", &NoProgress).unwrap();
        assert_eq!((d.all.games, d.all.score(), d.elo, d.years.len()), (0, None, None, 0));
    }

    #[test]
    fn cancels() {
        struct Stop;
        impl Progress for Stop {
            fn report(&self, _: u64, _: u64) {}
            fn is_cancelled(&self) -> bool {
                true
            }
        }
        let (_d, db) = db();
        assert!(matches!(player_dossier(&db, TAL, &Stop), Err(DbError::Cancelled)));
    }

    #[test]
    fn tree_with_and_without_the_index() {
        let (_d, db) = db();
        let d = player_dossier(&db, TAL, &NoProgress).unwrap();
        let games = &d.games;
        let start = Chess::default();
        // 1.d4 d5 2.e4 e6 and 1.e4 e6 2.d4 d5 are the same position.
        let french = after(&["e2e4", "e7e6", "d2d4", "d7d5"]);
        let check = |what: &str| {
            let t = player_tree(&db, games, true, &start, 0).unwrap().unwrap();
            assert_eq!(moves(&start, &t), ["e4:2", "d4:1", "end:1"], "{what}");
            assert_eq!((t.total.games, t.partial), (4, false), "{what}");
            // The strongest first, as in the Reference tab.
            assert_eq!(t.top_games.iter().map(|g| g.row.id).collect::<Vec<_>>(), [4, 2, 0, 3], "{what}");
            let t = player_tree(&db, games, true, &french, 4).unwrap().unwrap();
            assert_eq!(moves(&french, &t), ["end:2"], "{what}");
            // As Black: what the opponents open with, Elos still from his side.
            let t = player_tree(&db, games, false, &start, 0).unwrap().unwrap();
            assert_eq!(t.total.games, 3, "{what}");
            assert_eq!((t.total.elo_sum, t.total.elo_count), (2700 + 2650, 2), "{what}");
            // …and the opponents' without the unfinished game, as in the results.
            assert_eq!(t.total.average_opponent(), d.black.average_opponent(), "{what}");
            let t = player_tree(&db, games, true, &start, 0).unwrap().unwrap();
            // …nor the forfeit.
            assert_eq!(t.total.average_opponent(), Some(2730), "{what}");
        };
        check("not indexed");
        update_position_index(&db, &NoProgress).unwrap();
        check("indexed");
        // Past the indexed plies his games are replayed.
        let t = player_tree(&db, games, true, &french, 100).unwrap().unwrap();
        assert_eq!(t.total.games, 2);
    }

    #[test]
    fn a_compaction_makes_the_games_stale() {
        let (_d, db) = db();
        let games = player_dossier(&db, TAL, &NoProgress).unwrap().games;
        let start = Chess::default();
        db.lock().unwrap().set_deleted(0, true).unwrap();
        // Deleted since: left out.
        assert_eq!(player_tree(&db, &games, true, &start, 0).unwrap().unwrap().total.games, 3);
        db.lock().unwrap().compact(&NoProgress).unwrap();
        assert!(player_tree(&db, &games, true, &start, 0).unwrap().is_none());
        assert!(player_tree(&db, &games, true, &start, 100).unwrap().is_none());
        let games = player_dossier(&db, TAL, &NoProgress).unwrap().games;
        assert_eq!(games.white, [1, 2, 3]);
        assert_eq!(player_tree(&db, &games, true, &start, 0).unwrap().unwrap().total.games, 3);
    }
}
