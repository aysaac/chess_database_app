//! The clip database (DB-14): one scratch database that is always there, to
//! collect games from anywhere quickly, like ChessBase's Clipboard
//! database.
//!
//! It lives in the app's data folder, never next to the user's databases, and
//! the app keeps it open from first use to exit (`AppState::clip_db`), so
//! closing it in the game list only takes it off the list and nothing can
//! delete it: the app has no command that removes a database. Games come in
//! through the copy path (DB-06), so medals and origins carry over, and a game
//! that's in the clip already isn't added again (its copy there may have been
//! edited, so it is never overwritten).
//!
//! Everything that reads the clip over time (adding, saving as, emptying, and
//! DB-06's copies and exports out of or into it) holds `AppState::clip.writing`
//! for the whole job: copying releases the database between chunks, and an
//! emptying in between would renumber the games under it.

use std::path::PathBuf;
use std::sync::Arc;

use chess_db::{Database, GameId, PreparedGame};
use chess_jobs::JobError;
use tauri::{AppHandle, Manager, State};

use crate::commands::db::{Listed, games, selected_ids, to_job_error};
use crate::dto::{ClipDto, ListSelectionDto};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::{AppState, GameHome, SharedDb};

const CLIP_DB: &str = "Clip database.chessdb";

/// Where the clip is kept.
fn clip_path(state: &AppState) -> AppResult<PathBuf> {
    Ok(state.data_dir()?.join(CLIP_DB))
}

fn io(what: impl std::fmt::Display) -> AppError {
    AppError::new(ErrorCode::Io, what.to_string())
}

impl AppState {
    /// The clip database, created and opened on first use and kept open. A
    /// folder that isn't a database is set aside (renamed, never deleted) and
    /// a new clip made.
    pub fn clip_db(&self) -> AppResult<SharedDb> {
        let mut held = self.clip.db.lock().expect("clip lock");
        if let Some(db) = held.as_ref() {
            return Ok(db.clone());
        }
        let path = clip_path(self)?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .map_err(|e| io(format!("couldn't create the folder {}: {e}", dir.display())))?;
        }
        let db = match self.db_at(&path, true) {
            Ok((db, _)) => db,
            Err(e) if e.message.contains("another process") => {
                return Err(AppError::new(
                    e.code,
                    "the clip is in use by another window of the app; close that one first",
                ));
            }
            Err(e) if e.code == ErrorCode::NotADatabase && path.exists() => {
                let aside = (1..)
                    .map(|n| path.with_file_name(format!("Clip database (unreadable {n}).chessdb")))
                    .find(|p| !p.exists())
                    .expect("unbounded");
                log::warn!(
                    "the clip {} can't be opened ({}); set aside as {}",
                    path.display(),
                    e.message,
                    aside.display()
                );
                std::fs::rename(&path, &aside).map_err(|r| {
                    io(format!("the clip can't be opened ({}) and can't be set aside: {r}", e.message))
                })?;
                *self.clip.aside.lock().expect("clip aside lock") = Some(format!(
                    "The clip database couldn't be read ({}). It was set aside as {} and a new one made.",
                    e.message,
                    aside.display()
                ));
                self.db_at(&path, true)?.0
            }
            Err(e) => {
                return Err(AppError::new(
                    e.code,
                    format!(
                        "the clip database {} can't be opened: {}. Check it with Check database (DB-12), or move the folder away to start a new clip",
                        path.display(),
                        e.message
                    ),
                ));
            }
        };
        *held = Some(db.clone());
        Ok(db)
    }

    /// The lock to hold while a job reads or writes `db` if it is the clip.
    pub fn clip_writing(&self, db: &SharedDb) -> Option<Arc<std::sync::Mutex<()>>> {
        // The clip is open once anything asks (it may be in the list through
        // the recents before the first command).
        if self.clip.db.lock().expect("clip lock").is_none() {
            let there = db.lock().expect("db lock").path().to_path_buf();
            let there = dunce::canonicalize(&there).unwrap_or(there);
            let clip = clip_path(self).ok().map(|p| dunce::canonicalize(&p).unwrap_or(p));
            if clip.as_deref() == Some(there.as_path()) {
                let _ = self.clip_db();
            }
        }
        let held = self.clip.db.lock().expect("clip lock");
        held.as_ref().filter(|c| Arc::ptr_eq(c, db)).map(|_| self.clip.writing.clone())
    }
}

/// The ids of the games not marked as deleted.
fn live_ids(db: &Database) -> AppResult<Vec<GameId>> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < db.count() {
        let n = (db.count() - start).min(64 * 1024);
        out.extend((start..).zip(db.records(start, n)?).filter(|(_, r)| !r.is_deleted()).map(|(id, _)| id));
        start += n;
    }
    Ok(out)
}

fn dto(state: &AppState) -> AppResult<ClipDto> {
    let db = state.clip_db()?;
    let db = db.lock().expect("db lock");
    let path = dunce::canonicalize(db.path()).unwrap_or_else(|_| db.path().to_path_buf());
    let games = live_ids(&db)?.len() as u32;
    // Without an origin, what's in the clip isn't anywhere else we know.
    let only_here = if games == 0 { 0 } else { db.games_without_origin(true)?.len() as u32 };
    let set_aside = state.clip.aside.lock().expect("clip aside lock").take();
    Ok(ClipDto { path: path.to_string_lossy().into_owned(), games, total: db.count(), only_here, set_aside })
}

/// Where the clip is and what it holds.
#[tauri::command]
pub async fn clip_info(state: State<'_, AppState>) -> AppResult<ClipDto> {
    dto(&state)
}

/// The completion message of adding games.
fn added(n: usize, already: u64, differ: u64, skipped_deleted: u64) -> String {
    let mut msg = match n {
        0 => "Nothing added to the clip".to_owned(),
        n => format!("Added {} to the clip", games(n as u64)),
    };
    let mut notes = Vec::new();
    if already > 0 {
        let mut note = format!("{} already there", games(already));
        if differ > 0 {
            note.push_str(&if differ == 1 {
                ", 1 of them differs from the original and was left as it is".to_owned()
            } else {
                format!(", {differ} of them differ from the original and were left as they are")
            });
        }
        notes.push(note);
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
fn add_ids(state: &AppState, source: SharedDb, listed: Listed) -> AppResult<u64> {
    let clip = state.clip_db()?;
    if Arc::ptr_eq(&source, &clip) {
        return Err(AppError::invalid("these games are in the clip already"));
    }
    let label = format!("Adding {} to the clip", games(listed.ids.len() as u64));
    let writing = state.clip.writing.clone();
    Ok(state.jobs.spawn("clip", label, move |ctx| {
        // One writer at a time, so two adds can't both miss the same game.
        let _writing = writing.lock().expect("clip writing lock");
        let summary = chess_db::copy_games_once(&source, &listed.ids, listed.compactions, &clip, ctx)
            .map_err(to_job_error)?;
        if summary.copy.cancelled {
            return Err(JobError::Cancelled);
        }
        Ok(added(
            summary.copy.copied.len(),
            summary.already_there,
            summary.differ,
            summary.copy.skipped_deleted,
        ))
    }))
}

/// Adds the selected rows of the list of `handle` to the clip.
#[tauri::command]
pub async fn clip_add_rows(
    state: State<'_, AppState>,
    handle: u32,
    selection: ListSelectionDto,
) -> AppResult<u64> {
    add_rows(&state, handle, &selection)
}

fn add_rows(state: &AppState, handle: u32, selection: &ListSelectionDto) -> AppResult<u64> {
    let source = state.db(handle)?;
    let listed = selected_ids(state, handle, selection)?;
    if listed.ids.is_empty() {
        return Err(AppError::invalid("select the games to add first"));
    }
    add_ids(state, source, listed)
}

/// Where a session's game is stored: by its handle if that database is
/// still open in the list, else by its permanent id in the database at its
/// home, opened if need be.
fn stored_game(
    state: &AppState,
    source: Option<(u32, GameId)>,
    home: Option<GameHome>,
) -> Option<(SharedDb, GameId, Listed)> {
    if let Some((h, id)) = source
        && let Ok(db) = state.db(h)
    {
        let compactions = db.lock().expect("db lock").compactions();
        return Some((db, id, Listed { ids: vec![id], compactions }));
    }
    let home = home?;
    let path = dunce::canonicalize(&home.path).unwrap_or(home.path);
    let db = state.open_db_at(&path).or_else(|| state.db_at(&path, false).ok().map(|(db, _)| db))?;
    let (id, compactions) = {
        let mut guard = db.lock().expect("db lock");
        (guard.game_by_uid(home.uid).ok()??, guard.compactions())
    };
    Some((db, id, Listed { ids: vec![id], compactions }))
}

/// Adds the game of a session to the clip. A game as stored in its database
/// is copied like a row would be; one with changes not saved, or one never
/// saved (or whose database can't be found), goes in as it is now (with the
/// medals of the stored one), as a game of its own.
#[tauri::command]
pub async fn clip_add_game(state: State<'_, AppState>, session: u32) -> AppResult<u64> {
    add_game(&state, session)
}

fn add_game(state: &AppState, session: u32) -> AppResult<u64> {
    let (dirty, source, home, game) = state.with_session(session, |s| {
        Ok((s.editor.is_dirty(), s.source, s.home.clone(), s.editor.game().clone()))
    })?;
    let stored = stored_game(state, source, home);
    if let Some((db, _, listed)) = &stored
        && !dirty
    {
        return add_ids(state, db.clone(), listed.clone());
    }
    let mut prepared = PreparedGame::new(&game);
    if let Some((src, id, _)) = &stored {
        // Medals and marks of the stored game, read under one lock.
        let db = src.lock().expect("db lock");
        if let (Ok(medals), Ok(marks)) = (db.medals(*id), db.marks(*id)) {
            prepared = prepared.with_medals(medals).with_marks(marks);
        }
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
/// `expected` is how many games the clip had (`ClipDto::total`) when the
/// user confirmed: if it holds others now, nothing is removed.
#[tauri::command]
pub async fn clip_empty(app: AppHandle, state: State<'_, AppState>, expected: u32) -> AppResult<u64> {
    let clip = state.clip_db()?;
    // A batch analysis (ANL-03) knows its games by their ids, and would stop.
    if state.batch.lock().expect("batch lock").is_on(&clip, &state.jobs) {
        return Err(AppError::invalid("the games of the clip are being analysed: empty it after that"));
    }
    let path = dunce::canonicalize(clip.lock().expect("db lock").path()).ok();
    if let Some(handle) = path.as_deref().and_then(|p| state.find_db(p)) {
        state.clear_filter(handle);
    }
    Ok(state.jobs.spawn("compact", "Emptying the clip", move |ctx| {
        empty_job(&app.state::<AppState>(), &clip, expected, ctx)
    }))
}

fn empty_job(
    state: &AppState,
    clip: &SharedDb,
    expected: u32,
    progress: &dyn chess_db::Progress,
) -> Result<String, JobError> {
    let _writing = state.clip.writing.lock().expect("clip writing lock");
    // Checked again: an analysis may have started while this waited.
    if state.batch.lock().expect("batch lock").is_on(clip, &state.jobs) {
        return Err(JobError::failed("the games of the clip are being analysed: empty it after that"));
    }
    let n = {
        let mut db = clip.lock().expect("db lock");
        if db.count() != expected {
            return Err(JobError::failed("the clip changed since you asked: look at it and try again"));
        }
        let path = dunce::canonicalize(db.path()).ok();
        let ids = live_ids(&db).map_err(|e| JobError::failed(e.message))?;
        db.set_deleted_many(&ids, true).map_err(to_job_error)?;
        match db.compact(progress) {
            Ok(summary) => {
                // The open games take their new numbers before anyone else
                // gets at the database, as `commands::db::compact` does.
                if let Some(handle) = path.as_deref().and_then(|p| state.find_db(p)) {
                    state.remap_sources(handle, &summary.mapping);
                }
                ids.len()
            }
            Err(e) => {
                // Cancelled or failed: the games stay, not struck out.
                if let Err(undo) = db.set_deleted_many(&ids, false) {
                    log::error!("couldn't restore the clip's games after a failed emptying: {undo}");
                }
                return Err(to_job_error(e));
            }
        }
    };
    Ok(format!("Emptied the clip ({})", games(n as u64)))
}

/// Saves the games of the clip as a new database at `target`, which must not
/// exist yet. The clip keeps its games. The copies have no origin: the clip's
/// games are no database's but its own.
#[tauri::command]
pub async fn clip_save_as(app: AppHandle, state: State<'_, AppState>, target: String) -> AppResult<u64> {
    let clip = state.clip_db()?;
    let target = Database::dir_for(&PathBuf::from(target));
    if target.exists() {
        return Err(AppError::invalid("that database exists already: choose a new name"));
    }
    let name = target.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    Ok(state.jobs.spawn("clip", format!("Saving the clip as {name}"), move |ctx| {
        save_job(&app.state::<AppState>(), &clip, &target, &name, ctx)
    }))
}

fn save_job(
    state: &AppState,
    clip: &SharedDb,
    target: &std::path::Path,
    name: &str,
    progress: &dyn chess_db::Progress,
) -> Result<String, JobError> {
    let _writing = state.clip.writing.lock().expect("clip writing lock");
    // Read after the lock: an emptying can't come between.
    let ids = live_ids(&clip.lock().expect("db lock")).map_err(|e| JobError::failed(e.message))?;
    if ids.is_empty() {
        return Err(JobError::failed("the clip is empty"));
    }
    // Checked again under the lock: another save to this name may have come
    // first, and a folder not made here is never written to or removed.
    if target.exists() {
        return Err(JobError::failed("that database exists already: choose a new name"));
    }
    let (dest, created) = state.db_at(target, true).map_err(|e| JobError::failed(e.message))?;
    if !created {
        return Err(JobError::failed("that database exists already: choose a new name"));
    }
    let result = chess_db::copy_games_as_new(clip, &ids, &dest, progress);
    let path = dest.lock().expect("db lock").path().to_path_buf();
    let path = dunce::canonicalize(&path).unwrap_or(path);
    let outcome = match result {
        Ok(summary) if !summary.cancelled => Ok(summary.copied.len()),
        Ok(_) => Err(JobError::Cancelled),
        Err(e) => Err(to_job_error(e)),
    };
    match outcome {
        Ok(n) => {
            state.update_settings(|s| {
                s.remember_database(&path);
                s.forget_db_view(&path);
            });
            Ok(format!("Saved {} as {name}", games(n as u64)))
        }
        Err(e) => {
            // What this job made goes: a half-written database would refuse
            // the name next time.
            drop(dest);
            if let Err(r) = std::fs::remove_dir_all(&path) {
                log::warn!("couldn't remove the unfinished {}: {r}", path.display());
            }
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chess_core::pgn::read_pgn_str;

    use super::*;
    use crate::commands::db::open_for;
    use crate::state::Session;

    fn listed(db: &SharedDb, ids: &[GameId]) -> Listed {
        Listed { ids: ids.to_vec(), compactions: db.lock().unwrap().compactions() }
    }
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
        let job = add_ids(&state, source.clone(), listed(&source, &[0, 1])).unwrap();
        assert_eq!(wait(job).message, "Added 2 games to the clip");
        let job = add_ids(&state, source.clone(), listed(&source, &[1])).unwrap();
        assert_eq!(wait(job).message, "Nothing added to the clip (1 game already there)");
        assert_eq!(dto(&state).unwrap().games, 2);
        // The clip can't take its own games.
        assert!(add_ids(&state, state.clip_db().unwrap(), Listed { ids: vec![0], compactions: 0 }).is_err());

        // A new app run finds the games where they were left.
        drop(state);
        let state = AppState::default();
        state.init_dirs(dir.path().join("config"), dir.path().join("data"));
        assert_eq!(dto(&state).unwrap().games, 2);
    }

    /// Saving the clip while it's emptied (B1): the save reads all the games
    /// (more than one 2,000-game chunk) or finds none, never part.
    #[test]
    fn saving_and_emptying_never_split_a_save() {
        use chess_db::NoProgress;
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        state.init_dirs(dir.path().join("config"), dir.path().join("data"));
        let clip = state.clip_db().unwrap();
        let game = read_pgn_str("[White \"A\"]\n\n1. e4 *\n").remove(0);
        let batch: Vec<_> = (0..2_500).map(|_| PreparedGame::new(&game)).collect();
        clip.lock().unwrap().append_prepared(&batch).unwrap();
        assert_eq!(dto(&state).unwrap().only_here, 2_500);

        let target = dir.path().join("Saved.chessdb");
        let (save, empty) = std::thread::scope(|s| {
            let save = s.spawn(|| save_job(&state, &clip, &target, "Saved", &NoProgress));
            let empty = s.spawn(|| empty_job(&state, &clip, 2_500, &NoProgress));
            (save.join().unwrap(), empty.join().unwrap())
        });
        assert!(empty.is_ok());
        match save {
            Ok(_) => assert_eq!(Database::open(&target).unwrap().count(), 2_500, "all of them"),
            Err(e) => assert!(!target.exists(), "a failed save leaves nothing: {e}"),
        }
        assert_eq!(dto(&state).unwrap().games, 0);
        // A changed count is refused, and nothing is removed.
        clip.lock().unwrap().append_prepared(&[PreparedGame::new(&game)]).unwrap();
        assert!(empty_job(&state, &clip, 5, &NoProgress).is_err());
        assert_eq!(dto(&state).unwrap().games, 1);
        // Saved after emptying: the whole clip.
        let target = dir.path().join("Saved2.chessdb");
        save_job(&state, &clip, &target, "Saved2", &NoProgress).unwrap();
        assert_eq!(Database::open(&target).unwrap().count(), 1);
    }

    /// A second save to one name is refused and the first stays (N1).
    #[test]
    fn a_second_save_to_a_name_is_refused_and_leaves_the_first() {
        use chess_db::NoProgress;
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        state.init_dirs(dir.path().join("config"), dir.path().join("data"));
        let clip = state.clip_db().unwrap();
        let game = read_pgn_str("[White \"A\"]\n\n1. e4 *\n").remove(0);
        clip.lock().unwrap().append_prepared(&[PreparedGame::new(&game)]).unwrap();
        let target = dir.path().join("X.chessdb");
        save_job(&state, &clip, &target, "X", &NoProgress).unwrap();
        assert!(save_job(&state, &clip, &target, "X", &NoProgress).is_err());
        assert_eq!(Database::open(&target).unwrap().count(), 1, "the first save is as it was");
    }

    fn finished(state: &AppState, job: u64) -> chess_jobs::JobStatus {
        loop {
            match state.jobs.status(job) {
                Some(s) if s.state != chess_jobs::JobState::Running => break s,
                _ => std::thread::sleep(std::time::Duration::from_millis(10)),
            }
        }
    }

    /// An edited game on the board goes in with the marks and medals of the
    /// stored one (DB-11, GAME-11).
    #[test]
    fn an_edited_board_game_keeps_its_marks_and_medals() {
        use chess_core::game::GameEditor;
        use chess_db::{Mark, Marks, Medal, Medals};
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        state.init_dirs(dir.path().join("config"), dir.path().join("data"));
        let handle =
            state.add_db(Database::create(&dir.path().join("Src")).unwrap(), crate::state::DbUse::List);
        let src = state.db(handle).unwrap();
        let game = read_pgn_str("[White \"A\"]\n\n1. e4 e5 *\n").remove(0);
        {
            let mut db = src.lock().unwrap();
            db.append(&game).unwrap();
            db.change_marks(&[0], Marks::from_iter([Mark::Red]), Marks::NONE).unwrap();
            db.change_medals(&[0], Medals::from_iter([Medal::Endgame]), Medals::default()).unwrap();
        }
        let mut editor = GameEditor::new(game);
        let mut headers = editor.game().headers.clone();
        headers.white = "Edited".into();
        editor.set_headers(headers);
        assert!(editor.is_dirty());
        let session = state.add_session(Session::new(editor, Some((handle, 0)))).unwrap();
        let job = add_game(&state, session).unwrap();
        assert_eq!(finished(&state, job).state, chess_jobs::JobState::Done);
        let clip = state.clip_db().unwrap();
        let clip = clip.lock().unwrap();
        assert_eq!(clip.count(), 1);
        assert_eq!(clip.read_game(0).unwrap().headers.white, "Edited");
        assert_eq!(clip.marks(0).unwrap(), Marks::from_iter([Mark::Red]));
        assert_eq!(clip.medals(0).unwrap(), Medals::from_iter([Medal::Endgame]));
    }

    /// Rows of a list that has changed since are refused. (Empty's job has the
    /// kind "compact", which makes every window refresh its list.)
    #[test]
    fn a_stale_selection_is_refused_and_empty_is_a_compact_job() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        state.init_dirs(dir.path().join("config"), dir.path().join("data"));
        let handle =
            state.add_db(Database::create(&dir.path().join("Src")).unwrap(), crate::state::DbUse::List);
        let game = read_pgn_str("[White \"A\"]\n\n1. e4 *\n").remove(0);
        state.db(handle).unwrap().lock().unwrap().append(&game).unwrap();
        let stale = ListSelectionDto {
            sort: crate::dto::SortSpecDto { key: crate::dto::SortKeyDto::Id, descending: false },
            order: None,
            ranges: vec![(0, 1)],
        };
        let e = add_rows(&state, handle, &stale).unwrap_err();
        assert_eq!(e.code, ErrorCode::ListChanged);
        assert_eq!(dto(&state).unwrap().games, 0, "nothing was added");

        let clip = state.clip_db().unwrap();
        clip.lock().unwrap().append(&game).unwrap();
        assert_eq!(empty_job(&state, &clip, 1, &chess_db::NoProgress).unwrap(), "Emptied the clip (1 game)");
    }
}
