//! The Plan Explorer (OPEN-16) for the position on screen: where each
//! side's pieces go in the games that reach it (`plan_explorer`, a job for
//! common positions), and the strongest games with one plan (`plan_games`).

use chess_core::position;
use chess_core::shakmaty::{Chess, Position};
use chess_db::plans::MAX_PLAN_MOVES;
use chess_db::reference::{LINES_JOB_GAMES, TOP_GAMES};
use chess_db::{
    NoProgress, Plan, PlanKey, PlanStats, Plans, find_position, plan_games as games_with, plan_tree,
};
use tauri::{AppHandle, Manager, State};

use crate::commands::db::{thousands, to_job_error};
use crate::commands::reference::{internal, top_game_dto};
use crate::commands::tree::{beyond_index, position_and_setup, position_of};
use crate::dto::{PlanDto, PlanExplorerDto, PlanStatsDto, PlansDto, TopGameDto};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::{AppState, LinesKey};

fn stats_dto(s: &PlanStats) -> PlanStatsDto {
    PlanStatsDto { games: s.games, white_wins: s.white_wins, draws: s.draws, black_wins: s.black_wins }
}

fn plan_dto(p: &Plan) -> PlanDto {
    PlanDto {
        key: p.key.to_u64(),
        piece: p.key.role().upper_char().to_string(),
        squares: p.key.squares().iter().map(ToString::to_string).collect(),
        stats: stats_dto(&p.stats),
        next: p.next.iter().map(plan_dto).collect(),
    }
}

/// What the answer says besides the plans.
#[derive(Clone, Copy)]
struct About {
    generation: u64,
    moves: u16,
    indexed: bool,
    partial: bool,
    beyond_index: bool,
    max_ply: u16,
}

fn plans_dto(pos: &Chess, plans: &Plans, about: About) -> PlansDto {
    PlansDto {
        fen: position::to_fen(pos),
        moves: about.moves,
        white_to_move: pos.turn().is_white(),
        white: plans.white.iter().map(plan_dto).collect(),
        black: plans.black.iter().map(plan_dto).collect(),
        total: stats_dto(&plans.total),
        indexed: about.indexed,
        partial: about.partial,
        beyond_index: about.beyond_index,
        max_ply: about.max_ply,
        generation: about.generation,
    }
}

/// The plans of both sides from the position on screen in `session`, in the
/// next `moves` moves of the games of database `handle` that reach it.
/// They're counted from every such game, so from about 50,000 games on this
/// starts a job (with progress and Cancel) and returns it: ask again when
/// it's done. Results are cached until the database changes.
#[tauri::command]
pub async fn plan_explorer(
    app: AppHandle,
    webview: tauri::Webview,
    state: State<'_, AppState>,
    handle: u32,
    session: u32,
    moves: u16,
) -> AppResult<PlanExplorerDto> {
    let page = state.page(webview.label());
    let moves = moves.clamp(1, MAX_PLAN_MOVES);
    let (pos, set_up) = position_and_setup(&state, session)?;
    let db = state.db(handle)?;
    let (key, indexed) = {
        let db = db.lock().expect("db lock");
        ((LinesKey::new(handle, position::hash(&pos), &db), moves), db.positions().is_built())
    };
    {
        let mut cache = state.plans.lock().expect("plans lock");
        if let Some(plans) = cache.get(&key) {
            return Ok(ready(plans, &pos, set_up));
        }
        if let Some((job, games)) = cache.running(&key, &state.jobs, &page) {
            drop(cache);
            state.leave_if_gone(&page, job);
            return Ok(PlanExplorerDto::Job { job, games });
        }
    }
    let hits = tauri::async_runtime::spawn_blocking({
        let (db, pos) = (db.clone(), pos.clone());
        move || find_position(&db, &pos)
    })
    .await
    .map_err(internal)??;
    let about = About {
        generation: key.0.generation,
        moves,
        indexed,
        partial: hits.partial,
        beyond_index: beyond_index(&pos, set_up, hits.max_ply),
        max_ply: hits.max_ply,
    };
    let games = hits.entries.len();
    if games < LINES_JOB_GAMES {
        let dto = tauri::async_runtime::spawn_blocking({
            let pos = pos.clone();
            move || plan_tree(&db, &pos, &hits, moves, &NoProgress).map(|p| plans_dto(&pos, &p, about))
        })
        .await
        .map_err(internal)??;
        state.plans.lock().expect("plans lock").put(key, dto.clone());
        return Ok(ready(dto, &pos, set_up));
    }
    // Checked again and registered under one lock, so two calls for the
    // same position (the board went there and back) share one job.
    let mut cache = state.plans.lock().expect("plans lock");
    if let Some(plans) = cache.get(&key) {
        return Ok(ready(plans, &pos, set_up));
    }
    if let Some((job, games)) = cache.running(&key, &state.jobs, &page) {
        drop(cache);
        state.leave_if_gone(&page, job);
        return Ok(PlanExplorerDto::Job { job, games });
    }
    let label = format!("Finding the plans in {} games", thousands(games as u64));
    let job = state.jobs.spawn("plans", label, move |ctx| {
        let plans = plan_tree(&db, &pos, &hits, moves, ctx).map_err(to_job_error)?;
        let dto = plans_dto(&pos, &plans, about);
        app.state::<AppState>().plans.lock().expect("plans lock").put(key, dto);
        Ok(format!("Found the plans in {} games", thousands(u64::from(plans.total.games))))
    });
    cache.add_job(key, job, games as u32, &page);
    drop(cache);
    state.leave_if_gone(&page, job);
    Ok(PlanExplorerDto::Job { job, games: games as u32 })
}

/// `plans` for the board as it is now: the same position can come with
/// another move number, or from a game with a set-up position.
fn ready(mut plans: PlansDto, pos: &Chess, set_up: bool) -> PlanExplorerDto {
    plans.fen = position::to_fen(pos);
    plans.beyond_index = beyond_index(pos, set_up, plans.max_ply);
    PlanExplorerDto::Ready { plans: Box::new(plans) }
}

/// The strongest games (at most 100) reaching the position on screen in
/// `session` that have `plan` (a `PlanDto`'s key) in the next `moves` moves.
#[tauri::command]
pub async fn plan_games(
    state: State<'_, AppState>,
    handle: u32,
    session: u32,
    moves: u16,
    plan: u64,
) -> AppResult<Vec<TopGameDto>> {
    let plan = PlanKey::from_u64(plan)
        .ok_or_else(|| AppError::new(ErrorCode::Internal, format!("{plan} isn't a plan")))?;
    let pos = position_of(&state, session)?;
    let db = state.db(handle)?;
    let games = tauri::async_runtime::spawn_blocking(move || {
        let hits = find_position(&db, &pos)?;
        games_with(&db, &pos, &hits, moves, plan, TOP_GAMES)
    })
    .await
    .map_err(internal)??;
    Ok(games.into_iter().map(top_game_dto).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chess_core::pgn::read_pgn_str;
    use chess_db::{Database, update_position_index};
    use std::sync::Mutex;

    #[test]
    fn plans_become_dtos_with_keys_that_come_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut db = Database::create(&dir.path().join("Plans")).unwrap();
        db.append(&read_pgn_str("[Result \"1-0\"]\n1. d4 c5 2. dxc5 e6 1-0").remove(0)).unwrap();
        let db = Mutex::new(db);
        update_position_index(&db, &NoProgress).unwrap();
        let pos = Chess::default();
        let hits = find_position(&db, &pos).unwrap();
        let plans = plan_tree(&db, &pos, &hits, 10, &NoProgress).unwrap();
        let about = About {
            generation: 1,
            moves: 10,
            indexed: true,
            partial: false,
            beyond_index: false,
            max_ply: 50,
        };
        let dto = plans_dto(&pos, &plans, about);
        assert!(dto.white_to_move);
        assert_eq!((dto.total.games, dto.total.white_wins), (1, 1));
        let d4 = &dto.white[0];
        assert_eq!((d4.piece.as_str(), d4.squares.join("-")), ("P", "d2-d4".to_owned()));
        let c5 = &d4.next[0];
        assert_eq!(c5.squares.join("-"), "d2-d4-c5");
        let key = PlanKey::from_u64(c5.key).unwrap();
        let games = games_with(&db, &pos, &hits, 10, key, TOP_GAMES).unwrap();
        assert_eq!(games.len(), 1);
        // The same position from a set-up game may be past the index.
        let PlanExplorerDto::Ready { plans } = ready(dto, &pos, true) else { panic!("ready") };
        assert!(plans.beyond_index);
    }
}
