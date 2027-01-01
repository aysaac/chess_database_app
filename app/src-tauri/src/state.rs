use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use chess_core::game::GameEditor;
use chess_db::{Database, GameId, GameUid, SortSpec, sorted_subset};
use chess_jobs::{JobId, JobManager};

use crate::assist::Assist;
use crate::commands::duplicates::DbDuplicates;
use crate::dto::{ImportReportDto, LinesDto, PlansDto};
use crate::engines::Analysis;
use crate::error::{AppError, AppResult, ErrorCode};
use crate::settings::{DbView, EngineConfig, FilterStep, SavedFilter, Settings};
use crate::training::{Trainer, Training};

pub type SharedDb = Arc<Mutex<Database>>;

pub struct OpenDb {
    pub db: SharedDb,
    pub path: PathBuf,
    /// Shown in the game list (until `close_db`).
    pub listed: bool,
    /// The editor windows showing it: it leaves the list with the last one.
    pub windows: BTreeSet<String>,
    /// The reference database (DB-13), until another one is chosen.
    pub reference: bool,
}

/// What a database is open for. It stays open while anything uses it: the
/// reference database is often the one in the list too, and a folder can
/// only be opened once (it's locked).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DbUse {
    List,
    Reference,
}

impl OpenDb {
    fn flag(&mut self, usage: DbUse) -> &mut bool {
        match usage {
            DbUse::List => &mut self.listed,
            DbUse::Reference => &mut self.reference,
        }
    }
}

/// Running position index builds (SRCH-04), by database. A database closed
/// while its build runs and opened again gets a new handle for the same
/// `Database` (A5); a second build there would write the same temporary
/// files and fail when the first one cleans up.
#[derive(Default)]
pub struct IndexBuilds(Vec<(Weak<Mutex<Database>>, JobId)>);

impl IndexBuilds {
    /// The build of `db` that's still running, if any.
    pub fn running(&mut self, db: &SharedDb, jobs: &JobManager) -> Option<JobId> {
        self.0.retain(|(weak, job)| {
            weak.strong_count() > 0 && jobs.status(*job).is_some_and(|s| !s.state.is_finished())
        });
        self.0.iter().find(|(weak, _)| std::ptr::eq(weak.as_ptr(), Arc::as_ptr(db))).map(|(_, job)| *job)
    }

    pub fn add(&mut self, db: Weak<Mutex<Database>>, job: JobId) {
        self.0.push((db, job));
    }
}

/// What a Reference tab result (OPEN-14) was counted for: a database handle
/// (handles are never reused), a position (its hash) and the state of the
/// database then. Any change to the games, or more of them indexed, makes a
/// new key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinesKey {
    pub handle: u32,
    pub position: u64,
    pub generation: u64,
    pub indexed: GameId,
}

impl LinesKey {
    pub fn new(handle: u32, position: u64, db: &Database) -> LinesKey {
        LinesKey { handle, position, generation: db.generation(), indexed: db.positions().covered() }
    }
}

/// Results cached at most.
const COUNTS_CACHED: usize = 32;

/// What's counted from every game reaching a position (the Reference tab's
/// lines, OPEN-14; the plans, OPEN-16): the most recent results, and the
/// jobs counting them for common positions.
pub struct CountCache<K, V> {
    /// Most recently used first.
    cached: VecDeque<(K, V)>,
    jobs: Vec<Counting<K>>,
}

/// A job counting for `key`.
struct Counting<K> {
    key: K,
    job: JobId,
    /// How many games it reads.
    games: u32,
    /// The pages waiting for it, once per answer that named it, less those
    /// that `leave` gave up: windows at the same position share a job.
    waiting: Vec<Page>,
}

impl<K, V> Default for CountCache<K, V> {
    fn default() -> Self {
        CountCache { cached: VecDeque::new(), jobs: Vec::new() }
    }
}

/// The Reference tab's lines (OPEN-14).
pub type LinesCache = CountCache<LinesKey, LinesDto>;
/// The Plan Explorer's plans (OPEN-16), by how many moves they look ahead.
pub type PlansCache = CountCache<(LinesKey, u16), PlansDto>;

impl<K: PartialEq, V: Clone> CountCache<K, V> {
    pub fn get(&mut self, key: &K) -> Option<V> {
        let i = self.cached.iter().position(|(k, _)| k == key)?;
        let entry = self.cached.remove(i)?;
        let value = entry.1.clone();
        self.cached.push_front(entry);
        Some(value)
    }

    pub fn put(&mut self, key: K, value: V) {
        self.cached.retain(|(k, _)| *k != key);
        self.cached.push_front((key, value));
        self.cached.truncate(COUNTS_CACHED);
    }

    /// The job still counting for `key`, and how many games it reads. The
    /// caller waits for it from here on, until it ends or they `leave` it.
    pub fn running(&mut self, key: &K, jobs: &JobManager, page: &Page) -> Option<(JobId, u32)> {
        self.jobs.retain(|c| jobs.status(c.job).is_some_and(|s| !s.state.is_finished()));
        let counting = self.jobs.iter_mut().find(|c| c.key == *key)?;
        counting.waiting.push(page.clone());
        Some((counting.job, counting.games))
    }

    pub fn add_job(&mut self, key: K, job: JobId, games: u32, page: &Page) {
        self.jobs.push(Counting { key, job, games, waiting: vec![page.clone()] });
    }

    /// `page` gives up one wait for `job`, which is cancelled when nobody
    /// else waits. Does nothing for a job that isn't counting here.
    pub fn leave(&mut self, job: JobId, jobs: &JobManager, page: &Page) {
        if let Some(c) = self.jobs.iter_mut().find(|c| c.job == job)
            && let Some(i) = c.waiting.iter().position(|p| p == page)
        {
            c.waiting.swap_remove(i);
        }
        self.cancel_unwanted(jobs);
    }

    /// The pages `now`'s window showed before it are gone, and wait for
    /// nothing. (`now` itself may already wait for something.)
    pub fn leave_window(&mut self, now: &Page, jobs: &JobManager) {
        for c in &mut self.jobs {
            c.waiting.retain(|p| p.window != now.window || p.number >= now.number);
        }
        self.cancel_unwanted(jobs);
    }

    fn cancel_unwanted(&mut self, jobs: &JobManager) {
        self.jobs.retain(|c| {
            if c.waiting.is_empty() {
                jobs.cancel(c.job);
            }
            !c.waiting.is_empty()
        });
    }

    /// `job` is being cancelled: whoever asks for its key next needs a new one.
    pub fn forget(&mut self, job: JobId) {
        self.jobs.retain(|c| c.job != job);
    }
}

/// Search results the game list is limited to (SRCH-14).
pub struct ActiveFilter {
    /// Ascending game ids; a duplicates filter (DB-08) lists each kept game
    /// before its copies instead, so the list's natural order shows them
    /// together.
    pub ids: Arc<Vec<GameId>>,
    pub description: String,
    /// How the filter was made, to make it again when the database is
    /// reopened (QOL-07); empty for one that can't be made again.
    pub steps: Vec<FilterStep>,
    /// The ids in each sort order used so far, with their `list_id`, valid
    /// for `epoch`.
    orders: HashMap<SortSpec, (Arc<Vec<GameId>>, u64)>,
    epoch: u64,
}

impl ActiveFilter {
    pub fn new(ids: Vec<GameId>, description: String, steps: Vec<FilterStep>) -> ActiveFilter {
        ActiveFilter { ids: Arc::new(ids), description, steps, orders: HashMap::new(), epoch: 0 }
    }

    pub fn saved(&self) -> SavedFilter {
        SavedFilter { steps: self.steps.clone(), description: self.description.clone() }
    }

    /// The filtered ids in `spec` order, and which order that is, like
    /// `chess_db::order_id` (fails with `NotSorted` like the full list when
    /// the sort order isn't built).
    pub fn ordered(
        &mut self,
        db: &Database,
        spec: SortSpec,
    ) -> Result<(Arc<Vec<GameId>>, u64), chess_db::DbError> {
        if self.epoch != db.sort_epoch() {
            self.orders.clear();
            self.epoch = db.sort_epoch();
        }
        if let Some(order) = self.orders.get(&spec) {
            return Ok(order.clone());
        }
        let ids = sorted_subset(db, spec, &self.ids)?;
        let id = chess_db::list_id(db.compactions(), &ids);
        let order = (Arc::new(ids), id);
        self.orders.insert(spec, order.clone());
        Ok(order)
    }
}

/// A game an editor window opens for the Play zone.
#[derive(Debug, Clone, Copy)]
pub struct EditorGame {
    pub uid: GameUid,
    /// After how many moves.
    pub ply: Option<u32>,
    pub task: Option<crate::dto::play::EditorTaskDto>,
}

/// A game's database and its permanent id there: unlike a handle and a game
/// id, they still find it after the database was closed or compacted.
#[derive(Debug, Clone)]
pub struct GameHome {
    pub path: PathBuf,
    pub uid: GameUid,
}

/// An editing session for one game shown in the UI: a tab of an editor
/// window (UI-05, DB-07).
pub struct Session {
    pub editor: GameEditor,
    /// Database handle and game id the game was loaded from / saved to.
    pub source: Option<(u32, GameId)>,
    /// Where that game is kept, to find it once the handle is closed.
    pub home: Option<GameHome>,
    /// Editor revision whose notation the frontend already has.
    pub sent_revision: Option<u64>,
    /// The page whose tab it is: its sessions go when its window closes or
    /// loads its page again (`drop_window_sessions`), as its tabs do. None
    /// outside a window (tests).
    pub page: Option<Page>,
    /// The replay training of this game (TRN-03), once started.
    pub training: Option<Training>,
}

impl Session {
    pub fn new(editor: GameEditor, source: Option<(u32, GameId)>) -> Session {
        Session { editor, source, home: None, sent_revision: None, page: None, training: None }
    }

    /// This session, as a tab of `page`.
    pub fn in_page(self, page: Option<Page>) -> Session {
        Session { page, ..self }
    }
}

/// A page a window shows: the window's label and the page's number there
/// (`AppState::page_number`). Each time a window loads its page, and when
/// it closes, a new number starts (R6-1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub window: String,
    pub number: u64,
}

impl Page {
    pub fn new(window: &str, number: u64) -> Page {
        Page { window: window.to_owned(), number }
    }
}

/// The sessions, by id, and each window's page number: they change
/// together, under one lock, so a session is never added for a page once
/// the next one started.
#[derive(Default)]
struct Sessions {
    by_id: HashMap<u32, Session>,
    /// The number of the page each window shows (by label): how many times
    /// it loaded its page or closed. 0 until the first load.
    pages: HashMap<String, u64>,
}

impl Sessions {
    fn page_number(&self, window: &str) -> u64 {
        self.pages.get(window).copied().unwrap_or(0)
    }
}

/// The clip database (DB-14) the app keeps open once it's used.
#[derive(Default)]
pub struct Clip {
    pub db: Mutex<Option<SharedDb>>,
    /// Held by a job writing to the clip, taken before its database.
    pub writing: Arc<Mutex<()>>,
    /// What to tell the user once: an unreadable clip was set aside.
    pub aside: Mutex<Option<String>>,
}

/// Lock order: a database before `sessions` (a game is opened in a session
/// under its database's lock, R5-1), `sessions` before `analysis`;
/// `settings` is never held while taking another lock.
#[derive(Default)]
pub struct AppState {
    dbs: Mutex<HashMap<u32, OpenDb>>,
    /// Databases closed while a job (the position index, a compaction)
    /// still held them: opening the folder again reuses the same
    /// `Database` instead of failing on its lock.
    released: Mutex<Vec<(PathBuf, Weak<Mutex<Database>>)>>,
    next_db: AtomicU32,
    /// Lock order: `filters` before a database. Change it through
    /// `set_filter` and `clear_filter`, which remember it (QOL-07).
    pub filters: Mutex<HashMap<u32, ActiveFilter>>,
    /// Bumped (under the `filters` lock) whenever a list filter is set or
    /// cleared, so a filter being restored doesn't replace a newer one.
    filter_generation: AtomicU64,
    sessions: Mutex<Sessions>,
    next_session: AtomicU32,
    pub jobs: JobManager,
    /// Lock order: `index_builds` before a database.
    pub index_builds: Mutex<IndexBuilds>,
    pub settings: Mutex<Settings>,
    config_dir: OnceLock<PathBuf>,
    /// Where the app keeps its own data, such as the sample database (QOL-08).
    data_dir: OnceLock<PathBuf>,
    pub analysis: Mutex<Option<Analysis>>,
    /// Assisted analysis's engine (ENG-10).
    pub assist: Assist,
    /// The replay trainings' engine (TRN-03); they own it.
    trainer: Mutex<Weak<Trainer>>,
    /// The batch analysis running (ANL-03): one at a time.
    pub batch: Mutex<crate::commands::batch::RunningBatch>,
    /// The download of online games running (NET-01), by its label: one at a
    /// time, so two can't add the same games to a database twice, and each
    /// server gets one request at a time. A study's import or export
    /// (IO-10, NET-12) takes it too.
    pub download: Mutex<Option<String>>,
    /// The Lichess login (NET-11), and what the study commands keep.
    pub lichess: crate::lichess::Lichess,
    /// Lichess's opening explorer in the Reference tab (OPEN-02).
    pub online_trees: crate::explorer::OnlineTrees,
    /// The sign-in to the self-hosted server (NET-03).
    pub server: crate::server_login::Server,
    /// The login to ChessBase's cloud (NET-15).
    pub cloud: crate::chessbase_login::Cloud,
    /// The last import into each database (by handle), while it had warnings.
    pub import_reports: Mutex<HashMap<u32, ImportReportDto>>,
    /// The searches for duplicate games (DB-08) in each database in the
    /// list, by handle. Lock order: `duplicates` before a database.
    pub duplicates: Mutex<HashMap<u32, DbDuplicates>>,
    /// What the last checks and repairs (DB-12) found, until their dialogs
    /// take it. Held only for that.
    pub checks: Mutex<crate::commands::check::Checks>,
    /// The Reference tab's counted lines (OPEN-14). Held only to read or
    /// store them (and to ask `jobs` about its jobs), never while taking a
    /// database or session lock.
    pub lines: Mutex<LinesCache>,
    /// The player dossiers made last (REF-01). Held only to read or store
    /// them, never while taking a database lock.
    pub dossiers: Mutex<crate::commands::dossier::Dossiers>,
    /// The Plan Explorer's counted plans (OPEN-16), held as `lines` is.
    pub plans: Mutex<PlansCache>,
    /// Searches across databases (SRCH-13) and their results. Held only to
    /// read or store them, never while taking a database lock.
    pub cross: Mutex<crate::commands::cross::CrossSearches>,
    /// The clip database (DB-14), once opened, and a lock for what writes to it.
    pub clip: Clip,
    next_window: AtomicU32,
    /// A database an editor window should open on start-up (the library
    /// window spawned it for this path), by the new window's label; taken
    /// (removed) once that window reads it.
    pub editor_targets: Mutex<HashMap<String, Option<PathBuf>>>,
    /// Files dropped on another window (IO-09) that a new editor window
    /// imports into its database once it's open; by label, taken once.
    pub editor_imports: Mutex<HashMap<String, Vec<String>>>,
    /// The game an editor window opens from its database (a game played in
    /// the Play zone); by label, taken once.
    pub editor_games: Mutex<HashMap<String, EditorGame>>,
    /// The Play zone's game (PLAY-01), from its first use.
    pub play: OnceLock<Arc<crate::play::Zone>>,
    /// The position the Play zone is to offer a game from (PLAY-09), until
    /// its page takes it.
    pub play_start: Mutex<Option<crate::dto::play::PlayStartDto>>,
}

impl AppState {
    /// Loads the settings from `config_dir` and notes the data folder
    /// (called once at start-up).
    pub fn init_dirs(&self, config_dir: PathBuf, data_dir: PathBuf) {
        *self.settings.lock().expect("settings lock") = Settings::load(&config_dir);
        let _ = self.config_dir.set(config_dir);
        let _ = self.data_dir.set(data_dir);
    }

    /// The app's data folder (it may not exist yet).
    pub fn data_dir(&self) -> AppResult<PathBuf> {
        self.data_dir.get().cloned().ok_or_else(|| AppError::not_found("the app's data folder"))
    }

    /// Changes the settings and saves them.
    pub fn update_settings<T>(&self, f: impl FnOnce(&mut Settings) -> T) -> T {
        let mut settings = self.settings.lock().expect("settings lock");
        let out = f(&mut settings);
        if let Some(dir) = self.config_dir.get()
            && let Err(e) = settings.save(dir)
        {
            log::warn!("couldn't save settings in {}: {e}", dir.display());
        }
        out
    }

    /// A fresh, unique label for an editor window (DB-07's library window
    /// opens one of these per database).
    pub fn new_editor_label(&self) -> String {
        format!("editor-{}", self.next_window.fetch_add(1, Ordering::Relaxed) + 1)
    }

    pub fn db(&self, handle: u32) -> AppResult<SharedDb> {
        self.dbs
            .lock()
            .expect("dbs lock")
            .get(&handle)
            .map(|o| o.db.clone())
            .ok_or_else(|| AppError::not_found(format!("database {handle}")))
    }

    pub fn find_db(&self, path: &Path) -> Option<u32> {
        let dbs = self.dbs.lock().expect("dbs lock");
        dbs.iter().find(|(_, o)| o.path == path).map(|(&h, _)| h)
    }

    /// Every open database (SRCH-13): (handle, path, database, in a list,
    /// the reference database), by handle.
    pub fn open_dbs(&self) -> Vec<(u32, PathBuf, SharedDb, bool, bool)> {
        let dbs = self.dbs.lock().expect("dbs lock");
        let mut out: Vec<_> =
            dbs.iter().map(|(&h, o)| (h, o.path.clone(), o.db.clone(), o.listed, o.reference)).collect();
        out.sort_by_key(|o| o.0);
        out
    }

    /// Adds an opened database for `usage`. Databases opened for the list
    /// become the most recent one.
    pub fn add_db(&self, db: Database, usage: DbUse) -> u32 {
        // Canonical, as `find_db` is given: a folder can only be opened once.
        let path = dunce::canonicalize(db.path()).unwrap_or_else(|_| db.path().to_path_buf());
        self.add_shared(Arc::new(Mutex::new(db)), path, usage)
    }

    /// The database at `path` (canonical) if this process has it open: in
    /// the list, as the reference, or held by a job after it was closed.
    pub fn open_db_at(&self, path: &Path) -> Option<SharedDb> {
        self.find_db(path).and_then(|h| self.db(h).ok()).or_else(|| self.revive_db(path))
    }

    /// A database closed at `path` (canonical) that a job still holds.
    pub fn revive_db(&self, path: &Path) -> Option<SharedDb> {
        let mut released = self.released.lock().expect("released lock");
        released.retain(|(_, weak)| weak.strong_count() > 0);
        released.iter().find(|(p, _)| p == path).and_then(|(_, weak)| weak.upgrade())
    }

    /// The database at `path` for a job that writes into it (copying games,
    /// DB-06/QOL-04): the app's own if it has it open, else it's opened for
    /// the job alone, or created first with `create` if it doesn't exist.
    /// Opening it in the list while the job still runs shares the job's
    /// (see [`revive_db`](Self::revive_db)); otherwise it closes when the
    /// job lets go of it. Also says whether it was created.
    pub fn db_at(&self, path: &Path, create: bool) -> AppResult<(SharedDb, bool)> {
        let dir = if create { Database::dir_for(path) } else { path.to_path_buf() };
        let canonical = dunce::canonicalize(&dir).unwrap_or_else(|_| dir.clone());
        if let Some(handle) = self.find_db(&canonical) {
            return Ok((self.db(handle)?, false));
        }
        if let Some(db) = self.revive_db(&canonical) {
            return Ok((db, false));
        }
        let created = create && !dir.exists();
        let db = if created { Database::create(&dir)? } else { Database::open(&canonical)? };
        let canonical = dunce::canonicalize(db.path()).unwrap_or_else(|_| db.path().to_path_buf());
        let db = Arc::new(Mutex::new(db));
        let mut released = self.released.lock().expect("released lock");
        released.retain(|(_, weak)| weak.strong_count() > 0);
        released.push((canonical, Arc::downgrade(&db)));
        Ok((db, created))
    }

    /// Adds a database that's already open, from [`revive_db`](Self::revive_db).
    pub fn add_shared(&self, db: SharedDb, path: PathBuf, usage: DbUse) -> u32 {
        let handle = self.next_db.fetch_add(1, Ordering::Relaxed) + 1;
        if usage == DbUse::List {
            self.update_settings(|s| s.note_recent(&path));
        }
        let mut open = OpenDb { db, path, listed: false, windows: BTreeSet::new(), reference: false };
        *open.flag(usage) = true;
        self.dbs.lock().expect("dbs lock").insert(handle, open);
        handle
    }

    /// Marks an open database as used for `usage` as well.
    pub fn claim_db(&self, handle: u32, usage: DbUse) {
        let path = {
            let mut dbs = self.dbs.lock().expect("dbs lock");
            let Some(open) = dbs.get_mut(&handle) else { return };
            *open.flag(usage) = true;
            open.path.clone()
        };
        if usage == DbUse::List {
            self.update_settings(|s| s.note_recent(&path));
        }
    }

    /// Stops using a database for `usage`; it's closed once nothing uses it.
    /// Leaving the list drops its filter, import report and searches for
    /// duplicates either way. False if `handle` isn't open.
    pub fn release_db(&self, handle: u32, usage: DbUse) -> bool {
        self.release_if(handle, usage, |_| true)
    }

    /// [`release_db`](Self::release_db) if `free` says so, asked under the
    /// lock: nothing can start using the database in between. False only if
    /// `handle` isn't open.
    fn release_if(&self, handle: u32, usage: DbUse, free: impl FnOnce(&mut OpenDb) -> bool) -> bool {
        {
            let mut dbs = self.dbs.lock().expect("dbs lock");
            let Some(open) = dbs.get_mut(&handle) else { return false };
            if !free(open) {
                return true;
            }
            *open.flag(usage) = false;
            if !open.listed
                && !open.reference
                && let Some(open) = dbs.remove(&handle)
                && Arc::strong_count(&open.db) > 1
            {
                let mut released = self.released.lock().expect("released lock");
                released.retain(|(_, weak)| weak.strong_count() > 0);
                released.push((open.path, Arc::downgrade(&open.db)));
            }
        }
        if usage == DbUse::List {
            self.filters.lock().expect("filters lock").remove(&handle);
            self.import_reports.lock().expect("import reports lock").remove(&handle);
            self.duplicates.lock().expect("duplicates lock").remove(&handle);
        }
        true
    }

    /// Marks a database as shown by the window `label`. False if `handle`
    /// isn't open.
    pub fn show_in_window(&self, handle: u32, label: &str) -> bool {
        let mut dbs = self.dbs.lock().expect("dbs lock");
        let Some(open) = dbs.get_mut(&handle) else { return false };
        open.listed = true;
        open.windows.insert(label.to_owned());
        true
    }

    /// The window `label` stops showing a database; it leaves the list
    /// unless another window shows it. False if `handle` isn't open.
    pub fn close_in_window(&self, handle: u32, label: &str) -> bool {
        self.release_if(handle, DbUse::List, |open| {
            open.windows.remove(label);
            open.windows.is_empty()
        })
    }

    /// Forgets a window that closed. What only it showed stays open for its
    /// jobs, until it's opened and closed again.
    pub fn forget_window(&self, label: &str) {
        for open in self.dbs.lock().expect("dbs lock").values_mut() {
            open.windows.remove(label);
        }
    }

    /// Where a game of an open database is kept, for its session.
    pub fn game_home(&self, handle: u32, db: &Database, id: GameId) -> Option<GameHome> {
        let path = self.dbs.lock().expect("dbs lock").get(&handle)?.path.clone();
        Some(GameHome { path, uid: db.uid(id).ok()? })
    }

    /// After opening `handle`: games opened from it before it was closed
    /// are its games again, so saving them changes them there.
    pub fn reattach_sessions(&self, handle: u32) {
        let (path, db, open) = {
            let dbs = self.dbs.lock().expect("dbs lock");
            let Some(this) = dbs.get(&handle) else { return };
            (this.path.clone(), this.db.clone(), dbs.keys().copied().collect::<HashSet<u32>>())
        };
        // The database's lock before the sessions', as when opening a game.
        let mut db = db.lock().expect("db lock");
        for session in self.sessions.lock().expect("sessions lock").by_id.values_mut() {
            if let (Some((old, _)), Some(home)) = (session.source, &session.home)
                && home.path == path
                && !open.contains(&old)
                && let Ok(Some(id)) = db.game_by_uid(home.uid)
            {
                session.source = Some((handle, id));
            }
        }
    }

    /// The canonical path of `handle` while it's shown in the game list.
    pub(crate) fn list_path(&self, handle: u32) -> Option<PathBuf> {
        self.dbs.lock().expect("dbs lock").get(&handle).filter(|o| o.listed).map(|o| o.path.clone())
    }

    /// Whether `handle` is open in the game list.
    pub fn is_listed(&self, handle: u32) -> bool {
        self.list_path(handle).is_some()
    }

    /// Limits the list of `handle` to `filter`, and remembers it for the next
    /// time the database is opened (QOL-07). A filter without steps can't be
    /// made again (a cross-table edition's games, DB-16, or DB-08's
    /// duplicates): it's for this session, and the saved filter is forgotten.
    pub fn set_filter(&self, handle: u32, filter: ActiveFilter) {
        let saved = (!filter.steps.is_empty()).then(|| filter.saved());
        {
            let mut filters = self.filters.lock().expect("filters lock");
            filters.insert(handle, filter);
            self.filter_generation.fetch_add(1, Ordering::Relaxed);
        }
        self.remember_filter(handle, saved);
    }

    /// Shows all games of `handle` again, next time too.
    pub fn clear_filter(&self, handle: u32) {
        {
            let mut filters = self.filters.lock().expect("filters lock");
            filters.remove(&handle);
            self.filter_generation.fetch_add(1, Ordering::Relaxed);
        }
        self.remember_filter(handle, None);
    }

    /// Where a filter change stands, for [`finish_restore`](Self::finish_restore).
    pub fn filter_generation(&self) -> u64 {
        let _filters = self.filters.lock().expect("filters lock");
        self.filter_generation.load(Ordering::Relaxed)
    }

    /// Finishes restoring the saved filter of `handle`: installs `filter`,
    /// or with `None` (it couldn't be made again) forgets the saved one.
    /// Does nothing, returning false, if the list's filter changed since
    /// `generation` or the database left the list.
    pub fn finish_restore(&self, handle: u32, filter: Option<ActiveFilter>, generation: u64) -> bool {
        if self.list_path(handle).is_none() {
            return false;
        }
        {
            let mut filters = self.filters.lock().expect("filters lock");
            if self.filter_generation.load(Ordering::Relaxed) != generation {
                return false;
            }
            let Some(filter) = filter else {
                drop(filters);
                self.remember_filter(handle, None);
                return true;
            };
            filters.insert(handle, filter);
            self.filter_generation.fetch_add(1, Ordering::Relaxed);
        }
        true
    }

    fn remember_filter(&self, handle: u32, saved: Option<SavedFilter>) {
        if let Some(path) = self.list_path(handle) {
            self.update_settings(|s| s.db_view_mut(&path).filter = saved);
        }
    }

    /// The saved list view of the database `handle` (empty if it has none).
    pub fn db_view(&self, handle: u32) -> AppResult<DbView> {
        let path = self.list_path(handle).ok_or_else(|| AppError::not_found(format!("database {handle}")))?;
        let settings = self.settings.lock().expect("settings lock");
        Ok(settings.db_view(&path).cloned().unwrap_or_default())
    }

    /// Changes and saves the list view of the database `handle`.
    pub fn update_db_view(&self, handle: u32, f: impl FnOnce(&mut DbView)) -> AppResult<()> {
        let path = self.list_path(handle).ok_or_else(|| AppError::not_found(format!("database {handle}")))?;
        self.update_settings(|s| f(s.db_view_mut(&path)));
        Ok(())
    }

    /// Forgets the list view saved for the database `handle` (it was just
    /// created, maybe where an older one was).
    pub fn forget_db_view(&self, handle: u32) {
        if let Some(path) = self.list_path(handle) {
            self.update_settings(|s| s.forget_db_view(&path));
        }
    }

    /// Handle of the open reference database.
    pub fn reference_db(&self) -> Option<u32> {
        self.dbs.lock().expect("dbs lock").iter().find(|(_, o)| o.reference).map(|(&h, _)| h)
    }

    /// Adds a session, unless its page is gone. The newest session is the
    /// one on screen, so a running analysis switches to it.
    ///
    /// A page is gone once its window loaded its page again or closed
    /// (`drop_window_sessions`), and nothing would ever close a tab added
    /// for it (R6-1). That happens to an `open_game` that waits for its
    /// database's lock (another window compacting it) while its window
    /// reloads or closes, and to the copy of it Tauri sends again when the
    /// reload cuts its first try short. Each carries the number its page
    /// had (`page_number`), so either is refused, whenever it gets here.
    pub fn add_session(&self, session: Session) -> AppResult<u32> {
        let id = {
            let mut sessions = self.sessions.lock().expect("sessions lock");
            if let Some(page) = &session.page
                && sessions.page_number(&page.window) != page.number
            {
                return Err(AppError::new(
                    ErrorCode::NotFound,
                    format!("window {} loaded its page again or closed: the tab is gone", page.window),
                ));
            }
            let id = self.next_session.fetch_add(1, Ordering::Relaxed) + 1;
            sessions.by_id.insert(id, session);
            id
        };
        if let Some(a) = self.analysis.lock().expect("analysis lock").as_mut() {
            a.attach(id);
        }
        Ok(id)
    }

    pub fn remove_session(&self, id: u32) {
        self.sessions.lock().expect("sessions lock").by_id.remove(&id);
    }

    /// The number of the page the window labelled `window` shows now. Its
    /// page asks once (`api.ts`) and sends it with the commands that open a
    /// tab, as `add_session` wants. wry reports a page loading once it
    /// commits, when the page before has stopped running, so a page can
    /// only learn its own number.
    pub fn page_number(&self, window: &str) -> u64 {
        self.sessions.lock().expect("sessions lock").page_number(window)
    }

    /// The page the window labelled `window` showed is gone: the window
    /// closed, or loaded its page again (`lib.rs`). Its tabs went with it,
    /// so its sessions are dropped: its page closes none as it goes
    /// (app/AGENTS.md), and one left over would keep counting as a game
    /// open in a tab (`open_games`). The window's page number moves on, so
    /// a session still on its way for that page is refused (R6-1).
    pub fn drop_window_sessions(&self, window: &str) {
        let mut sessions = self.sessions.lock().expect("sessions lock");
        let number = sessions.pages.entry(window.to_owned()).or_default();
        *number += 1;
        let now = Page::new(window, *number);
        sessions.by_id.retain(|_, s| s.page.as_ref().is_none_or(|p| p.window != window));
        drop(sessions);
        self.lines.lock().expect("lines lock").leave_window(&now, &self.jobs);
        self.plans.lock().expect("plans lock").leave_window(&now, &self.jobs);
    }

    /// The page `window` shows now.
    pub fn page(&self, window: &str) -> Page {
        Page::new(window, self.page_number(window))
    }

    /// `page` was just given `job` to wait for: gives it up again if the
    /// page went meanwhile, after `drop_window_sessions` gave up its others.
    pub fn leave_if_gone(&self, page: &Page, job: JobId) {
        if self.page_number(&page.window) != page.number {
            self.leave_job(page, job);
        }
    }

    /// `page` gives up one wait for `job` (`CountCache::leave`).
    pub fn leave_job(&self, page: &Page, job: JobId) {
        self.lines.lock().expect("lines lock").leave(job, &self.jobs, page);
        self.plans.lock().expect("plans lock").leave(job, &self.jobs, page);
    }

    /// How many sessions the window labelled `window` has, of any page.
    #[cfg(test)]
    pub fn window_sessions(&self, window: &str) -> usize {
        let sessions = self.sessions.lock().expect("sessions lock");
        sessions.by_id.values().filter(|s| s.page.as_ref().is_some_and(|p| p.window == window)).count()
    }

    /// The games of `db` open in a session (a tab of any window), ascending,
    /// each once. Call it under `db`'s lock: opening a game adds its session
    /// before letting go of that lock (`commands::game::open`), so no game
    /// is opened meanwhile, and a game opened afterwards reads what was
    /// written under it. Deleting duplicates (DB-08) leaves the groups whose
    /// kept game is open (R5-1).
    pub fn open_games(&self, db: &Mutex<Database>) -> Vec<GameId> {
        let handles = self.handles_of(db);
        let sessions = self.sessions.lock().expect("sessions lock");
        let mut games: Vec<GameId> = sessions
            .by_id
            .values()
            .filter_map(|s| s.source)
            .filter(|(h, _)| handles.contains(h))
            .map(|(_, game)| game)
            .collect();
        games.sort_unstable();
        games.dedup();
        games
    }

    fn handles_of(&self, db: &Mutex<Database>) -> Vec<u32> {
        let dbs = self.dbs.lock().expect("dbs lock");
        dbs.iter().filter(|(_, o)| std::ptr::eq(Arc::as_ptr(&o.db), db)).map(|(&h, _)| h).collect()
    }

    /// The games of `db` open in a tab with unsaved changes. Call it under
    /// `db`'s lock, like [`open_games`](Self::open_games).
    pub fn unsaved_games(&self, db: &Mutex<Database>) -> HashSet<GameId> {
        let handles = self.handles_of(db);
        let sessions = self.sessions.lock().expect("sessions lock");
        let unsaved = sessions.by_id.values().filter(|s| s.editor.is_dirty()).filter_map(|s| s.source);
        unsaved.filter(|(h, _)| handles.contains(h)).map(|(_, game)| game).collect()
    }

    /// Runs `f` on the editor of each tab that shows a game of `db` without
    /// unsaved changes, for what a job just wrote into those games. Call it
    /// under `db`'s lock, like [`open_games`](Self::open_games).
    pub fn edit_open_games(&self, db: &Mutex<Database>, mut f: impl FnMut(GameId, &mut GameEditor)) {
        let handles = self.handles_of(db);
        let mut sessions = self.sessions.lock().expect("sessions lock");
        for session in sessions.by_id.values_mut().filter(|s| !s.editor.is_dirty()) {
            if let Some((h, game)) = session.source
                && handles.contains(&h)
            {
                f(game, &mut session.editor);
            }
        }
    }

    /// Whether an engine works for the user right now: the interactive
    /// analysis (ENG-02), a blunder check (ANL-01) or a game in the Play zone
    /// (PLAY-01). A batch analysis (ANL-03) waits meanwhile.
    pub fn engine_in_use(&self) -> bool {
        self.analysis.lock().expect("analysis lock").as_ref().is_some_and(Analysis::is_alive)
            || self.jobs.list().iter().any(|j| j.kind == "review" && !j.state.is_finished())
            || self.play.get().is_some_and(|zone| zone.is_playing())
    }

    /// After a compaction renumbered the games of `handle`: sessions and
    /// import warnings follow their game's new id; a game that was removed
    /// becomes unsaved.
    pub fn remap_sources(&self, handle: u32, mapping: &[Option<GameId>]) {
        if let Some(report) = self.import_reports.lock().expect("import reports lock").get_mut(&handle) {
            for w in &mut report.warnings {
                w.game = w.game.and_then(|id| mapping.get(id as usize).copied().flatten());
            }
        }
        for session in self.sessions.lock().expect("sessions lock").by_id.values_mut() {
            if let Some((h, id)) = session.source
                && h == handle
            {
                session.source = mapping.get(id as usize).copied().flatten().map(|new| (h, new));
            }
        }
    }

    /// The tab of `page` that shows game `id` of database `handle`.
    pub fn session_of(&self, page: &Page, handle: u32, id: GameId) -> Option<u32> {
        let sessions = self.sessions.lock().expect("sessions lock");
        let shows = |s: &Session| s.source == Some((handle, id)) && s.page.as_ref() == Some(page);
        sessions.by_id.iter().filter(|(_, s)| shows(s)).map(|(&id, _)| id).min()
    }

    /// The engine started last for a training (TRN-03), while it runs, for
    /// another to share.
    pub fn trainer(&self, config: &EngineConfig) -> Option<Arc<Trainer>> {
        let last = self.trainer.lock().expect("trainer lock").upgrade()?;
        (last.config == *config && last.failure().is_none()).then_some(last)
    }

    pub fn share_trainer(&self, trainer: &Arc<Trainer>) {
        *self.trainer.lock().expect("trainer lock") = Arc::downgrade(trainer);
    }

    /// Runs `f` on a session while holding the sessions lock. Afterwards a
    /// running analysis of this session picks up a changed position.
    pub fn with_session<T>(&self, id: u32, f: impl FnOnce(&mut Session) -> AppResult<T>) -> AppResult<T> {
        let mut sessions = self.sessions.lock().expect("sessions lock");
        let session =
            sessions.by_id.get_mut(&id).ok_or_else(|| AppError::not_found(format!("session {id}")))?;
        let out = f(session)?;
        if let Some(a) = self.analysis.lock().expect("analysis lock").as_mut() {
            a.follow(id, session);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_that_goes_gives_up_its_counts() {
        let state = AppState::default();
        let count = || {
            state.jobs.spawn("plans", "", |ctx| {
                loop {
                    ctx.check_cancelled()?;
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            })
        };
        let ended = |job| {
            (0..2000).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(5));
                state.jobs.status(job).is_none_or(|s| s.state.is_finished())
            })
        };
        let key = |position| (LinesKey { handle: 1, position, generation: 0, indexed: 0 }, 10);
        let page = state.page("editor-1");
        let job = count();
        state.plans.lock().unwrap().add_job(key(1), job, 60_000, &page);
        state.leave_if_gone(&page, job);
        assert!(
            state.plans.lock().unwrap().running(&key(1), &state.jobs, &page).is_some(),
            "it's still there"
        );
        state.drop_window_sessions("editor-1");
        assert!(ended(job));

        // An answer on its way when the page went is given up when it comes.
        let late = count();
        state.plans.lock().unwrap().add_job(key(2), late, 60_000, &page);
        state.leave_if_gone(&page, late);
        assert!(ended(late));
    }

    #[test]
    fn a_shared_count_is_cancelled_when_its_last_window_leaves() {
        let jobs = JobManager::new();
        let count = |jobs: &JobManager| {
            jobs.spawn("plans", "", |ctx| {
                loop {
                    ctx.check_cancelled()?;
                    std::thread::sleep(std::time::Duration::from_millis(2));
                }
            })
        };
        let ended = |job| {
            for _ in 0..2000 {
                if jobs.status(job).is_none_or(|s| s.state.is_finished()) {
                    return true;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            false
        };
        let running = |job| jobs.status(job).is_some_and(|s| !s.state.is_finished());
        let mut cache = CountCache::<u8, ()>::default();
        let (a, b) = (Page::new("editor-1", 0), Page::new("editor-2", 0));
        let job = count(&jobs);
        cache.add_job(1, job, 60_000, &a);
        assert_eq!(cache.running(&1, &jobs, &b), Some((job, 60_000)), "a second window waits for it");
        assert_eq!(cache.running(&2, &jobs, &b), None);

        cache.leave(job + 100, &jobs, &a);
        cache.leave(job, &jobs, &a);
        cache.leave(job, &jobs, &a);
        std::thread::sleep(std::time::Duration::from_millis(30));
        assert!(running(job), "the other window still waits");
        cache.leave(job, &jobs, &b);
        assert_eq!(cache.running(&1, &jobs, &b), None, "a job being cancelled isn't given out");
        assert!(ended(job));
        cache.leave(job, &jobs, &b);

        // A window that closes waits for nothing, however often it asked.
        let job = count(&jobs);
        cache.add_job(1, job, 60_000, &a);
        cache.running(&1, &jobs, &a);
        cache.running(&1, &jobs, &b);
        cache.leave_window(&a, &jobs);
        assert!(cache.jobs[0].waiting.contains(&a), "the page showing now stays");
        cache.leave_window(&Page::new("editor-1", 1), &jobs);
        assert!(!cache.jobs[0].waiting.contains(&a));
        assert_eq!(cache.running(&1, &jobs, &b), Some((job, 60_000)), "the other one still waits");
        cache.leave_window(&Page::new("editor-2", 1), &jobs);
        assert!(ended(job));

        // The user cancels it for every window; asking again needs a new job.
        let job = count(&jobs);
        cache.add_job(1, job, 60_000, &a);
        cache.forget(job);
        jobs.cancel(job);
        assert_eq!(cache.running(&1, &jobs, &a), None);
        assert!(ended(job));
    }

    #[test]
    fn a_database_stays_open_while_anything_uses_it() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        let db = Database::create(&dir.path().join("Ref")).unwrap();
        let path = db.path().to_path_buf();
        let handle = state.add_db(db, DbUse::List);
        state.claim_db(handle, DbUse::Reference);
        assert_eq!(state.reference_db(), Some(handle));

        // Leaving the list keeps the reference open, without the list's filter.
        state.filters.lock().unwrap().insert(handle, ActiveFilter::new(vec![0], "f".into(), Vec::new()));
        assert!(state.release_db(handle, DbUse::List));
        assert!(state.db(handle).is_ok());
        assert!(state.filters.lock().unwrap().is_empty());

        assert!(state.release_db(handle, DbUse::Reference));
        assert!(state.db(handle).is_err(), "closed once nothing uses it");
        assert!(!state.release_db(handle, DbUse::List));
        // The folder isn't locked any more.
        Database::open(&path).unwrap();
    }

    /// A course opened in two windows (TRN-07): one going to another
    /// database doesn't close it for the other.
    #[test]
    fn a_database_stays_open_for_the_other_window_showing_it() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        let handle = state.add_db(Database::create(&dir.path().join("A")).unwrap(), DbUse::List);
        assert!(state.show_in_window(handle, "editor-1") && state.show_in_window(handle, "editor-2"));
        assert!(state.show_in_window(handle, "editor-1"), "shown twice by one window is once");
        state.filters.lock().unwrap().insert(handle, ActiveFilter::new(vec![0], "f".into(), Vec::new()));
        assert!(state.close_in_window(handle, "editor-1"));
        assert!(state.is_listed(handle) && !state.filters.lock().unwrap().is_empty());
        assert!(state.close_in_window(handle, "editor-2"));
        assert!(state.db(handle).is_err(), "closed with the last one");

        // A window that closed isn't waited for.
        let handle = state.add_db(Database::create(&dir.path().join("B")).unwrap(), DbUse::List);
        assert!(state.show_in_window(handle, "editor-1") && state.show_in_window(handle, "editor-2"));
        state.forget_window("editor-1");
        assert!(state.close_in_window(handle, "editor-2"));
        assert!(!state.show_in_window(handle, "editor-2"), "closed");
    }

    fn step(text: &str) -> FilterStep {
        FilterStep::Header {
            query: crate::dto::HeaderQueryDto { text: text.into(), ..Default::default() },
            quick: true,
        }
    }

    #[test]
    fn the_list_filter_is_remembered_per_database() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let state = AppState::default();
        state.init_dirs(config.clone(), dir.path().join("data"));
        let handle = state.add_db(Database::create(&dir.path().join("A")).unwrap(), DbUse::List);
        assert_eq!(state.db_view(handle).unwrap(), DbView::default());

        state.set_filter(handle, ActiveFilter::new(vec![1, 2], "“x”".into(), vec![step("x")]));
        let saved = state.db_view(handle).unwrap().filter.expect("saved");
        assert_eq!((saved.description.as_str(), saved.steps.as_slice()), ("“x”", [step("x")].as_slice()));
        // Saved to disk, keyed by the database's folder.
        let path = state.list_path(handle).unwrap();
        assert_eq!(Settings::load(&config).db_view(&path).unwrap().filter.as_ref(), Some(&saved));

        // Closing keeps it for next time; clearing forgets it.
        assert!(state.release_db(handle, DbUse::List));
        assert!(Settings::load(&config).db_view(&path).unwrap().filter.is_some());
        let handle = state.add_db(Database::open(&path).unwrap(), DbUse::List);
        assert!(state.filters.lock().unwrap().get(&handle).is_none(), "not active until restored");
        state.clear_filter(handle);
        assert_eq!(state.db_view(handle).unwrap().filter, None);

        // The reference database (not in the list) remembers nothing.
        let other = state.add_db(Database::create(&dir.path().join("B")).unwrap(), DbUse::Reference);
        state.set_filter(other, ActiveFilter::new(vec![], "y".into(), vec![step("y")]));
        assert!(state.db_view(other).is_err());
        assert_eq!(Settings::load(&config).database_views.len(), 1);
    }

    /// R2-3 of the DB-16 review: a filter for this session only saves no
    /// filter, so reopening shows all games without a "Restoring" message.
    #[test]
    fn a_filter_without_steps_is_not_saved() {
        let dir = tempfile::tempdir().unwrap();
        let config = dir.path().join("config");
        let state = AppState::default();
        state.init_dirs(config.clone(), dir.path().join("data"));
        let handle = state.add_db(Database::create(&dir.path().join("A")).unwrap(), DbUse::List);
        let path = state.list_path(handle).unwrap();
        state.set_filter(handle, ActiveFilter::new(vec![1], "“x”".into(), vec![step("x")]));
        assert!(state.db_view(handle).unwrap().filter.is_some());
        state.set_filter(handle, ActiveFilter::new(vec![2], "Event: X (2020)".into(), Vec::new()));
        assert_eq!(state.filters.lock().unwrap()[&handle].description, "Event: X (2020)", "it's the list's");
        assert_eq!(state.db_view(handle).unwrap().filter, None, "and nothing is saved");
        assert_eq!(Settings::load(&config).db_view(&path).unwrap().filter, None);
        assert_eq!(crate::dto::DbViewDto::from(&state.db_view(handle).unwrap()).filter, None);
    }

    #[test]
    fn a_restored_filter_doesnt_replace_a_newer_one() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        state.init_dirs(dir.path().join("config"), dir.path().join("data"));
        let handle = state.add_db(Database::create(&dir.path().join("A")).unwrap(), DbUse::List);
        state.set_filter(handle, ActiveFilter::new(vec![1], "old".into(), vec![step("old")]));
        state.filters.lock().unwrap().clear();

        let generation = state.filter_generation();
        assert!(state.finish_restore(
            handle,
            Some(ActiveFilter::new(vec![1], "old".into(), vec![])),
            generation
        ));
        assert_eq!(state.filters.lock().unwrap()[&handle].description, "old");

        // The user filtered while it was being restored: theirs stays.
        let generation = state.filter_generation();
        state.set_filter(handle, ActiveFilter::new(vec![2], "new".into(), vec![step("new")]));
        assert!(!state.finish_restore(
            handle,
            Some(ActiveFilter::new(vec![1], "old".into(), vec![])),
            generation
        ));
        assert!(!state.finish_restore(handle, None, generation), "and stays saved");
        assert_eq!(state.filters.lock().unwrap()[&handle].description, "new");
        assert_eq!(state.db_view(handle).unwrap().filter.unwrap().description, "new");

        // A filter that couldn't be made again is forgotten.
        let generation = state.filter_generation();
        assert!(state.finish_restore(handle, None, generation));
        assert_eq!(state.db_view(handle).unwrap().filter, None);

        // Not after the database left the list.
        let generation = state.filter_generation();
        state.release_db(handle, DbUse::List);
        assert!(!state.finish_restore(
            handle,
            Some(ActiveFilter::new(vec![], "x".into(), vec![])),
            generation
        ));
        assert!(state.filters.lock().unwrap().is_empty());
    }

    #[test]
    fn a_reopened_database_shares_its_running_index_build() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        let handle = state.add_db(Database::create(&dir.path().join("A")).unwrap(), DbUse::List);
        let other = state.add_db(Database::create(&dir.path().join("B")).unwrap(), DbUse::List);
        let db = state.db(handle).unwrap();
        let (finish, finished) = std::sync::mpsc::channel::<()>();
        let held = db.clone();
        let job = state.jobs.spawn("index", "Indexing positions", move |_| {
            let _held = held;
            let _ = finished.recv();
            Ok(String::new())
        });
        state.index_builds.lock().unwrap().add(Arc::downgrade(&db), job);
        let path = dunce::canonicalize(db.lock().unwrap().path()).unwrap();
        drop(db);

        // Closed and opened again while the build runs: the same build.
        assert!(state.release_db(handle, DbUse::List));
        let again = state.revive_db(&path).expect("the build still holds it");
        let handle = state.add_shared(again, path, DbUse::List);
        let db = state.db(handle).unwrap();
        let mut builds = state.index_builds.lock().unwrap();
        assert_eq!(builds.running(&db, &state.jobs), Some(job));
        assert_eq!(builds.running(&state.db(other).unwrap(), &state.jobs), None, "another database");
        drop(builds);

        finish.send(()).unwrap();
        state.jobs.wait(job);
        assert_eq!(state.index_builds.lock().unwrap().running(&db, &state.jobs), None, "finished");
    }

    #[test]
    fn a_copy_target_is_shared_while_a_job_writes_into_it() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        let listed = state.add_db(Database::create(&dir.path().join("Listed")).unwrap(), DbUse::List);
        let path = dunce::canonicalize(dir.path().join("Listed.chessdb")).unwrap();

        // An open database is the app's own.
        let (db, created) = state.db_at(&path, false).unwrap();
        assert!(Arc::ptr_eq(&db, &state.db(listed).unwrap()) && !created);

        // A new one is created (with its extension) for the job alone.
        let (clip, created) = state.db_at(&dir.path().join("Clip"), true).unwrap();
        let clip_path = dunce::canonicalize(dir.path().join("Clip.chessdb")).unwrap();
        assert!(created && state.find_db(&clip_path).is_none());
        // Asked again (another drop) or opened in the list meanwhile: the same one.
        let (again, created) = state.db_at(&dir.path().join("Clip.chessdb"), true).unwrap();
        assert!(Arc::ptr_eq(&again, &clip) && !created);
        let revived = state.revive_db(&clip_path).expect("held by the job");
        assert!(Arc::ptr_eq(&revived, &clip));
        drop((again, revived, clip));

        // Once the job is done it's closed: opening it again works.
        let (reopened, created) = state.db_at(&clip_path, false).unwrap();
        assert!(!created);
        drop(reopened);
        Database::open(&clip_path).unwrap();
        assert!(state.db_at(&dir.path().join("Missing.chessdb"), false).is_err());
    }

    #[test]
    fn a_database_closed_while_a_job_holds_it_can_be_reopened() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        let db = Database::create(&dir.path().join("Busy")).unwrap();
        let path = dunce::canonicalize(db.path()).unwrap();
        let handle = state.add_db(db, DbUse::List);
        let job = state.db(handle).unwrap();
        assert!(state.release_db(handle, DbUse::List));
        assert!(state.db(handle).is_err(), "closed for the app");
        assert!(Database::open(&path).is_err(), "still locked: the job has it");

        let again = state.revive_db(&path).expect("the job's database");
        assert!(Arc::ptr_eq(&again, &job));
        let handle = state.add_shared(again, path.clone(), DbUse::List);
        drop(job);
        assert!(state.db(handle).is_ok(), "open again under a new handle");

        // Once nothing holds it, it closes for real and isn't revived.
        assert!(state.release_db(handle, DbUse::List));
        assert!(state.revive_db(&path).is_none());
        Database::open(&path).unwrap();
    }
}
