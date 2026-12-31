use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use chess_core::material::MaterialQuery;
use chess_db::{
    CompactSummary, Database, DbError, EloMode, GameId, GameSet, HeaderQuery, Progress, ResultFilter,
    SortSpec, build_sort, copy_listed, export_pgn as export_db, game_mainline, import_pgn as import_db,
    order_id, page_ids, search_headers, search_material,
};
use chess_jobs::JobError;
use tauri::{AppHandle, Manager, State, Webview};

use crate::commands::reference::{positions, year_of};
use crate::dto::material::MaterialQueryDto;
use crate::dto::sync::SyncSourceDto;
use crate::dto::{
    CopyModeDto, DbInfoDto, FilterDto, GameLineDto, GamePage, GameRowDto, HeaderQueryDto, ImportReportDto,
    IndexStatusDto, ListSelectionDto, ReferenceDbDto, SortSpecDto,
};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::settings::FilterStep;
use crate::state::{ActiveFilter, AppState, DbUse};

const MAX_PAGE: u32 = 1000;

/// `1234567` → `1,234,567` for messages shown to the user.
pub fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub(crate) fn info(state: &AppState, handle: u32) -> AppResult<DbInfoDto> {
    let db = state.db(handle)?;
    let filter = state
        .filters
        .lock()
        .expect("filters lock")
        .get(&handle)
        .map(|f| FilterDto { count: f.ids.len() as u32, description: f.description.clone() });
    let mut db = db.lock().expect("db lock");
    let index = index_status(&db);
    let deleted = db.game_stats()?.iter().filter(|g| g.deleted).count() as u32;
    Ok(DbInfoDto::new(handle, db.info(), filter, index, deleted, db.generation()))
}

pub fn index_status(db: &Database) -> IndexStatusDto {
    let p = db.positions();
    IndexStatusDto {
        built: p.is_built(),
        covered: p.covered(),
        up_to_date: p.plan(db.count()) == chess_db::IndexPlan::UpToDate,
        max_ply: p.max_ply(),
        size_bytes: p.size_bytes(),
    }
}

#[tauri::command]
pub async fn create_db(state: State<'_, AppState>, path: String) -> AppResult<DbInfoDto> {
    let db = Database::create(&PathBuf::from(path))?;
    log::info!("created database {}", db.path().display());
    let handle = state.add_db(db, DbUse::List);
    // A new database starts with the default list, even where an old one was.
    state.forget_db_view(handle);
    info(&state, handle)
}

/// The handle of `path` for `usage`: the open database if it's open
/// already (a folder can only be opened once), else it's opened.
pub(crate) fn open_for(state: &AppState, path: &Path, usage: DbUse) -> AppResult<u32> {
    let path = dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    if let Some(handle) = state.find_db(&path) {
        state.claim_db(handle, usage);
        return Ok(handle);
    }
    if let Some(db) = state.revive_db(&path) {
        log::info!("reopened database {} (a job still had it open)", path.display());
        return Ok(state.add_shared(db, path, usage));
    }
    let db = Database::open(&path)?;
    log::info!("opened database {} ({} games)", path.display(), db.count());
    Ok(state.add_db(db, usage))
}

/// Opens the database at `path` in the list of the window `label`.
pub(crate) fn open_in_window(state: &AppState, path: &Path, label: &str) -> AppResult<u32> {
    let mut handle = open_for(state, path, DbUse::List)?;
    // The library (`main`) only opens databases for editor windows to show.
    while label != "main" && !state.show_in_window(handle, label) {
        // Another window closed it in between.
        handle = open_for(state, path, DbUse::List)?;
    }
    state.reattach_sessions(handle);
    Ok(handle)
}

#[tauri::command]
pub async fn open_db(webview: Webview, state: State<'_, AppState>, path: String) -> AppResult<DbInfoDto> {
    let handle = open_in_window(&state, Path::new(&path), webview.label())?;
    info(&state, handle)
}

/// Reads from the database at `path` without opening it for use (DB-07's
/// library screen): the one already open under a handle, if there is one, or
/// a `Database` opened just for this call and dropped right after, so a peek
/// never pins a database open in the background or disturbs a lock a
/// background job holds on it.
pub(crate) fn peek<T>(
    state: &AppState,
    path: &Path,
    f: impl FnOnce(&Database) -> AppResult<T>,
) -> AppResult<T> {
    let path = dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    // Also a database a job or the app (the clip, DB-14) holds open: a
    // second `Database` would fail on its lock.
    if let Some(db) = state.open_db_at(&path) {
        let db = db.lock().expect("db lock");
        return f(&db);
    }
    let db = Database::open(&path)?;
    f(&db)
}

/// A sample of a database's games (DB-07's library preview), in natural
/// order: the one already open, if there is one, else a database opened
/// just for this and closed right after (see `peek`).
#[tauri::command]
pub async fn peek_database(state: State<'_, AppState>, path: String, limit: u32) -> AppResult<GamePage> {
    let limit = limit.min(MAX_PAGE);
    peek(&state, Path::new(&path), |db| {
        let ids = page_ids(db, SortSpec::NATURAL, 0, limit)?;
        let rows = db.rows(&ids)?.into_iter().map(GameRowDto::from).collect();
        Ok(GamePage { total: db.count(), offset: 0, order: String::new(), rows })
    })
}

/// One sample game's whole main line (DB-07's library preview mini board):
/// the same shape the Reference tab's mini board steps through, but always
/// from the start, since there's no board position here to resume at.
#[tauri::command]
pub async fn peek_game_line(state: State<'_, AppState>, path: String, game: u32) -> AppResult<GameLineDto> {
    peek(&state, Path::new(&path), |db| {
        let row = db.row(game)?;
        let (start, moves) = game_mainline(db, game)?;
        Ok(GameLineDto {
            id: row.id,
            year: year_of(&row.date),
            white: row.white,
            white_elo: row.white_elo,
            black: row.black,
            black_elo: row.black_elo,
            result: row.result.as_str().to_owned(),
            event: row.event,
            positions: positions(&start, &moves),
            start: 0,
        })
    })
}

/// Removes a database from the game list. It stays open while it's the
/// reference database.
#[tauri::command]
pub async fn close_db(webview: Webview, state: State<'_, AppState>, handle: u32) -> AppResult<()> {
    if state.close_in_window(handle, webview.label()) {
        Ok(())
    } else {
        Err(AppError::not_found(format!("database {handle}")))
    }
}

pub(crate) fn reference(state: &AppState) -> Option<ReferenceDbDto> {
    let path = state.settings.lock().expect("settings lock").reference_database.clone()?;
    let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let opened = match state.reference_db() {
        Some(handle) => Ok(handle),
        None => open_for(state, &path, DbUse::Reference),
    }
    .and_then(|handle| info(state, handle));
    let (info, error) = match opened {
        Ok(info) => (Some(info), None),
        Err(e) => (None, Some(format!("{name} couldn't be opened: {}", e.message))),
    };
    Some(ReferenceDbDto { path: path.to_string_lossy().into_owned(), name, info, error })
}

/// The reference database (DB-13), opened on first use; `None` if none is set.
#[tauri::command]
pub async fn reference_db(state: State<'_, AppState>) -> AppResult<Option<ReferenceDbDto>> {
    Ok(reference(&state))
}

/// Makes `path` the reference database, or stops using one (`None`).
#[tauri::command]
pub async fn set_reference_db(
    state: State<'_, AppState>,
    path: Option<String>,
) -> AppResult<Option<ReferenceDbDto>> {
    if let Some(old) = state.reference_db() {
        state.release_db(old, DbUse::Reference);
    }
    let path = path.map(|p| {
        let p = PathBuf::from(p);
        dunce::canonicalize(&p).unwrap_or(p)
    });
    state.update_settings(|s| s.reference_database = path);
    Ok(reference(&state))
}

#[tauri::command]
pub async fn db_info(state: State<'_, AppState>, handle: u32) -> AppResult<DbInfoDto> {
    info(&state, handle)
}

/// One page of the game list. Fails with `notSorted` if `sort` needs a
/// permutation that hasn't been built (call `sort_games` first).
#[tauri::command]
pub async fn list_games(
    state: State<'_, AppState>,
    handle: u32,
    sort: SortSpecDto,
    offset: u32,
    limit: u32,
) -> AppResult<GamePage> {
    let db = state.db(handle)?;
    let mut filters = state.filters.lock().expect("filters lock");
    let db = db.lock().expect("db lock");
    let limit = limit.min(MAX_PAGE);
    let (ids, total, order) = match filters.get_mut(&handle) {
        Some(filter) => {
            let (order, order_id) = filter.ordered(&db, sort.into())?;
            let end = offset.saturating_add(limit).min(order.len() as u32);
            let ids = order.get(offset as usize..end as usize).map(<[u32]>::to_vec).unwrap_or_default();
            (ids, order.len() as u32, order_id)
        }
        None => (page_ids(&db, sort.into(), offset, limit)?, db.count(), order_id(&db, sort.into())?),
    };
    let rows = db.rows(&ids)?.into_iter().map(GameRowDto::from).collect();
    Ok(GamePage { total, offset, order: order_name(handle, order), rows })
}

/// A list order (`chess_db::order_id`) for the frontend: text, as numbers in
/// JavaScript are too short, and with its database, as two lists by game
/// number have the same one.
fn order_name(handle: u32, id: u64) -> String {
    format!("{handle}-{id:016x}")
}

/// Starts building a sort order. Returns `None` when no job is needed. With
/// `fresh` (the user asked for the order), one by marks (DB-11) that's out of
/// date since some changed is built again; the list keeps it otherwise.
#[tauri::command]
pub async fn sort_games(
    state: State<'_, AppState>,
    handle: u32,
    sort: SortSpecDto,
    fresh: bool,
) -> AppResult<Option<u64>> {
    let spec: SortSpec = sort.into();
    let db = state.db(handle)?;
    {
        let db = db.lock().expect("db lock");
        if db.has_sort(spec) && !(fresh && !db.sort_is_current(spec)) {
            return Ok(None);
        }
    }
    let id = state.jobs.spawn("sort", "Sorting game list", move |ctx| {
        let perm = build_sort(&db, spec, ctx).map_err(to_job_error)?;
        Ok(format!("Sorted {} games", thousands(perm.len() as u64)))
    });
    Ok(Some(id))
}

pub fn to_job_error(e: chess_db::DbError) -> JobError {
    match e {
        chess_db::DbError::Cancelled => JobError::Cancelled,
        other => JobError::failed(other),
    }
}

fn file_label(path: &std::path::Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Imports a PGN file as a job. When it had warnings, `import_report`
/// returns them afterwards.
#[tauri::command]
pub async fn import_pgn(
    app: AppHandle,
    state: State<'_, AppState>,
    handle: u32,
    path: String,
) -> AppResult<u64> {
    spawn_import(app, &state, handle, PathBuf::from(path), import_db)
}

/// Imports a ChessBase database (IO-03), given its `.cbh` file, as a job.
/// When it had warnings, `import_report` returns them afterwards.
#[tauri::command]
pub async fn import_cb(
    app: AppHandle,
    state: State<'_, AppState>,
    handle: u32,
    path: String,
) -> AppResult<u64> {
    spawn_import(app, &state, handle, PathBuf::from(path), chess_db::import_cb)
}

type ImportFn = fn(
    &std::sync::Mutex<Database>,
    &Path,
    &dyn chess_db::Progress,
) -> Result<chess_db::ImportSummary, chess_db::DbError>;

fn spawn_import(
    app: AppHandle,
    state: &AppState,
    handle: u32,
    path: PathBuf,
    import: ImportFn,
) -> AppResult<u64> {
    let db = state.db(handle)?;
    let label = format!("Importing {}", file_label(&path));
    state.import_reports.lock().expect("import reports lock").remove(&handle);
    Ok(state.jobs.spawn("import", label, move |ctx| {
        let summary = import(&db, &path, ctx).map_err(to_job_error)?;
        for w in summary.warnings.iter().take(20) {
            log::warn!("{}: game {}: {}", path.display(), w.game_index + 1, w.message);
        }
        if summary.warning_count > 0 {
            let report = ImportReportDto::new(file_label(&path), &summary);
            app.state::<AppState>()
                .import_reports
                .lock()
                .expect("import reports lock")
                .insert(handle, report);
        }
        if summary.cancelled {
            log::info!("import of {} cancelled after {} games", path.display(), summary.imported);
            return Err(JobError::Cancelled);
        }
        let mut msg = match summary.imported {
            1 => "Imported 1 game".to_owned(),
            n => format!("Imported {} games", thousands(n)),
        };
        if summary.skipped > 0 || summary.warning_count > 0 {
            msg.push_str(&format!(
                " ({} skipped, {} warnings)",
                thousands(summary.skipped),
                thousands(summary.warning_count)
            ));
        }
        Ok(msg)
    }))
}

/// Warnings of the last import into `handle`, if it had any.
#[tauri::command]
pub async fn import_report(state: State<'_, AppState>, handle: u32) -> AppResult<Option<ImportReportDto>> {
    Ok(state.import_reports.lock().expect("import reports lock").get(&handle).cloned())
}

/// A short description of a search, for the filter bar.
pub(crate) fn describe(q: &HeaderQuery) -> String {
    let mut parts = Vec::new();
    let t = |s: &str| s.trim().to_owned();
    if !t(&q.text).is_empty() {
        parts.push(format!("“{}”", t(&q.text)));
    }
    match (t(&q.white), t(&q.black)) {
        (w, b) if !w.is_empty() && !b.is_empty() => {
            parts.push(format!("{w} vs {b}{}", if q.ignore_colors { " (either colour)" } else { "" }))
        }
        (w, _) if !w.is_empty() => {
            parts.push(if q.ignore_colors { format!("Player: {w}") } else { format!("White: {w}") })
        }
        (_, b) if !b.is_empty() => {
            parts.push(if q.ignore_colors { format!("Player: {b}") } else { format!("Black: {b}") })
        }
        _ => {}
    }
    for (label, v) in [("Event", &q.event), ("Site", &q.site), ("Annotator", &q.annotator)] {
        if !t(v).is_empty() {
            parts.push(format!("{label}: {}", t(v)));
        }
    }
    match (q.year_from, q.year_to) {
        (Some(a), Some(b)) => parts.push(format!("{a}–{b}")),
        (Some(a), None) => parts.push(format!("from {a}")),
        (None, Some(b)) => parts.push(format!("until {b}")),
        _ => {}
    }
    match (t(&q.eco_from).to_uppercase(), t(&q.eco_to).to_uppercase()) {
        (a, b) if !a.is_empty() && !b.is_empty() && a != b => parts.push(format!("ECO {a}–{b}")),
        (a, _) if !a.is_empty() => parts.push(format!("ECO {a}")),
        (_, b) if !b.is_empty() => parts.push(format!("ECO up to {b}")),
        _ => {}
    }
    if let Some(r) = q.result {
        parts.push(
            match r {
                ResultFilter::WhiteWins => "White won",
                ResultFilter::BlackWins => "Black won",
                ResultFilter::Draw => "Draws",
                ResultFilter::Decisive => "Decisive games",
            }
            .to_owned(),
        );
    }
    let who = match q.elo_mode {
        EloMode::Both => "both players",
        EloMode::Either => "either player",
        EloMode::Average => "average",
    };
    match (q.elo_min, q.elo_max) {
        (Some(a), Some(b)) => parts.push(format!("Elo {a}–{b} ({who})")),
        (Some(a), None) => parts.push(format!("Elo ≥ {a} ({who})")),
        (None, Some(b)) => parts.push(format!("Elo ≤ {b} ({who})")),
        _ => {}
    }
    match (q.moves_min, q.moves_max) {
        (Some(a), Some(b)) => parts.push(format!("{a}–{b} moves")),
        (Some(a), None) => parts.push(format!("at least {a} moves")),
        (None, Some(b)) => parts.push(format!("at most {b} moves")),
        _ => {}
    }
    if q.annotated_only {
        parts.push("annotated".into());
    }
    if q.skip_deleted {
        parts.push("not deleted".into());
    }
    if q.medals == chess_db::Medals::EVERY {
        parts.push("with a medal".into());
    } else if !q.medals.is_empty() {
        let names: Vec<_> = q.medals.iter().map(chess_db::Medal::name).collect();
        parts.push(format!("Medal: {}", names.join(" or ")));
    }
    if q.marks == chess_db::Marks::EVERY {
        parts.push("marked".into());
    } else if !q.marks.is_empty() {
        let names: Vec<_> = q.marks.iter().map(chess_db::Mark::name).collect();
        parts.push(format!("Mark: {}", names.join(" or ")));
    }
    if parts.is_empty() { "All games".into() } else { parts.join(" · ") }
}

/// A description of a search for players and so on, for material, or both.
pub(crate) fn describe_search(query: &HeaderQuery, material: Option<&MaterialQuery>) -> String {
    match material {
        None => describe(query),
        Some(m) if *query == HeaderQuery::default() => format!("Material: {m}"),
        Some(m) => format!("{} · material: {m}", describe(query)),
    }
}

/// The games matching a header search (SRCH-01) and, of those, the ones
/// with some material (SRCH-06), ascending; `within` earlier results only.
pub(crate) fn find_games(
    db: &Mutex<Database>,
    query: &HeaderQuery,
    material: Option<&MaterialQuery>,
    within: Option<&GameSet>,
    progress: &dyn Progress,
) -> Result<Vec<GameId>, DbError> {
    /// The header search is over at once: only the reading that follows
    /// shows its progress.
    struct Quiet<'a>(&'a dyn Progress);
    impl Progress for Quiet<'_> {
        fn report(&self, _done: u64, _total: u64) {}
        fn is_cancelled(&self) -> bool {
            self.0.is_cancelled()
        }
    }
    let Some(material) = material else { return search_headers(db, query, within, progress) };
    if *query == HeaderQuery::default() {
        return search_material(db, material, within, progress);
    }
    let first = search_headers(db, query, within, &Quiet(progress))?;
    search_material(db, material, Some(&GameSet::from_ids(&first)), progress)
}

/// Starts a header search (SRCH-01) that becomes the list's filter when it
/// finishes. `within` searches the current results (SRCH-14); `quick` marks
/// quick-filter searches (SRCH-02), which report no completion notice.
/// With `material`, only the games with that material (SRCH-06), which reads
/// every game the rest of the search leaves.
/// An empty query clears the filter and starts no job (`None`).
#[tauri::command]
pub async fn search_games(
    app: AppHandle,
    state: State<'_, AppState>,
    handle: u32,
    query: HeaderQueryDto,
    within: bool,
    quick: bool,
    material: Option<MaterialQueryDto>,
) -> AppResult<Option<u64>> {
    let db = state.db(handle)?;
    let mut before = None;
    let base = within
        .then(|| {
            state.filters.lock().expect("filters lock").get(&handle).map(|f| {
                before = Some(f.steps.clone());
                (f.ids.clone(), f.description.clone())
            })
        })
        .flatten();
    let header = FilterStep::Header { query: query.clone(), quick };
    let query: HeaderQuery = query.into();
    let steps = match material {
        None => search_steps(before, header),
        Some(m) if query == HeaderQuery::default() => search_steps(before, FilterStep::Material { query: m }),
        Some(m) => search_steps(Some(search_steps(before, header)), FilterStep::Material { query: m }),
    };
    let material: Option<MaterialQuery> = material.map(Into::into);
    if query == HeaderQuery::default() && material.is_none() && base.is_none() {
        state.clear_filter(handle);
        return Ok(None);
    }
    let mut description = describe_search(&query, material.as_ref());
    if let Some((_, base_desc)) = &base {
        description = format!("{base_desc}, then {description}");
    }
    let (kind, label) = if quick { ("filter", "Filtering games") } else { ("search", "Searching games") };
    Ok(Some(state.jobs.spawn(kind, label, move |ctx| {
        let within = base.as_ref().map(|(ids, _)| GameSet::from_ids(ids));
        let ids = find_games(&db, &query, material.as_ref(), within.as_ref(), ctx).map_err(to_job_error)?;
        let n = ids.len() as u64;
        app.state::<AppState>().set_filter(handle, ActiveFilter::new(ids, description, steps));
        Ok(match n {
            0 => "No games match the search".to_owned(),
            1 => "Found 1 game".to_owned(),
            n => format!("Found {} games", thousands(n)),
        })
    })))
}

/// The steps of the filter a search makes: the search, after those of the
/// filter it searched within. Within a filter that isn't saved (no steps:
/// a cross-table edition's games, DB-16, or DB-08's duplicates), none: a
/// filter made again from the search alone would be another one.
fn search_steps(within: Option<Vec<FilterStep>>, search: FilterStep) -> Vec<FilterStep> {
    match within {
        Some(steps) if steps.is_empty() => Vec::new(),
        Some(mut steps) => {
            steps.push(search);
            steps
        }
        None => vec![search],
    }
}

/// Compacts `db`, open as `handle`, and gives the open games their new
/// numbers before anyone else gets at the database: a save waiting for it
/// sets its tab's number too, which must not be mapped again.
pub(crate) fn compact(
    state: &AppState,
    handle: u32,
    db: &Mutex<Database>,
    progress: &dyn Progress,
) -> Result<CompactSummary, DbError> {
    let mut db = db.lock().expect("db lock");
    let summary = db.compact(progress)?;
    state.remap_sources(handle, &summary.mapping);
    Ok(summary)
}

/// Compacts the database (DB-06) in a background job: deleted games and
/// the space of old game versions are removed for good, games are
/// renumbered. The filter is cleared; open games follow their new ids.
#[tauri::command]
pub async fn compact_db(app: AppHandle, state: State<'_, AppState>, handle: u32) -> AppResult<u64> {
    let db = state.db(handle)?;
    // A batch analysis (ANL-03) knows its games by their ids, and would stop.
    if state.batch.lock().expect("batch lock").is_on(&db, &state.jobs) {
        return Err(AppError::invalid(
            "the games of this database are being analysed: compact it after that, or cancel the analysis first",
        ));
    }
    state.clear_filter(handle);
    let clip_writing = state.clip_writing(&db);
    Ok(state.jobs.spawn("compact", "Compacting the database", move |ctx| {
        let _clip = clip_writing.as_ref().map(|w| w.lock().expect("clip writing lock"));
        let summary = compact(&app.state::<AppState>(), handle, &db, ctx).map_err(to_job_error)?;
        let mb = |b: u64| format!("{:.1} MB", b as f64 / 1e6);
        let games = match summary.removed {
            1 => "1 deleted game".to_owned(),
            n => format!("{} deleted games", thousands(u64::from(n))),
        };
        Ok(format!("Compacted: removed {games}; {} → {}", mb(summary.bytes_before), mb(summary.bytes_after)))
    }))
}

/// Shows all games again.
#[tauri::command]
pub async fn clear_filter(state: State<'_, AppState>, handle: u32) -> AppResult<DbInfoDto> {
    state.clear_filter(handle);
    info(&state, handle)
}

/// Exports `ids`, or the filtered games when a filter is active (IO-11), or
/// else all games. Deleted games are skipped unless listed in `ids`.
#[tauri::command]
pub async fn export_pgn(
    state: State<'_, AppState>,
    handle: u32,
    path: String,
    ids: Option<Vec<u32>>,
) -> AppResult<u64> {
    let db = state.db(handle)?;
    // The ids are those of the database as it is now; a compaction while the
    // job waits for the clip (DB-14) would renumber them.
    let compactions = db.lock().expect("db lock").compactions();
    let ids = match ids {
        Some(ids) => Some(ids),
        None => {
            let filtered = state.filters.lock().expect("filters lock").get(&handle).map(|f| f.ids.clone());
            match filtered {
                Some(f) => {
                    let db = db.lock().expect("db lock");
                    let mut keep = Vec::with_capacity(f.len());
                    for &id in f.iter() {
                        if !db.record(id)?.is_deleted() {
                            keep.push(id);
                        }
                    }
                    Some(keep)
                }
                None => None,
            }
        }
    };
    let path = PathBuf::from(path);
    let label = format!("Exporting {}", file_label(&path));
    let clip_writing = state.clip_writing(&db);
    Ok(state.jobs.spawn("export", label, move |ctx| {
        // Reading the clip: not while it is being emptied (DB-14).
        let _clip = clip_writing.as_ref().map(|w| w.lock().expect("clip writing lock"));
        if clip_writing.is_some() && db.lock().expect("db lock").compactions() != compactions {
            return Err(JobError::failed("the games were renumbered meanwhile: select them again"));
        }
        let n = export_db(&db, ids, &path, ctx).map_err(to_job_error)?;
        Ok(format!("Exported {} games to {}", thousands(n), file_label(&path)))
    }))
}

#[tauri::command]
pub async fn set_deleted(
    state: State<'_, AppState>,
    handle: u32,
    ids: Vec<u32>,
    deleted: bool,
) -> AppResult<()> {
    let db = state.db(handle)?;
    let path = state.list_path(handle);
    let mut db = db.lock().expect("db lock");
    if let Some(path) = path {
        crate::commands::sync::note_local_edits_in(&state, &path, &mut db, &ids);
    }
    db.set_deleted_many(&ids, deleted)?;
    Ok(())
}

/// Marks the selected rows as deleted, or restores them. Returns how many
/// games changed.
#[tauri::command]
pub async fn set_deleted_rows(
    state: State<'_, AppState>,
    handle: u32,
    selection: ListSelectionDto,
    deleted: bool,
) -> AppResult<u32> {
    let listed = selected_ids(&state, handle, &selection)?;
    let db = state.db(handle)?;
    let path = state.list_path(handle);
    let mut db = listed.lock(&db)?;
    if let Some(path) = path {
        crate::commands::sync::note_local_edits_in(&state, &path, &mut db, &listed.ids);
    }
    let changed = db.set_deleted_many(&listed.ids, deleted)?;
    Ok(changed)
}

/// Games by their ids, which a compaction makes other games: every lock that
/// uses the ids is taken with `lock`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Listed {
    pub ids: Vec<GameId>,
    /// `Database::compactions` when they were read.
    pub compactions: u64,
}

impl Listed {
    /// The games' database `db`, unless it was compacted since.
    pub fn lock<'a>(&self, db: &'a Mutex<Database>) -> Result<MutexGuard<'a, Database>, DbError> {
        let db = db.lock().expect("db lock");
        db.check_numbering(self.compactions)?;
        Ok(db)
    }
}

/// The games of the selected rows, in list order. Fails with
/// `listChanged` if the rows are of another order than the list has now.
pub(crate) fn selected_ids(state: &AppState, handle: u32, selection: &ListSelectionDto) -> AppResult<Listed> {
    let (listed, order) = row_ids(state, handle, selection.sort.into(), &selection.ranges)?;
    if selection.order.as_deref() != Some(order_name(handle, order).as_str()) {
        return Err(AppError::new(
            ErrorCode::ListChanged,
            "the list changed meanwhile, so nothing was done: select the games again",
        ));
    }
    Ok(listed)
}

/// The games of rows of the list as it is now, and which order that is.
pub(crate) fn row_ids(
    state: &AppState,
    handle: u32,
    spec: SortSpec,
    ranges: &[(u32, u32)],
) -> AppResult<(Listed, u64)> {
    let db = state.db(handle)?;
    let mut filters = state.filters.lock().expect("filters lock");
    let db = db.lock().expect("db lock");
    let mut ids = Vec::new();
    let order = match filters.get_mut(&handle) {
        Some(filter) => {
            let (order, id) = filter.ordered(&db, spec)?;
            for &(start, end) in ranges {
                let end = (end as usize).min(order.len());
                ids.extend_from_slice(order.get(start as usize..end).unwrap_or_default());
            }
            id
        }
        None => {
            for &(start, end) in ranges {
                ids.extend(page_ids(&db, spec, start, end.saturating_sub(start))?);
            }
            order_id(&db, spec)?
        }
    };
    Ok((Listed { ids, compactions: db.compactions() }, order))
}

/// `1 game`, `1,234 games`.
pub(crate) fn games(n: u64) -> String {
    if n == 1 { "1 game".to_owned() } else { format!("{} games", thousands(n)) }
}

/// Copies or moves the selected rows of `handle` to the database at
/// `target` (DB-06), as dropping games on a database does (QOL-04), in a
/// background job. With `create`, a database that doesn't exist yet is
/// created (and listed among the recent ones). Deleted games are skipped.
/// Moving marks the originals as deleted once they're copied, so they can
/// be restored until the database is compacted.
#[tauri::command]
pub async fn copy_games(
    state: State<'_, AppState>,
    handle: u32,
    selection: ListSelectionDto,
    target: String,
    create: bool,
    mode: CopyModeDto,
) -> AppResult<u64> {
    let source = state.db(handle)?;
    let listed = selected_ids(&state, handle, &selection)?;
    if listed.ids.is_empty() {
        return Err(AppError::invalid("select the games to copy first"));
    }
    let target = PathBuf::from(target);
    let name =
        Database::dir_for(&target).file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let (dest, created) = state.db_at(&target, create)?;
    if Arc::ptr_eq(&source, &dest) {
        return Err(AppError::invalid(format!("the games are already in {name}; choose another database")));
    }
    if created {
        let path = dest.lock().expect("db lock").path().to_path_buf();
        let path = dunce::canonicalize(&path).unwrap_or(path);
        // Like `create_db`: a new database starts with the default list
        // (QOL-07), even where an old one was.
        state.update_settings(|s| {
            s.remember_database(&path);
            s.forget_db_view(&path);
        });
    }
    let into_server_copy = {
        let path = dest.lock().expect("db lock").path().to_path_buf();
        let path = dunce::canonicalize(&path).unwrap_or(path);
        let settings = state.settings.lock().expect("settings lock");
        settings
            .synced(&path)
            .is_some_and(|s| s.sources.iter().any(|s| matches!(s, SyncSourceDto::Server { .. })))
    };
    let moving = mode == CopyModeDto::Move;
    let label =
        format!("{} {} to {name}", if moving { "Moving" } else { "Copying" }, games(listed.ids.len() as u64));
    // Reading from or writing to the clip: not while it is emptied (DB-14).
    let clip_writing = state.clip_writing(&source).or_else(|| state.clip_writing(&dest));
    Ok(state.jobs.spawn("copy", label, move |ctx| {
        let _clip = clip_writing.as_ref().map(|w| w.lock().expect("clip writing lock"));
        // In a server copy an origin is the game's id on the server.
        let (ids, compactions) = (&listed.ids, listed.compactions);
        let compacted = |e| match e {
            DbError::Compacted => JobError::failed(format!(
                "the database was compacted meanwhile, which renumbers its games. Some may be in {name} \
                 already; none was marked as deleted here"
            )),
            e => to_job_error(e),
        };
        let summary =
            copy_listed(&source, ids, compactions, &dest, !into_server_copy, ctx).map_err(compacted)?;
        if moving && !summary.copied.is_empty() {
            let mut source = listed.lock(&source).map_err(compacted)?;
            source.set_deleted_many(&summary.copied, true).map_err(to_job_error)?;
        }
        if summary.cancelled {
            log::info!("copying to {name} cancelled after {} games", summary.copied.len());
            return Err(JobError::Cancelled);
        }
        let n = summary.copied.len() as u64;
        let mut msg = match (n, moving) {
            (0, _) => "Nothing to copy: the selected games are marked as deleted".to_owned(),
            (n, false) => format!("Copied {} to {name}", games(n)),
            (n, true) => format!("Moved {} to {name}; the originals are marked as deleted", games(n)),
        };
        if n > 0 && summary.skipped_deleted > 0 {
            msg.push_str(&format!(" (skipped {} marked as deleted)", games(summary.skipped_deleted)));
        }
        Ok(msg)
    }))
}

#[cfg(test)]
mod tests {
    #[test]
    fn thousands_separators() {
        assert_eq!(super::thousands(0), "0");
        assert_eq!(super::thousands(999), "999");
        assert_eq!(super::thousands(1000), "1,000");
        assert_eq!(super::thousands(1_000_000), "1,000,000");
        assert_eq!(super::thousands(12_345_678), "12,345,678");
    }

    /// Another window sorts, filters or compacts the database: rows selected
    /// before are refused, not taken for the games on them now.
    #[test]
    fn rows_of_an_older_order_are_refused() {
        use super::{order_name, row_ids, selected_ids};
        use crate::dto::{ListSelectionDto, SortKeyDto, SortSpecDto};
        use crate::error::ErrorCode;
        use crate::state::{ActiveFilter, AppState, DbUse};
        use chess_db::{Database, Mark, Marks, NoProgress};
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        let handle = state.add_db(Database::create(&dir.path().join("List")).unwrap(), DbUse::List);
        let db = state.db(handle).unwrap();
        let pgn = dir.path().join("games.pgn");
        std::fs::write(&pgn, "[White \"A\"]\n\n1. e4 *\n\n".repeat(5)).unwrap();
        chess_db::import_pgn(&db, &pgn, &NoProgress).unwrap();
        let sort = SortSpecDto { key: SortKeyDto::Marks, descending: false };
        let natural = SortSpecDto { key: SortKeyDto::Id, descending: false };
        let mark = |id| db.lock().unwrap().change_marks(&[id], Mark::Red.into(), Marks::NONE).unwrap();
        let rows = |sort: SortSpecDto| {
            let (_, order) = row_ids(&state, handle, sort.into(), &[]).unwrap();
            ListSelectionDto { sort, order: Some(order_name(handle, order)), ranges: vec![(0, 1), (2, 3)] }
        };
        let refused = |rows: &ListSelectionDto| {
            selected_ids(&state, handle, rows).is_err_and(|e| e.code == ErrorCode::ListChanged)
        };
        mark(3);
        chess_db::build_sort(&db, sort.into(), &NoProgress).unwrap();
        let picked = rows(sort);
        assert_eq!(selected_ids(&state, handle, &picked).unwrap().ids, [3, 1]);
        assert!(refused(&ListSelectionDto { order: None, ..picked.clone() }));
        mark(4);
        assert_eq!(
            selected_ids(&state, handle, &picked).unwrap().ids,
            [3, 1],
            "marked, but not sorted again"
        );
        mark(0);
        chess_db::build_sort(&db, sort.into(), &NoProgress).unwrap();
        assert!(refused(&picked));

        let picked = rows(natural);
        state
            .filters
            .lock()
            .unwrap()
            .insert(handle, ActiveFilter::new(vec![1, 2, 3], "x".into(), Vec::new()));
        assert!(refused(&picked));
        let filtered = rows(natural);
        assert_eq!(selected_ids(&state, handle, &filtered).unwrap().ids, [1, 3]);
        state.filters.lock().unwrap().clear();
        assert!(refused(&filtered));
        assert_eq!(selected_ids(&state, handle, &picked).unwrap().ids, [0, 2]);

        // Compacted between looking the rows up and acting on them.
        let listed = selected_ids(&state, handle, &picked).unwrap();
        assert!(listed.lock(&db).is_ok());
        db.lock().unwrap().set_deleted(0, true).unwrap();
        db.lock().unwrap().compact(&NoProgress).unwrap();
        assert!(matches!(listed.lock(&db), Err(chess_db::DbError::Compacted)));
        assert!(refused(&picked));
    }

    #[test]
    fn a_medal_search_is_described() {
        use chess_db::{HeaderQuery, Medal, Medals};
        let with = |medals: Medals| super::describe(&HeaderQuery { medals, ..HeaderQuery::default() });
        assert_eq!(with(Medals::EVERY), "with a medal");
        assert_eq!(
            with([Medal::Endgame, Medal::BestGame].into_iter().collect()),
            "Medal: Best game or Endgame"
        );
    }

    #[test]
    fn a_mark_search_is_described() {
        use chess_db::{HeaderQuery, Mark, Marks};
        let with = |marks: Marks| super::describe(&HeaderQuery { marks, ..HeaderQuery::default() });
        assert_eq!(with(Marks::EVERY), "marked");
        assert_eq!(with([Mark::ToDo, Mark::Red].into_iter().collect()), "Mark: Red or To do");
    }

    /// A search within a filter that isn't saved (a cross-table edition's
    /// games, DB-16) isn't saved either; within a saved one it adds a step.
    #[test]
    fn a_search_within_an_unsaved_filter_is_not_saved() {
        use super::search_steps;
        use crate::dto::{HeaderQueryDto, NameKindDto};
        use crate::settings::FilterStep;
        let search = FilterStep::Header {
            query: HeaderQueryDto { white: "Oak".into(), ..Default::default() },
            quick: false,
        };
        let event = FilterStep::Name { table: NameKindDto::Event, name: "Club Championship".into() };
        assert_eq!(search_steps(None, search.clone()), std::slice::from_ref(&search));
        assert_eq!(search_steps(Some(vec![event.clone()]), search.clone()), [event, search.clone()]);
        assert_eq!(search_steps(Some(Vec::new()), search), []);
    }
}
