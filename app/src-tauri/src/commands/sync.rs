//! Databases kept up to date (NET-01, IO-10, NET-03): choosing where a
//! database's games come from, and the update that brings the new ones
//! in as one job. Also the sign-in to the self-hosted server.

use std::path::Path;
use std::sync::Mutex;

use chess_db::{Database, GameId};
use chess_jobs::{JobContext, JobError};
use chess_net::server::{self, CopyMark, CopySource, LocalEdit};
use chess_net::study::{self, StudyRef};
use chess_net::{NetError, Period, Request};
use tauri::{AppHandle, Manager, State};

use crate::commands::db::{thousands, to_job_error};
use crate::commands::online::claim_download;
use crate::dto::sync::{
    DbSyncDto, LimitPolicyDto, OutgoingDto, ServerAccountDto, ServerDbDto, SyncSourceDto, SyncWayDto,
};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::AppState;

fn internal(e: impl ToString) -> AppError {
    AppError::new(crate::error::ErrorCode::Internal, e.to_string())
}

// ---- The server sign-in ------------------------------------------------------

#[tauri::command]
pub async fn server_account(state: State<'_, AppState>) -> AppResult<ServerAccountDto> {
    Ok(crate::server_login::account(&state))
}

/// Signs in to the server at `url` with a username and password, which are
/// used once: the app keeps the API token the server makes for this computer.
#[tauri::command]
pub async fn server_sign_in(
    app: AppHandle,
    url: String,
    username: String,
    password: String,
) -> AppResult<ServerAccountDto> {
    let url = server::server_url(&url)?;
    let name = crate::server_login::token_name();
    let user = username.trim().to_owned();
    let signed = {
        let app = app.clone();
        tauri::async_runtime::spawn_blocking(move || {
            let state = app.state::<AppState>();
            server::sign_in(state.server.client(), &url, &user, &password, &name).map(|s| (url, s))
        })
        .await
        .map_err(internal)??
    };
    let state = app.state::<AppState>();
    let (url, signed) = signed;
    let (_, replaced) = crate::server_login::keep(&state, &url, signed);
    if let Some(old) = replaced {
        crate::server_login::revoke_in_background(state.server.client(), old);
    }
    Ok(crate::server_login::account(&state))
}

/// Signs out: the app forgets the token, and the server revokes it.
#[tauri::command]
pub async fn server_sign_out(app: AppHandle) -> AppResult<ServerAccountDto> {
    let state = app.state::<AppState>();
    if let Some(old) = crate::server_login::forget(&state) {
        crate::server_login::revoke_in_background(state.server.client(), old);
    }
    Ok(crate::server_login::account(&state))
}

/// The databases the signed-in account may read on the server.
#[tauri::command]
pub async fn server_databases(app: AppHandle) -> AppResult<Vec<ServerDbDto>> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let login = crate::server_login::login(&state)?
            .ok_or_else(|| AppError::invalid("Sign in to the server first"))?;
        match server::databases(state.server.client(), &login.url, &login.token) {
            Ok(list) => Ok(list.into_iter().map(ServerDbDto::from).collect()),
            Err(e) => {
                if matches!(e, NetError::ServerSignInRejected) {
                    crate::server_login::forget_rejected(&state, &login.token);
                }
                Err(e.into())
            }
        }
    })
    .await
    .map_err(internal)?
}

// ---- Choosing the sources ----------------------------------------------------

/// A source as the app keeps it: a study's link read, a server's address
/// written one way, a username checked.
fn normalized(source: SyncSourceDto) -> AppResult<SyncSourceDto> {
    Ok(match source {
        SyncSourceDto::Player {
            site,
            username,
            speeds,
            rated_only,
            color,
            since,
            until,
            latest,
            reached,
        } => {
            let username = chess_net::check_username(&username)?.to_owned();
            if let (Some(from), Some(to)) = (since, until)
                && from > to
            {
                return Err(AppError::invalid("The first day is after the last day"));
            }
            if latest == Some(0) {
                return Err(AppError::invalid("The latest games is at least 1 game"));
            }
            SyncSourceDto::Player { site, username, speeds, rated_only, color, since, until, latest, reached }
        }
        SyncSourceDto::Study { study, chapter, name, last_modified } => {
            // The study field may hold a pasted link.
            let r = study::parse_study_link(&study)?;
            let chapter = chapter.or(r.chapter);
            SyncSourceDto::Study { study: r.study, chapter, name, last_modified }
        }
        SyncSourceDto::Server { url, username, database, name, next, epoch, seq } => SyncSourceDto::Server {
            url: server::server_url(&url)?,
            username,
            database,
            name,
            next,
            epoch,
            seq,
        },
        source @ SyncSourceDto::ChessBase { .. } => source,
    })
}

#[tauri::command]
pub async fn db_sync(state: State<'_, AppState>, handle: u32) -> AppResult<Option<DbSyncDto>> {
    let Some(path) = state.list_path(handle) else { return Ok(None) };
    Ok(state.settings.lock().expect("settings lock").synced(&path).cloned())
}

/// Sets where the database gets its games and whether it updates on its own
/// (no sources: it's no longer kept up to date). Sources it had keep how
/// far their updates got.
#[tauri::command]
pub async fn set_db_sync(
    state: State<'_, AppState>,
    handle: u32,
    sources: Vec<SyncSourceDto>,
    auto: bool,
    limit: Option<u32>,
    limit_policy: LimitPolicyDto,
) -> AppResult<Option<DbSyncDto>> {
    if limit == Some(0) {
        return Err(AppError::invalid("A limit is at least 1 game"));
    }
    let path = state.list_path(handle).ok_or_else(|| AppError::not_found(format!("database {handle}")))?;
    let sources = sources.into_iter().map(normalized).collect::<AppResult<Vec<_>>>()?;
    Ok(state.update_settings(|s| {
        s.set_sources(&path, sources, auto, limit, limit_policy);
        s.synced(&path).cloned()
    }))
}

// ---- The update --------------------------------------------------------------

/// What one source's update did, for the notice.
struct Outcome {
    text: String,
    failed: bool,
}

fn games(n: u64) -> String {
    if n == 1 { "1 new game".to_owned() } else { format!("{} new games", thousands(n)) }
}

/// Brings a player's new games in.
fn update_player(
    state: &AppState,
    db: &Mutex<Database>,
    path: &Path,
    source: &SyncSourceDto,
    max_games: Option<u64>,
    newest: Option<u64>,
    ctx: &JobContext,
) -> Result<(SyncSourceDto, u64), NetError> {
    let SyncSourceDto::Player { site, username, speeds, rated_only, color, since, until, latest, reached } =
        source
    else {
        unreachable!("a player's source")
    };
    // From where the last update got to, or the first day asked for.
    let from = match (reached, since) {
        (Some(a), Some(b)) => Some(*a.max(b)),
        (a, b) => a.or(*b),
    };
    // A first update that only wants the newest games asks for them first
    // (a download of the whole account would be wasted); later ones go on
    // from where it got to.
    let cap = match (reached, latest.map(u64::from), newest) {
        (None, Some(a), Some(b)) => Some(a.min(b)),
        (None, a, b) => a.or(b),
        _ => None,
    };
    let latest_first = cap.is_some();
    let max_games = match (max_games, cap) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    };
    let req = Request {
        site: (*site).into(),
        username: username.clone(),
        speeds: crate::dto::speeds_of(speeds),
        rated_only: *rated_only,
        period: from.map_or(Period::All, Period::Since),
        until: *until,
        color: color.map(Into::into),
        max_games,
        latest_first,
    };
    let own = match req.site {
        chess_net::Site::Lichess => crate::lichess::login_of(state, username).unwrap_or_else(|e| {
            log::warn!("updating {username}'s games without the Lichess login: {e}");
            None
        }),
        chess_net::Site::ChessCom => None,
    };
    let token = own.as_ref().map(|l| l.token.clone());
    let client = match own {
        Some(l) => crate::commands::online::client().clone().with_lichess_login(&l.username, l.token),
        None => crate::commands::online::client().clone(),
    };
    let s = chess_net::download_into(&client, db, &req, ctx);
    if let Some(token) = &token
        && client.lichess_login_rejected()
    {
        crate::lichess::forget_rejected(state, token);
    }
    let s = s?;
    let mut next = source.clone();
    // Oldest first, what came is a run from where it started; newest first
    // it's the newest games alone, so a download that broke off keeps its
    // mark where it was (the next one asks again, and the games it has
    // are skipped).
    let whole = !latest_first || (s.stopped.is_none() && !s.cancelled);
    if let (SyncSourceDto::Player { reached, .. }, Some(covered), true) = (&mut next, s.covered, whole) {
        *reached = Some(reached.map_or(covered, |r| r.max(covered)));
    }
    state.update_settings(|st| st.note_source(path, &next));
    if let Some(e) = s.stopped {
        return Err(e);
    }
    if s.cancelled {
        return Err(NetError::Cancelled);
    }
    Ok((next, s.import.imported))
}

/// Brings a study's new chapters in.
fn update_study(
    state: &AppState,
    db: &Mutex<Database>,
    path: &Path,
    source: &SyncSourceDto,
    ctx: &JobContext,
) -> Result<(SyncSourceDto, u64), NetError> {
    let SyncSourceDto::Study { study, chapter, last_modified, .. } = source else {
        unreachable!("a study's source")
    };
    let link = StudyRef { study: study.clone(), chapter: chapter.clone() };
    let login = crate::lichess::login(state).ok().flatten();
    let token = login.as_ref().map(|l| &l.token);
    let client = state.lichess.client();
    let done = study::refresh_study_into(client, db, &link, token, last_modified.as_deref(), ctx);
    if matches!(done, Err(NetError::TokenRejected))
        && let Some(l) = &login
    {
        crate::lichess::forget_rejected(state, &l.token);
    }
    let done = done?;
    let mut next = source.clone();
    if let SyncSourceDto::Study { last_modified, .. } = &mut next {
        *last_modified = done.last_modified;
    }
    let imported = done.import.as_ref().map_or(0, |i| i.import.imported);
    state.update_settings(|st| st.note_source(path, &next));
    if done.import.is_some_and(|i| i.cancelled) {
        return Err(NetError::Cancelled);
    }
    Ok((next, imported))
}

/// Notes games of a database edited here (saved, deleted or restored), if
/// it's a copy of a server database: the next update sends them back.
/// Called before the change is written, so an update running meanwhile
/// leaves the game as it is here rather than overwrite the edit.
pub(crate) fn note_local_edits(state: &AppState, handle: u32, ids: &[GameId]) {
    let Some(path) = state.list_path(handle) else { return };
    let Ok(db) = state.db(handle) else { return };
    note_local_edits_at(state, &path, &db, ids);
}

/// [`note_local_edits`] for a database that may not be in the list.
pub(crate) fn note_local_edits_at(state: &AppState, path: &Path, db: &Mutex<Database>, ids: &[GameId]) {
    note_local_edits_in(state, path, &mut db.lock().expect("db lock"), ids);
}

/// [`note_local_edits_at`] under the lock the change is then written in, so
/// no compaction makes `ids` other games in between.
pub(crate) fn note_local_edits_in(state: &AppState, path: &Path, db: &mut Database, ids: &[GameId]) {
    if state.settings.lock().expect("settings lock").server_copy_of(path).is_none() {
        return;
    }
    let uids: Vec<String> =
        ids.iter().filter_map(|&id| db.origin(id).ok().flatten()).map(|u| u.to_string()).collect();
    if !uids.is_empty() {
        state.update_settings(|s| s.note_local_edits(path, &uids));
    }
}

fn counted(n: u64, one: &str, many: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{} {many}", thousands(n)) }
}

/// The games made in the copy of a server database at `path` that the
/// server doesn't have. (Added before the copy took its first game, they
/// are only new there if the server's database was empty.)
fn new_for_server(db: &Mutex<Database>, next: Option<u32>) -> Result<Vec<chess_db::GameUid>, NetError> {
    Ok(db.lock().expect("db lock").games_without_origin(next == Some(0))?)
}

/// Sends the games made here to a server database (the last step of an
/// update, so that what was edited on both sides, now kept here as a new
/// game, goes too).
fn send_new_to_server(
    state: &AppState,
    db: &Mutex<Database>,
    path: &Path,
    src: CopySource<'_>,
    next: Option<u32>,
    ctx: &JobContext,
    notes: &mut Vec<String>,
) -> Result<(), NetError> {
    let new = new_for_server(db, next)?;
    if new.is_empty() {
        return Ok(());
    }
    // Noted before the first goes: a crash leaves the note.
    state.update_settings(|s| s.note_server_copy(path, |d| d.adding = true));
    let pushed = server::push_new(state.server.client(), src, db, &new, ctx);
    let unsure = pushed.as_ref().map_or(true, |p| p.unsure);
    let read_only = pushed.as_ref().is_ok_and(|p| p.read_only);
    state.update_settings(|s| {
        s.note_server_copy(path, |d| (d.adding, d.read_only) = (unsure, read_only));
        if let Ok(p) = &pushed {
            let edited: Vec<String> = p.edited.iter().map(|u| u.to_string()).collect();
            s.note_local_edits(path, &edited);
        }
    });
    let pushed = pushed?;
    if pushed.sent > 0 {
        notes.push(format!("{} sent", counted(pushed.sent, "game made here", "games made here")));
    }
    if pushed.read_only {
        let n = counted(new.len() as u64, "game made here", "games made here");
        notes.push(format!("{n} not sent: you may only read this database"));
    }
    if let Some(first) = pushed.refused.first() {
        let n = counted(pushed.refused.len() as u64, "game", "games");
        notes.push(format!("{n} not taken by the server ({first})"));
    }
    if pushed.cancelled {
        return Err(NetError::Cancelled);
    }
    pushed.stopped.map_or(Ok(()), Err)
}

/// Sends the games edited here back to a server database, brings the games
/// changed and added there in, and sends the games made here, as `way`
/// says. What else happened, besides the new games, goes in `notes`.
fn update_server(
    state: &AppState,
    db: &Mutex<Database>,
    path: &Path,
    source: &SyncSourceDto,
    way: SyncWayDto,
    ctx: &JobContext,
    notes: &mut Vec<String>,
) -> Result<(SyncSourceDto, u64), NetError> {
    let SyncSourceDto::Server { url, username, database, next, epoch, seq, .. } = source else {
        unreachable!("a server's source")
    };
    let login = crate::server_login::login(state)
        .map_err(|e| NetError::ServerBadData { server: url.clone(), reason: e.message })?
        .filter(|l| l.url == *url && l.username.eq_ignore_ascii_case(username))
        .ok_or(NetError::ServerSignInRejected)?;
    let rejected = |e: &NetError| {
        if matches!(e, NetError::ServerSignInRejected) {
            crate::server_login::forget_rejected(state, &login.token);
        }
    };
    let src = CopySource { url, token: &login.token, id: database };

    // The edits made here first: an update would otherwise leave them as
    // they are (they wait) but go past the server's changes to them.
    let edits: Vec<LocalEdit> = state
        .settings
        .lock()
        .expect("settings lock")
        .pending_edits(path, url, database)
        .into_iter()
        .filter_map(|e| Some(LocalEdit { uid: e.uid.parse().ok()?, base_seq: e.base_seq }))
        .collect();
    if !edits.is_empty() && way != SyncWayDto::Pull {
        let pushed = server::push_edits(state.server.client(), src, db, &edits)?;
        let done: Vec<String> = pushed.done.iter().map(|u| u.to_string()).collect();
        state.update_settings(|s| s.drop_pending(path, url, database, &done));
        if pushed.sent > 0 {
            notes.push(format!("{} sent", counted(pushed.sent, "edited game", "edited games")));
        }
        if pushed.kept_as_new > 0 {
            notes.push(format!(
                "{} changed on the server too, or can't be changed there: each edit was kept as a new game here",
                counted(pushed.kept_as_new, "edited game", "edited games")
            ));
        }
        if let Some(e) = pushed.stopped {
            rejected(&e);
            if matches!(e, NetError::ServerSignInRejected | NetError::NoSuchServerDb) {
                return Err(e);
            }
            let left = edits.len() - pushed.done.len();
            notes.push(format!("{} not sent yet ({e})", counted(left as u64, "edited game", "edited games")));
        }
    }

    let from = match (next, epoch) {
        (Some(next), Some(epoch)) => Some(CopyMark { next: *next, epoch: *epoch, seq: *seq }),
        _ => None,
    };
    // Edits and new games go back only from a copy of just one database.
    let copy_of_one = {
        let settings = state.settings.lock().expect("settings lock");
        settings.synced(path).is_some_and(|s| s.sources.len() == 1)
    };
    let adding = |state: &AppState| {
        state.settings.lock().expect("settings lock").synced_db(path).is_some_and(|d| d.adding)
    };
    if let Some(mark) = from
        && adding(state)
    {
        let new = new_for_server(db, *next)?;
        server::find_lost(state.server.client(), src, mark, db, &new).inspect_err(&rejected)?;
        state.update_settings(|s| s.note_server_copy(path, |d| d.adding = false));
    }
    if !way.pulls() {
        if from.is_none() {
            notes.push("nothing sent: the copy isn't made yet, use Update".to_owned());
            return Ok((source.clone(), 0));
        }
        if copy_of_one {
            send_new_to_server(state, db, path, src, *next, ctx, notes).inspect_err(&rejected)?;
        }
        return Ok((source.clone(), 0));
    }
    let mut latest = source.clone();
    let waiting = |uid: chess_db::GameUid| {
        let uid = uid.to_string();
        state
            .settings
            .lock()
            .expect("settings lock")
            .pending_edits(path, url, database)
            .iter()
            .any(|e| e.uid == uid)
    };
    let result = server::copy_into(state.server.client(), src, from, db, ctx, &waiting, &mut |m| {
        if let SyncSourceDto::Server { next, epoch, seq, .. } = &mut latest {
            (*next, *epoch, *seq) = (Some(m.next), Some(m.epoch), m.seq);
        }
        state.update_settings(|st| st.note_source(path, &latest));
    });
    if let Err(e) = &result {
        rejected(e);
    }
    let copy = result?;
    if copy.changed > 0 {
        notes.push(format!("{} on the server", counted(copy.changed, "game changed", "games changed")));
    }
    if copy.kept > 0 {
        notes.push(format!(
            "{} on the server kept as edited here, to send",
            counted(copy.kept, "game changed", "games changed")
        ));
    }
    if let Some(e) = copy.stopped {
        return Err(e);
    }
    if copy.cancelled {
        return Err(NetError::Cancelled);
    }
    if way.pushes() && copy_of_one {
        let next = Some(copy.reached.next);
        send_new_to_server(state, db, path, src, next, ctx, notes).inspect_err(&rejected)?;
    }
    Ok((latest, copy.import.imported))
}

/// Updates every source of the database in order, noting after each how
/// far it got. A source that fails doesn't stop the others.
fn run_update(
    state: &AppState,
    db: &Mutex<Database>,
    path: &Path,
    sync: &DbSyncDto,
    way: SyncWayDto,
    ctx: &JobContext,
) -> Result<Vec<Outcome>, JobError> {
    let mut out = Vec::new();
    // The limit counts every live game the database has (whatever brought
    // it), and is for databases with players' games.
    let limit = sync.limit.filter(|_| sync.sources.iter().any(|s| matches!(s, SyncSourceDto::Player { .. })));
    for source in &sync.sources {
        ctx.check_cancelled()?;
        if !way.pulls() && !source.takes_changes() {
            continue;
        }
        let what = source.describe();
        let mut room = None;
        // Over a limit that keeps the latest, no source needs more than that many.
        let newest = limit.filter(|_| sync.limit_policy == LimitPolicyDto::KeepLatest).map(u64::from);
        if let (Some(limit), LimitPolicyDto::Stop, SyncSourceDto::Player { .. }) =
            (limit, sync.limit_policy, source)
        {
            let live = live_count(db).map_err(to_job_error)?;
            if live >= limit {
                out.push(Outcome {
                    text: format!(
                        "{what} not updated: the database has its {} games",
                        thousands(limit.into())
                    ),
                    failed: false,
                });
                continue;
            }
            room = Some(u64::from(limit - live));
        }
        if let SyncSourceDto::ChessBase { .. } = source {
            // It also changes games, so it says more than how many are new.
            use crate::commands::chessbase::{send_source, update_source};
            let done = if way.pushes() {
                send_source(state, db, source, sync.sources.len() == 1, ctx)
            } else {
                update_source(state, db, source, ctx).map(|text| (text, true))
            };
            out.push(match done {
                Ok((text, all_went)) => Outcome { text, failed: !all_went },
                Err(NetError::Cancelled) => return Err(JobError::Cancelled),
                Err(NetError::Db(e)) => return Err(to_job_error(e)),
                Err(e) => Outcome { text: format!("{what}: {e}"), failed: true },
            });
            continue;
        }
        let mut notes = Vec::new();
        let result = match source {
            SyncSourceDto::Player { .. } => update_player(state, db, path, source, room, newest, ctx),
            SyncSourceDto::Study { .. } => update_study(state, db, path, source, ctx),
            SyncSourceDto::Server { .. } => update_server(state, db, path, source, way, ctx, &mut notes),
            SyncSourceDto::ChessBase { .. } => unreachable!("done above"),
        };
        let notes: String = notes.iter().map(|n| format!(", {n}")).collect();
        out.push(match result {
            Ok(_) if !way.pulls() => {
                let sent = if notes.is_empty() { "nothing to send" } else { &notes[2..] };
                Outcome { text: format!("{what}: {sent}"), failed: false }
            }
            Ok((_, 0)) => Outcome { text: format!("no new games from {what}{notes}"), failed: false },
            Ok((_, n)) => Outcome { text: format!("{} from {what}{notes}", games(n)), failed: false },
            Err(NetError::Cancelled) => return Err(JobError::Cancelled),
            Err(NetError::Db(e)) => return Err(to_job_error(e)),
            Err(e) => Outcome { text: format!("{what}: {e}{notes}"), failed: true },
        });
    }
    if let Some(limit) = limit.filter(|_| way.pulls()) {
        let thousands = |n: u32| thousands(n.into());
        match sync.limit_policy {
            LimitPolicyDto::KeepLatest => {
                let trimmed = trim_oldest(db, limit, ctx).map_err(to_job_error)?;
                if trimmed > 0 {
                    out.push(Outcome {
                        text: format!(
                            "the {} oldest games over the limit of {} were marked as deleted (Compact the database to free the space)",
                            thousands(trimmed),
                            thousands(limit)
                        ),
                        failed: false,
                    });
                }
            }
            LimitPolicyDto::Stop if live_count(db).map_err(to_job_error)? >= limit => out.push(Outcome {
                text: format!(
                    "the database has its limit of {} games: it stops updating until the limit is raised or games are removed",
                    thousands(limit)
                ),
                failed: false,
            }),
            LimitPolicyDto::Stop => {}
        }
    }
    Ok(out)
}

/// The games in the database, not counting those marked as deleted.
fn live_count(db: &Mutex<Database>) -> Result<u32, chess_db::DbError> {
    let mut db = db.lock().expect("db lock");
    Ok(db.game_stats()?.iter().filter(|g| !g.deleted).count() as u32)
}

/// Marks the oldest games (by date, then as they came) over `limit` as
/// deleted; how many.
fn trim_oldest(
    db: &Mutex<Database>,
    limit: u32,
    progress: &dyn chess_db::Progress,
) -> Result<u32, chess_db::DbError> {
    use chess_db::{SortKey, SortSpec, ensure_sort};
    let order = ensure_sort(db, SortSpec::new(SortKey::Date, false), progress)?;
    let mut db = db.lock().expect("db lock");
    let deleted: Vec<bool> = db.game_stats()?.iter().map(|g| g.deleted).collect();
    let live: Vec<chess_db::GameId> =
        order.iter().copied().filter(|&id| !deleted.get(id as usize).copied().unwrap_or(false)).collect();
    let over = live.len().saturating_sub(limit as usize);
    if over > 0 {
        db.set_deleted_many(&live[..over], true)?;
    }
    Ok(over as u32)
}

/// What a push would send, over the database's sources and the study it's
/// linked to, by the last sync.
#[tauri::command]
pub async fn sync_outgoing(app: AppHandle, handle: u32) -> AppResult<OutgoingDto> {
    tauri::async_runtime::spawn_blocking(move || outgoing(&app.state::<AppState>(), handle))
        .await
        .map_err(|e| AppError::new(ErrorCode::Internal, e.to_string()))?
}

fn outgoing(state: &AppState, handle: u32) -> AppResult<OutgoingDto> {
    let db = state.db(handle)?;
    let mut out = OutgoingDto::default();
    let mut add = |new: u32, edited: u32| {
        out.can_push = true;
        out.new += new;
        out.edited += edited;
    };
    if let Some(path) = state.list_path(handle) {
        // Copied out: nothing takes a database's lock holding the settings'.
        let copy = {
            let settings = state.settings.lock().expect("settings lock");
            settings.server_copy_of(&path).and_then(|(url, database, _)| {
                let d = settings.synced_db(&path).filter(|d| !d.read_only && d.sync.sources.len() == 1)?;
                let next = d.sync.sources.iter().find_map(|s| match s {
                    SyncSourceDto::Server { next, .. } => *next,
                    _ => None,
                });
                Some((next, settings.pending_edits(&path, &url, &database).len()))
            })
        };
        if let Some((next, edits)) = copy {
            add(new_for_server(&db, next)?.len() as u32, edits as u32);
        }
    }
    if let Some(u) = crate::commands::chessbase::unsent(state, handle)? {
        add(u.new.unwrap_or(0), u.edited);
    }
    if let Some((new, edited)) = chess_net::study::sync::unsent(&mut db.lock().expect("db lock"))? {
        add(new as u32, edited as u32);
    }
    Ok(out)
}

/// Updates the database from its sources as a job, one download at a time,
/// and sends them what changed here, as `way` says. Returns the job; its
/// message says what came and went. A database with no sources is an error.
#[tauri::command]
pub async fn sync_database(
    app: AppHandle,
    state: State<'_, AppState>,
    handle: u32,
    way: SyncWayDto,
) -> AppResult<u64> {
    let db = state.db(handle)?;
    let path = state.list_path(handle).ok_or_else(|| AppError::not_found(format!("database {handle}")))?;
    let sync = state
        .settings
        .lock()
        .expect("settings lock")
        .synced(&path)
        .cloned()
        .filter(|d| !d.sources.is_empty())
        .ok_or_else(|| AppError::invalid("This database has no sources to update from"))?;
    if !way.pulls() && !sync.sources.iter().any(SyncSourceDto::takes_changes) {
        return Err(AppError::invalid("This database's sources can't be sent changes"));
    }
    let label = if way.pulls() { "Updating the database" } else { "Sending changes" }.to_owned();
    let slot = claim_download(&app, &label)?;
    state.import_reports.lock().expect("import reports lock").remove(&handle);
    Ok(state.jobs.spawn("sync", label, move |ctx| {
        let _slot = slot;
        let state = app.state::<AppState>();
        let result = run_update(&state, &db, &path, &sync, way, ctx);
        let (message, failed) = match &result {
            Ok(outcomes) => {
                let failed = outcomes.iter().any(|o| o.failed);
                let text: Vec<_> = outcomes.iter().map(|o| o.text.as_str()).collect();
                let mut m = text.join("; ");
                if let Some(c) = m.get_mut(..1) {
                    c.make_ascii_uppercase();
                }
                (m, failed)
            }
            Err(JobError::Cancelled) => ("Cancelled".to_owned(), true),
            Err(e) => (e.to_string(), true),
        };
        let now = chess_net::time::now_ms();
        state.update_settings(|s| {
            if s.synced(&path).is_some() {
                let sync = s.synced_mut(&path);
                sync.last_update = Some(now);
                sync.last_result = Some(message.clone());
                sync.last_failed = failed;
            }
        });
        result?;
        if failed { Err(JobError::failed(message)) } else { Ok(message) }
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chess_db::{NoProgress, import_pgn};

    fn db_with(fixture: &str) -> (tempfile::TempDir, Mutex<Database>) {
        let dir = tempfile::tempdir().unwrap();
        let db = Mutex::new(Database::create(&dir.path().join("Sync")).unwrap());
        let file =
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../testdata/pgn").join(fixture);
        import_pgn(&db, &file, &NoProgress).unwrap();
        (dir, db)
    }

    /// The dates of the games not marked as deleted, in game order.
    fn live_dates(db: &Mutex<Database>) -> Vec<String> {
        let mut db = db.lock().unwrap();
        let gone: Vec<bool> = db.game_stats().unwrap().iter().map(|g| g.deleted).collect();
        (0..db.count()).filter(|&i| !gone[i as usize]).map(|i| db.row(i).unwrap().date).collect()
    }

    #[test]
    fn the_oldest_games_over_the_limit_are_marked_as_deleted() {
        let (_dir, db) = db_with("crosstable.pgn");
        let total = live_count(&db).unwrap();
        assert!(total > 4);
        let mut dates = live_dates(&db);
        dates.sort();
        // Nothing over the limit: nothing goes.
        assert_eq!(trim_oldest(&db, total, &NoProgress).unwrap(), 0);
        // A game already deleted doesn't count toward it.
        db.lock().unwrap().set_deleted_many(&[0], true).unwrap();
        assert_eq!(live_count(&db).unwrap(), total - 1);
        assert_eq!(trim_oldest(&db, total - 1, &NoProgress).unwrap(), 0);
        // Over it: the oldest by date go, and what's left is the newest.
        let left = trim_oldest(&db, 3, &NoProgress).unwrap();
        assert_eq!(left, total - 1 - 3);
        assert_eq!(live_count(&db).unwrap(), 3);
        let mut kept = live_dates(&db);
        kept.sort();
        assert_eq!(kept, dates[dates.len() - 3..], "the three newest dates");
        // Again: nothing more.
        assert_eq!(trim_oldest(&db, 3, &NoProgress).unwrap(), 0);
    }
}
