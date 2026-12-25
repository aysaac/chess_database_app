use tauri::State;

use crate::dto::JobDto;
use crate::error::AppResult;
use crate::state::AppState;

#[tauri::command]
pub async fn cancel_job(state: State<'_, AppState>, id: u64) -> AppResult<bool> {
    state.lines.lock().expect("lines lock").forget(id);
    state.plans.lock().expect("plans lock").forget(id);
    Ok(state.jobs.cancel(id))
}

/// The page no longer needs a job that counts for the Reference tab
/// (OPEN-14) or the Plan Explorer (OPEN-16), because its board moved on.
/// Another window at the same position may still wait for it, so it's
/// cancelled only when none does. Call it once per answer that named the job.
#[tauri::command]
pub async fn leave_job(state: State<'_, AppState>, id: u64) -> AppResult<()> {
    state.lines.lock().expect("lines lock").leave(id, &state.jobs);
    state.plans.lock().expect("plans lock").leave(id, &state.jobs);
    Ok(())
}

#[tauri::command]
pub async fn list_jobs(state: State<'_, AppState>) -> AppResult<Vec<JobDto>> {
    Ok(state.jobs.list().iter().map(JobDto::from).collect())
}
