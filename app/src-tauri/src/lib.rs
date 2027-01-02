//! Tauri shell: a thin command/event layer over the `chess-*` crates.
//! All state and logic live in Rust; the webview renders views and sends
//! user intents.

mod assist;
mod chessbase_login;
mod commands;
mod dto;
mod engines;
mod error;
mod explorer;
mod lichess;
mod play;
mod puzzles;
mod ratings;
mod server_login;
mod settings;
mod state;
mod training;
mod view;

use tauri::webview::PageLoadEvent;
use tauri::{Emitter, Manager};

use crate::dto::JobDto;
use crate::state::AppState;

/// Event carrying a [`JobDto`] whenever a background job changes.
pub const JOB_EVENT: &str = "job";

/// Lets smoke-test scripts report progress to the terminal.
#[tauri::command]
async fn dev_log(message: String) {
    log::info!("[smoke] {message}");
}

/// Debug builds only: evaluates the script named by `CHESSDB_SMOKE` once the
/// page has loaded, so the UI can be driven end to end without input tools.
fn run_smoke_script<R: tauri::Runtime>(webview: &tauri::Webview<R>) {
    if !cfg!(debug_assertions) {
        return;
    }
    let Some(path) = std::env::var_os("CHESSDB_SMOKE") else { return };
    match std::fs::read_to_string(&path) {
        Ok(script) => {
            if let Err(e) = webview.eval(&script) {
                log::warn!("smoke script failed to start: {e}");
            }
        }
        Err(e) => log::warn!("cannot read smoke script {}: {e}", path.to_string_lossy()),
    }
}

/// Release builds on Windows: turns off WebView2's browser shortcuts, which
/// Linux and macOS webviews don't have: F5/Ctrl+R reload the page (losing
/// what's on screen), Ctrl+P prints it, Ctrl+F in a text field opens a find
/// bar. The page still gets the keys, so the app's own Ctrl+F (flip) works.
/// Debug builds keep them: they include F12 and Ctrl+Shift+I for DevTools.
#[cfg(windows)]
fn disable_browser_shortcuts(window: &tauri::WebviewWindow) {
    if cfg!(debug_assertions) {
        return;
    }
    let result = window.with_webview(|webview| {
        use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Settings3;
        use windows_core::Interface;
        // SAFETY: COM calls on the webview's own controller, on the thread
        // `with_webview` runs us on.
        let done = unsafe {
            webview.controller().CoreWebView2().and_then(|core| core.Settings()).and_then(|settings| {
                settings.cast::<ICoreWebView2Settings3>()?.SetAreBrowserAcceleratorKeysEnabled(false)
            })
        };
        if let Err(e) = done {
            log::warn!("couldn't turn off the browser shortcuts: {e}");
        }
    });
    if let Err(e) = result {
        log::warn!("couldn't reach the webview: {e}");
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_log::Builder::new().level(log::LevelFilter::Info).build())
        .plugin(tauri_plugin_dialog::init())
        // Board images (QOL-06) are put on the clipboard, and the ribbon's
        // paste buttons (IO-08) read it, from Rust only, so the frontend
        // gets no clipboard permissions.
        .plugin(tauri_plugin_clipboard_manager::init())
        // App updates (INF-05), used from Rust only.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .manage(AppState::default())
        .manage(commands::app_update::PendingUpdate::default())
        .manage(commands::app_update::RunningCopies::default())
        .on_page_load(|webview, payload| match payload.event() {
            // A page loading again (a reload) starts with no tabs: the
            // sessions of the one before go (they'd count as games open in
            // a tab, R5-1), and so does any still on its way for it (R6-1).
            // wry sends Started once the new page commits (on Linux,
            // Windows and macOS), so the page before has stopped running.
            PageLoadEvent::Started => {
                webview.state::<AppState>().drop_window_sessions(webview.label());
                webview.state::<AppState>().forget_window(webview.label());
            }
            PageLoadEvent::Finished => run_smoke_script(webview),
        })
        .on_window_event(|window, event| {
            // Its tabs went with it, and any still on its way.
            if let tauri::WindowEvent::Destroyed = event {
                window.state::<AppState>().drop_window_sessions(window.label());
                let state = window.state::<AppState>();
                state.forget_window(window.label());
                state.editor_games.lock().expect("editor games lock").remove(window.label());
                // Its page saved the game and stopped the engines (`play_close`)
                // unless it was killed.
                if window.label() == commands::play::PLAY_WINDOW
                    && let Some(zone) = window.state::<AppState>().play.get().cloned()
                {
                    std::thread::spawn(move || zone.close());
                }
            }
        })
        .setup(|app| {
            // CHESSDB_CONFIG_DIR (test runs) holds the app's data as well,
            // so a run never touches the user's folders.
            let (config_dir, data_dir) = match std::env::var_os("CHESSDB_CONFIG_DIR") {
                Some(dir) => (std::path::PathBuf::from(&dir), std::path::PathBuf::from(dir)),
                None => (app.path().app_config_dir()?, app.path().app_data_dir()?),
            };
            log::info!("settings in {}", config_dir.display());
            app.state::<commands::app_update::RunningCopies>().join(&config_dir);
            app.state::<AppState>().init_dirs(config_dir, data_dir);
            let handle = app.handle().clone();
            app.state::<AppState>().jobs.set_listener(move |status| {
                if let Err(e) = handle.emit(JOB_EVENT, JobDto::from(status)) {
                    log::warn!("failed to emit job event: {e}");
                }
            });
            #[cfg(windows)]
            if let Some(window) = app.get_webview_window("main") {
                disable_browser_shortcuts(&window);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::db::create_db,
            commands::db::open_db,
            commands::db::peek_database,
            commands::db::peek_game_line,
            commands::window::open_editor_window,
            commands::window::take_editor_target,
            commands::window::take_editor_imports,
            commands::drop::inspect_files,
            commands::window::list_windows,
            commands::window::page_number,
            commands::db::close_db,
            commands::db::reference_db,
            commands::db::set_reference_db,
            commands::db::db_info,
            commands::db::list_games,
            commands::db::sort_games,
            commands::db::import_pgn,
            commands::db::import_cb,
            commands::db::import_report,
            commands::db::export_pgn,
            commands::db::set_deleted,
            commands::db::set_deleted_rows,
            commands::marks::game_marks,
            commands::marks::set_marks,
            commands::marks::set_marks_rows,
            commands::medals::game_medals,
            commands::medals::set_medals,
            commands::medals::set_medals_rows,
            commands::db::copy_games,
            // The clip database (DB-14).
            commands::clip::clip_info,
            commands::clip::clip_add_rows,
            commands::clip::clip_add_game,
            commands::clip::clip_empty,
            commands::clip::clip_save_as,
            commands::db::search_games,
            // Searching several databases at once (SRCH-13).
            commands::cross::open_databases,
            commands::cross::search_databases,
            commands::cross::cross_info,
            commands::cross::cross_sort,
            commands::cross::cross_page,
            commands::cross::close_search,
            commands::db::clear_filter,
            commands::db::compact_db,
            commands::check::check_database,
            commands::check::check_result,
            commands::duplicates::find_duplicates,
            commands::duplicates::duplicates_report,
            commands::duplicates::delete_duplicates,
            commands::duplicates::restore_duplicates,
            commands::duplicates::show_duplicates,
            commands::dbview::db_view,
            commands::dbview::save_db_layout,
            commands::dbview::restore_filter,
            // A player's dossier (REF-01).
            commands::dossier::player_dossier,
            commands::dossier::dossier_tree,
            commands::dossier::dossier_game_line,
            commands::dossier::dossier_open_game,
            commands::dossier::show_player_games,
            // Replay training (TRN-03).
            commands::training::training_start,
            commands::training::training_state,
            commands::training::training_engine,
            commands::training::training_options,
            commands::training::training_think,
            commands::training::training_move,
            commands::training::training_reply,
            commands::training::training_show,
            commands::training::training_hint,
            commands::training::training_mode,
            commands::training::training_goto_line,
            commands::training::training_step_line,
            commands::training::training_delete_line,
            commands::training::training_save,
            commands::training::training_restart,
            commands::names::list_names,
            commands::names::show_name_games,
            commands::names::rename_name,
            commands::crosstable::cross_table,
            commands::crosstable::show_edition_games,
            commands::tree::update_index,
            commands::tree::opening_tree,
            commands::tree::search_position,
            commands::tree::scan_position_games,
            commands::plans::plan_explorer,
            commands::plans::plan_games,
            // Polyglot opening books (IO-06).
            commands::book::open_book,
            commands::book::book_moves,
            commands::book::book_moves_at,
            commands::book::build_book,
            // Online tablebase lookup (NET-07).
            commands::tablebase::tablebase_lookup,
            commands::reference::reference_view,
            commands::reference::reference_lines,
            commands::reference::game_line,
            // Online trees (OPEN-02).
            commands::explorer::explorer_tree,
            commands::explorer::explorer_stop,
            commands::explorer::explorer_game_pgn,
            commands::explorer::explorer_game_line,
            commands::game::open_game,
            commands::game::new_game,
            commands::game::close_session,
            commands::game::activate_session,
            commands::game::check_fen,
            commands::game::goto_position,
            commands::game::game_view_cmd,
            commands::game::goto_node,
            commands::game::step,
            commands::game::play_move,
            commands::game::legal_moves,
            commands::game::promote_variation,
            commands::game::delete_variation,
            commands::game::delete_remaining,
            commands::game::set_comment,
            commands::game::toggle_nag,
            commands::game::set_shapes,
            commands::game::set_headers,
            commands::game::undo,
            commands::game::redo,
            commands::game::save_game,
            commands::game::game_pgn,
            commands::game::paste_game,
            commands::clipboard::clipboard_text,
            commands::clipboard::copy_text,
            commands::image::copy_board_image,
            commands::image::save_board_image,
            commands::jobs::cancel_job,
            commands::jobs::leave_job,
            commands::jobs::list_jobs,
            commands::engine::list_engines,
            commands::engine::detect_engines,
            commands::engine::add_engine,
            commands::engine::remove_engine,
            commands::engine::set_default_engine,
            commands::engine::set_engine_options,
            commands::engine::start_analysis,
            commands::engine::stop_analysis,
            commands::engine::analysis_status,
            commands::engine::set_analysis_lines,
            commands::engine::set_analysis_threat,
            commands::engine::scan_moves,
            commands::engine::stop_move_scan,
            commands::engine::add_engine_line,
            commands::engine::blunder_check,
            commands::batch::analyse_games,
            commands::settings::recent_databases,
            commands::settings::forget_recent_database,
            commands::settings::ui_prefs,
            commands::settings::set_ui_pref,
            commands::onboarding::onboarding_status,
            commands::onboarding::finish_welcome,
            commands::onboarding::open_sample_db,
            commands::onboarding::suggest_db_path,
            commands::online::online_player,
            commands::online::download_games,
            // Lichess: the login (NET-11), studies in and out (IO-10, NET-12).
            commands::lichess::lichess_account,
            commands::lichess::lichess_login,
            commands::lichess::lichess_login_cancel,
            commands::lichess::lichess_use_token,
            commands::lichess::lichess_logout,
            commands::lichess::lichess_open,
            commands::lichess::lichess_studies,
            commands::lichess::lichess_study_lookup,
            commands::lichess::import_study,
            commands::lichess::send_to_study,
            commands::lichess::study_export_report,
            commands::study_sync::study_sync_status,
            commands::study_sync::study_sync_plan,
            commands::study_sync::study_sync_preview,
            commands::study_sync::study_sync_apply,
            commands::study_sync::study_sync_send_new,
            commands::study_sync::study_sync_update,
            commands::study_sync::study_sync_report,
            commands::study_sync::study_sync_set_mode,
            commands::study_sync::study_sync_unlink,
            commands::study_sync::study_sync_conflict,
            commands::study_sync::study_sync_resolve,
            // Databases kept up to date, and the server sign-in (NET-01, IO-10, NET-03).
            commands::sync::server_account,
            commands::sync::server_sign_in,
            commands::sync::server_sign_out,
            commands::sync::server_databases,
            commands::chessbase::chessbase_account,
            commands::chessbase::chessbase_log_in,
            commands::chessbase::chessbase_log_out,
            commands::chessbase::chessbase_databases,
            commands::chessbase::chessbase_download,
            commands::chessbase::chessbase_unsent,
            commands::chessbase::chessbase_upload,
            // Courses (TRN-07): their texts and games.
            commands::course::add_course,
            commands::course::list_courses,
            commands::course::read_course,
            commands::course::course_game,
            commands::course::open_course_page,
            commands::sync::db_sync,
            commands::sync::set_db_sync,
            commands::sync::sync_database,
            commands::sync::sync_outgoing,
            // The Play zone (PLAY-*).
            commands::play::open_play_window,
            commands::play::take_play_start,
            commands::play::play_start_of,
            commands::play::play_line,
            commands::play::play_tree,
            commands::play::play_openings,
            commands::play::play_state,
            commands::play::play_new,
            commands::play::play_zone_move,
            commands::play::play_answer,
            commands::play::play_take_back,
            commands::play::play_replay,
            commands::play::play_move_now,
            commands::play::play_resign,
            commands::play::play_cancel,
            commands::play::play_ratings,
            commands::play::play_offer_draw,
            commands::play::play_stop_clocks,
            commands::play::play_coach,
            commands::play::play_mode,
            commands::play::play_analyse,
            commands::play::play_details,
            commands::play::play_pgn,
            commands::play::play_hint,
            commands::play::play_calculate,
            commands::play::play_calc_move,
            commands::play::play_calc_goto,
            commands::play::play_calc_undo,
            commands::play::play_calc_peek,
            commands::play::play_calc_done,
            commands::play::play_calc_score,
            commands::play::play_calc_delete,
            commands::play::play_calc_hint,
            commands::play::play_load,
            commands::play::play_note,
            commands::play::play_medals,
            commands::play::play_save,
            commands::play::play_export,
            commands::play::play_book,
            commands::play::play_puzzle,
            commands::play::play_threat,
            commands::play::play_close,
            commands::play::play_open_game,
            commands::play::take_editor_game,
            // App updates (INF-05).
            commands::app_update::app_update_check,
            commands::app_update::app_update_download,
            commands::app_update::app_update_close_windows,
            commands::app_update::app_update_install,
            commands::app_update::app_update_restart,
            commands::app_update::app_update_open_page,
            dev_log,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
