//! The Play zone (PLAY-*): its window and its game (`crate::play`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use chess_core::game::{Game, NodeId};
use chess_core::notation::{san, uci};
use chess_core::openings::{self, Classifier};
use chess_core::pgn::{decode_text, read_pgn_str, write_game};
use chess_core::position;
use chess_core::shakmaty::{Chess, Position};
use chess_db::{MEDALS_TAG, Medal, Medals, fold, position_tree};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

use crate::commands::book::moves_at;
use crate::commands::db::reference;
use crate::commands::game::{parse_promotion, parse_square};
use crate::commands::image::write_file;
use crate::commands::tree::tree_row;
use crate::commands::window::new_editor;
use crate::dto::medal::{MedalDto, medal_set};
use crate::dto::play::{
    EditorGameDto, EditorTaskDto, PlayAnswerDto, PlayDetailsDto, PlayDto, PlayHintDto, PlayLineDto,
    PlayLineMoveDto, PlayModeDto, PlayNoteDto, PlayOpeningDto, PlayRatingsDto, PlaySetupDto, PlaySourceDto,
    PlayStartDto, PlayTreeDto, PlayTreeMoveDto, PlayTreeSourceDto, PuzzleDto,
};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::play::{Engines, Hooks, PlayBook, Zone, read_start};
use crate::puzzles;
use crate::ratings;
use crate::state::{AppState, EditorGame, GameHome};
use crate::view::dests;

/// The Play zone window's label.
pub const PLAY_WINDOW: &str = "play";
/// Event carrying a [`PlayDto`]: the game changed by itself.
const PLAY_EVENT: &str = "play";
/// Event carrying an `AnalysisDto`: what the engine thinks.
const LINES_EVENT: &str = "play-lines";
/// Event: there's a position to start from (`take_play_start`).
const START_EVENT: &str = "play-start";
/// Event carrying a database's path: a game was added to it.
const DATABASE_EVENT: &str = "database-changed";
/// Where the games played are saved (PLAY-11), in the app's data folder.
const PLAYED_DB: &str = "Played games.chessdb";

fn played_path(state: &AppState) -> AppResult<PathBuf> {
    Ok(state.data_dir()?.join(PLAYED_DB))
}

/// Saves a game: over the one at `home`, or, without one (or if it's gone),
/// into the database of played games, made on first use.
fn save(state: &AppState, game: &Game, home: Option<&GameHome>) -> AppResult<GameHome> {
    if let Some(home) = home {
        let (db, _) = state.db_at(&home.path, false)?;
        let mut db = db.lock().expect("db lock");
        if let Some(id) = db.game_by_uid(home.uid)? {
            db.replace(id, game)?;
            let medals = game.headers.get_extra(MEDALS_TAG).and_then(Medals::from_tag).unwrap_or_default();
            let all = Medal::ALL.into_iter().collect();
            db.change_medals(&[id], medals, all)?;
            return Ok(home.clone());
        }
    }
    let path = played_path(state)?;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| {
            AppError::new(ErrorCode::Io, format!("couldn't create the folder {}: {e}", dir.display()))
        })?;
    }
    let (db, _) = state.db_at(&path, true)?;
    let mut db = db.lock().expect("db lock");
    let id = db.append(game)?;
    let path = dunce::canonicalize(db.path()).unwrap_or(path);
    let home = GameHome { uid: db.uid(id)?, path };
    state.update_settings(|s| s.remember_database(&home.path));
    Ok(home)
}

/// The Play zone's game, made with the first thing asked of it.
fn zone(app: &AppHandle) -> Arc<Zone> {
    let state = app.state::<AppState>();
    let make = || {
        let (changed, saving, thinking) = (app.clone(), app.clone(), app.clone());
        let (reading, rating) = (app.clone(), app.clone());
        Zone::new(Hooks {
            changed: Box::new(move |dto| {
                if let Err(e) = changed.emit(PLAY_EVENT, dto) {
                    log::warn!("failed to emit the game's state: {e}");
                }
            }),
            lines: Arc::new(move |dto| {
                if let Err(e) = thinking.emit_to(PLAY_WINDOW, LINES_EVENT, dto) {
                    log::warn!("failed to emit the engine's lines: {e}");
                }
            }),
            save: Box::new(move |game, home| {
                let home = save(&saving.state::<AppState>(), game, home)?;
                let path = home.path.to_string_lossy();
                if let Err(e) = saving.emit(DATABASE_EVENT, &path) {
                    log::warn!("failed to tell that a game was saved: {e}");
                }
                Ok(home)
            }),
            ratings: Box::new(move || ratings::load(&reading.state::<AppState>().data_dir()?)),
            rate: Box::new(move |game| ratings::add(&rating.state::<AppState>().data_dir()?, game)),
        })
    };
    state.play.get_or_init(make).clone()
}

/// Runs what waits for an engine or a database off the async threads.
async fn blocking<T: Send + 'static>(
    app: &AppHandle,
    f: impl FnOnce(&Zone) -> AppResult<T> + Send + 'static,
) -> AppResult<T> {
    let zone = zone(app);
    tauri::async_runtime::spawn_blocking(move || f(&zone))
        .await
        .map_err(|e| AppError::new(ErrorCode::Internal, e.to_string()))?
}

/// Where the game of `session` is on the board, to play on from (PLAY-09).
fn start_from(state: &AppState, session: u32) -> AppResult<PlayStartDto> {
    state.with_session(session, |s| Ok(start_at(s.editor.game(), s.editor.cursor())))
}

fn start_at(game: &Game, at: NodeId) -> PlayStartDto {
    let players = [game.headers.white.as_str(), game.headers.black.as_str()];
    let named = players.iter().any(|p| !p.is_empty());
    PlayStartDto {
        fen: game.setup.as_ref().map(position::to_fen),
        moves: game.path(at).iter().map(|&n| uci(game.node(n).mv.expect("a move"))).collect(),
        position: position::to_fen(&game.position_at(at)),
        dests: dests(&game.position_at(at)),
        title: if named { chess_db::game_label(&game.headers) } else { String::new() },
    }
}

/// Opens the Play zone, or brings its window to the front. With `session`,
/// it offers a game from the position on that board.
#[tauri::command]
pub async fn open_play_window(
    app: AppHandle,
    state: State<'_, AppState>,
    session: Option<u32>,
) -> AppResult<()> {
    if let Some(id) = session {
        *state.play_start.lock().expect("play start lock") = Some(start_from(&state, id)?);
    }
    let internal = |e: tauri::Error| AppError::new(ErrorCode::Internal, e.to_string());
    if let Some(window) = app.get_webview_window(PLAY_WINDOW) {
        window.unminimize().and_then(|()| window.set_focus()).map_err(internal)?;
        return app.emit_to(PLAY_WINDOW, START_EVENT, ()).map_err(internal);
    }
    WebviewWindowBuilder::new(&app, PLAY_WINDOW, WebviewUrl::App("index.html".into()))
        .title("Play zone")
        .inner_size(1280.0, 860.0)
        .build()
        .map_err(internal)?;
    Ok(())
}

/// The position the Play zone was opened with; taken once.
#[tauri::command]
pub async fn take_play_start(state: State<'_, AppState>) -> AppResult<Option<PlayStartDto>> {
    Ok(state.play_start.lock().expect("play start lock").take())
}

/// The position or game in pasted text, to play on from; null if there's
/// none. A game that's over starts at its last position that isn't.
#[tauri::command]
pub async fn play_start_of(text: String) -> AppResult<Option<PlayStartDto>> {
    let game = read_pgn_str(&text).into_iter().next().filter(|g| g.mainline_len() > 0);
    if let Some(game) = game {
        let mut path = game.path(game.line_end(NodeId::ROOT));
        while path.last().is_some_and(|&n| game.position_at(n).is_game_over()) {
            path.pop();
        }
        return Ok(Some(start_at(&game, path.last().copied().unwrap_or(NodeId::ROOT))));
    }
    let Some(fen) = position::find_fen(&text) else { return Ok(None) };
    let pos =
        position::from_fen(&fen).map_err(|e| AppError::invalid(format!("can't play from there: {e}")))?;
    let fen = position::to_fen(&pos);
    Ok(Some(PlayStartDto {
        position: fen.clone(),
        fen: Some(fen),
        dests: dests(&pos),
        ..PlayStartDto::default()
    }))
}

/// The start after `moves` from `fen` (none: the usual position), for the
/// setup's board, where both sides' pieces move and nobody answers.
#[tauri::command]
pub async fn play_line(fen: Option<String>, moves: Vec<String>) -> AppResult<PlayLineDto> {
    line(PlayStartDto { fen, moves, ..PlayStartDto::default() })
}

fn line(start: PlayStartDto) -> AppResult<PlayLineDto> {
    let (setup, moves) = read_start(Some(&start))?;
    let setup = setup.filter(|p| *p != Chess::default());
    let mut pos = setup.clone().unwrap_or_default();
    let mut named = Classifier::default();
    named.see(position::hash(&pos));
    let mut played = Vec::new();
    for &mv in &moves {
        played.push(PlayLineMoveDto {
            san: san(&pos, mv),
            move_number: pos.fullmoves().get(),
            white: pos.turn().is_white(),
        });
        pos.play_unchecked(mv);
        named.see(position::hash(&pos));
    }
    let start = PlayStartDto {
        fen: setup.as_ref().map(position::to_fen),
        position: position::to_fen(&pos),
        dests: dests(&pos),
        ..start
    };
    Ok(PlayLineDto { start, moves: played, opening: named.result().map(Into::into) })
}

/// The moves of an opening tree at a position, the most played first.
#[tauri::command]
pub async fn play_tree(app: AppHandle, fen: String, source: PlayTreeSourceDto) -> AppResult<PlayTreeDto> {
    let pos = position::from_fen(&fen).map_err(|e| AppError::invalid(e.to_string()))?;
    match source {
        PlayTreeSourceDto::Names => Ok(PlayTreeDto { moves: named_moves(&pos), indexed: true }),
        PlayTreeSourceDto::Book { path } => {
            let found = moves_at(path, pos.clone()).await?.moves;
            let rows = found.into_iter().filter_map(|m| tree_move(&pos, &m.uci, m.weight, Some(m.share)));
            Ok(PlayTreeDto { moves: rows.collect(), indexed: true })
        }
        PlayTreeSourceDto::Reference => {
            blocking(&app.clone(), move |_| {
                let state = app.state::<AppState>();
                let handle = reference(&state).and_then(|r| r.info).map(|i| i.handle);
                let handle = handle.ok_or_else(|| AppError::not_found("the reference database"))?;
                let db = state.db(handle)?;
                let tree = position_tree(&db, &pos)?;
                let indexed = db.lock().expect("db lock").positions().is_built();
                let white = pos.turn().is_white();
                let rows = tree.moves.iter().filter_map(|(mv, stats)| {
                    let row = tree_row(stats, white, None);
                    tree_move(&pos, &uci((*mv)?), row.games, Some(row.score))
                });
                Ok(PlayTreeDto { moves: rows.collect(), indexed })
            })
            .await
        }
    }
}

fn tree_move(pos: &Chess, text: &str, count: u32, part: Option<f64>) -> Option<PlayTreeMoveDto> {
    let mv = position::parse_uci(pos, text)?;
    let mut after = pos.clone();
    after.play_unchecked(mv);
    let opening = openings::at_position(&after).map(Into::into);
    Some(PlayTreeMoveDto { uci: uci(mv), san: san(pos, mv), opening, count, part })
}

/// The moves that lead into named openings.
fn named_moves(pos: &Chess) -> Vec<PlayTreeMoveDto> {
    let mut rows: Vec<_> = pos
        .legal_moves()
        .into_iter()
        .filter_map(|mv| {
            let mut after = pos.clone();
            after.play_unchecked(mv);
            let lines = openings::lines_through(&after);
            if lines == 0 { None } else { tree_move(pos, &uci(mv), lines.into(), None) }
        })
        .collect();
    rows.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.san.cmp(&b.san)));
    rows
}

/// How many openings a search by name shows.
const OPENINGS_FOUND: usize = 40;

/// The openings whose ECO code or name has every word of `text`, the
/// shortest lines first.
#[tauri::command]
pub async fn play_openings(text: String) -> AppResult<Vec<PlayOpeningDto>> {
    Ok(find_openings(&text))
}

fn find_openings(text: &str) -> Vec<PlayOpeningDto> {
    let text = fold(text);
    let words: Vec<&str> = text.split_whitespace().collect();
    if words.is_empty() {
        return Vec::new();
    }
    let has = |o: &&openings::Opening| {
        let name = fold(&format!("{} {}", o.eco, o.name));
        words.iter().all(|w| name.contains(w))
    };
    let mut found: Vec<_> = openings::all().iter().filter(has).collect();
    found.sort_by_key(|o| o.plies);
    let dto = |o: &openings::Opening| PlayOpeningDto {
        opening: o.into(),
        line: o.line().to_owned(),
        moves: o.moves().into_iter().map(uci).collect(),
    };
    found.into_iter().take(OPENINGS_FOUND).map(dto).collect()
}

/// The game as it stands, if one was started.
#[tauri::command]
pub async fn play_state(app: AppHandle) -> AppResult<Option<PlayDto>> {
    Ok(zone(&app).view())
}

/// Starts a new game against the engine chosen.
#[tauri::command]
pub async fn play_new(app: AppHandle, setup: PlaySetupDto) -> AppResult<PlayDto> {
    let engines = engines(&app, setup.engine.as_deref())?;
    blocking(&app, move |z| z.start(engines, &setup)).await
}

/// The engine with the id `plays`, or the default one, which also helps.
fn engines(app: &AppHandle, plays: Option<&str>) -> AppResult<Engines> {
    let state = app.state::<AppState>();
    let settings = state.settings.lock().expect("settings lock");
    let helps = settings.preferred_engine().cloned().ok_or_else(|| {
        AppError::new(ErrorCode::Engine, "no engine is set up: add one with Engine management first")
    })?;
    let plays = plays.and_then(|id| settings.engine(id)).unwrap_or(&helps).clone();
    Ok(Engines { plays, helps })
}

/// The first game of PGN text.
fn first_game(text: &str) -> AppResult<Game> {
    let game = read_pgn_str(text).into_iter().find(|g| g.mainline_len() > 0);
    game.ok_or_else(|| AppError::invalid("there's no game in it"))
}

/// The played game after (or before) the one at `home`; without one, the last.
fn neighbour(state: &AppState, home: Option<GameHome>, next: bool) -> AppResult<(Game, Medals, GameHome)> {
    let none =
        || AppError::invalid(if next { "that's the last game" } else { "there's no game before this one" });
    let path = home.as_ref().map_or_else(|| played_path(state), |h| Ok(h.path.clone()))?;
    if !path.exists() {
        return Err(none());
    }
    let (db, _) = state.db_at(&path, false)?;
    let mut db = db.lock().expect("db lock");
    let at = match &home {
        Some(h) => db.game_by_uid(h.uid)?,
        None => None,
    };
    let count = db.count();
    let mut ids: Box<dyn Iterator<Item = u32>> = match (at, next) {
        (Some(at), true) => Box::new(at + 1..count),
        (None, true) => Box::new(0..0),
        (at, false) => Box::new((0..at.unwrap_or(count)).rev()),
    };
    let id = loop {
        let id = ids.next().ok_or_else(none)?;
        if !db.record(id)?.is_deleted() {
            break id;
        }
    };
    let home = GameHome { uid: db.uid(id)?, path };
    Ok((db.read_game(id)?, db.medals(id)?, home))
}

/// Puts a game on the board to look at and play on from.
#[tauri::command]
pub async fn play_load(app: AppHandle, source: PlaySourceDto, setup: PlaySetupDto) -> AppResult<PlayDto> {
    let engines = engines(&app, setup.engine.as_deref())?;
    let handle = app.clone();
    blocking(&app, move |z| {
        let state = handle.state::<AppState>();
        let next = matches!(source, PlaySourceDto::Next);
        let (game, medals, home) = match source {
            PlaySourceDto::Text { text } => (first_game(&text)?, Medals::default(), None),
            PlaySourceDto::File { path } => {
                let bytes = std::fs::read(&path)
                    .map_err(|e| AppError::new(ErrorCode::Io, format!("couldn't read {path}: {e}")))?;
                (first_game(&decode_text(&bytes))?, Medals::default(), None)
            }
            PlaySourceDto::Next | PlaySourceDto::Previous => {
                let (game, medals, home) = neighbour(&state, z.saved(), next)?;
                (game, medals, Some(home))
            }
        };
        let tagged = game.headers.get_extra(MEDALS_TAG).and_then(Medals::from_tag);
        z.load(engines, &setup, game, tagged.unwrap_or(medals), home)
    })
    .await
}

/// Moves a piece on the board, for either side (PLAY-14).
#[tauri::command]
pub async fn play_zone_move(
    app: AppHandle,
    orig: String,
    dest: String,
    promotion: Option<String>,
) -> AppResult<PlayAnswerDto> {
    let (from, to) = (parse_square(&orig)?, parse_square(&dest)?);
    let promotion = parse_promotion(promotion.as_deref())?;
    blocking(&app, move |z| z.play(from, to, promotion)).await
}

/// Answers the coach: play the move all the same, or not.
#[tauri::command]
pub async fn play_answer(app: AppHandle, keep: bool) -> AppResult<PlayDto> {
    zone(&app).answer(keep)
}

#[tauri::command]
pub async fn play_take_back(app: AppHandle) -> AppResult<PlayDto> {
    zone(&app).take_back()
}

#[tauri::command]
pub async fn play_replay(app: AppHandle) -> AppResult<PlayDto> {
    zone(&app).replay()
}

#[tauri::command]
pub async fn play_move_now(app: AppHandle) -> AppResult<PlayDto> {
    zone(&app).move_now()
}

#[tauri::command]
pub async fn play_resign(app: AppHandle) -> AppResult<PlayDto> {
    zone(&app).resign()
}

/// Leaves a rated game that hasn't really begun, without a result.
#[tauri::command]
pub async fn play_cancel(app: AppHandle) -> AppResult<()> {
    blocking(&app, Zone::cancel).await
}

/// The player's ratings and last rated games (PLAY-06).
#[tauri::command]
pub async fn play_ratings(app: AppHandle) -> AppResult<PlayRatingsDto> {
    blocking(&app, |z| Ok(ratings::overview(&z.rated_games()?))).await
}

/// Offers a draw; whether the engine agreed, and the game after that.
#[tauri::command]
pub async fn play_offer_draw(app: AppHandle) -> AppResult<(bool, PlayDto)> {
    zone(&app).offer_draw()
}

#[tauri::command]
pub async fn play_stop_clocks(app: AppHandle, stop: bool) -> AppResult<PlayDto> {
    zone(&app).stop_clocks(stop)
}

#[tauri::command]
pub async fn play_coach(app: AppHandle, on: bool) -> AppResult<PlayDto> {
    zone(&app).set_coach(on)
}

/// The engine plays, doesn't answer, or analyses.
#[tauri::command]
pub async fn play_mode(app: AppHandle, mode: PlayModeDto) -> AppResult<PlayDto> {
    blocking(&app, move |z| z.set_mode(mode)).await
}

/// Analyses the position after `ply` moves; null: the last.
#[tauri::command]
pub async fn play_analyse(app: AppHandle, ply: Option<usize>) -> AppResult<()> {
    blocking(&app, move |z| z.analyse(ply)).await
}

#[tauri::command]
pub async fn play_details(app: AppHandle, details: PlayDetailsDto) -> AppResult<PlayDto> {
    zone(&app).set_details(details)
}

/// The game so far as PGN.
#[tauri::command]
pub async fn play_pgn(app: AppHandle) -> AppResult<String> {
    Ok(write_game(&zone(&app).game()?))
}

/// A good move for the player.
#[tauri::command]
pub async fn play_hint(app: AppHandle) -> AppResult<PlayHintDto> {
    blocking(&app, Zone::hint).await
}

/// Calculates lines at the position after `ply` moves (TRN-08); null: the
/// last. The game and its clocks go on.
#[tauri::command]
pub async fn play_calculate(app: AppHandle, ply: Option<usize>) -> AppResult<PlayDto> {
    blocking(&app, move |z| z.calculate(ply)).await
}

/// Enters a calculated move, legal or not.
#[tauri::command]
pub async fn play_calc_move(
    app: AppHandle,
    orig: String,
    dest: String,
    promotion: Option<String>,
) -> AppResult<PlayAnswerDto> {
    let (from, to) = (parse_square(&orig)?, parse_square(&dest)?);
    zone(&app).calc_move(from, to, parse_promotion(promotion.as_deref())?)
}

#[tauri::command]
pub async fn play_calc_goto(app: AppHandle, step: usize) -> AppResult<PlayDto> {
    zone(&app).calc_goto(step)
}

#[tauri::command]
pub async fn play_calc_undo(app: AppHandle) -> AppResult<PlayDto> {
    zone(&app).calc_undo()
}

/// The player looked at the position a line leads to.
#[tauri::command]
pub async fn play_calc_peek(app: AppHandle) -> AppResult<PlayDto> {
    zone(&app).calc_peek()
}

/// Ends a calculation, or puts it away unscored to go on with later.
#[tauri::command]
pub async fn play_calc_done(app: AppHandle, minimize: bool) -> AppResult<PlayDto> {
    zone(&app).calc_done(minimize)
}

#[tauri::command]
pub async fn play_calc_score(app: AppHandle, id: u32) -> AppResult<PlayDto> {
    zone(&app).calc_score(id)
}

#[tauri::command]
pub async fn play_calc_delete(app: AppHandle, id: u32) -> AppResult<PlayDto> {
    zone(&app).calc_delete(id)
}

/// A good move that isn't calculated yet; null: all of them are.
#[tauri::command]
pub async fn play_calc_hint(app: AppHandle) -> AppResult<Option<PlayHintDto>> {
    blocking(&app, Zone::calc_hint).await
}

/// What the opponent threatens; null if nothing can be shown.
#[tauri::command]
pub async fn play_threat(app: AppHandle) -> AppResult<Option<PlayHintDto>> {
    blocking(&app, Zone::threat).await
}

/// The window is about to close: saves an unfinished game and stops the
/// engines. An error means a game couldn't be saved.
#[tauri::command]
pub async fn play_close(app: AppHandle) -> AppResult<()> {
    blocking(&app, Zone::close).await
}

/// Writes about the move at `ply`; 0: before the first.
#[tauri::command]
pub async fn play_note(app: AppHandle, ply: usize, note: PlayNoteDto) -> AppResult<PlayDto> {
    zone(&app).set_note(ply, note)
}

#[tauri::command]
pub async fn play_medals(app: AppHandle, medals: Vec<MedalDto>) -> AppResult<PlayDto> {
    zone(&app).set_medals(medal_set(&medals))
}

/// Saves the game as it stands; the database's name.
#[tauri::command]
pub async fn play_save(app: AppHandle) -> AppResult<String> {
    let home = blocking(&app, Zone::save_now).await?;
    Ok(home.path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default())
}

/// Writes the game to a PGN file of its own.
#[tauri::command]
pub async fn play_export(app: AppHandle, path: String) -> AppResult<()> {
    blocking(&app, move |z| {
        write_file(Path::new(&path), write_game(&z.game()?).as_bytes())
            .map_err(|e| AppError::new(ErrorCode::Io, format!("couldn't save {path}: {e}")))
    })
    .await
}

/// The opening book the engine plays from, up to move `until`; null: none.
#[tauri::command]
pub async fn play_book(app: AppHandle, path: Option<String>, until: u32) -> AppResult<()> {
    zone(&app).set_book(path.map(|p| PlayBook { path: p.into(), until }));
    Ok(())
}

/// Tactics puzzle `index`, counted round (TRN-01).
#[tauri::command]
pub async fn play_puzzle(index: u32) -> AppResult<PuzzleDto> {
    puzzles::puzzle(index).ok_or_else(|| AppError::new(ErrorCode::Internal, "the puzzles can't be read"))
}

/// Opens the game in an editor window, from the database it's saved in (it's
/// saved first if need be): after `ply` moves, to do `task`.
#[tauri::command]
pub async fn play_open_game(
    app: AppHandle,
    state: State<'_, AppState>,
    ply: Option<u32>,
    task: Option<EditorTaskDto>,
) -> AppResult<()> {
    // The database app has an engine too.
    zone(&app).check_casual()?;
    let home = blocking(&app, Zone::save_now).await?;
    let label = state.new_editor_label();
    let game = EditorGame { uid: home.uid, ply, task };
    state.editor_games.lock().expect("editor games lock").insert(label.clone(), game);
    new_editor(&app, &state, label, Some(home.path))?;
    zone(&app).hand_over();
    Ok(())
}

/// The game an editor window should open from its database `handle`, once.
#[tauri::command]
pub async fn take_editor_game(
    state: State<'_, AppState>,
    label: String,
    handle: u32,
) -> AppResult<Option<EditorGameDto>> {
    let wanted = state.editor_games.lock().expect("editor games lock").remove(&label);
    let Some(EditorGame { uid, ply, task }) = wanted else { return Ok(None) };
    let db = state.db(handle)?;
    let mut db = db.lock().expect("db lock");
    Ok(db.game_by_uid(uid)?.map(|game| EditorGameDto { game, ply, task }))
}

#[cfg(test)]
mod tests {
    use chess_core::game::{GameEditor, Headers};
    use chess_core::position::parse_uci;

    use super::*;
    use crate::state::Session;

    #[test]
    fn played_games_go_into_one_database() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        state.init_dirs(dir.path().join("config"), dir.path().join("data"));
        let game = |white: &str| Game::new(Headers { white: white.into(), ..Headers::default() }, None);
        let first = save(&state, &game("A"), None).unwrap();
        let second = save(&state, &game("B"), None).unwrap();
        assert_eq!(first.path, second.path);
        let (db, created) = state.db_at(&played_path(&state).unwrap(), false).unwrap();
        assert!(!created);
        let mut db = db.lock().unwrap();
        assert_eq!(db.count(), 2);
        assert_eq!(db.game_by_uid(second.uid).unwrap(), Some(1));
        let settings = state.settings.lock().unwrap();
        assert_eq!(settings.recent_databases, [first.path], "listed once");
    }

    #[test]
    fn a_saved_game_is_replaced_and_the_games_are_gone_through() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        state.init_dirs(dir.path().join("config"), dir.path().join("data"));
        assert!(neighbour(&state, None, false).is_err(), "nothing played yet");
        let game = |white: &str| Game::new(Headers { white: white.into(), ..Headers::default() }, None);
        let first = save(&state, &game("A"), None).unwrap();
        let second = save(&state, &game("B"), None).unwrap();
        let mut better = game("A2");
        better.headers.set(MEDALS_TAG, "Tactics");
        assert_eq!(save(&state, &better, Some(&first)).unwrap().uid, first.uid);
        let (last, _, at) = neighbour(&state, None, false).unwrap();
        assert_eq!((last.headers.white.as_str(), at.uid), ("B", second.uid));
        assert!(neighbour(&state, Some(at.clone()), true).is_err(), "the last one");
        let (before, medals, at) = neighbour(&state, Some(at), false).unwrap();
        assert_eq!(before.headers.white, "A2");
        assert_eq!(medals.to_tag(), "Tactics");
        assert_eq!(neighbour(&state, Some(at), true).unwrap().2.uid, second.uid);
        save(&state, &game("A3"), Some(&first)).unwrap();
        assert_eq!(neighbour(&state, Some(second), false).unwrap().1, Medals::default(), "taken away");
    }

    #[test]
    fn a_pasted_game_or_position_is_a_start() {
        let start = |text: &str| tauri::async_runtime::block_on(play_start_of(text.into())).unwrap();
        let mate = start("1. f3 e5 2. g4 Qh4# 0-1").unwrap();
        assert_eq!(mate.moves, ["f2f3", "e7e5", "g2g4"], "before the mate");
        let fen = "4k3/8/8/8/8/8/4P3/4K3 w - - 0 1";
        assert_eq!(start(fen).unwrap().fen.as_deref(), Some(fen));
        assert_eq!(start("nothing"), None);
    }

    #[test]
    fn a_start_is_made_by_moving_both_sides() {
        let to = |fen: Option<&str>, moves: &[&str]| {
            let moves = moves.iter().map(|&m| m.to_owned()).collect();
            line(PlayStartDto { fen: fen.map(Into::into), moves, ..PlayStartDto::default() })
        };
        let sicilian = to(None, &["e2e4", "c7c5"]).unwrap();
        assert_eq!(sicilian.opening.unwrap().name, "Sicilian Defense");
        assert_eq!((sicilian.moves[1].san.as_str(), sicilian.moves[1].white), ("c5", false));
        assert!(sicilian.start.position.contains(" w "), "White again");
        assert!(sicilian.start.dests.contains_key("g1"));
        let usual = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        assert_eq!(to(Some(usual), &[]).unwrap().start.fen, None, "the usual position isn't set up");
        assert!(to(None, &["e2e5"]).is_err());
    }

    #[test]
    fn the_named_openings_are_a_tree_and_found_by_name() {
        let first = named_moves(&Chess::default());
        assert!(["e4", "d4"].contains(&first[0].san.as_str()), "{first:?}");
        assert_eq!(first.iter().find(|m| m.san == "e4").unwrap().opening.as_ref().unwrap().eco, "B00");
        let found = find_openings("najdorf sicil");
        assert!(found[0].opening.name.starts_with("Sicilian Defense: Najdorf"));
        assert_eq!(found[0].moves[..2], ["e2e4", "c7c5"]);
        assert!(!find_openings("grunfeld").is_empty(), "without its accent");
        assert!(find_openings(" ").is_empty());
    }

    #[test]
    fn a_game_starts_where_the_board_is() {
        let state = AppState::default();
        let mut game =
            Game::new(Headers { white: "Tal".into(), black: "Smyslov".into(), ..Headers::default() }, None);
        let e4 = parse_uci(&game.start_position(), "e2e4").unwrap();
        let at = game.add_line(chess_core::game::NodeId::ROOT, &[e4]);
        let c6 = parse_uci(&game.position_at(at), "c7c6").unwrap();
        game.add_line(at, &[c6]);
        let mut editor = GameEditor::new(game);
        editor.goto(at);
        let id = state.add_session(Session::new(editor, None)).unwrap();
        let start = start_from(&state, id).unwrap();
        assert_eq!((start.fen, start.moves), (None, vec!["e2e4".to_owned()]));
        assert!(start.position.contains(" b KQkq"), "{}", start.position);
        assert!(start.title.contains("Tal"), "{}", start.title);
    }
}
