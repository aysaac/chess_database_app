//! Batch analysis (ANL-03): the engine goes through many games in the
//! background and stores what it finds in them, an evaluation after every
//! main-line move (`[%eval]`, GAME-12) and, if asked, the marks and better
//! lines of the blunder check (ANL-01).
//!
//! **One engine at a time.** The batch keeps one engine process, on one or
//! two threads unless told otherwise. Starting it stops the interactive
//! analysis (ENG-02). When that is started again, or a blunder check runs,
//! the batch gives way: it stops the search it's in, waits, and goes on with
//! the same position afterwards ([`Batch::give_way`]). Only one batch runs
//! at a time.
//!
//! **What's stored when.** Games finished are committed together, every
//! [`COMMIT_GAMES`] or [`COMMIT_EVERY`], and when the batch pauses, stops or
//! fails, so a crash loses those few and the game being analysed. Analysing
//! again with "skip games that have evaluations" goes on where it stopped.
//!
//! **Games that change meanwhile.** The database is only locked to read a
//! game and to commit. A game saved in between is left as it is; one open in
//! a tab gets the evaluations there too, unless it has unsaved changes: then
//! it's left alone, as saving it would undo them.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use chess_core::game::Game;
use chess_db::{Database, GameId};
use chess_engine::review::{GameReview, MoveReview, ReviewSettings, apply_batch_review, is_evaluated};
use chess_engine::{Engine, EngineError, Limits, UciOption};
use chess_jobs::{JobContext, JobError, JobId, JobManager};
use tauri::{AppHandle, Manager, State};

use crate::commands::db::{selected_ids, thousands, to_job_error};
use crate::dto::{BatchGamesDto, BatchOptionsDto};
use crate::engines;
use crate::error::{AppError, AppResult, ErrorCode};
use crate::settings::EngineConfig;
use crate::state::{AppState, SharedDb};

/// Finished games waiting to be stored, at most.
const COMMIT_GAMES: usize = 8;
/// How long a finished game waits to be stored, at most, while others finish.
const COMMIT_EVERY: Duration = Duration::from_secs(10);
/// Games in a row the engine may fail on before the batch gives up: one it
/// can't take (an odd set-up position) shouldn't end a night's work.
const MAX_FAILURES: u32 = 3;
/// Games read at a time when looking for those to analyse.
const SCAN: usize = 256;
/// Longest better line added, in plies, as the blunder check does.
const MAX_LINE: usize = 10;

/// The job kind, which the frontend knows it by.
pub const JOB_KIND: &str = "batch";

/// The batch running, if any: its database and job.
#[derive(Default)]
pub struct RunningBatch(Option<(Weak<Mutex<Database>>, JobId)>);

impl RunningBatch {
    fn get(&self, jobs: &JobManager) -> Option<&Weak<Mutex<Database>>> {
        let (db, job) = self.0.as_ref()?;
        jobs.status(*job).is_some_and(|s| !s.state.is_finished()).then_some(db)
    }

    /// Whether the games of `db` are being analysed.
    pub fn is_on(&self, db: &SharedDb, jobs: &JobManager) -> bool {
        self.get(jobs).is_some_and(|weak| std::ptr::eq(weak.as_ptr(), Arc::as_ptr(db)))
    }
}

/// Analyses games of `handle` as a background job.
#[tauri::command]
pub async fn analyse_games(
    app: AppHandle,
    state: State<'_, AppState>,
    handle: u32,
    games: BatchGamesDto,
    options: BatchOptionsDto,
) -> AppResult<u64> {
    let batch = Batch::prepare(&state, handle, &games, &options)?;
    start(&state, batch, |batch| {
        let label = batch.label();
        state.jobs.spawn(JOB_KIND, label, move |ctx| batch.run(&app.state::<AppState>(), ctx))
    })
}

/// Starts `batch` with `spawn` unless one runs, stopping the interactive
/// analysis.
fn start(state: &AppState, batch: Batch, spawn: impl FnOnce(Batch) -> JobId) -> AppResult<JobId> {
    let mut running = state.batch.lock().expect("batch lock");
    if running.get(&state.jobs).is_some() {
        return Err(AppError::invalid("games are being analysed already: wait for that, or cancel it first"));
    }
    crate::commands::engine::stop_analysis_now(state);
    let db = Arc::downgrade(&batch.db);
    let job = spawn(batch);
    running.0 = Some((db, job));
    Ok(job)
}

/// `1 game`, `1,234 games`.
fn count(n: usize) -> String {
    if n == 1 { "1 game".to_owned() } else { format!("{} games", thousands(n as u64)) }
}

fn engine_error(e: EngineError) -> JobError {
    JobError::failed(e)
}

/// The option values a batch's engine gets: the user's, but for the threads,
/// which the dialog asks for, and the lines, as one is enough.
fn engine_options(config: &EngineConfig, threads: u32) -> Vec<(String, String)> {
    let mut options = engines::usable_options(config);
    options.retain(|(name, _)| !["MultiPV", "Threads"].iter().any(|n| name.eq_ignore_ascii_case(n)));
    let declared = config.declared.iter().find(|o| o.name().eq_ignore_ascii_case("Threads"));
    if let Some(option) = declared {
        // The engine's own limit, if it's lower.
        let threads = match option {
            UciOption::Spin { max, .. } => i64::from(threads).min(*max),
            _ => i64::from(threads),
        };
        options.push((option.name().to_owned(), threads.to_string()));
    }
    options
}

/// What to analyse, and how.
struct Batch {
    db: SharedDb,
    /// Where the database is, to note its edits even if it's closed
    /// meanwhile.
    path: Option<PathBuf>,
    /// Compactions of the database when the games were listed: their ids are
    /// others after one.
    compactions: u64,
    ids: Vec<GameId>,
    engine: EngineConfig,
    threads: u32,
    settings: ReviewSettings,
    skip_evaluated: bool,
    mark_mistakes: bool,
}

/// A game analysed and not stored yet.
struct Finished {
    id: GameId,
    /// The game as it was analysed.
    blob: Vec<u8>,
    reviews: Vec<MoveReview>,
}

/// How the games asked for went.
#[derive(Default)]
struct Tally {
    analysed: usize,
    evaluated: usize,
    deleted: usize,
    no_moves: usize,
    changed: usize,
    unsaved: usize,
    failed: usize,
}

impl Tally {
    /// `5 had evaluations already, 1 is marked as deleted`; empty if none
    /// was left out.
    fn left_out(&self) -> String {
        [
            (self.evaluated, "with evaluations already"),
            (self.deleted, "marked as deleted"),
            (self.no_moves, "without moves"),
            (self.changed, "changed meanwhile"),
            (self.unsaved, "open with unsaved changes"),
            (self.failed, "that couldn't be analysed"),
        ]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, what)| format!("{} {what}", thousands(n as u64)))
        .collect::<Vec<_>>()
        .join(", ")
    }

    fn summary(&self) -> String {
        let done = if self.analysed == 0 {
            "No games analysed".to_owned()
        } else {
            format!("Analysed {}", count(self.analysed))
        };
        match self.left_out() {
            left if left.is_empty() => done,
            left => format!("{done} (left out: {left})"),
        }
    }
}

/// `12 games a minute, about 3 min left`, from the `spent` analysing `done`
/// games with `left` to go.
fn pace(done: usize, left: usize, spent: Duration) -> String {
    let per_game = spent.as_secs_f64().max(0.001) / done.max(1) as f64;
    let rate = match 60.0 / per_game {
        r if r >= 1.5 => format!("{} games a minute", thousands(r.round() as u64)),
        r => format!("{} an hour", count((r * 60.0).round() as usize)),
    };
    let minutes = per_game * left as f64 / 60.0;
    let time = match minutes {
        m if m < 1.0 => "less than a minute".to_owned(),
        m if m < 90.0 => format!("about {} min", m.round()),
        m if m < 48.0 * 60.0 => format!("about {} h", (m / 60.0).round()),
        m => format!("about {} days", thousands((m / 60.0 / 24.0).round() as u64)),
    };
    format!("{rate}, {time} left")
}

impl Batch {
    fn prepare(
        state: &AppState,
        handle: u32,
        games: &BatchGamesDto,
        options: &BatchOptionsDto,
    ) -> AppResult<Batch> {
        let engine = {
            let s = state.settings.lock().expect("settings lock");
            match options.engine.as_deref() {
                Some(id) => s.engine(id).cloned(),
                None => s.preferred_engine().cloned(),
            }
        }
        .ok_or_else(|| AppError::new(ErrorCode::Engine, "no engine is set up yet: add one under Engines"))?;
        let limits = match (options.depth, options.movetime_ms) {
            (Some(depth), _) => Limits { depth: Some(depth.clamp(1, 60)), ..Limits::default() },
            (None, Some(ms)) => Limits::movetime(ms.clamp(20, 60_000)),
            (None, None) => return Err(AppError::invalid("choose a time per move or a depth")),
        };
        let db = state.db(handle)?;
        // Read before the ids are: if it's compacted after that, the batch
        // notices.
        let (compactions, total) = {
            let db = db.lock().expect("db lock");
            (db.compactions(), db.count())
        };
        let ids = match games {
            BatchGamesDto::Selection { selection } => selected_ids(state, handle, selection)?.ids,
            BatchGamesDto::Filter => {
                let filters = state.filters.lock().expect("filters lock");
                let filter = filters.get(&handle);
                filter.map(|f| f.ids.to_vec()).ok_or_else(|| AppError::invalid("the list has no filter"))?
            }
            BatchGamesDto::All => (0..total).collect(),
        };
        if ids.is_empty() {
            return Err(AppError::invalid("there are no games to analyse"));
        }
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get() as u32);
        Ok(Batch {
            db,
            path: state.list_path(handle),
            compactions,
            ids,
            engine,
            threads: options.threads.clamp(1, cores),
            settings: ReviewSettings { limits, max_line: MAX_LINE },
            skip_evaluated: options.skip_evaluated,
            mark_mistakes: options.mark_mistakes,
        })
    }

    fn label(&self) -> String {
        format!("Analysing {}", count(self.ids.len()))
    }

    fn start_engine(&self) -> Result<Engine, EngineError> {
        let mut engine = Engine::start(&self.engine.path)?;
        for (name, value) in engine_options(&self.engine, self.threads) {
            engine.set_option(&name, &value)?;
        }
        Ok(engine)
    }

    /// The database, unless it was compacted since the games were listed.
    fn lock(&self) -> Result<std::sync::MutexGuard<'_, Database>, JobError> {
        let db = self.db.lock().expect("db lock");
        if db.compactions() != self.compactions {
            return Err(JobError::Failed(
                "the database was compacted meanwhile, which renumbers its games; start again".into(),
            ));
        }
        Ok(db)
    }

    /// The games to analyse of those asked for, so the progress and the time
    /// left are about those only.
    fn todo(&self, ctx: &JobContext, tally: &mut Tally) -> Result<Vec<GameId>, JobError> {
        let mut todo = Vec::new();
        for ids in self.ids.chunks(SCAN) {
            ctx.check_cancelled()?;
            ctx.progress_msg(0, 0, "Looking for the games to analyse");
            let db = self.lock()?;
            for &id in ids {
                let rec = db.record(id).map_err(to_job_error)?;
                if rec.is_deleted() {
                    tally.deleted += 1;
                } else if rec.plies == 0 {
                    tally.no_moves += 1;
                } else if self.skip_evaluated {
                    match db.read_game(id) {
                        Ok(game) if is_evaluated(&game) => tally.evaluated += 1,
                        Ok(_) => todo.push(id),
                        Err(e) => {
                            log::warn!("batch analysis: game {id} can't be read: {e}");
                            tally.failed += 1;
                        }
                    }
                } else {
                    todo.push(id);
                }
            }
        }
        Ok(todo)
    }

    /// Reads game `id`, or `None`, noted in `tally`, if it's to be left out
    /// by now.
    fn read(
        &self,
        state: &AppState,
        id: GameId,
        tally: &mut Tally,
    ) -> Result<Option<(Vec<u8>, Game)>, JobError> {
        let db = self.lock()?;
        if db.record(id).map_err(to_job_error)?.is_deleted() {
            tally.deleted += 1;
        } else if state.unsaved_games(&self.db).contains(&id) {
            tally.unsaved += 1;
        } else {
            match db.read_blob(id).and_then(|blob| Ok((blob, db.read_game(id)?))) {
                Ok(read) => return Ok(Some(read)),
                Err(e) => {
                    log::warn!("batch analysis: game {id} can't be read: {e}");
                    tally.failed += 1;
                }
            }
        }
        Ok(None)
    }

    fn run(&self, state: &AppState, ctx: &JobContext) -> Result<String, JobError> {
        let mut tally = Tally::default();
        let mut finished = Vec::new();
        let result = self.analyse(state, ctx, &mut tally, &mut finished);
        // However it ended, what's done is stored.
        let stored = self.store(state, &mut finished, &mut tally);
        match result {
            Ok(()) => {
                stored?;
                Ok(tally.summary())
            }
            Err(JobError::Cancelled) => {
                stored?;
                // The job's last message: what the notice says was kept.
                let status = state.jobs.status(ctx.id());
                let (done, total) = status.map_or((0, 0), |s| (s.done, s.total));
                let kept = match tally.analysed {
                    0 => "no game was finished".to_owned(),
                    1 => "the 1 game analysed is stored".to_owned(),
                    n => format!("the {} analysed are stored", count(n)),
                };
                ctx.progress_msg(done, total, kept);
                Err(JobError::Cancelled)
            }
            Err(JobError::Failed(e)) => {
                if let Err(e) = stored {
                    log::warn!("batch analysis: couldn't store the last games: {e}");
                }
                Err(JobError::Failed(match tally.analysed {
                    0 => e,
                    1 => format!("{e} (the 1 game analysed before is stored)"),
                    n => format!("{e} (the {} analysed before are stored)", count(n)),
                }))
            }
        }
    }

    fn analyse(
        &self,
        state: &AppState,
        ctx: &JobContext,
        tally: &mut Tally,
        finished: &mut Vec<Finished>,
    ) -> Result<(), JobError> {
        let todo = self.todo(ctx, tally)?;
        if todo.is_empty() {
            return Ok(());
        }
        let total = todo.len();
        self.give_way(state, ctx, 0, total)?;
        let mut engine = self.start_engine().map_err(engine_error)?;
        // Analysing, without the pauses, and the games that took.
        let mut spent = Duration::ZERO;
        let mut reviewed = 0;
        let mut failures = 0;
        let mut last_store = Instant::now();
        for (done, &id) in todo.iter().enumerate() {
            ctx.check_cancelled()?;
            let Some((blob, game)) = self.read(state, id, tally)? else { continue };
            let mut review = GameReview::new(&game);
            let ended = loop {
                let started = Instant::now();
                let run = review.run(
                    &mut engine,
                    &self.settings,
                    &mut |position, positions| {
                        let message = if reviewed == 0 {
                            format!("position {position} of {positions} in the first game")
                        } else {
                            pace(reviewed, total - done, spent)
                        };
                        ctx.progress_msg(done as u64, total as u64, message);
                    },
                    &|| ctx.is_cancelled() || state.engine_in_use(),
                );
                spent += started.elapsed();
                match run {
                    Err(EngineError::Cancelled) => {
                        ctx.check_cancelled()?;
                        self.store(state, finished, tally)?;
                        self.give_way(state, ctx, done, total)?;
                    }
                    ended => break ended,
                }
            };
            match ended {
                Ok(()) => {
                    failures = 0;
                    reviewed += 1;
                    finished.push(Finished { id, blob, reviews: review.finish(&self.settings) });
                }
                Err(e) => {
                    log::warn!("batch analysis: the engine failed on game {id}: {e}");
                    failures += 1;
                    tally.failed += 1;
                    if failures == MAX_FAILURES || total == 1 {
                        return Err(engine_error(e));
                    }
                    // A new process for the next game, once the old one is gone.
                    drop(engine);
                    engine = self.start_engine().map_err(engine_error)?;
                }
            }
            if finished.len() >= COMMIT_GAMES || last_store.elapsed() >= COMMIT_EVERY {
                self.store(state, finished, tally)?;
                last_store = Instant::now();
            }
            ctx.progress(done as u64 + 1, total as u64);
        }
        engine.quit();
        Ok(())
    }

    /// Waits while the engine pane or a blunder check has the engine.
    fn give_way(
        &self,
        state: &AppState,
        ctx: &JobContext,
        done: usize,
        total: usize,
    ) -> Result<(), JobError> {
        let mut told = Instant::now();
        let mut first = true;
        while state.engine_in_use() {
            ctx.check_cancelled()?;
            // Again now and then, for windows opened meanwhile.
            if first || told.elapsed() > Duration::from_secs(2) {
                let message = "paused while the engine analyses the board";
                ctx.progress_msg(done as u64, total as u64, message);
                told = Instant::now();
                // The first may have come too soon after the last progress
                // to be passed on: it's said again.
                if first {
                    std::thread::sleep(Duration::from_millis(150));
                    ctx.progress_msg(done as u64, total as u64, message);
                    first = false;
                }
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        Ok(())
    }

    /// Stores the finished games in one crash-safe commit, and in the tabs
    /// they are open in.
    fn store(
        &self,
        state: &AppState,
        finished: &mut Vec<Finished>,
        tally: &mut Tally,
    ) -> Result<(), JobError> {
        if finished.is_empty() {
            return Ok(());
        }
        let games = std::mem::take(finished);
        // Before the change, as a save does.
        if let Some(path) = &self.path {
            let ids: Vec<GameId> = games.iter().map(|g| g.id).collect();
            crate::commands::sync::note_local_edits_at(state, path, &self.db, &ids);
        }
        let annotate = |game: &mut Game, reviews: &[MoveReview]| {
            let changed = apply_batch_review(game, reviews, self.mark_mistakes);
            if changed && self.mark_mistakes && game.headers.annotator.is_empty() {
                game.headers.annotator = self.engine.name.clone();
            }
            changed
        };
        let mut db = self.lock()?;
        let unsaved: HashSet<GameId> = state.unsaved_games(&self.db);
        let mut writes = Vec::new();
        let mut stored = Vec::new();
        for g in games {
            if unsaved.contains(&g.id) {
                tally.unsaved += 1;
                continue;
            }
            // The game as it is now: a header may have changed (a player
            // renamed), but its moves and notes have to be those analysed.
            if db.read_blob(g.id).map_err(to_job_error)? != g.blob {
                tally.changed += 1;
                continue;
            }
            let mut game = db.read_game(g.id).map_err(to_job_error)?;
            if annotate(&mut game, &g.reviews) {
                writes.push((g.id, game));
            }
            stored.push(g);
        }
        db.replace_annotations(&writes).map_err(to_job_error)?;
        tally.analysed += stored.len();
        state.edit_open_games(&self.db, |id, editor| {
            if let Some(g) = stored.iter().find(|g| g.id == id) {
                editor.edit_with(|game| annotate(game, &g.reviews));
                editor.mark_saved();
            }
        });
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chess_core::game::GameEditor;
    use chess_core::pgn::read_pgn_str;
    use chess_jobs::{JobState, JobStatus};

    use super::*;
    use crate::commands::engine::start_test_analysis;
    use crate::engines::testing::{START, config, fake_uci, scripted_fake_uci, session_at};
    use crate::state::{ActiveFilter, DbUse, Session};

    /// 2.Qg4 loses the queen; the second game has every evaluation, the
    /// third an annotator's marks, the fourth no moves.
    const GAMES: &str = "[White \"A\"]\n\n1. e4 d5 2. Qg4 Bxg4 *\n\n\
        [White \"B\"]\n\n1. e4 { [%eval 0.3] } e5 { [%eval 0.2] } *\n\n\
        [White \"C\"]\n[Annotator \"Me\"]\n\n1. e4 d5 2. Qg4! Bxg4 *\n\n\
        [White \"D\"]\n\n*\n\n\
        [White \"E\"]\n\n1. d4 d5 2. c4 *\n";

    struct App {
        _dir: tempfile::TempDir,
        state: Arc<AppState>,
        handle: u32,
    }

    fn app(pgn: &str, engine: EngineConfig) -> App {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        state.settings.lock().unwrap().engines.push(engine);
        let mut db = Database::create(&dir.path().join("Batch")).unwrap();
        for g in read_pgn_str(pgn) {
            db.append(&g).unwrap();
        }
        let handle = state.add_db(db, DbUse::List);
        App { _dir: dir, state: Arc::new(state), handle }
    }

    fn options() -> BatchOptionsDto {
        BatchOptionsDto {
            engine: None,
            movetime_ms: None,
            depth: Some(2),
            threads: 1,
            skip_evaluated: true,
            mark_mistakes: true,
        }
    }

    impl App {
        fn start(&self, games: BatchGamesDto, options: BatchOptionsDto) -> AppResult<JobId> {
            let batch = Batch::prepare(&self.state, self.handle, &games, &options)?;
            start(&self.state, batch, |batch| {
                let state = self.state.clone();
                self.state.jobs.spawn(JOB_KIND, batch.label(), move |ctx| batch.run(&state, ctx))
            })
        }

        fn run(&self, games: BatchGamesDto, options: BatchOptionsDto) -> JobStatus {
            let job = self.start(games, options).unwrap();
            self.state.jobs.wait(job).unwrap()
        }

        fn game(&self, id: GameId) -> Game {
            self.state.db(self.handle).unwrap().lock().unwrap().read_game(id).unwrap()
        }

        fn evaluated(&self) -> Vec<bool> {
            let n = self.state.db(self.handle).unwrap().lock().unwrap().count();
            (0..n).map(|id| is_evaluated(&self.game(id))).collect()
        }

        fn status(&self, job: JobId) -> JobStatus {
            self.state.jobs.status(job).unwrap()
        }

        fn until(&self, what: &str, cond: impl Fn() -> bool) {
            let end = Instant::now() + Duration::from_secs(10);
            while !cond() {
                assert!(Instant::now() < end, "{what}");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    }

    /// `n` games of the same few moves.
    fn many(n: usize) -> String {
        (0..n).map(|i| format!("[White \"P{i}\"]\n\n1. e4 e5 2. Nf3 Nc6 *\n\n")).collect()
    }

    /// The toy engine, slow: `ms` between depths.
    fn slow(ms: &str) -> EngineConfig {
        config(fake_uci(), &[("Delay", ms)])
    }

    #[test]
    fn evaluates_and_marks_the_games_that_need_it() {
        let app = app(GAMES, config(fake_uci(), &[]));
        app.state.db(app.handle).unwrap().lock().unwrap().set_deleted(4, true).unwrap();
        let done = app.run(BatchGamesDto::All, options());
        assert_eq!(done.state, JobState::Done);
        assert_eq!(
            done.message,
            "Analysed 2 games (left out: 1 with evaluations already, 1 marked as deleted, 1 without moves)"
        );
        assert_eq!((done.done, done.total), (2, 2), "only those to analyse count");
        assert_eq!(app.evaluated(), [true, true, true, false, false]);

        let game = app.game(0);
        let line = game.path(game.line_end(chess_core::game::NodeId::ROOT));
        assert_eq!(game.node(line[2]).nags, [chess_core::game::Nag(4)], "2.Qg4 is a blunder");
        assert_eq!(game.node(line[1]).children.len(), 2, "with a better line");
        assert_eq!(game.headers.annotator, config(fake_uci(), &[]).name);
        // The annotator's mark and name stay; the evaluations come.
        let game = app.game(2);
        let line = game.path(game.line_end(chess_core::game::NodeId::ROOT));
        assert_eq!(game.node(line[2]).nags, [chess_core::game::Nag(1)]);
        assert_eq!((game.has_variations(), game.headers.annotator.as_str()), (false, "Me"));

        // Again: nothing left to do.
        let again = app.run(BatchGamesDto::All, options());
        assert!(again.message.starts_with("No games analysed (left out: 3 with"), "{}", again.message);
    }

    #[test]
    fn evaluations_alone_add_no_marks_and_no_annotator() {
        let app = app(GAMES, config(fake_uci(), &[]));
        app.state
            .filters
            .lock()
            .unwrap()
            .insert(app.handle, ActiveFilter::new(vec![0, 1], "f".into(), Vec::new()));
        let done = app.run(BatchGamesDto::Filter, BatchOptionsDto { mark_mistakes: false, ..options() });
        assert_eq!(done.message, "Analysed 1 game (left out: 1 with evaluations already)");
        assert_eq!(app.evaluated(), [true, true, false, false, false]);
        let game = app.game(0);
        assert!(!game.has_variations() && game.headers.annotator.is_empty());
        assert!(game.preorder().iter().all(|&n| game.node(n).nags.is_empty()));
    }

    #[test]
    fn cancelling_keeps_the_games_done() {
        // Four searches of three depths a game, 10 ms apart.
        let app = app(&many(60), slow("10"));
        let job = app.start(BatchGamesDto::All, BatchOptionsDto { depth: Some(3), ..options() }).unwrap();
        // One batch at a time, and no compaction under it.
        assert!(app.start(BatchGamesDto::All, options()).is_err());
        let db = app.state.db(app.handle).unwrap();
        assert!(app.state.batch.lock().unwrap().is_on(&db, &app.state.jobs));
        app.until("some games done", || app.status(job).done >= 3);
        let asked = Instant::now();
        app.state.jobs.cancel(job);
        let end = app.state.jobs.wait(job).unwrap();
        assert!(asked.elapsed() < Duration::from_secs(2), "took {:?}", asked.elapsed());
        assert_eq!(end.state, JobState::Cancelled);
        let kept = app.evaluated().iter().filter(|e| **e).count();
        assert!((3..60).contains(&kept), "{kept} kept");
        assert_eq!(end.message, format!("the {kept} games analysed are stored"));
        assert!(!app.state.batch.lock().unwrap().is_on(&db, &app.state.jobs));

        // Started again, it goes on with the others.
        let ids: Vec<GameId> = (0..kept as u32 + 2).collect();
        app.state.filters.lock().unwrap().insert(app.handle, ActiveFilter::new(ids, "f".into(), Vec::new()));
        let done = app.run(BatchGamesDto::Filter, options());
        assert_eq!(done.message, format!("Analysed 2 games (left out: {kept} with evaluations already)"));
    }

    #[test]
    fn the_batch_and_the_engine_pane_take_turns() {
        let app = app(&many(8), slow("10"));
        let session = app.state.add_session(session_at(START)).unwrap();
        start_test_analysis(&app.state, session);
        assert!(app.state.engine_in_use());
        // Starting a batch stops the analysis.
        let job = app.start(BatchGamesDto::All, BatchOptionsDto { depth: Some(3), ..options() }).unwrap();
        assert!(!app.state.engine_in_use());
        app.until("the first game done", || app.status(job).done >= 1);
        // The analysis started again: the batch stores what it has and waits.
        start_test_analysis(&app.state, session);
        app.until("a pause", || app.status(job).message.starts_with("paused"));
        let at = app.status(job).done;
        let kept = app.evaluated().iter().filter(|e| **e).count() as u64;
        assert_eq!(kept, at, "the games done are stored before the pause");
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(app.status(job).done, at, "nothing is analysed meanwhile");
        // And goes on once it stops.
        crate::commands::engine::stop_analysis_now(&app.state);
        let end = app.state.jobs.wait(job).unwrap();
        assert_eq!(end.message, "Analysed 8 games");

        // Cancelled while it waits, it ends at once.
        let again = BatchOptionsDto { skip_evaluated: false, ..options() };
        let job = app.start(BatchGamesDto::All, again).unwrap();
        start_test_analysis(&app.state, session);
        app.until("a pause", || app.status(job).message.starts_with("paused"));
        app.state.jobs.cancel(job);
        assert_eq!(app.state.jobs.wait(job).unwrap().state, JobState::Cancelled);
    }

    #[test]
    fn games_open_in_tabs_get_the_evaluations_unless_unsaved() {
        let app = app(&many(3), config(fake_uci(), &[]));
        let open = |id: GameId| {
            let editor = GameEditor::new(app.game(id));
            app.state.add_session(Session::new(editor, Some((app.handle, id)))).unwrap()
        };
        let (clean, unsaved) = (open(0), open(1));
        let edit = |s: &mut Session| {
            s.editor.edit_with(|g| {
                g.headers.event = "Edited".into();
                true
            });
            Ok(())
        };
        app.state.with_session(unsaved, edit).unwrap();
        let done = app.run(BatchGamesDto::All, options());
        assert_eq!(done.message, "Analysed 2 games (left out: 1 open with unsaved changes)");
        assert_eq!(app.evaluated(), [true, false, true]);
        let tab = |session| {
            app.state
                .with_session(session, |s| Ok((is_evaluated(s.editor.game()), s.editor.is_dirty())))
                .unwrap()
        };
        assert_eq!(tab(clean), (true, false), "the tab shows what's stored");
        assert_eq!(tab(unsaved), (false, true), "untouched");
    }

    #[test]
    fn a_game_saved_while_its_analysed_is_left_as_it_is() {
        let app = app(&many(1), slow("60"));
        let job = app.start(BatchGamesDto::All, BatchOptionsDto { depth: Some(3), ..options() }).unwrap();
        app.until("the analysis under way", || app.status(job).message.starts_with("position"));
        let mut game = app.game(0);
        let first = game.root().children[0];
        game.node_mut(first).comment_after = "mine".into();
        app.state.db(app.handle).unwrap().lock().unwrap().replace(0, &game).unwrap();
        let end = app.state.jobs.wait(job).unwrap();
        assert_eq!(end.message, "No games analysed (left out: 1 changed meanwhile)");
        assert_eq!(app.game(0).node(first).comment_after, "mine");
        assert_eq!(app.evaluated(), [false]);
    }

    #[test]
    fn a_compaction_ends_the_batch() {
        let app = app(&many(3), config(fake_uci(), &[]));
        let batch = Batch::prepare(&app.state, app.handle, &BatchGamesDto::All, &options()).unwrap();
        let db = app.state.db(app.handle).unwrap();
        db.lock().unwrap().compact(&chess_db::NoProgress).unwrap();
        let state = app.state.clone();
        let job = app.state.jobs.spawn(JOB_KIND, "", move |ctx| batch.run(&state, ctx));
        let end = app.state.jobs.wait(job).unwrap();
        assert!(matches!(end.state, JobState::Failed(e) if e.contains("compacted")));
        assert_eq!(app.evaluated(), [false; 3]);
    }

    #[test]
    fn a_failing_engine_is_started_again_then_given_up() {
        // Fails on every search: after three games it's over.
        let app = app(&many(5), config(fake_uci(), &[("CrashOnGo", "true")]));
        let end = app.run(BatchGamesDto::All, options());
        assert!(matches!(end.state, JobState::Failed(_)), "{:?}", end.state);
        assert_eq!(app.evaluated(), [false; 5]);

        // One that can't start says so.
        let dir = tempfile::tempdir().unwrap();
        let path = scripted_fake_uci(dir.path(), "refuse");
        let app = self::app(&many(1), config(path, &[]));
        assert!(matches!(app.run(BatchGamesDto::All, options()).state, JobState::Failed(_)));
    }

    #[test]
    fn the_engine_gets_the_threads_asked_for_and_one_line() {
        let mut c = config(fake_uci(), &[("MultiPV", "3"), ("Hash", "32")]);
        assert_eq!(engine_options(&c, 2), [("Hash".to_owned(), "32".to_owned())], "it has no such option");
        c.declared.push(UciOption::Spin { name: "Threads".into(), default: 1, min: 1, max: 4 });
        c.options.push(("Threads".into(), "4".into()));
        let threads = |n| engine_options(&c, n).pop().unwrap();
        assert_eq!(threads(1), ("Threads".to_owned(), "1".to_owned()), "not the engine's setting");
        assert_eq!(threads(99).1, "4", "the engine's limit");
        assert_eq!(engine_options(&c, 1).len(), 2);
    }

    #[test]
    fn the_pace_is_in_round_numbers() {
        let s = Duration::from_secs;
        assert_eq!(pace(10, 30, s(50)), "12 games a minute, about 3 min left");
        assert_eq!(pace(2, 100, s(240)), "30 games an hour, about 3 h left");
        assert_eq!(pace(1, 1, s(3600)), "1 game an hour, about 60 min left");
        assert_eq!(pace(1000, 10, s(10)), "6,000 games a minute, less than a minute left");
        assert_eq!(pace(1, 1_000_000, s(80)), "45 games an hour, about 926 days left");
    }
}
