//! The player dossier (REF-01): a player's results, years, opponents and
//! best games (`player_dossier`, a job on a big database), and their
//! openings a position at a time (`dossier_tree`).
//!
//! Players are asked for by name, not by name id: a compaction or a merge
//! in another window renumbers those while a dossier is open.

use std::collections::VecDeque;
use std::sync::Arc;

use chess_core::notation::{san, uci};
use chess_core::openings;
use chess_core::position::parse_uci;
use chess_core::shakmaty::{Chess, Move, Position};
use chess_db::dossier::DOSSIER_JOB_GAMES;
use chess_db::{
    Database, Dossier, NameKind, NoProgress, PlayerGames, PlayerTree, Tally, TreeStats,
    player_dossier as make_dossier, player_games, player_tree,
};
use tauri::{AppHandle, Manager, State};

use crate::commands::db::{thousands, to_job_error};
use crate::commands::names::limit_to_name;
use crate::commands::reference::{line_to, positions, top_game_dto};
use crate::commands::tree::tree_row;
use crate::dto::{
    DbInfoDto, DossierDto, DossierEloDto, DossierOpponentDto, DossierReplyDto, DossierScoreDto,
    DossierTreeDto, DossierYearDto, GameLineDto, NameKindDto, OpeningDto, TreeRowDto,
};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::AppState;

/// Dossiers kept at most, over all windows.
const KEPT: usize = 8;

/// What a dossier was made from. Any change to the games makes a new key.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Key {
    handle: u32,
    name: String,
    generation: u64,
}

impl Key {
    fn new(handle: u32, name: &str, db: &Database) -> Key {
        Key { handle, name: name.to_owned(), generation: db.generation() }
    }
}

struct Kept {
    key: Key,
    /// None when only the games were found again, for the tree.
    dossier: Option<DossierDto>,
    games: Arc<PlayerGames>,
}

/// The dossiers made last, most recently used first.
#[derive(Default)]
pub struct Dossiers {
    kept: VecDeque<Kept>,
}

impl Dossiers {
    fn find(&mut self, key: &Key) -> Option<&Kept> {
        let i = self.kept.iter().position(|k| k.key == *key)?;
        let kept = self.kept.remove(i)?;
        self.kept.push_front(kept);
        self.kept.front()
    }

    fn put(&mut self, key: Key, dossier: Option<DossierDto>, games: Arc<PlayerGames>) {
        // Another state of the same database is of no use any more.
        self.kept.retain(|k| k.key.handle != key.handle || k.key.name != key.name);
        self.kept.push_front(Kept { key, dossier, games });
        self.kept.truncate(KEPT);
    }
}

fn internal(e: impl std::fmt::Display) -> AppError {
    AppError::new(ErrorCode::Internal, e.to_string())
}

fn some_year(year: u16) -> Option<u16> {
    (year > 0).then_some(year)
}

fn score_dto(t: &Tally) -> DossierScoreDto {
    DossierScoreDto {
        games: t.games,
        wins: t.wins,
        draws: t.draws,
        losses: t.losses,
        unfinished: t.unfinished,
        score: t.score(),
        avg_opponent: t.average_opponent(),
        performance: t.performance(),
        rated_games: t.rated,
    }
}

fn dossier_dto(d: Dossier) -> DossierDto {
    let elo = |e: Option<(u16, u16)>| e.map(|(elo, year)| DossierEloDto { elo, year: some_year(year) });
    DossierDto {
        all: score_dto(&d.all),
        white: score_dto(&d.white),
        black: score_dto(&d.black),
        years: d
            .years
            .iter()
            .map(|y| DossierYearDto {
                year: some_year(y.year),
                score: score_dto(&y.tally),
                elo: y.average_elo(),
            })
            .collect(),
        opponents: d
            .opponents
            .into_iter()
            .map(|o| DossierOpponentDto {
                score: score_dto(&o.tally),
                last_year: some_year(o.last_year),
                name: o.name,
            })
            .collect(),
        opponent_count: d.opponent_count,
        best_games: d.best_games.into_iter().map(top_game_dto).collect(),
        win_count: d.win_count,
        elo: elo(d.elo),
        peak_elo: elo(d.peak_elo),
        name: d.name,
    }
}

/// The dossier of the player called `name` in database `handle`. Finding
/// their games reads every game's record, so on a big database this starts
/// a job (with progress and Cancel) and returns it: ask again when it's
/// done. The last few are kept until their database changes.
#[tauri::command]
pub async fn player_dossier(
    app: AppHandle,
    state: State<'_, AppState>,
    handle: u32,
    name: String,
) -> AppResult<DossierReplyDto> {
    let db = state.db(handle)?;
    let (key, count) = {
        let db = db.lock().expect("db lock");
        (Key::new(handle, &name, &db), db.count())
    };
    if let Some(d) = state.dossiers.lock().expect("dossiers lock").find(&key).and_then(|k| k.dossier.clone())
    {
        return Ok(DossierReplyDto::Ready { dossier: Box::new(d) });
    }
    if count < DOSSIER_JOB_GAMES {
        let mut d = tauri::async_runtime::spawn_blocking(move || make_dossier(&db, &name, &NoProgress))
            .await
            .map_err(internal)??;
        let games = Arc::new(std::mem::take(&mut d.games));
        let dto = dossier_dto(d);
        state.dossiers.lock().expect("dossiers lock").put(key, Some(dto.clone()), games);
        return Ok(DossierReplyDto::Ready { dossier: Box::new(dto) });
    }
    // Each call has a job of its own, so closing the dossier in one window
    // doesn't cancel another's.
    let job = state.jobs.spawn("dossier", format!("Finding the games of {name}"), move |ctx| {
        let mut d = make_dossier(&db, &name, ctx).map_err(to_job_error)?;
        let games = Arc::new(std::mem::take(&mut d.games));
        let found = thousands(u64::from(d.all.games));
        app.state::<AppState>().dossiers.lock().expect("dossiers lock").put(key, Some(dossier_dto(d)), games);
        Ok(format!("Found {found} games of {name}"))
    });
    Ok(DossierReplyDto::Job { job })
}

/// The moves `ucis` from the usual start, and the position after them.
fn follow(ucis: &[String]) -> AppResult<(Vec<Move>, Chess)> {
    let mut pos = Chess::default();
    let mut moves = Vec::with_capacity(ucis.len());
    for u in ucis {
        let m = parse_uci(&pos, u)
            .ok_or_else(|| AppError::invalid(format!("“{u}” is not a legal move here.")))?;
        pos.play_unchecked(m);
        moves.push(m);
    }
    Ok((moves, pos))
}

/// A row of the player's tree: [`tree_row`] with the opponents' average Elo,
/// which says more than the player's own.
fn row(stats: &TreeStats, white: bool, mv: Option<(String, String)>) -> TreeRowDto {
    let opponents =
        (stats.opp_elo_count > 0).then(|| (stats.opp_elo_sum / u64::from(stats.opp_elo_count)) as u32);
    TreeRowDto { avg_elo: opponents, ..tree_row(stats, white, mv) }
}

fn tree_dto(moves: &[Move], pos: &Chess, white: bool, t: PlayerTree) -> DossierTreeDto {
    DossierTreeDto {
        path: positions(&Chess::default(), moves),
        opening: openings::at_position(pos).map(OpeningDto::from),
        total: row(&t.total, white, None),
        moves: t.moves.iter().map(|(m, s)| row(s, white, m.map(|m| (uci(m), san(pos, m))))).collect(),
        top_games: t.top_games.into_iter().map(top_game_dto).collect(),
        partial: t.partial,
    }
}

/// What `name` plays and meets with one colour after `moves` (UCI) from the
/// usual start, by any move order.
#[tauri::command]
pub async fn dossier_tree(
    app: AppHandle,
    handle: u32,
    name: String,
    white: bool,
    moves: Vec<String>,
) -> AppResult<DossierTreeDto> {
    tauri::async_runtime::spawn_blocking(move || {
        tree_of(&app.state::<AppState>(), handle, &name, white, &moves)
    })
    .await
    .map_err(internal)?
}

fn tree_of(
    state: &AppState,
    handle: u32,
    name: &str,
    white: bool,
    moves: &[String],
) -> AppResult<DossierTreeDto> {
    let (moves, pos) = follow(moves)?;
    let db = state.db(handle)?;
    loop {
        let key = Key::new(handle, name, &db.lock().expect("db lock"));
        let kept = state.dossiers.lock().expect("dossiers lock").find(&key).map(|k| k.games.clone());
        let games = match kept {
            Some(games) => games,
            None => {
                // The database changed since the dossier was made.
                let games = Arc::new(player_games(&db, name, &NoProgress)?);
                state.dossiers.lock().expect("dossiers lock").put(key, None, games.clone());
                games
            }
        };
        // None: compacted meanwhile, so the next turn finds the games again.
        if let Some(tree) = player_tree(&db, &games, white, &pos, moves.len())? {
            return Ok(tree_dto(&moves, &pos, white, tree));
        }
    }
}

/// A game's main line for the dossier's mini board, with where it reaches
/// the position after `moves`.
#[tauri::command]
pub async fn dossier_game_line(
    state: State<'_, AppState>,
    handle: u32,
    game: u32,
    moves: Vec<String>,
) -> AppResult<GameLineDto> {
    line_to(&state, handle, game, &follow(&moves)?.1)
}

/// Limits the game list to a player's games, as the Players list does.
#[tauri::command]
pub async fn show_player_games(
    state: State<'_, AppState>,
    handle: u32,
    name: String,
) -> AppResult<DbInfoDto> {
    limit_to_name(state, handle, NameKindDto::Player, move |db| {
        db.names(NameKind::Player)
            .id_of(&name)
            .filter(|&id| id != 0)
            .ok_or_else(|| AppError::invalid(format!("There is no player called “{name}” in {}.", db.name())))
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::state::DbUse;
    use chess_core::pgn::read_pgn_str;

    fn setup() -> (tempfile::TempDir, AppState, u32) {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        let mut db = Database::create(&dir.path().join("Dossier")).unwrap();
        let pgn = "[White \"X\"][Black \"Y\"][Result \"1-0\"]\n1. a3 1-0\n\n\
                   [White \"A\"][Black \"B\"][WhiteElo \"2500\"][BlackElo \"2400\"][Result \"1-0\"]\n1. e4 e5 1-0\n\n\
                   [White \"B\"][Black \"A\"][WhiteElo \"2300\"][Result \"1-0\"]\n1. e4 c5 1-0\n";
        for g in read_pgn_str(pgn) {
            db.append(&g).unwrap();
        }
        let handle = state.add_db(db, DbUse::Reference);
        (dir, state, handle)
    }

    fn tree(state: &AppState, handle: u32, white: bool, moves: &[&str]) -> DossierTreeDto {
        let moves: Vec<String> = moves.iter().map(|m| m.to_string()).collect();
        tree_of(state, handle, "A", white, &moves).unwrap()
    }

    #[test]
    fn the_tree_is_from_the_players_side() {
        let (_d, state, handle) = setup();
        let t = tree(&state, handle, true, &["e2e4"]);
        assert_eq!((t.path.len(), t.path[1].san.as_deref()), (2, Some("e4")));
        // Black is to move, but the score is A's and the Elo their opponents'.
        assert_eq!(
            (t.moves[0].san.as_deref(), t.moves[0].score, t.moves[0].avg_elo),
            (Some("e5"), 1.0, Some(2400))
        );
        let t = tree(&state, handle, false, &[]);
        assert_eq!((t.total.games, t.total.score, t.total.avg_elo), (1, 0.0, Some(2300)));
        assert!(tree_of(&state, handle, "A", true, &["e2e5".to_owned()]).is_err(), "not a legal move");
        assert!(tree_of(&state, handle, "Nobody", true, &[]).is_err());
    }

    #[test]
    fn the_tree_follows_changes_and_a_compaction() {
        let (_d, state, handle) = setup();
        assert_eq!(tree(&state, handle, true, &[]).top_games[0].id, 1);
        let db = state.db(handle).unwrap();
        db.lock().unwrap().append(&read_pgn_str("[White \"A\"][Black \"C\"]\n1. d4 *").remove(0)).unwrap();
        assert_eq!(tree(&state, handle, true, &[]).total.games, 2);
        db.lock().unwrap().set_deleted(0, true).unwrap();
        db.lock().unwrap().compact(&NoProgress).unwrap();
        let t = tree(&state, handle, true, &[]);
        assert_eq!(
            t.top_games.iter().map(|g| (g.id, g.white.as_str())).collect::<Vec<_>>(),
            [(0, "A"), (2, "A")]
        );
        // One entry a player, however often the database changed.
        assert_eq!(state.dossiers.lock().unwrap().kept.len(), 1);
    }
}
