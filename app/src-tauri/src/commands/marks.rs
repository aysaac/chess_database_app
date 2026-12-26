//! Marking games with colours and flags (DB-11). A copy of a server's
//! database (NET-03) keeps its own, like medals: they aren't sent back.

use chess_db::Marks;
use tauri::State;

use crate::commands::db::selected_ids;
use crate::commands::game::with_source;
use crate::dto::ListSelectionDto;
use crate::dto::mark::{MarkDto, mark_dtos, mark_set};
use crate::error::AppResult;
use crate::state::AppState;

/// The marks to give and to take: `marks` one way or the other.
fn change(marks: &[MarkDto], on: bool) -> (Marks, Marks) {
    let marks = mark_set(marks);
    if on { (marks, Marks::NONE) } else { (Marks::NONE, marks) }
}

/// The marks of the game open in `session`, which its header shows. By its
/// session, not its number: the page's may be of before another window
/// compacted the database.
#[tauri::command]
pub async fn game_marks(state: State<'_, AppState>, session: u32) -> AppResult<Vec<MarkDto>> {
    Ok(mark_dtos(with_source(&state, session, |db, game| db.marks(game))?))
}

/// Gives the game open in `session` `marks` (a colour in place of the one it has), or takes them
/// (`on` false).
#[tauri::command]
pub async fn set_marks(
    state: State<'_, AppState>,
    session: u32,
    marks: Vec<MarkDto>,
    on: bool,
) -> AppResult<()> {
    let (add, remove) = change(&marks, on);
    with_source(&state, session, |db, game| db.change_marks(&[game], add, remove))?;
    Ok(())
}

/// Gives the selected rows' games `marks`, or takes them (`on` false).
/// Returns how many games changed.
#[tauri::command]
pub async fn set_marks_rows(
    state: State<'_, AppState>,
    handle: u32,
    selection: ListSelectionDto,
    marks: Vec<MarkDto>,
    on: bool,
) -> AppResult<u32> {
    let listed = selected_ids(&state, handle, &selection)?;
    let (add, remove) = change(&marks, on);
    let db = state.db(handle)?;
    let changed = listed.lock(&db)?.change_marks(&listed.ids, add, remove)?;
    Ok(changed)
}
