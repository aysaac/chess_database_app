//! Giving games medals and taking them (GAME-11). A copy of a server's
//! database (NET-03) keeps its own: they aren't sent back.

use chess_db::Medals;
use tauri::State;

use crate::commands::db::selected_ids;
use crate::dto::ListSelectionDto;
use crate::dto::medal::{MedalDto, medal_dtos, medal_set};
use crate::error::AppResult;
use crate::state::AppState;

/// The medals to add and to take: `medals` one way or the other.
fn change(medals: &[MedalDto], on: bool) -> (Medals, Medals) {
    let medals = medal_set(medals);
    if on { (medals, Medals::NONE) } else { (Medals::NONE, medals) }
}

/// The medals of one game (the open one's header shows them).
#[tauri::command]
pub async fn game_medals(state: State<'_, AppState>, handle: u32, game: u32) -> AppResult<Vec<MedalDto>> {
    let db = state.db(handle)?;
    let medals = db.lock().expect("db lock").medals(game)?;
    Ok(medal_dtos(medals))
}

/// Gives a game `medals`, or takes them (`on` false).
#[tauri::command]
pub async fn set_medals(
    state: State<'_, AppState>,
    handle: u32,
    game: u32,
    medals: Vec<MedalDto>,
    on: bool,
) -> AppResult<()> {
    let (add, remove) = change(&medals, on);
    state.db(handle)?.lock().expect("db lock").change_medals(&[game], add, remove)?;
    Ok(())
}

/// Gives the selected rows' games `medals`, or takes them (`on` false).
/// Returns how many games changed.
#[tauri::command]
pub async fn set_medals_rows(
    state: State<'_, AppState>,
    handle: u32,
    selection: ListSelectionDto,
    medals: Vec<MedalDto>,
    on: bool,
) -> AppResult<u32> {
    let ids = selected_ids(&state, handle, &selection)?;
    let (add, remove) = change(&medals, on);
    let changed = state.db(handle)?.lock().expect("db lock").change_medals(&ids, add, remove)?;
    Ok(changed)
}
