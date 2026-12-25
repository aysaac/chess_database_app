//! ChessBase's cloud (NET-15): the login, the account's databases, copies
//! of them here, kept up to date with the other online sources
//! (`sync.rs`), and sending a copy's changes, only when asked to. The work
//! is `chess_net::chessbase`'s.

use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chess_db::Database;
use chess_jobs::{JobContext, JobError};
use chess_net::NetError;
use chess_net::chessbase::Session;
use chess_net::chessbase::send::{self, Sent};
use chess_net::chessbase::sync::{self, Update};
use tauri::{AppHandle, Manager, State};

use crate::chessbase_login as login;
use crate::commands::db::thousands;
use crate::commands::online::claim_download;
use crate::dto::chessbase::{ChessBaseAccountDto, ChessBaseUnsentDto, CloudDbDto, CloudPickDto};
use crate::dto::sync::{DbSyncDto, LimitPolicyDto, SyncSourceDto};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::AppState;

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| AppError::new(ErrorCode::Internal, e.to_string()))?
}

#[tauri::command]
pub async fn chessbase_account(state: State<'_, AppState>) -> AppResult<ChessBaseAccountDto> {
    Ok(login::account(&state))
}

/// Logs in with a ChessBase name and password, which are used once: the app
/// keeps the token ChessBase gives for them.
#[tauri::command]
pub async fn chessbase_log_in(
    app: AppHandle,
    name: String,
    password: String,
) -> AppResult<ChessBaseAccountDto> {
    blocking(move || {
        let state = app.state::<AppState>();
        let new = state.cloud.chessbase().log_in(&name, &password)?;
        login::keep(&state, new);
        Ok(login::account(&state))
    })
    .await
}

#[tauri::command]
pub async fn chessbase_log_out(app: AppHandle) -> AppResult<ChessBaseAccountDto> {
    blocking(move || {
        let state = app.state::<AppState>();
        login::forget(&state);
        Ok(login::account(&state))
    })
    .await
}

/// The database here that is a whole copy of the cloud's `id`.
fn copy_of(synced: &[crate::settings::SyncedDb], id: &str) -> Option<PathBuf> {
    synced
        .iter()
        .filter(|d| d.sync.last_update.is_some() && !d.sync.last_failed && d.path.is_dir())
        .find(|d| {
            d.sync
                .sources
                .iter()
                .any(|s| matches!(s, SyncSourceDto::ChessBase { database, .. } if database == id))
        })
        .map(|d| d.path.clone())
}

#[tauri::command]
pub async fn chessbase_databases(app: AppHandle) -> AppResult<Vec<CloudDbDto>> {
    blocking(move || {
        let state = app.state::<AppState>();
        let l = login::login(&state)?.ok_or(NetError::ChessBaseLoginExpired)?;
        let list = state.cloud.chessbase().connect(&l, &|| false).and_then(|mut s| s.databases());
        if matches!(list, Err(NetError::ChessBaseLoginExpired)) {
            login::forget_rejected(&state, &l.token);
        }
        let synced = state.settings.lock().expect("settings lock").synced_databases.clone();
        Ok(list?
            .into_iter()
            .map(|d| CloudDbDto {
                here: copy_of(&synced, &d.id.to_string()).map(|p| p.to_string_lossy().into_owned()),
                id: d.id.to_string(),
                name: d.name,
                games: d.games,
                shared_by: (!d.owner.eq_ignore_ascii_case(&l.user)).then_some(d.owner),
            })
            .collect())
    })
    .await
}

fn count(n: u64, what: &str) -> String {
    format!("{} {what}", thousands(n))
}

/// What an update did, for the notice.
fn describe(u: &Update) -> String {
    let games = |n: u64| if n == 1 { "game" } else { "games" };
    let mut parts = Vec::new();
    if u.added > 0 {
        parts.push(count(u.added, &format!("new {}", games(u.added))));
    }
    if u.updated > 0 {
        parts.push(count(u.updated, "updated"));
    }
    if u.both > 0 {
        parts.push(count(
            u.both,
            "changed both here and in ChessBase (yours is kept, and ChessBase's version is added)",
        ));
    }
    if u.gone > 0 {
        parts.push(count(u.gone, "deleted in ChessBase (kept here)"));
    }
    if u.open > 0 {
        parts.push(count(u.open, "changed in ChessBase but open in a tab here (close it and update again)"));
    }
    if parts.is_empty() {
        parts.push("nothing new".to_owned());
    }
    if u.problem_count > 0 {
        let p = u.problems.first().map(String::as_str).unwrap_or_default();
        parts.push(format!("{} not read in full ({p})", count(u.problem_count, games(u.problem_count))));
    }
    parts.join(", ")
}

/// What a sending did, for the notice.
fn describe_sent(s: &Sent) -> String {
    let mut parts = Vec::new();
    if s.added > 0 {
        parts.push(format!(
            "sent {} new {}",
            thousands(s.added),
            if s.added == 1 { "game" } else { "games" }
        ));
    }
    if s.changed > 0 {
        parts.push(format!("sent {} edited here", thousands(s.changed)));
    }
    if s.added + s.changed == 0 {
        parts.push("nothing sent".to_owned());
    }
    let came = describe(&s.update);
    if came != "nothing new" {
        parts.push(format!("from ChessBase: {came}"));
    }
    if !s.problems.is_empty() {
        let n = s.problems.len();
        let more = if n > 2 { format!(" (and {} more)", n - 2) } else { String::new() };
        parts.push(format!("not sent: {}{more}", s.problems[..n.min(2)].join(" | ")));
    }
    parts.join(", ")
}

/// Does `work` in a session of the login, which must be `user`'s if given.
fn in_session<T>(
    state: &AppState,
    user: Option<&str>,
    progress: &dyn chess_db::Progress,
    work: impl FnOnce(&mut Session) -> Result<T, NetError>,
) -> Result<T, NetError> {
    let l = login::login(state)
        .map_err(|e| NetError::ChessBaseLogin(e.message))?
        .ok_or(NetError::ChessBaseLoginExpired)?;
    if let Some(user) = user.filter(|u| !l.user.eq_ignore_ascii_case(u)) {
        // Another account's list wouldn't have it, which reads like "deleted".
        return Err(NetError::ChessBaseLogin(format!(
            "it's {user}'s database, and you're logged in as {}",
            l.user
        )));
    }
    let stop = || progress.is_cancelled();
    let done = state.cloud.chessbase().connect(&l, &stop).and_then(|mut s| work(&mut s));
    if matches!(done, Err(NetError::ChessBaseLoginExpired)) {
        login::forget_rejected(state, &l.token);
    }
    done
}

/// Brings one cloud database's changes into `db`; what it did, in words.
pub(crate) fn update_source(
    state: &AppState,
    db: &Mutex<Database>,
    source: &SyncSourceDto,
    progress: &dyn chess_db::Progress,
) -> Result<String, NetError> {
    let SyncSourceDto::ChessBase { user, database, name } = source else {
        unreachable!("a ChessBase source")
    };
    let id = database.parse().map_err(|_| NetError::NoSuchCloudDb)?;
    let open = || state.open_games(db);
    let u = in_session(state, Some(user), progress, |s| sync::update(s, id, db, &open, progress))?;
    if u.cancelled {
        return Err(NetError::Cancelled);
    }
    for p in &u.problems {
        log::warn!("ChessBase cloud, {name}: {p}");
    }
    Ok(format!("{name}: {}", describe(&u)))
}

/// Sends one cloud database what is edited and new here; in words what it
/// did, and whether all went.
fn send_source(
    state: &AppState,
    db: &Mutex<Database>,
    source: &SyncSourceDto,
    add_new: bool,
    progress: &dyn chess_db::Progress,
) -> Result<(String, bool), NetError> {
    let SyncSourceDto::ChessBase { user, database, name } = source else {
        unreachable!("a ChessBase source")
    };
    let id = database.parse().map_err(|_| NetError::NoSuchCloudDb)?;
    let open = || state.open_games(db);
    let sent = in_session(state, Some(user), progress, |s| send::send(s, id, db, add_new, &open, progress))?;
    for p in &sent.problems {
        log::warn!("Sending to ChessBase cloud, {name}: {p}");
    }
    if sent.cancelled {
        return Err(NetError::Cancelled);
    }
    Ok((format!("{name}: {}", describe_sent(&sent)), sent.problems.is_empty()))
}

/// The cloud databases the open database is a copy of, and its path.
fn cloud_sources(state: &AppState, handle: u32) -> AppResult<(PathBuf, Vec<SyncSourceDto>)> {
    let path = state.list_path(handle).ok_or_else(|| AppError::not_found(format!("database {handle}")))?;
    let settings = state.settings.lock().expect("settings lock");
    let mut sources = settings.synced(&path).map(|s| s.sources.clone()).unwrap_or_default();
    sources.retain(|s| matches!(s, SyncSourceDto::ChessBase { .. }));
    drop(settings);
    Ok((path, sources))
}

/// How many games here aren't in ChessBase as they are, by the last update.
#[tauri::command]
pub async fn chessbase_unsent(app: AppHandle, handle: u32) -> AppResult<ChessBaseUnsentDto> {
    blocking(move || {
        let state = app.state::<AppState>();
        let db = state.db(handle)?;
        let (_, sources) = cloud_sources(&state, handle)?;
        let one = sources.len() == 1;
        let mut unsent = ChessBaseUnsentDto { new: one.then_some(0), edited: 0 };
        for source in &sources {
            let SyncSourceDto::ChessBase { database, .. } = source else { continue };
            let id = database.parse().map_err(|_| NetError::NoSuchCloudDb)?;
            let (new, edited) = send::count(id, &db, one)?;
            unsent.new = unsent.new.map(|n| n + new as u32);
            unsent.edited += edited as u32;
        }
        Ok(unsent)
    })
    .await
}

/// Sends the open database's changes to its cloud databases, as a job: the
/// games edited here, and the new ones if it's a copy of just one.
#[tauri::command]
pub async fn chessbase_send(app: AppHandle, state: State<'_, AppState>, handle: u32) -> AppResult<u64> {
    let db = state.db(handle)?;
    let (path, sources) = cloud_sources(&state, handle)?;
    if sources.is_empty() {
        return Err(AppError::invalid("This database isn't a copy of a ChessBase cloud database"));
    }
    let label = "Sending to ChessBase".to_owned();
    let slot = claim_download(&app, &label)?;
    Ok(state.jobs.spawn("chessbase", label, move |ctx| {
        let _slot = slot;
        send_all(&app.state::<AppState>(), &db, &path, &sources, ctx)
    }))
}

/// Makes a new cloud database of the open one, which is its copy from then
/// on, as a job.
#[tauri::command]
pub async fn chessbase_upload(
    app: AppHandle,
    state: State<'_, AppState>,
    handle: u32,
    name: String,
    auto: bool,
) -> AppResult<u64> {
    let db = state.db(handle)?;
    let path = state.list_path(handle).ok_or_else(|| AppError::not_found(format!("database {handle}")))?;
    if state.settings.lock().expect("settings lock").synced(&path).is_some_and(|s| !s.sources.is_empty()) {
        return Err(AppError::invalid("This database gets its games from somewhere else already"));
    }
    let label = "Sending to ChessBase".to_owned();
    let slot = claim_download(&app, &label)?;
    Ok(state.jobs.spawn("chessbase", label, move |ctx| {
        let _slot = slot;
        let state = app.state::<AppState>();
        let made = in_session(&state, None, ctx, |s| Ok((s.user().to_owned(), s.create_database(&name)?)));
        let (user, d) = made.map_err(|e| match e {
            NetError::Cancelled => JobError::Cancelled,
            e => JobError::failed(e.to_string()),
        })?;
        let source = SyncSourceDto::ChessBase { user, database: d.id.to_string(), name: d.name };
        // Whatever happens next, it's known which one it is: Send goes on.
        state.update_settings(|s| {
            s.set_sources(&path, vec![source.clone()], auto, None, LimitPolicyDto::default());
        });
        send_all(&state, &db, &path, &[source], ctx)
    }))
}

fn send_all(
    state: &AppState,
    db: &Mutex<Database>,
    path: &Path,
    sources: &[SyncSourceDto],
    ctx: &JobContext,
) -> Result<String, JobError> {
    let (mut said, mut all_went) = (Vec::new(), true);
    for (n, source) in sources.iter().enumerate() {
        let share = Share { ctx, before: n as u64, of: sources.len() as u64 };
        match send_source(state, db, source, sources.len() == 1, &share) {
            Ok((words, went)) => {
                all_went &= went;
                said.push(words);
            }
            Err(NetError::Cancelled) => {
                note(state, path, "Cancelled while sending: Send goes on from there".into(), true);
                return Err(JobError::Cancelled);
            }
            Err(e) => {
                all_went = false;
                said.push(format!("{}: {e}", source.describe()));
            }
        }
    }
    let message = said.join("; ");
    note(state, path, message.clone(), !all_went);
    if all_went { Ok(message) } else { Err(JobError::failed(message)) }
}

/// `name` as a file name on any system.
fn file_name(name: &str) -> String {
    let bad = |c: char| c.is_control() || r#"/\:*?"<>|"#.contains(c);
    let name: String = name.chars().map(|c| if bad(c) { '_' } else { c }).collect();
    // File systems take 255 bytes; some goes to a number and `.chessdb`.
    let end = (0..=name.len().min(150)).rev().find(|&i| name.is_char_boundary(i)).unwrap_or(0);
    let name = &name[..end];
    let name = name.trim().trim_matches('.').trim();
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    match (name.is_empty(), device) {
        (true, _) => "ChessBase database".to_owned(),
        (_, true) => format!("{name}_"),
        _ => name.to_owned(),
    }
}

/// Where a copy of `sources` named `name` goes in `folder`: the database an
/// earlier download of them left off in, else a name nothing has yet.
fn place(state: &AppState, folder: &Path, name: &str, sources: &[SyncSourceDto]) -> PathBuf {
    let name = file_name(name);
    let settings = state.settings.lock().expect("settings lock");
    for n in 1.. {
        let file = if n == 1 { format!("{name}.chessdb") } else { format!("{name} {n}.chessdb") };
        let path = folder.join(file);
        if !path.exists() {
            return path;
        }
        let canonical = dunce::canonicalize(&path).unwrap_or_else(|_| path.clone());
        let same = |d: &DbSyncDto| {
            d.sources.len() == sources.len() && d.sources.iter().all(|s| sources.iter().any(|t| t.same(s)))
        };
        if settings.synced(&canonical).is_some_and(same) {
            return path;
        }
    }
    unreachable!("some number is free")
}

/// A share of a job's progress: one of `of` downloads.
struct Share<'a> {
    ctx: &'a JobContext,
    before: u64,
    of: u64,
}

impl chess_db::Progress for Share<'_> {
    fn report(&self, done: u64, total: u64) {
        let part = (done.min(total) * 1000).checked_div(total).unwrap_or(0);
        chess_db::Progress::report(self.ctx, self.before * 1000 + part, self.of * 1000);
    }
    fn is_cancelled(&self) -> bool {
        self.ctx.check_cancelled().is_err()
    }
}

/// Copies cloud databases into new databases in `folder` as one job: one
/// for each, or all of them in one named `together`. Cancelled or broken
/// off, what came stays, and the same download goes on from there.
#[tauri::command]
pub async fn chessbase_download(
    app: AppHandle,
    state: State<'_, AppState>,
    picks: Vec<CloudPickDto>,
    folder: String,
    together: Option<String>,
    auto: bool,
) -> AppResult<u64> {
    if picks.is_empty() {
        return Err(AppError::invalid("Pick at least one database"));
    }
    let user = login::account(&state).user.ok_or(NetError::ChessBaseLoginExpired)?;
    let source = |p: &CloudPickDto| SyncSourceDto::ChessBase {
        user: user.clone(),
        database: p.id.clone(),
        name: p.name.clone(),
    };
    let copies: Vec<(String, Vec<SyncSourceDto>)> = match together {
        Some(name) => vec![(name, picks.iter().map(source).collect())],
        None => picks.iter().map(|p| (p.name.clone(), vec![source(p)])).collect(),
    };
    let folder = PathBuf::from(folder);
    if !folder.is_absolute() {
        return Err(AppError::invalid("Your Documents folder can't be found, so there's nowhere to save"));
    }
    let label = "Downloading from ChessBase".to_owned();
    let slot = claim_download(&app, &label)?;
    Ok(state.jobs.spawn("chessbase", label, move |ctx| {
        let _slot = slot;
        let state = app.state::<AppState>();
        std::fs::create_dir_all(&folder)
            .map_err(|e| JobError::failed(format!("couldn't make the folder {}: {e}", folder.display())))?;
        let of = picks.len() as u64;
        let (mut said, mut failed, mut before) = (Vec::new(), false, 0);
        for (name, sources) in copies {
            ctx.check_cancelled()?;
            let path = place(&state, &folder, &name, &sources);
            let db = match state.db_at(&path, true) {
                Ok((db, _)) => db,
                Err(e) => {
                    failed = true;
                    before += sources.len() as u64;
                    said.push(format!("{name}: {}", e.message));
                    continue;
                }
            };
            let path = dunce::canonicalize(&path).unwrap_or(path);
            state.update_settings(|s| {
                s.set_sources(&path, sources.clone(), auto, None, LimitPolicyDto::default());
                s.remember_database(&path);
            });
            let mut words = Vec::new();
            let mut all_in = true;
            for source in &sources {
                let share = Share { ctx, before, of };
                before += 1;
                match update_source(&state, &db, source, &share) {
                    Ok(w) => words.push(w),
                    Err(NetError::Cancelled) => {
                        note(&state, &path, "Cancelled: Update goes on from there".into(), true);
                        return Err(JobError::Cancelled);
                    }
                    Err(e) => {
                        all_in = false;
                        words.push(format!("{}: {e}", source.describe()));
                    }
                }
            }
            failed |= !all_in;
            let words = words.join("; ");
            note(&state, &path, words.clone(), !all_in);
            said.push(words);
            if !all_in && login::account(&state).user.is_none() {
                break; // the others would say the same
            }
        }
        let message = said.join("; ");
        if failed { Err(JobError::failed(message)) } else { Ok(message) }
    }))
}

/// Notes how the last update of the database at `path` went.
fn note(state: &AppState, path: &Path, result: String, failed: bool) {
    state.update_settings(|s| {
        if s.synced(path).is_some() {
            let sync = s.synced_mut(path);
            sync.last_update = Some(chess_net::time::now_ms());
            sync.last_result = Some(result);
            sync.last_failed = failed;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloud_names_become_file_names() {
        assert_eq!(file_name("Partidas modelo reti"), "Partidas modelo reti");
        assert_eq!(file_name("../a:b?"), "_a_b_");
        assert_eq!(file_name(" .. "), "ChessBase database");
        assert_eq!(file_name("con"), "con_");
        assert_eq!(file_name("Com1.x"), "Com1.x_");
        assert_eq!(file_name("Combo"), "Combo");
        let long = file_name(&"棋".repeat(120));
        assert!(long.len() <= 150 && long.chars().all(|c| c == '棋'));
    }

    #[test]
    fn a_download_goes_on_in_its_own_database_only() {
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        let source = |id: &str| SyncSourceDto::ChessBase {
            user: "T".into(),
            database: id.into(),
            name: "Openings".into(),
        };
        let first = place(&state, dir.path(), "Openings", &[source("1")]);
        assert_eq!(first, dir.path().join("Openings.chessdb"));
        drop(Database::create(&first).unwrap());
        // Something else with that name is never written into.
        assert_eq!(
            place(&state, dir.path(), "Openings", &[source("1")]),
            dir.path().join("Openings 2.chessdb")
        );
        let canonical = dunce::canonicalize(&first).unwrap();
        state.update_settings(|s| {
            s.set_sources(&canonical, vec![source("1")], true, None, LimitPolicyDto::Stop)
        });
        assert_eq!(place(&state, dir.path(), "Openings", &[source("1")]), first);
        assert_eq!(
            place(&state, dir.path(), "Openings", &[source("2")]),
            dir.path().join("Openings 2.chessdb")
        );
    }

    #[test]
    fn an_update_is_said_in_words() {
        let u = Update { added: 1, updated: 2, gone: 1, ..Update::default() };
        assert_eq!(describe(&u), "1 new game, 2 updated, 1 deleted in ChessBase (kept here)");
        assert_eq!(describe(&Update::default()), "nothing new");
        let mut s = Sent { added: 2, changed: 1, ..Sent::default() };
        assert_eq!(describe_sent(&s), "sent 2 new games, sent 1 edited here");
        (s.added, s.changed) = (0, 0);
        s.problems = vec!["A – B: why".into(), "C – D: why".into(), "E – F: why".into()];
        assert_eq!(describe_sent(&s), "nothing sent, not sent: A – B: why | C – D: why (and 1 more)");
    }
}
