//! The Play zone (PLAY-*): its window and its game (`crate::play`).

use std::path::PathBuf;
use std::sync::Arc;

use chess_core::game::Game;
use chess_core::notation::uci;
use chess_core::position;
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

use crate::commands::game::{parse_promotion, parse_square};
use crate::commands::window::new_editor;
use crate::dto::play::{PlayAnswerDto, PlayDto, PlayHintDto, PlaySetupDto, PlayStartDto};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::play::{Hooks, Zone};
use crate::state::{AppState, GameHome};

/// The Play zone window's label.
pub const PLAY_WINDOW: &str = "play";
/// Event carrying a [`PlayDto`]: the game changed by itself.
const PLAY_EVENT: &str = "play";
/// Event: there's a position to start from (`take_play_start`).
const START_EVENT: &str = "play-start";
/// Event carrying a database's path: a game was added to it.
const DATABASE_EVENT: &str = "database-changed";
/// Where the games played are saved (PLAY-11), in the app's data folder.
const PLAYED_DB: &str = "Played games.chessdb";

fn played_path(state: &AppState) -> AppResult<PathBuf> {
    Ok(state.data_dir()?.join(PLAYED_DB))
}

/// Adds a game to the database of played games, made on first use.
fn save(state: &AppState, game: &Game) -> AppResult<GameHome> {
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
        let (changed, saving) = (app.clone(), app.clone());
        Zone::new(Hooks {
            changed: Box::new(move |dto| {
                if let Err(e) = changed.emit(PLAY_EVENT, dto) {
                    log::warn!("failed to emit the game's state: {e}");
                }
            }),
            save: Box::new(move |game| {
                let home = save(&saving.state::<AppState>(), game)?;
                let path = home.path.to_string_lossy();
                if let Err(e) = saving.emit(DATABASE_EVENT, &path) {
                    log::warn!("failed to tell that a game was saved: {e}");
                }
                Ok(home)
            }),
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
    state.with_session(session, |s| {
        let (game, at) = (s.editor.game(), s.editor.cursor());
        let moves = game.path(at).iter().map(|&n| uci(game.node(n).mv.expect("a move"))).collect();
        let players = [game.headers.white.as_str(), game.headers.black.as_str()];
        let title = if players.iter().all(|p| p.is_empty()) {
            String::new()
        } else {
            chess_db::game_label(&game.headers)
        };
        Ok(PlayStartDto {
            fen: game.setup.as_ref().map(position::to_fen),
            moves,
            position: position::to_fen(&game.position_at(at)),
            title,
        })
    })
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

/// The position in pasted text, to play from; null if there's none.
#[tauri::command]
pub async fn play_start_of(text: String) -> AppResult<Option<PlayStartDto>> {
    let Some(fen) = position::find_fen(&text) else { return Ok(None) };
    let pos =
        position::from_fen(&fen).map_err(|e| AppError::invalid(format!("can't play from there: {e}")))?;
    let fen = position::to_fen(&pos);
    Ok(Some(PlayStartDto { position: fen.clone(), fen: Some(fen), ..PlayStartDto::default() }))
}

/// The game as it stands, if one was started.
#[tauri::command]
pub async fn play_state(app: AppHandle) -> AppResult<Option<PlayDto>> {
    Ok(zone(&app).view())
}

/// Starts a new game against the default engine.
#[tauri::command]
pub async fn play_new(app: AppHandle, setup: PlaySetupDto) -> AppResult<PlayDto> {
    let config = {
        let state = app.state::<AppState>();
        let settings = state.settings.lock().expect("settings lock");
        settings.preferred_engine().cloned()
    };
    let config = config.ok_or_else(|| {
        AppError::new(ErrorCode::Engine, "no engine is set up: add one with Engines… first")
    })?;
    blocking(&app, move |z| z.start(config, &setup)).await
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

/// A good move for the player.
#[tauri::command]
pub async fn play_hint(app: AppHandle) -> AppResult<PlayHintDto> {
    blocking(&app, Zone::hint).await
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

/// Opens the finished game in an editor window, from the database it was
/// saved in.
#[tauri::command]
pub async fn play_open_game(app: AppHandle, state: State<'_, AppState>) -> AppResult<()> {
    let home = zone(&app).saved().ok_or_else(|| AppError::invalid("this game isn't saved yet"))?;
    let label = state.new_editor_label();
    state.editor_games.lock().expect("editor games lock").insert(label.clone(), home.uid);
    new_editor(&app, &state, label, Some(home.path))
}

/// The game an editor window should open from its database `handle`, once.
#[tauri::command]
pub async fn take_editor_game(
    state: State<'_, AppState>,
    label: String,
    handle: u32,
) -> AppResult<Option<u32>> {
    let uid = state.editor_games.lock().expect("editor games lock").remove(&label);
    let Some(uid) = uid else { return Ok(None) };
    let db = state.db(handle)?;
    let mut db = db.lock().expect("db lock");
    Ok(db.game_by_uid(uid)?)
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
        let first = save(&state, &game("A")).unwrap();
        let second = save(&state, &game("B")).unwrap();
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
