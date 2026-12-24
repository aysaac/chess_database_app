//! Checking a database, and repairing it (DB-12), in background jobs.
//!
//! Both take the database's folder, not a handle: one that no longer opens
//! is the one that needs it most. A database this app has open is checked
//! as it is; for another, its files are looked at before it's opened
//! (`chess_db::check_path`). The outcome is kept until the dialog that
//! started the job takes it.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chess_db::{Database, DbError, Progress};
use chess_jobs::JobId;
use tauri::{AppHandle, Manager, State};

use crate::commands::db::to_job_error;
use crate::dto::check::CheckResultDto;
use crate::error::AppResult;
use crate::state::{AppState, SharedDb};

/// Outcomes kept for dialogs that didn't take them (closed meanwhile).
const KEPT: usize = 8;

/// The outcomes of the last checks and repairs, by job.
#[derive(Default)]
pub struct Checks(VecDeque<(JobId, CheckResultDto)>);

impl Checks {
    fn put(&mut self, job: JobId, result: CheckResultDto) {
        self.0.push_back((job, result));
        while self.0.len() > KEPT {
            self.0.pop_front();
        }
    }

    fn take(&mut self, job: JobId) -> Option<CheckResultDto> {
        let i = self.0.iter().position(|(j, _)| *j == job)?;
        self.0.remove(i).map(|(_, r)| r)
    }
}

/// Starts checking the database in folder `path`, or repairing it; the
/// outcome is then in `check_result`.
#[tauri::command]
pub async fn check_database(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    repair: bool,
) -> AppResult<u64> {
    let path = PathBuf::from(path);
    let path = dunce::canonicalize(&path).unwrap_or(path);
    let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (kind, label) =
        if repair { ("repair", format!("Repairing {name}")) } else { ("check", format!("Checking {name}")) };
    Ok(state.jobs.spawn(kind, &label, move |ctx| {
        let state = app.state::<AppState>();
        let result = run(&state, &path, repair, ctx.id(), ctx).map_err(to_job_error)?;
        let message = summary(&name, &result);
        state.checks.lock().expect("checks lock").put(ctx.id(), result);
        Ok(message)
    }))
}

/// The outcome of a check or repair, once its job is done; it's kept until
/// asked for.
#[tauri::command]
pub async fn check_result(state: State<'_, AppState>, job: u64) -> AppResult<Option<CheckResultDto>> {
    Ok(state.checks.lock().expect("checks lock").take(job))
}

fn run(
    state: &AppState,
    path: &Path,
    repair: bool,
    job: JobId,
    progress: &dyn Progress,
) -> Result<CheckResultDto, DbError> {
    let ready = |db: SharedDb| -> Result<SharedDb, DbError> {
        wait_for_index(state, &db, repair.then_some(job), progress)?;
        Ok(db)
    };
    if let Some(db) = state.open_db_at(path) {
        let db = ready(db)?;
        return Ok(if repair {
            chess_db::repair_database(&db, progress)?.into()
        } else {
            chess_db::check_database(&db, progress)?.into()
        });
    }
    // Shared, so a window can open the database while it's checked.
    let mut open = |path: &Path| -> Result<Arc<Mutex<Database>>, DbError> {
        ready(state.db_at(path, false).map_err(|e| DbError::Invalid(e.message))?.0)
    };
    Ok(if repair {
        chess_db::repair_path(path, &mut open, progress)?.into()
    } else {
        chess_db::check_path(path, &mut open, progress)?.into()
    })
}

/// Waits for a build of the position index to end: one half done would look
/// as if the index lacked games, and two at once would write the same
/// temporary files. A repair (`as_build`) then counts as one itself, so none
/// starts next to it.
fn wait_for_index(
    state: &AppState,
    db: &SharedDb,
    as_build: Option<JobId>,
    progress: &dyn Progress,
) -> Result<(), DbError> {
    loop {
        {
            let mut builds = state.index_builds.lock().expect("index builds lock");
            if builds.running(db, &state.jobs).is_none() {
                if let Some(job) = as_build {
                    builds.add(Arc::downgrade(db), job);
                }
                return Ok(());
            }
        }
        progress.check_cancelled()?;
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The notice when the job is done (the dialog may be closed by then).
fn summary(name: &str, result: &CheckResultDto) -> String {
    if let Some(why) = &result.failed {
        return format!("The repair of {name} stopped partway: {why}");
    }
    let (errors, warnings) = result.report.as_ref().map_or((0, 0), |r| (r.errors, r.warnings));
    match (result.repaired, errors, warnings) {
        (true, 0, _) => format!("Repaired {name}"),
        (true, ..) => format!("Repaired {name} in part: some problems are left"),
        (false, 0, 0) => format!("{name} is sound"),
        (false, 0, _) => format!("{name} is sound; there's something to tidy up"),
        (false, ..) => format!("{name} is damaged"),
    }
}

#[cfg(test)]
mod tests {
    use chess_db::NoProgress;

    use super::*;
    use crate::dto::check::RemedyKindDto;
    use crate::state::DbUse;

    fn database(dir: &Path) -> Database {
        let db = Mutex::new(Database::create(&dir.join("Checked")).unwrap());
        let pgn = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/pgn/variations.pgn");
        chess_db::import_pgn(&db, &pgn, &NoProgress).unwrap();
        db.into_inner().unwrap()
    }

    #[test]
    fn checks_a_database_that_is_open_and_one_that_does_not_open() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        let db = database(dir.path());
        let path = dunce::canonicalize(db.path()).unwrap();
        let handle = state.add_db(db, DbUse::List);

        // Open: only the index isn't built. Repairing builds it.
        let r = run(&state, &path, false, 1, &NoProgress).unwrap().report.unwrap();
        assert_eq!((r.errors, r.warnings, r.complete), (0, 1, true));
        assert_eq!(r.findings[0].remedy_kind, RemedyKindDto::Repair);
        let r = run(&state, &path, true, 2, &NoProgress).unwrap();
        assert!(r.repaired && r.changes.len() == 1);
        assert_eq!(r.report.unwrap().findings.len(), 0);

        // Closed, with games cut off: it can't be opened, but checked.
        let games = state.db(handle).unwrap().lock().unwrap().count();
        assert!(state.release_db(handle, DbUse::List));
        let idx = path.join("games.idx");
        let bytes = std::fs::read(&idx).unwrap();
        std::fs::write(&idx, &bytes[..bytes.len() - 64]).unwrap();
        assert!(state.db_at(&path, false).is_err());
        let r = run(&state, &path, false, 3, &NoProgress).unwrap().report.unwrap();
        assert_eq!((r.errors, r.complete, r.repairable), (1, false, true));
        let r = run(&state, &path, true, 4, &NoProgress).unwrap();
        assert_eq!((r.failed, r.report.unwrap().errors), (None, 0));
        assert_eq!(state.db_at(&path, false).unwrap().0.lock().unwrap().count(), games - 1);
    }

    #[test]
    fn keeps_outcomes_until_they_are_taken() {
        let mut checks = Checks::default();
        for job in 0..KEPT as u64 + 2 {
            checks.put(job, chess_db::CheckReport::default().into());
        }
        assert!(checks.take(0).is_none() && checks.take(1).is_none(), "the oldest went");
        assert!(checks.take(2).is_some() && checks.take(2).is_none());
    }
}
