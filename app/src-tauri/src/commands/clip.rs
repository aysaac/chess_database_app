//! The clip database (DB-14): one scratch database that is always there, to
//! collect games from anywhere quickly, like ChessBase's Clipboard
//! database.
//!
//! It lives in the app's data folder, never next to the user's databases, and
//! the app keeps it open from first use to exit (`AppState::clip_db`), so
//! closing it in the game list only takes it off the list and nothing can
//! delete it: the app has no command that removes a database. Games come in
//! through the copy path (DB-06), so medals and origins carry over, and a game
//! that's in the clip already isn't added again.

use std::path::PathBuf;

use chess_db::{Database, GameId, PreparedGame};
use tauri::{AppHandle, Manager, State};

use crate::commands::db::{games, selected_ids, to_job_error};
use crate::dto::{ClipDto, ListSelectionDto};
use crate::error::{AppError, AppResult};
use crate::state::{AppState, SharedDb};

const CLIP_DB: &str = "Clip database.chessdb";

/// Where the clip is kept.
fn clip_path(state: &AppState) -> AppResult<PathBuf> {
    Ok(state.data_dir()?.join(CLIP_DB))
}

impl AppState {
    /// The clip database, created and opened on first use and kept open.
    pub fn clip_db(&self) -> AppResult<SharedDb> {
        let mut held = self.clip.db.lock().expect("clip lock");
        if let Some(db) = held.as_ref() {
            return Ok(db.clone());
        }
        let path = clip_path(self)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| {
                AppError::new(
                    crate::error::ErrorCode::Io,
                    format!("couldn't create the folder {}: {e}", dir.display()),
                )
            })?;
        }
        let (db, _) = self.db_at(&path, true)?;
        *held = Some(db.clone());
        Ok(db)
    }
}

fn dto(state: &AppState) -> AppResult<ClipDto> {
    let db = state.clip_db()?;
    let db = db.lock().expect("db lock");
    let path = dunce::canonicalize(db.path()).unwrap_or_else(|_| db.path().to_path_buf());
    Ok(ClipDto { path: path.to_string_lossy().into_owned(), games: db.count() })
}

/// Where the clip is and how many games it holds (deleted ones included, as
/// in the game list).
#[tauri::command]
pub async fn clip_info(state: State<'_, AppState>) -> AppResult<ClipDto> {
    dto(&state)
}

/// The completion message of adding `n` games.
fn added(n: usize, already: u64, skipped_deleted: u64) -> String {
    let mut msg = match n {
        0 => "Nothing added to the clip".to_owned(),
        n => format!("Added {} to the clip", games(n as u64)),
    };
    let mut notes = Vec::new();
    if already > 0 {
        notes.push(format!("{} already there", games(already)));
    }
    if skipped_deleted > 0 {
        notes.push(format!("{} marked as deleted", games(skipped_deleted)));
    }
    if !notes.is_empty() {
        msg.push_str(&format!(" ({})", notes.join(", ")));
    }
    msg
}

/// Copies games `ids` of `source` into the clip, in a background job.
fn add_ids(state: &AppState, source: SharedDb, ids: Vec<GameId>) -> AppResult<u64> {
    let clip = state.clip_db()?;
    if std::sync::Arc::ptr_eq(&source, &clip) {
        return Err(AppError::invalid("these games are in the clip already"));
    }
    let label = format!("Adding {} to the clip", games(ids.len() as u64));
    let app_writing = state.clip.writing.clone();
    Ok(state.jobs.spawn("clip", label, move |ctx| {
        // One writer at a time, so two adds can't both miss the same game.
        let _writing = app_writing.lock().expect("clip writing lock");
        let summary = chess_db::copy_games_once(&source, &ids, &clip, ctx).map_err(to_job_error)?;
        if summary.copy.cancelled {
            return Err(chess_jobs::JobError::Cancelled);
        }
        Ok(added(summary.copy.copied.len(), summary.already_there, summary.copy.skipped_deleted))
    }))
}

/// Adds the selected rows of the list of `handle` to the clip.
#[tauri::command]
pub async fn clip_add_rows(
    state: State<'_, AppState>,
    handle: u32,
    selection: ListSelectionDto,
) -> AppResult<u64> {
    let source = state.db(handle)?;
    let ids = selected_ids(&state, handle, &selection)?;
    if ids.is_empty() {
        return Err(AppError::invalid("select the games to add first"));
    }
    add_ids(&state, source, ids)
}

/// Adds the game of a session to the clip. A game as stored in its database
/// is copied like a row would be; one with changes not saved, or one never
/// saved, goes in as it is now (with the medals of the stored one), as a
/// game of its own.
#[tauri::command]
pub async fn clip_add_game(state: State<'_, AppState>, session: u32) -> AppResult<u64> {
    let (stored, prepared) = state.with_session(session, |s| {
        let stored = s.source.filter(|_| !s.editor.is_dirty());
        let prepared =
            if stored.is_some() { None } else { Some((PreparedGame::new(s.editor.game()), s.source)) };
        Ok((stored, prepared))
    })?;
    if let Some((h, id)) = stored {
        return add_ids(&state, state.db(h)?, vec![id]);
    }
    let Some((mut prepared, source)) = prepared else { return Err(AppError::invalid("no game to add")) };
    if let Some((h, id)) = source
        && let Ok(src) = state.db(h)
        && let Ok(medals) = src.lock().expect("db lock").medals(id)
    {
        prepared = prepared.with_medals(medals);
    }
    let clip = state.clip_db()?;
    let writing = state.clip.writing.clone();
    Ok(state.jobs.spawn("clip", "Adding 1 game to the clip", move |_| {
        let _writing = writing.lock().expect("clip writing lock");
        clip.lock().expect("db lock").append_prepared(&[prepared]).map_err(to_job_error)?;
        Ok("Added 1 game to the clip".to_owned())
    }))
}

/// Empties the clip, in a background job: its games are marked as deleted
/// and the database compacted, so it is a new scratch database. Games open
/// from it follow their new ids; those that went become games of no database.
#[tauri::command]
pub async fn clip_empty(app: AppHandle, state: State<'_, AppState>) -> AppResult<u64> {
    let clip = state.clip_db()?;
    // A batch analysis (ANL-03) knows its games by their ids, and would stop.
    if state.batch.lock().expect("batch lock").is_on(&clip, &state.jobs) {
        return Err(AppError::invalid("the games of the clip are being analysed: empty it after that"));
    }
    let path = dunce::canonicalize(clip.lock().expect("db lock").path()).ok();
    if let Some(handle) = path.as_deref().and_then(|p| state.find_db(p)) {
        state.clear_filter(handle);
    }
    let writing = state.clip.writing.clone();
    Ok(state.jobs.spawn("clip", "Emptying the clip", move |ctx| {
        let _writing = writing.lock().expect("clip writing lock");
        let (summary, n) = {
            let mut db = clip.lock().expect("db lock");
            let n = db.count();
            let ids: Vec<GameId> = (0..n).collect();
            db.set_deleted_many(&ids, true).map_err(to_job_error)?;
            (db.compact(ctx).map_err(to_job_error)?, n)
        };
        let state = app.state::<AppState>();
        if let Some(handle) = path.as_deref().and_then(|p| state.find_db(p)) {
            state.remap_sources(handle, &summary.mapping);
        }
        Ok(format!("Emptied the clip ({})", games(u64::from(n))))
    }))
}

/// Saves the games of the clip as a new database at `target`, which must not
/// exist yet. The clip keeps its games.
#[tauri::command]
pub async fn clip_save_as(state: State<'_, AppState>, target: String) -> AppResult<u64> {
    let clip = state.clip_db()?;
    let target = Database::dir_for(&PathBuf::from(target));
    if target.exists() {
        return Err(AppError::invalid("that database exists already: choose a new name"));
    }
    let n = clip.lock().expect("db lock").count();
    if n == 0 {
        return Err(AppError::invalid("the clip is empty"));
    }
    let name = target.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (dest, _) = state.db_at(&target, true)?;
    {
        let path = dest.lock().expect("db lock").path().to_path_buf();
        let path = dunce::canonicalize(&path).unwrap_or(path);
        state.update_settings(|s| {
            s.remember_database(&path);
            s.forget_db_view(&path);
        });
    }
    let ids: Vec<GameId> = (0..n).collect();
    Ok(state.jobs.spawn("clip", format!("Saving the clip as {name}"), move |ctx| {
        let summary = chess_db::copy_games(&clip, &ids, &dest, ctx).map_err(to_job_error)?;
        if summary.cancelled {
            return Err(chess_jobs::JobError::Cancelled);
        }
        Ok(format!("Saved {} as {name}", games(summary.copied.len() as u64)))
    }))
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chess_core::pgn::read_pgn_str;

    use super::*;
    use crate::commands::db::open_for;
    use crate::state::DbUse;

    #[test]
    fn the_clip_is_made_in_the_data_folder_and_stays_open() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        state.init_dirs(dir.path().join("config"), dir.path().join("data"));
        let clip = state.clip_db().unwrap();
        assert!(dir.path().join("data").join(CLIP_DB).exists(), "in the data folder");
        assert!(Arc::ptr_eq(&clip, &state.clip_db().unwrap()), "one clip");

        // Opened in the list and closed again: the same database, still open.
        let path = clip_path(&state).unwrap();
        let handle = open_for(&state, &path, DbUse::List).unwrap();
        assert!(Arc::ptr_eq(&clip, &state.db(handle).unwrap()), "the list shows the app's clip");
        assert!(state.release_db(handle, DbUse::List));
        assert!(state.db(handle).is_err());
        let again = open_for(&state, &path, DbUse::List).unwrap();
        assert!(Arc::ptr_eq(&clip, &state.db(again).unwrap()), "reopened without a lock error");
        assert_eq!(dto(&state).unwrap().games, 0);
    }

    #[test]
    fn games_added_twice_go_in_once_and_the_clip_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        state.init_dirs(dir.path().join("config"), dir.path().join("data"));
        let source = Arc::new(std::sync::Mutex::new(Database::create(&dir.path().join("Source")).unwrap()));
        for g in read_pgn_str("[White \"A\"]\n\n1. e4 *\n\n[White \"B\"]\n\n1. d4 *\n") {
            source.lock().unwrap().append(&g).unwrap();
        }
        let wait = |job| loop {
            match state.jobs.status(job) {
                Some(s) if s.state != chess_jobs::JobState::Running => break s,
                _ => std::thread::sleep(std::time::Duration::from_millis(10)),
            }
        };
        let job = add_ids(&state, source.clone(), vec![0, 1]).unwrap();
        assert_eq!(wait(job).message, "Added 2 games to the clip");
        let job = add_ids(&state, source.clone(), vec![1]).unwrap();
        assert_eq!(wait(job).message, "Nothing added to the clip (1 game already there)");
        assert_eq!(dto(&state).unwrap().games, 2);
        // The clip can't take its own games.
        assert!(add_ids(&state, state.clip_db().unwrap(), vec![0]).is_err());

        // A new app run finds the games where they were left.
        drop(state);
        let state = AppState::default();
        state.init_dirs(dir.path().join("config"), dir.path().join("data"));
        assert_eq!(dto(&state).unwrap().games, 2);
    }
}
