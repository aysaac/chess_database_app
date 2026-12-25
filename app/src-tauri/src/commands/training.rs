//! Replay training (TRN-03): guessing the moves of the game in a session.
//! The state is `crate::training::Training`, kept in the session; commands
//! that move the board answer with the game's view too.

use std::sync::Arc;

use chess_core::game::NodeId;
use tauri::State;

use crate::commands::game::{parse_promotion, parse_square};
use crate::dto::StepDto;
use crate::dto::training::{
    TrainingDto, TrainingModeDto, TrainingMoveDto, TrainingOptionsDto, TrainingStepDto,
};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::{AppState, Session};
use crate::training::{self, Played, Trainer, Training, default_options};
use crate::view::game_view;

fn step(id: u32, s: &mut Session) -> TrainingStepDto {
    let view = game_view(id, s, false);
    let training = s.training.as_mut().map(|t| t.dto(id, &s.editor));
    TrainingStepDto { view, training }
}

/// Changes the training of `session` and answers with how it stands. A game
/// that isn't trained (any more) stays as it is.
fn change(state: &AppState, session: u32, f: impl FnOnce(&mut Session)) -> AppResult<TrainingStepDto> {
    state.with_session(session, |s| {
        if s.training.is_some() {
            f(s);
        }
        Ok(step(session, s))
    })
}

/// [`change`] for the training alone.
fn change_training(
    state: &AppState,
    session: u32,
    f: impl FnOnce(&mut Training, &mut chess_core::game::GameEditor),
) -> AppResult<TrainingStepDto> {
    change(state, session, |s| {
        if let Some(t) = &mut s.training {
            f(t, &mut s.editor);
        }
    })
}

async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(f)
        .await
        .map_err(|e| AppError::new(ErrorCode::Internal, e.to_string()))
}

/// Starts training the game in `session` where the board is, with its own
/// process of the default engine; without one, moves are only compared with
/// the game's. `options`: None for the winner's side, or White's.
#[tauri::command]
pub async fn training_start(
    state: State<'_, AppState>,
    session: u32,
    options: Option<TrainingOptionsDto>,
) -> AppResult<TrainingStepDto> {
    start(&state, session, options).await
}

async fn start(
    state: &AppState,
    session: u32,
    options: Option<TrainingOptionsDto>,
) -> AppResult<TrainingStepDto> {
    state.with_session(session, |s| match s.editor.game().root().children.is_empty() {
        true => Err(AppError::invalid("this game has no moves to guess")),
        false => Ok(()),
    })?;
    let config = state.settings.lock().expect("settings lock").preferred_engine().cloned();
    let shared = config.as_ref().and_then(|config| state.trainer(config));
    let started = match config {
        Some(_) if shared.is_some() => shared.map(Ok),
        Some(config) => {
            Some(blocking(move || Trainer::start(&config).map(Arc::new).map_err(|e| e.to_string())).await?)
        }
        None => None,
    };
    let (trainer, error) = match started {
        Some(Ok(t)) => (Some(t), None),
        Some(Err(e)) => (None, Some(e)),
        None => (None, None),
    };
    state.with_session(session, |s| {
        let options = options.unwrap_or_else(|| default_options(s.editor.game()));
        s.training = Some(Training::new(options, trainer, error));
        Ok(step(session, s))
    })
}

/// How the training stands, after the board moved some other way.
#[tauri::command]
pub async fn training_state(state: State<'_, AppState>, session: u32) -> AppResult<Option<TrainingDto>> {
    state.with_session(session, |s| Ok(s.training.as_mut().map(|t| t.dto(session, &s.editor))))
}

#[tauri::command]
pub async fn training_options(
    state: State<'_, AppState>,
    session: u32,
    options: TrainingOptionsDto,
) -> AppResult<TrainingStepDto> {
    change_training(&state, session, |t, _| t.options = options)
}

/// Searches the position on the board while the user thinks, for the
/// evaluation, the hints and the comparison. Answers when it's done, or
/// when a guess interrupts it.
#[tauri::command]
pub async fn training_think(state: State<'_, AppState>, session: u32) -> AppResult<Option<TrainingDto>> {
    think(&state, session).await?;
    state.with_session(session, |s| Ok(s.training.as_mut().map(|t| t.dto(session, &s.editor))))
}

async fn think(state: &AppState, session: u32) -> AppResult<()> {
    let work = state.with_session(session, |s| {
        let Some(t) = &s.training else { return Ok(None) };
        Ok(t.trainer().zip(t.to_think(&s.editor).ok()))
    })?;
    let Some((trainer, spot)) = work else { return Ok(()) };
    let pos = spot.pos.clone();
    let engine = trainer.clone();
    let Some(found) = blocking(move || training::think(&engine, &spot)).await? else { return Ok(()) };
    state.with_session(session, |s| {
        if let Some(t) = same_training(s, &trainer) {
            t.keep_thought(&pos, found);
        }
        Ok(())
    })
}

/// The session's training, if it's still the one `trainer` works for.
fn same_training<'a>(s: &'a mut Session, trainer: &Arc<Trainer>) -> Option<&'a mut Training> {
    s.training.as_mut().filter(|t| t.trainer().is_some_and(|now| Arc::ptr_eq(&now, trainer)))
}

/// A move on the board: a guess, compared and answered (this takes the
/// engine a second or so), or a move of the analysis.
#[tauri::command]
pub async fn training_move(
    state: State<'_, AppState>,
    session: u32,
    orig: String,
    dest: String,
    promotion: Option<String>,
) -> AppResult<TrainingMoveDto> {
    guess(&state, session, &orig, &dest, promotion.as_deref()).await
}

async fn guess(
    state: &AppState,
    session: u32,
    orig: &str,
    dest: &str,
    promotion: Option<&str>,
) -> AppResult<TrainingMoveDto> {
    let (from, to, promotion) = (parse_square(orig)?, parse_square(dest)?, parse_promotion(promotion)?);
    let played = state.with_session(session, |s| {
        let Some(t) = &mut s.training else { return Ok((Played::Illegal, None, None)) };
        let played = t.play(&s.editor, from, to, promotion);
        Ok((played, t.trainer(), t.to_think(&s.editor).err().flatten()))
    })?;
    let (attempt, trainer, thought) = match played {
        (Played::Illegal, ..) => return Ok(TrainingMoveDto::Illegal),
        (Played::NeedsPromotion, ..) => return Ok(TrainingMoveDto::NeedsPromotion),
        (Played::Analysed, ..) => {
            let step = change(state, session, |_| {})?;
            return Ok(TrainingMoveDto::Done { step: Box::new(step) });
        }
        (Played::Guess(attempt), trainer, thought) => (attempt, trainer, thought),
    };
    let engine = trainer.clone();
    let (attempt, (thought, compared)) = blocking(move || {
        let found = training::compare(engine.as_deref(), &attempt, thought);
        (attempt, found)
    })
    .await?;
    let step = change(state, session, |s| {
        let same = match &trainer {
            Some(trainer) => same_training(s, trainer).is_some(),
            None => true,
        };
        if let Some(t) = s.training.as_mut().filter(|_| same) {
            if let Some(thought) = thought {
                t.keep_thought(&attempt.spot.pos, thought);
            }
            t.record(&mut s.editor, &attempt, compared);
        }
    })?;
    Ok(TrainingMoveDto::Done { step: Box::new(step) })
}

/// Plays the game's move for the side that isn't guessed, if the board is
/// still at `node`.
#[tauri::command]
pub async fn training_reply(
    state: State<'_, AppState>,
    session: u32,
    node: u32,
) -> AppResult<TrainingStepDto> {
    change_training(&state, session, |t, editor| t.reply(editor, NodeId(node)))
}

/// Gives up on this move: the game's is played.
#[tauri::command]
pub async fn training_show(state: State<'_, AppState>, session: u32) -> AppResult<TrainingStepDto> {
    change_training(&state, session, |t, editor| t.show_move(editor))
}

/// One more hint for the position on the board, which costs no points. The
/// engine looks at it first if it hasn't.
#[tauri::command]
pub async fn training_hint(state: State<'_, AppState>, session: u32) -> AppResult<TrainingStepDto> {
    think(&state, session).await?;
    change_training(&state, session, |t, editor| t.ask_hint(editor))
}

#[tauri::command]
pub async fn training_mode(
    state: State<'_, AppState>,
    session: u32,
    mode: TrainingModeDto,
) -> AppResult<TrainingStepDto> {
    change_training(&state, session, |t, editor| t.set_mode(editor, mode))
}

#[tauri::command]
pub async fn training_goto_line(
    state: State<'_, AppState>,
    session: u32,
    node: u32,
) -> AppResult<TrainingStepDto> {
    change_training(&state, session, |t, _| t.goto_line(NodeId(node)))
}

#[tauri::command]
pub async fn training_step_line(
    state: State<'_, AppState>,
    session: u32,
    dir: StepDto,
) -> AppResult<TrainingStepDto> {
    change_training(&state, session, |t, _| t.step_line(dir))
}

#[tauri::command]
pub async fn training_delete_line(state: State<'_, AppState>, session: u32) -> AppResult<TrainingStepDto> {
    change_training(&state, session, |t, _| t.delete_line())
}

/// Puts the wrong guesses and the analysed lines into the notation, as one
/// undo step. Nothing is written to a database.
#[tauri::command]
pub async fn training_save(state: State<'_, AppState>, session: u32) -> AppResult<TrainingStepDto> {
    change_training(&state, session, |t, editor| t.save(editor))
}

/// Starts over at the beginning of the game, with no points.
#[tauri::command]
pub async fn training_restart(state: State<'_, AppState>, session: u32) -> AppResult<TrainingStepDto> {
    change_training(&state, session, |t, editor| {
        t.restart();
        editor.to_start();
    })
}

#[cfg(test)]
mod tests {
    use chess_core::game::GameEditor;
    use chess_core::pgn::read_pgn_str;

    use super::*;
    use crate::dto::training::{TrainingScoreDto, VerdictDto};
    use crate::engines::testing::{config, fake_uci};

    const GAME: &str = "[Result \"1-0\"]\n\n1. e4 {best by test} e5 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxf7# 1-0";

    fn app(pgn: &str, engine: bool) -> (AppState, u32) {
        let state = AppState::default();
        if engine {
            state.settings.lock().unwrap().engines.push(config(fake_uci(), &[]));
        }
        let game = read_pgn_str(pgn).remove(0);
        let id = state.add_session(Session::new(GameEditor::new(game), None)).unwrap();
        (state, id)
    }

    fn block_on<F: std::future::Future>(f: F) -> F::Output {
        tauri::async_runtime::block_on(f)
    }

    fn begin(state: &AppState, id: u32, options: Option<TrainingOptionsDto>) -> TrainingDto {
        block_on(start(state, id, options)).unwrap().training.unwrap()
    }

    fn try_guess(state: &AppState, id: u32, mv: &str) -> TrainingMoveDto {
        block_on(guess(state, id, &mv[..2], &mv[2..4], mv.get(4..).filter(|p| !p.is_empty()))).unwrap()
    }

    fn play(state: &AppState, id: u32, mv: &str) -> TrainingDto {
        match try_guess(state, id, mv) {
            TrainingMoveDto::Done { step } => step.training.unwrap(),
            other => panic!("{mv}: {other:?}"),
        }
    }

    fn with(state: &AppState, id: u32, f: impl FnOnce(&mut Training, &mut GameEditor)) -> TrainingDto {
        change_training(state, id, f).unwrap().training.unwrap()
    }

    fn reply(state: &AppState, id: u32) -> TrainingDto {
        with(state, id, |t, e| {
            let at = e.cursor();
            t.reply(e, at);
        })
    }

    fn pgn(state: &AppState, id: u32) -> String {
        let text = state.with_session(id, |s| Ok(chess_core::pgn::write_game(s.editor.game()))).unwrap();
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    const BOTH: TrainingOptionsDto =
        TrainingOptionsDto { white: true, black: true, hints: false, repertoire: false };

    #[test]
    fn a_game_guessed_with_a_blunder_on_the_way() {
        let (state, id) = app(GAME, true);
        let t = begin(&state, id, None);
        assert!(t.options.white && !t.options.black, "the winner's side");
        assert!(t.your_turn && t.in_theory && t.radar.is_some() && t.engine.is_some());

        let t = play(&state, id, "e2e4");
        assert_eq!(t.feedback.as_ref().unwrap().verdict, VerdictDto::Game);
        assert!(!t.your_turn, "Black isn't guessed");
        assert!(matches!(try_guess(&state, id, "e7e5"), TrainingMoveDto::Illegal));
        assert!(reply(&state, id).your_turn);
        play(&state, id, "d1h5");
        reply(&state, id);

        // 3.Qxe5+ gives the queen away: another try, with the reason but
        // without the game's move.
        let t = play(&state, id, "h5e5");
        let f = t.feedback.unwrap();
        assert_eq!((f.verdict, f.points), (VerdictDto::Blunder, 0));
        assert!(t.retry && t.your_turn && f.game.is_none() && f.best.is_none());
        assert_eq!(f.refutation[0].san, "Nxe5");
        assert!(f.yours.unwrap().eval.unwrap().cp.unwrap() < -500);
        assert!(t.guesses.iter().all(|g| g.node != t.cursor), "nor in the list");

        // The first try counts.
        let t = play(&state, id, "f1c4");
        assert!(!t.retry);
        assert_eq!(t.feedback.unwrap().verdict, VerdictDto::Game);
        reply(&state, id);
        let t = play(&state, id, "h5f7");
        assert!(t.finished);
        assert_eq!(t.feedback.unwrap().yours.unwrap().eval.unwrap().mate, Some(1));
        let score = TrainingScoreDto {
            points: 30,
            max: 40,
            moves: 4,
            found: 3,
            tactical_found: 1,
            tactical: 1,
            losing: 1,
        };
        assert_eq!(t.score, score);

        // Saving keeps the game's comments; undo takes it all back.
        let before = pgn(&state, id);
        assert!(t.can_save);
        with(&state, id, |t, e| t.save(e));
        let saved = pgn(&state, id);
        assert!(saved.contains("{best by test}") && saved.contains("(3. Qxe5+ $4 {My move: -"), "{saved}");
        assert!(state.with_session(id, |s| Ok(s.editor.undo())).unwrap());
        assert_eq!(pgn(&state, id), before);
    }

    #[test]
    fn another_good_move_gives_way_to_the_games() {
        let (state, id) = app(GAME, true);
        begin(&state, id, None);
        let t = play(&state, id, "d2d4");
        let f = t.feedback.unwrap();
        assert_eq!((f.verdict, f.points), (VerdictDto::Good, 10));
        assert_eq!(f.game.unwrap().san, "e4");
        assert_eq!(t.cursor, 1, "the game's move is on the board");
        assert_eq!((t.score.found, t.score.points), (0, 10));
    }

    #[test]
    fn without_an_engine_moves_are_only_compared() {
        let (state, id) = app(GAME, false);
        let t = begin(&state, id, Some(BOTH));
        assert!(t.engine.is_none() && t.engine_error.is_none());
        let t = play(&state, id, "d2d4");
        assert_eq!(t.feedback.unwrap().verdict, VerdictDto::Unjudged);
        assert_eq!(t.score.max, 0, "not counted");
        let t = play(&state, id, "e7e5");
        assert_eq!((t.score.points, t.score.max), (10, 10));
        // Shown: no points, but it counts.
        let t = with(&state, id, |t, e| t.show_move(e));
        assert_eq!(t.feedback.unwrap().verdict, VerdictDto::Shown);
        assert_eq!((t.score.points, t.score.max), (10, 20));
    }

    #[test]
    fn hints_wait_for_the_opening_to_end_and_come_one_at_a_time() {
        let (state, id) = app(GAME, true);
        let t = begin(&state, id, Some(TrainingOptionsDto { hints: true, ..BOTH }));
        assert!(t.in_theory && t.hints.is_empty() && t.more_hints);
        let t = with(&state, id, |t, e| t.ask_hint(e));
        assert_eq!(t.hints, ["Make a pawn move in the centre"]);
        let t = with(&state, id, |t, e| {
            t.ask_hint(e);
            t.ask_hint(e);
            t.ask_hint(e);
        });
        assert_eq!((t.hints.len(), t.hint_squares, t.more_hints), (3, vec!["e2".into(), "e4".into()], false));

        // Mate in one: no hint unasked.
        state
            .with_session(id, |s| {
                let end = s.editor.game().line_end(NodeId::ROOT);
                let before = s.editor.game().node(end).parent.unwrap();
                Ok(s.editor.goto(before))
            })
            .unwrap();
        block_on(think(&state, id)).unwrap();
        let t = with(&state, id, |_, _| {});
        assert!(t.tactical_moment && t.hints.is_empty() && t.more_hints && !t.in_theory);
        assert_eq!(t.eval.unwrap().mate, Some(1));
    }

    #[test]
    fn a_repertoire_takes_any_of_its_moves_and_tours_its_lines() {
        let (state, id) = app("1. e4 e5 (1... c5 2. Nf3 d6 3. d4) 2. Nf3 Nc6 *", false);
        let options = TrainingOptionsDto { white: true, black: false, hints: false, repertoire: true };
        let t = begin(&state, id, Some(options));
        assert_eq!(t.progress.unwrap().total, 8);
        play(&state, id, "e2e4");
        let t = reply(&state, id);
        assert!(t.fen.starts_with("rnbqkbnr/pp1ppppp/8/2p5"), "the longer line first: {}", t.fen);
        // A move outside it is tried again, without saying what's in it.
        let at = t.cursor;
        let t = play(&state, id, "b1c3");
        let f = t.feedback.unwrap();
        assert_eq!(f.verdict, VerdictDto::OffRepertoire);
        assert!(t.retry && t.your_turn && t.cursor == at && f.game.is_none() && f.best.is_none());
        let t = play(&state, id, "g1f3");
        assert!(!t.retry && t.score.points == 10 && t.score.max == 20);
        reply(&state, id);
        let t = play(&state, id, "d2d4");
        assert!(t.finished);
        assert_eq!(t.progress.unwrap().seen, 5);

        // Saved guesses don't join the repertoire.
        let t = with(&state, id, |t, e| {
            t.save(e);
            e.to_start();
        });
        assert_eq!(t.progress.unwrap().total, 8);
        play(&state, id, "e2e4");
        let t = reply(&state, id);
        assert!(t.fen.starts_with("rnbqkbnr/pppp1ppp/8/4p3"), "then the other: {}", t.fen);
    }

    #[test]
    fn calculating_leaves_the_board_and_the_game_alone() {
        let (state, id) = app(GAME, false);
        begin(&state, id, Some(BOTH));
        let start = with(&state, id, |_, _| {}).fen;
        with(&state, id, |t, e| t.set_mode(e, TrainingModeDto::Calculation));
        play(&state, id, "d2d4");
        let t = play(&state, id, "d7d5");
        let board = t.board.unwrap();
        assert!(board.frozen && board.fen == start && board.last_move.is_none());
        assert!(board.real_fen.starts_with("rnbqkbnr/ppp1pppp/8/3p4/3P4"));
        assert_eq!(board.dests["c2"], ["c3", "c4"]);

        // Another try from the start, then back to where it began.
        let t = with(&state, id, |t, _| t.step_line(StepDto::Start));
        assert_eq!(t.line_cursor, 0);
        let t = play(&state, id, "c2c4");
        assert_eq!(t.lines[0].variations.len(), 1);
        let t = with(&state, id, |t, _| t.delete_line());
        assert!(t.lines[0].variations.is_empty());
        let t = with(&state, id, |t, e| t.set_mode(e, TrainingModeDto::Guess));
        assert!(t.your_turn && t.board.is_none() && t.fen == start && t.can_save);
        assert!(!pgn(&state, id).contains("d4"));
        with(&state, id, |t, e| t.save(e));
        assert!(pgn(&state, id).contains("(1. d4 d5)"));
    }

    #[test]
    fn a_guess_is_dropped_when_the_board_moved_on() {
        let (state, id) = app(GAME, false);
        begin(&state, id, Some(BOTH));
        let attempt = state
            .with_session(id, |s| {
                let t = s.training.as_mut().unwrap();
                let played = t.play(&s.editor, "e2".parse().unwrap(), "e4".parse().unwrap(), None);
                let Played::Guess(attempt) = played else { panic!("a guess") };
                s.editor.to_end();
                Ok(attempt)
            })
            .unwrap();
        let t = with(&state, id, |t, e| t.record(e, &attempt, None));
        assert!(t.guesses.is_empty() && t.finished);
    }

    #[test]
    fn an_engine_that_cannot_start_is_said_and_training_goes_on() {
        let (state, id) = app(GAME, false);
        let missing = crate::settings::EngineConfig {
            path: std::env::temp_dir().join("no such engine"),
            ..config(fake_uci(), &[])
        };
        state.settings.lock().unwrap().engines.push(missing);
        let t = begin(&state, id, None);
        assert!(t.engine.is_none() && t.engine_error.is_some());
        assert_eq!(play(&state, id, "e2e4").score.points, 10);
    }

    #[test]
    fn trainings_share_an_engine() {
        let (state, a) = app(GAME, true);
        let b = state.add_session(Session::new(GameEditor::new(read_pgn_str(GAME).remove(0)), None)).unwrap();
        begin(&state, a, None);
        begin(&state, b, None);
        let trainer = |id| state.with_session(id, |s| Ok(s.training.as_ref().unwrap().trainer().unwrap()));
        assert!(Arc::ptr_eq(&trainer(a).unwrap(), &trainer(b).unwrap()));
        // It outlives the training that started it.
        drop(state.with_session(a, |s| Ok(s.training.take())).unwrap());
        assert_eq!(play(&state, b, "e2e4").score.points, 10);
    }
}
