//! Giving games medals and taking them (GAME-11). A copy of a server's
//! database (NET-03) keeps its own: they aren't sent back.

use chess_db::Medals;
use tauri::State;

use crate::commands::db::selected_ids;
use crate::commands::game::with_source;
use crate::dto::ListSelectionDto;
use crate::dto::medal::{MedalDto, medal_dtos, medal_set};
use crate::error::AppResult;
use crate::state::AppState;

/// The medals to add and to take: `medals` one way or the other.
fn change(medals: &[MedalDto], on: bool) -> (Medals, Medals) {
    let medals = medal_set(medals);
    if on { (medals, Medals::NONE) } else { (Medals::NONE, medals) }
}

/// The medals of the game open in `session`, which its header shows. By its
/// session, not its number: the page's may be of before another window
/// compacted the database.
#[tauri::command]
pub async fn game_medals(state: State<'_, AppState>, session: u32) -> AppResult<Vec<MedalDto>> {
    Ok(medal_dtos(with_source(&state, session, |db, game| db.medals(game))?))
}

/// Gives the game open in `session` `medals`, or takes them (`on` false).
#[tauri::command]
pub async fn set_medals(
    state: State<'_, AppState>,
    session: u32,
    medals: Vec<MedalDto>,
    on: bool,
) -> AppResult<()> {
    let (add, remove) = change(&medals, on);
    with_source(&state, session, |db, game| db.change_medals(&[game], add, remove))?;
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
    let listed = selected_ids(&state, handle, &selection)?;
    let (add, remove) = change(&medals, on);
    let db = state.db(handle)?;
    let changed = listed.lock(&db)?.change_medals(&listed.ids, add, remove)?;
    Ok(changed)
}
