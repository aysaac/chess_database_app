//! The player dossier (REF-01): a player's results, years, opponents and
//! best games (`player_dossier`, a job on a big database), and their
//! openings a position at a time (`dossier_tree`).
//!
//! Players are asked for by name, not by name id: a compaction or a merge
//! in another window renumbers those while a dossier is open. Game ids go
//! back and forth with the number of compactions they're from, checked under
//! the database's lock.

use std::collections::VecDeque;
use std::sync::{Arc, MutexGuard};

use chess_core::notation::{san, uci};
use chess_core::openings;
use chess_core::position::parse_uci;
use chess_core::shakmaty::{Chess, Move, Position};
use chess_db::dossier::DOSSIER_JOB_GAMES;
use chess_db::{
    Database, Dossier, NameKind, NoProgress, PlayerGames, PlayerTree, Tally, TreeStats,
    player_dossier as make_dossier, player_tree,
};
use tauri::{AppHandle, Manager, State, Webview};

use crate::commands::db::{thousands, to_job_error};
use crate::commands::game::open_in;
use crate::commands::names::limit_to_name;
use crate::commands::reference::{line_to, positions, top_game_dto};
use crate::commands::tree::tree_row;
use crate::dto::{
    DbInfoDto, DossierDto, DossierEloDto, DossierGameDto, DossierOpponentDto, DossierReplyDto,
    DossierScoreDto, DossierTreeDto, DossierYearDto, GameLineDto, NameKindDto, OpeningDto, TreeRowDto,
};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::{AppState, Page, SharedDb};
use crate::view::game_view;

/// Dossiers kept at most, over all windows.
const KEPT: usize = 8;

struct Kept {
    handle: u32,
    dossier: DossierDto,
    games: Arc<PlayerGames>,
}

/// The dossiers made last, most recently used first.
#[derive(Default)]
pub struct Dossiers {
    kept: VecDeque<Kept>,
}

impl Dossiers {
    /// The last one made of a player, whatever happened to the database since.
    fn find(&mut self, handle: u32, name: &str) -> Option<&Kept> {
        let i = self.kept.iter().position(|k| k.handle == handle && k.dossier.name == name)?;
        let kept = self.kept.remove(i)?;
        self.kept.push_front(kept);
        self.kept.front()
    }

    fn put(&mut self, handle: u32, generation: u64, mut made: Dossier) -> DossierDto {
        let games = Arc::new(std::mem::take(&mut made.games));
        let dossier = dossier_dto(made, games.compactions(), generation);
        self.kept.retain(|k| k.handle != handle || k.dossier.name != dossier.name);
        self.kept.push_front(Kept { handle, dossier: dossier.clone(), games });
        self.kept.truncate(KEPT);
        dossier
    }
}

/// The dossier on screen is from before a compaction.
fn changed() -> AppError {
    AppError::new(ErrorCode::Changed, "The database was compacted, so its games were looked up again.")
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

fn dossier_dto(d: Dossier, compactions: u64, generation: u64) -> DossierDto {
    let elo = |e: Option<(u16, u16)>| e.map(|(elo, year)| DossierEloDto { elo, year: some_year(year) });
    DossierDto {
        compactions,
        generation,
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
/// done, with `fresh` off, which takes what it made even if games were added
/// meanwhile (else it would never be ready during an import).
#[tauri::command]
pub async fn player_dossier(
    app: AppHandle,
    state: State<'_, AppState>,
    handle: u32,
    name: String,
    fresh: bool,
) -> AppResult<DossierReplyDto> {
    if let Some(d) = kept(&state, handle, &name, fresh)? {
        return Ok(DossierReplyDto::Ready { dossier: Box::new(d) });
    }
    let db = state.db(handle)?;
    let (generation, count) = {
        let db = db.lock().expect("db lock");
        (db.generation(), db.count())
    };
    if count < DOSSIER_JOB_GAMES {
        let made = tauri::async_runtime::spawn_blocking(move || make_dossier(&db, &name, &NoProgress))
            .await
            .map_err(internal)??;
        let dossier = state.dossiers.lock().expect("dossiers lock").put(handle, generation, made);
        return Ok(DossierReplyDto::Ready { dossier: Box::new(dossier) });
    }
    // Each call has a job of its own, so closing the dossier in one window
    // doesn't cancel another's.
    let job = state.jobs.spawn("dossier", format!("Finding the games of {name}"), move |ctx| {
        let made = make_dossier(&db, &name, ctx).map_err(to_job_error)?;
        let found = thousands(u64::from(made.all.games));
        app.state::<AppState>().dossiers.lock().expect("dossiers lock").put(handle, generation, made);
        Ok(format!("Found {found} games of {name}"))
    });
    Ok(DossierReplyDto::Job { job })
}

/// The dossier made last, unless its games were renumbered since, or with
/// `fresh` if anything changed.
fn kept(state: &AppState, handle: u32, name: &str, fresh: bool) -> AppResult<Option<DossierDto>> {
    let db = state.db(handle)?;
    let (generation, compactions) = {
        let db = db.lock().expect("db lock");
        (db.generation(), db.compactions())
    };
    let mut dossiers = state.dossiers.lock().expect("dossiers lock");
    Ok(dossiers
        .find(handle, name)
        .map(|k| &k.dossier)
        .filter(|d| d.compactions == compactions && (!fresh || d.generation == generation))
        .cloned())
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
    TreeRowDto { avg_elo: stats.average_opponent().map(u32::from), ..tree_row(stats, white, mv) }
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
/// usual start, by any move order: over the games of their dossier, which
/// `compactions` comes from. Fails with `Changed` if that isn't kept any
/// more: ask for the dossier again (a scan, so not done here).
#[tauri::command]
pub async fn dossier_tree(
    app: AppHandle,
    handle: u32,
    name: String,
    compactions: u64,
    white: bool,
    moves: Vec<String>,
) -> AppResult<DossierTreeDto> {
    tauri::async_runtime::spawn_blocking(move || {
        tree_of(&app.state::<AppState>(), handle, &name, compactions, white, &moves)
    })
    .await
    .map_err(internal)?
}

fn tree_of(
    state: &AppState,
    handle: u32,
    name: &str,
    compactions: u64,
    white: bool,
    moves: &[String],
) -> AppResult<DossierTreeDto> {
    let (moves, pos) = follow(moves)?;
    let db = state.db(handle)?;
    let games = {
        let mut dossiers = state.dossiers.lock().expect("dossiers lock");
        let kept = dossiers.find(handle, name).filter(|k| k.dossier.compactions == compactions);
        kept.map(|k| k.games.clone()).ok_or_else(changed)?
    };
    let tree = player_tree(&db, &games, white, &pos, moves.len())?.ok_or_else(changed)?;
    Ok(tree_dto(&moves, &pos, white, tree))
}

/// The database, locked, if its games still have the ids they had after
/// `compactions` compactions.
fn unchanged(db: &SharedDb, compactions: u64) -> AppResult<MutexGuard<'_, Database>> {
    let db = db.lock().expect("db lock");
    if db.compactions() == compactions { Ok(db) } else { Err(changed()) }
}

/// The main line of a game of a dossier, for its mini board, with where it
/// reaches the position after `moves`.
#[tauri::command]
pub async fn dossier_game_line(
    state: State<'_, AppState>,
    handle: u32,
    game: u32,
    compactions: u64,
    moves: Vec<String>,
) -> AppResult<GameLineDto> {
    game_line(&state, handle, game, compactions, &moves)
}

fn game_line(
    state: &AppState,
    handle: u32,
    game: u32,
    compactions: u64,
    moves: &[String],
) -> AppResult<GameLineDto> {
    let pos = follow(moves)?.1;
    line_to(unchanged(&state.db(handle)?, compactions)?, game, &pos)
}

/// Opens a game of a dossier `ply` moves into its main line, in a new
/// session of the window's page; unless `new_tab`, says which of its tabs
/// has the game already (a tab's own idea of its game may be from before a
/// compaction too).
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn dossier_open_game(
    webview: Webview,
    state: State<'_, AppState>,
    page: u64,
    handle: u32,
    game: u32,
    compactions: u64,
    ply: u32,
    new_tab: bool,
) -> AppResult<DossierGameDto> {
    open_game(&state, Page::new(webview.label(), page), handle, game, compactions, ply, new_tab)
}

fn open_game(
    state: &AppState,
    page: Page,
    handle: u32,
    game: u32,
    compactions: u64,
    ply: u32,
    new_tab: bool,
) -> AppResult<DossierGameDto> {
    let db = state.db(handle)?;
    let session = {
        let db = unchanged(&db, compactions)?;
        if !new_tab && let Some(session) = state.session_of(&page, handle, game) {
            return Ok(DossierGameDto::Tab { session });
        }
        open_in(state, Some(page), handle, &db, game, Some(ply))?
    };
    let view = state.with_session(session, |s| Ok(game_view(session, s, true)))?;
    Ok(DossierGameDto::Opened { view: Box::new(view) })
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

    /// A's dossier, made anew.
    fn make(state: &AppState, handle: u32) -> DossierDto {
        let db = state.db(handle).unwrap();
        let generation = db.lock().unwrap().generation();
        let made = make_dossier(&db, "A", &NoProgress).unwrap();
        state.dossiers.lock().unwrap().put(handle, generation, made)
    }

    fn tree(state: &AppState, handle: u32, from: &DossierDto, white: bool, moves: &[&str]) -> DossierTreeDto {
        let moves: Vec<String> = moves.iter().map(|m| m.to_string()).collect();
        tree_of(state, handle, "A", from.compactions, white, &moves).unwrap()
    }

    /// Deletes X – Y and compacts: every game after it has another id.
    fn compact(state: &AppState, handle: u32) {
        let db = state.db(handle).unwrap();
        let mut db = db.lock().unwrap();
        db.set_deleted(0, true).unwrap();
        let summary = db.compact(&NoProgress).unwrap();
        state.remap_sources(handle, &summary.mapping);
    }

    fn is_changed<T>(r: AppResult<T>) -> bool {
        r.err().is_some_and(|e| e.code == ErrorCode::Changed)
    }

    #[test]
    fn the_tree_is_from_the_players_side() {
        let (_d, state, handle) = setup();
        let d = make(&state, handle);
        let t = tree(&state, handle, &d, true, &["e2e4"]);
        assert_eq!((t.path.len(), t.path[1].san.as_deref()), (2, Some("e4")));
        // Black is to move, but the score is A's and the Elo their opponents'.
        assert_eq!(
            (t.moves[0].san.as_deref(), t.moves[0].score, t.moves[0].avg_elo),
            (Some("e5"), 1.0, Some(2400))
        );
        let t = tree(&state, handle, &d, false, &[]);
        assert_eq!((t.total.games, t.total.score, t.total.avg_elo), (1, 0.0, Some(2300)));
        let illegal = tree_of(&state, handle, "A", d.compactions, true, &["e2e5".to_owned()]);
        assert_eq!(illegal.unwrap_err().code, ErrorCode::InvalidInput);
        assert!(is_changed(tree_of(&state, handle, "B", d.compactions, true, &[])), "no dossier kept");
    }

    #[test]
    fn a_kept_dossier_until_something_changes() {
        let (_d, state, handle) = setup();
        assert!(kept(&state, handle, "A", false).unwrap().is_none());
        make(&state, handle);
        assert!(kept(&state, handle, "A", true).unwrap().is_some());
        let db = state.db(handle).unwrap();
        db.lock().unwrap().append(&read_pgn_str("[White \"A\"][Black \"C\"]\n1. d4 *").remove(0)).unwrap();
        assert!(kept(&state, handle, "A", true).unwrap().is_none());
        // What a job made is taken though games were added while it ran.
        let old = kept(&state, handle, "A", false).unwrap().unwrap();
        assert_eq!((old.all.games, tree(&state, handle, &old, true, &[]).total.games), (2, 1));
        let new = make(&state, handle);
        assert_eq!((new.compactions, new.all.games), (old.compactions, 3));
        assert_ne!(new.generation, old.generation);
        assert_eq!(tree(&state, handle, &new, true, &[]).total.games, 2);
        // One entry a player, however often the database changed.
        assert_eq!(state.dossiers.lock().unwrap().kept.len(), 1);
        compact(&state, handle);
        assert!(kept(&state, handle, "A", false).unwrap().is_none(), "its games have other ids");
    }

    /// Another window compacted while the dossier was open: its ids are
    /// other games' now.
    #[test]
    fn a_compaction_refuses_the_ids_from_before() {
        let (_d, state, handle) = setup();
        let old = make(&state, handle);
        let id = old.best_games[0].id;
        let line = |d: &DossierDto, id| game_line(&state, handle, id, d.compactions, &["e2e4".to_owned()]);
        let page = || Page::new("main", state.page_number("main"));
        let open =
            |d: &DossierDto, id, new_tab| open_game(&state, page(), handle, id, d.compactions, 1, new_tab);

        let l = line(&old, id).unwrap();
        assert_eq!((l.white.as_str(), l.black.as_str(), l.start), ("A", "B", 1));
        let DossierGameDto::Opened { view } = open(&old, id, false).unwrap() else { panic!("a new tab") };
        assert_eq!((view.headers.white.as_str(), view.cursor_path.len()), ("A", 1));

        compact(&state, handle);
        assert!(is_changed(line(&old, id)));
        assert!(is_changed(open(&old, id, false)));
        assert!(is_changed(open(&old, id, true)));
        assert!(is_changed(tree_of(&state, handle, "A", old.compactions, true, &[])));

        let new = make(&state, handle);
        let moved = new.best_games[0].id;
        assert_ne!((new.compactions, moved), (old.compactions, id));
        assert_eq!(line(&new, moved).unwrap().black, "B");
        assert_eq!(tree(&state, handle, &new, true, &[]).top_games[0].id, moved);
        // The tab it's open in followed it; the other game isn't open.
        let DossierGameDto::Tab { session } = open(&new, moved, false).unwrap() else {
            panic!("open already")
        };
        assert_eq!(session, view.session);
        assert!(matches!(open(&new, moved, true), Ok(DossierGameDto::Opened { .. })));
        let DossierGameDto::Opened { view } = open(&new, id, false).unwrap() else { panic!("a new tab") };
        assert_eq!(view.headers.white, "B");
        // A tab of another window isn't this one's.
        let elsewhere = Page::new("other", state.page_number("other"));
        let r = open_game(&state, elsewhere, handle, moved, new.compactions, 0, false);
        assert!(matches!(r, Ok(DossierGameDto::Opened { .. })));
    }
}
