//! App updates (INF-05): a newer version found on the project's GitHub
//! releases, downloaded and installed by `tauri-plugin-updater`, so nobody
//! has to fetch installers by hand. The release workflow puts `latest.json`
//! on each release; `releases/latest` only follows published ones, so
//! publishing the draft is what offers a version to everyone.
//!
//! Three steps, each its own command: check, download (the app stays usable)
//! and install, which restarts the app and so refuses while another window or
//! a job is open. The library window drives them (`appUpdate.svelte.ts`).

use std::sync::Mutex;
use std::time::Duration;

use tauri::utils::platform::bundle_type;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::{Update, UpdaterExt};

use crate::dto::update::{AppUpdateDto, AppUpdateProgressDto};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::AppState;

/// Event carrying an [`AppUpdateProgressDto`] during the download.
const PROGRESS_EVENT: &str = "app-update";

const RELEASES: &str = "https://github.com/aysaac/chess_database_app/releases";

/// The label of the library's window, the one that updates the app.
const LIBRARY: &str = "main";

/// The newer version the last check found, and its installer once downloaded.
#[derive(Default)]
pub struct PendingUpdate(Mutex<Option<Found>>);

#[derive(Clone)]
struct Found {
    update: Update,
    installer: Option<Vec<u8>>,
}

/// Debug builds only: a stand-in for the releases (smoke runs), as the
/// address of its `latest.json`; its key is `CHESSDB_UPDATE_PUBKEY`.
fn stand_in() -> Option<String> {
    std::env::var("CHESSDB_UPDATE_URL").ok().filter(|_| cfg!(debug_assertions))
}

fn to_app(e: tauri_plugin_updater::Error) -> AppError {
    use tauri_plugin_updater::Error;
    log::warn!("app update: {e}");
    match e {
        Error::Reqwest(_) | Error::Network(_) => AppError::new(
            ErrorCode::Network,
            "Couldn't reach GitHub for the update. Check the connection and try again.",
        ),
        Error::ReleaseNotFound => AppError::new(
            ErrorCode::Network,
            "GitHub gave no update information. Try again later, or look at the releases page.",
        ),
        Error::TargetNotFound(_) | Error::TargetsNotFound(_) => AppError::new(
            ErrorCode::NotFound,
            "The new version has no installer for this kind of installation. Get it from the releases page.",
        ),
        e => AppError::new(
            ErrorCode::Internal,
            format!("The update failed: {e}. You can install the new version from the releases page."),
        ),
    }
}

fn updater(app: &AppHandle) -> AppResult<tauri_plugin_updater::Updater> {
    // No limit on the whole download, which can be slow; only on a server
    // that stops answering.
    let mut builder = app.updater_builder().configure_client(|client| {
        client.connect_timeout(Duration::from_secs(15)).read_timeout(Duration::from_secs(30))
    });
    if let Some(url) = stand_in() {
        let url = url.parse().map_err(|_| AppError::invalid("CHESSDB_UPDATE_URL isn't an address"))?;
        builder = builder
            .endpoints(vec![url])
            .map_err(to_app)?
            .pubkey(std::env::var("CHESSDB_UPDATE_PUBKEY").unwrap_or_default());
    }
    builder.build().map_err(to_app)
}

/// Whether this copy can update itself: it came from one of the installers
/// (the bundler writes which into the binary), of a build with the update key.
fn supported(app: &AppHandle) -> bool {
    let key = app.config().plugins.0.get("updater").and_then(|u| u.get("pubkey")).and_then(|k| k.as_str());
    stand_in().is_some() || (bundle_type().is_some() && key.is_some_and(|k| !k.is_empty()))
}

/// Looks for a newer version. A copy that can't update itself asks nobody.
#[tauri::command]
pub async fn app_update_check(app: AppHandle, pending: State<'_, PendingUpdate>) -> AppResult<AppUpdateDto> {
    let current = app.package_info().version.to_string();
    if !supported(&app) {
        return Ok(AppUpdateDto { current, supported: false, available: None });
    }
    let found = updater(&app)?.check().await.map_err(to_app)?;
    let available = found.as_ref().map(|u| u.version.clone());
    let mut pending = pending.0.lock().expect("pending update lock");
    // A second check keeps what's downloaded of the same version.
    if pending.as_ref().map(|p| &p.update.version) != available.as_ref() {
        *pending = found.map(|update| Found { update, installer: None });
    }
    Ok(AppUpdateDto { current, supported: true, available })
}

/// Downloads the version found and checks its signature. Progress comes as
/// `app-update` events.
#[tauri::command]
pub async fn app_update_download(app: AppHandle, pending: State<'_, PendingUpdate>) -> AppResult<()> {
    let found = pending.0.lock().expect("pending update lock").clone();
    let Some(Found { update, installer }) = found else {
        return Err(AppError::not_found("A newer version"));
    };
    if installer.is_some() {
        return Ok(());
    }
    let (mut done, mut told) = (0u64, 0u64);
    let bytes = update
        .download(
            |chunk, total| {
                done += chunk as u64;
                // Every half megabyte is enough for a progress bar.
                if done - told >= 512 * 1024 || Some(done) == total {
                    told = done;
                    let _ =
                        app.emit(PROGRESS_EVENT, AppUpdateProgressDto { done, total: total.unwrap_or(0) });
                }
            },
            || {},
        )
        .await
        .map_err(to_app)?;
    let mut pending = pending.0.lock().expect("pending update lock");
    if let Some(p) = pending.as_mut().filter(|p| p.update.version == update.version) {
        p.installer = Some(bytes);
    }
    Ok(())
}

/// Asks every window but the library's to close, as its close button does:
/// one with unsaved games asks about them, and may stay open.
#[tauri::command]
pub async fn app_update_close_windows(app: AppHandle) -> AppResult<()> {
    for (label, window) in app.webview_windows() {
        if label != LIBRARY
            && let Err(e) = window.close()
        {
            log::warn!("couldn't close {label}: {e}");
        }
    }
    Ok(())
}

/// Installs the downloaded version and starts it. Doesn't return when it
/// works. Refused while another window is open (its games may be unsaved) or
/// a job runs (an import would stop halfway).
#[tauri::command]
pub async fn app_update_install(
    app: AppHandle,
    state: State<'_, AppState>,
    pending: State<'_, PendingUpdate>,
) -> AppResult<()> {
    if app.webview_windows().keys().any(|label| label != LIBRARY) {
        return Err(AppError::invalid("Close the other windows first, then update."));
    }
    if let Some(job) = state.jobs.list().into_iter().find(|j| !j.state.is_finished()) {
        return Err(AppError::invalid(format!(
            "Wait for \"{}\" to finish (or cancel it), then update.",
            job.label
        )));
    }
    let found = pending.0.lock().expect("pending update lock").clone();
    let Some(Found { update, installer: Some(bytes) }) = found else {
        return Err(AppError::invalid("Download the new version first."));
    };
    log::info!("installing version {}", update.version);
    // On Windows this starts the installer and ends the app; the installer
    // starts the new version. On Linux it may wait for the user's password
    // (.deb, .rpm).
    tauri::async_runtime::spawn_blocking(move || update.install(bytes))
        .await
        .map_err(|e| AppError::new(ErrorCode::Internal, e.to_string()))?
        .map_err(to_app)?;
    app.restart()
}

/// Opens the release's page in the browser: what's new in the version found,
/// or the latest one's installers.
#[tauri::command]
pub async fn app_update_open_page(pending: State<'_, PendingUpdate>) -> AppResult<()> {
    let version = pending.0.lock().expect("pending update lock").as_ref().map(|p| p.update.version.clone());
    let url = match version {
        Some(version) => format!("{RELEASES}/tag/v{version}"),
        None => format!("{RELEASES}/latest"),
    };
    open::that_detached(&url)
        .map_err(|e| AppError::new(ErrorCode::Io, format!("Couldn't open the browser ({e}). Go to {url}")))
}
