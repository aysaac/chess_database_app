//! Online tablebase lookup (NET-07): the Tablebase panel's query. The answer
//! is cached per position by the client (`chess_net::tablebase`), so stepping
//! back and forth through a game asks the server once.

use std::sync::OnceLock;

use chess_core::position;
use chess_net::tablebase::{MAX_PIECES, Tablebase, TbError, piece_count};
use tauri::State;

use crate::commands::tree::position_of;
use crate::dto::tablebase::{TablebaseDto, TbPositionDto};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::AppState;

/// One client for the app, so its cache and its wait after a 429 are shared
/// by every window. Debug builds take `CHESSDB_TABLEBASE_URL`, a server
/// standing in for Lichess's (smoke runs).
fn client() -> &'static Tablebase {
    static CLIENT: OnceLock<Tablebase> = OnceLock::new();
    CLIENT.get_or_init(|| {
        match std::env::var("CHESSDB_TABLEBASE_URL").ok().filter(|_| cfg!(debug_assertions)) {
            Some(url) => {
                log::info!("The tablebase stands in at {url}");
                Tablebase::with_base(&url)
            }
            None => Tablebase::new(),
        }
    })
}

fn to_app(e: TbError) -> AppError {
    let code = match e {
        TbError::BadFen(_) => ErrorCode::InvalidInput,
        _ => ErrorCode::Network,
    };
    AppError::new(code, e.to_string())
}

/// What the tablebase says of the position on screen in `session`. A
/// position with more pieces than it covers answers without a request.
#[tauri::command]
pub async fn tablebase_lookup(state: State<'_, AppState>, session: u32) -> AppResult<TablebaseDto> {
    let pos = position_of(&state, session)?;
    let fen = position::to_fen(&pos);
    let pieces = piece_count(&fen);
    let mut out = TablebaseDto { fen: fen.clone(), pieces, max_pieces: MAX_PIECES, position: None };
    if pieces > MAX_PIECES {
        return Ok(out);
    }
    let found =
        tauri::async_runtime::spawn_blocking(move || client().lookup_scoped(Some(u64::from(session)), &fen))
            .await
            .map_err(|e| AppError::new(ErrorCode::Internal, e.to_string()))?
            .map_err(to_app)?;
    out.position = Some(TbPositionDto::from(&found));
    Ok(out)
}
