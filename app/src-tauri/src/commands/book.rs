//! Polyglot opening books (IO-06, `.bin`): the Book panel's moves, and
//! building a book from a database.
//!
//! No book stays open: each call opens the file and searches it, which
//! takes a few small reads. So a book can be built again, moved or deleted
//! while the panel shows it. Which one is open is a preference of the
//! frontend's (`openingBook`), shared by every window.

use std::fs::File;
use std::path::{Path, PathBuf};

use chess_core::notation::{san, uci};
use chess_core::polyglot::Book;
use chess_core::position;
use chess_core::shakmaty::Chess;
use chess_db::{BookOptions, build_book as build};
use tauri::State;

use crate::commands::db::{thousands, to_job_error};
use crate::commands::tree::position_of;
use crate::dto::{BookDto, BookInfoDto, BookMoveDto, BookOptionsDto};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::AppState;

fn file_name(path: &Path) -> String {
    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Runs `read` on the book at `path`, off the async threads.
async fn with_book<T: Send + 'static>(
    path: String,
    read: impl FnOnce(&mut Book<File>) -> std::io::Result<T> + Send + 'static,
) -> AppResult<T> {
    let path = PathBuf::from(path);
    tauri::async_runtime::spawn_blocking(move || {
        File::open(&path).and_then(Book::open).and_then(|mut book| read(&mut book)).map_err(|e| {
            let (code, why) = match e.kind() {
                std::io::ErrorKind::NotFound => {
                    (ErrorCode::NotFound, "it isn't there any more (moved or deleted?)".to_owned())
                }
                std::io::ErrorKind::InvalidData => (ErrorCode::InvalidInput, e.to_string()),
                _ => (ErrorCode::Io, e.to_string()),
            };
            AppError::new(code, format!("Couldn't read the book {}: {why}", file_name(&path)))
        })
    })
    .await
    .map_err(|e| AppError::new(ErrorCode::Internal, e.to_string()))?
}

/// Checks that `path` is a Polyglot book, before the panel opens it.
#[tauri::command]
pub async fn open_book(path: String) -> AppResult<BookInfoDto> {
    let name = file_name(Path::new(&path));
    let entries = with_book(path, |book| Ok(book.len())).await?;
    Ok(BookInfoDto { name, entries })
}

/// The book's moves for the position on screen in `session`.
#[tauri::command]
pub async fn book_moves(state: State<'_, AppState>, path: String, session: u32) -> AppResult<BookDto> {
    moves_at(path, position_of(&state, session)?).await
}

/// The book's moves for a position (the Play zone's, which has no session).
#[tauri::command]
pub async fn book_moves_at(path: String, fen: String) -> AppResult<BookDto> {
    let pos = position::from_fen(&fen).map_err(|e| AppError::invalid(e.to_string()))?;
    moves_at(path, pos).await
}

pub(crate) async fn moves_at(path: String, pos: Chess) -> AppResult<BookDto> {
    let found = with_book(path, {
        let pos = pos.clone();
        move |book| book.moves(&pos)
    })
    .await?;
    let total: u32 = found.iter().map(|m| m.weight).sum();
    let moves = found
        .iter()
        .map(|m| BookMoveDto {
            uci: uci(m.mv),
            san: san(&pos, m.mv),
            weight: m.weight,
            share: if total == 0 { 0.0 } else { f64::from(m.weight) / f64::from(total) },
        })
        .collect();
    Ok(BookDto { fen: position::to_fen(&pos), moves })
}

/// Builds a Polyglot book at `path` as a job, from the games of `handle`
/// or, with `options.filtered`, those its list is limited to.
#[tauri::command]
pub async fn build_book(
    state: State<'_, AppState>,
    handle: u32,
    path: String,
    options: BookOptionsDto,
) -> AppResult<u64> {
    let db = state.db(handle)?;
    let ids = if options.filtered {
        state.filters.lock().expect("filters lock").get(&handle).map(|f| f.ids.to_vec())
    } else {
        None
    };
    if options.max_moves == 0 {
        return Err(AppError::invalid("a book needs at least the first move of the games"));
    }
    let build_options = BookOptions {
        max_ply: options.max_moves.saturating_mul(2),
        min_games: options.min_games,
        weights: options.weights.into(),
    };
    let path = PathBuf::from(path);
    let name = file_name(&path);
    Ok(state.jobs.spawn("book", format!("Building the book {name}"), move |ctx| {
        let s = build(&db, ids, &path, build_options, ctx).map_err(to_job_error)?;
        let positions = match s.positions {
            1 => "1 position".to_owned(),
            n => format!("{} positions", thousands(n)),
        };
        Ok(format!("Built the book {name}: {positions} from {} games", thousands(s.games)))
    }))
}
