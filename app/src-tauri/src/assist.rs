//! Assisted analysis (ENG-10): every move of the position on the board
//! scored by a short search, for the colours of the squares a picked-up
//! piece can go to. The page picks the colours (`app/src/lib/assist.ts`),
//! from these scores and the main analysis's lines.
//!
//! It runs on an engine process of its own, like the threat (`engines.rs`
//! says why), with one thread and a small hash, and idles once a scan is
//! over. Unlike the threat it doesn't need the main analysis: the page asks
//! for a scan when its board comes to rest. There's one for the whole app,
//! and the last request wins.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use chess_core::position;
use chess_core::shakmaty::{Chess, Position};
use chess_engine::scan::{MoveScores, SCAN_LIMITS, scan_lines};
use chess_engine::{AnalysisRequest, Analyzer, AnalyzerEvent, EngineError, SearchPosition, threat};

use crate::dto::{MoveScoreDto, MoveScoresDto};
use crate::engines::{Events, eval_dto, search_position, usable_options};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::settings::EngineConfig;
use crate::state::AppState;

/// The app's move scan, and how many times it was asked for.
#[derive(Default)]
pub struct Assist {
    asked: AtomicU64,
    /// The last request when it was turned off.
    stopped: AtomicU64,
    /// Held while its engine starts (seconds, for a slow one), so two
    /// requests don't start two: not for the async threads. The sessions and
    /// analysis locks are taken under it, so never take it under those.
    scan: Mutex<Option<MoveScan>>,
}

impl Assist {
    /// Numbers a request, for [`scan`]; it overtakes the ones before it.
    pub fn ask(&self) -> u64 {
        self.asked.fetch_add(1, Ordering::SeqCst) + 1
    }

    fn is_last(&self, asked: u64) -> bool {
        self.asked.load(Ordering::SeqCst) == asked
    }

    /// Turns it off: the scan ends, also one whose engine still starts (blocking).
    pub fn stop(&self) {
        self.stopped.store(self.ask(), Ordering::SeqCst);
        drop(self.take());
    }

    /// Lets the scan go if its engine is engine `id`, which was removed
    /// (blocking).
    pub fn drop_engine(&self, id: &str) {
        let old = self.scan.lock().expect("move scan lock").take_if(|s| s.config.id == id);
        drop(old);
    }

    /// Takes the scan out, to be dropped (its engine takes a moment to quit).
    fn take(&self) -> Option<MoveScan> {
        self.scan.lock().expect("move scan lock").take()
    }
}

/// What the engine is searching.
struct Target {
    request: u64,
    session: u32,
    fen: String,
    scores: MoveScores,
}

/// The engine that scores moves.
pub struct MoveScan {
    /// What it was started with: other settings want another engine.
    config: EngineConfig,
    analyzer: Analyzer,
    target: Arc<Mutex<Option<Target>>>,
}

impl MoveScan {
    /// Starts the engine (blocking: up to the handshake timeout).
    /// Given up once `unwanted`.
    fn start(
        config: EngineConfig,
        events: Events,
        unwanted: &dyn Fn() -> bool,
    ) -> Result<MoveScan, EngineError> {
        let target: Arc<Mutex<Option<Target>>> = Arc::default();
        let shared = target.clone();
        let options = threat::engine_options(&config.declared, &usable_options(&config));
        let analyzer = Analyzer::start_unless(&config.path, &options, unwanted, move |event| {
            let mut target = shared.lock().expect("move scan target lock");
            let dto = match event {
                AnalyzerEvent::Update(update) => {
                    let Some(t) = target.as_mut().filter(|t| t.request == update.request) else { return };
                    t.scores.absorb(&update);
                    scores_dto(t, update.finished)
                }
                AnalyzerEvent::Failed(message) => {
                    let (session, fen) = target.take().map(|t| (t.session, t.fen)).unwrap_or_default();
                    MoveScoresDto { session, fen, error: Some(message), ..MoveScoresDto::default() }
                }
            };
            drop(target);
            events.move_scores(dto);
        })?;
        Ok(MoveScan { config, analyzer, target })
    }

    fn search(&mut self, session: u32, request: SearchPosition, pos: Chess) {
        // The target is set under the lock, so the first update can't slip past it.
        let mut target = self.target.lock().expect("move scan target lock");
        let request = self.analyzer.analyze(AnalysisRequest {
            position: request,
            multipv: scan_lines(&pos, &self.analyzer.id().options),
            limits: SCAN_LIMITS,
        });
        *target =
            Some(Target { request, session, fen: position::to_fen(&pos), scores: MoveScores::new(pos) });
    }
}

fn scores_dto(t: &Target, finished: bool) -> MoveScoresDto {
    let moves = t
        .scores
        .moves()
        .map(|(uci, s)| MoveScoreDto { uci: uci.to_owned(), depth: s.depth, eval: eval_dto(s.score) })
        .collect();
    MoveScoresDto { session: t.session, fen: t.fen.clone(), finished, moves, error: None }
}

/// Scans the position on `session`'s board for request `asked`, unless a
/// newer one came (blocking while the engine starts).
pub fn scan(state: &AppState, events: &Events, asked: u64, session: u32) -> AppResult<()> {
    let mut slot = state.assist.scan.lock().expect("move scan lock");
    if !state.assist.is_last(asked) {
        return Ok(());
    }
    // Under the lock, so an engine removed meanwhile isn't started again.
    let config = state.settings.lock().expect("settings lock").preferred_engine().cloned();
    let config = config
        .ok_or_else(|| AppError::new(ErrorCode::Engine, "no engine is set up yet: add one under Engines"))?;
    // Read only now: the board may have moved on while this waited.
    let (request, pos) = state.with_session(session, |s| {
        Ok((search_position(s), s.editor.game().position_at(s.editor.cursor())))
    })?;
    if pos.is_game_over() {
        return Ok(());
    }
    if slot.as_ref().is_none_or(|s| s.config != config || !s.analyzer.is_alive()) {
        *slot = None;
        // Loading can take a minute, and removing the engine or turning this
        // off waits for the lock. A newer request doesn't count: it needs the
        // same engine.
        let id = config.id.clone();
        let unwanted = || {
            state.assist.stopped.load(Ordering::SeqCst) > asked
                || state.settings.lock().expect("settings lock").engine(&id).is_none()
        };
        *slot = match MoveScan::start(config, events.clone(), &unwanted) {
            Err(EngineError::Cancelled) => return Ok(()),
            started => Some(started?),
        };
    }
    if let Some(s) = slot.as_mut()
        && state.assist.is_last(asked)
    {
        s.search(session, request, pos);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::Receiver;
    use std::time::{Duration, Instant};

    use super::*;
    use crate::engines::EngineEvent;
    use crate::engines::testing::*;

    /// A state with the toy engine set up with `options`, and a game at each of `fens`.
    fn state_with(options: &[(&str, &str)], fens: &[&str]) -> (AppState, Vec<u32>) {
        let state = AppState::default();
        state.update_settings(|s| s.engines.push(config(fake_uci(), options)));
        let ids = fens.iter().map(|fen| state.add_session(session_at(fen)).expect("a session")).collect();
        (state, ids)
    }

    /// The first scores `wanted` accepts, within 5 s.
    fn scores_where(rx: &Receiver<EngineEvent>, wanted: impl Fn(&MoveScoresDto) -> bool) -> MoveScoresDto {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            match rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
                Ok(EngineEvent::MoveScores(s)) if wanted(&s) => return s,
                Ok(_) => {}
                Err(_) => panic!("no such scores within 5 s"),
            }
        }
    }

    #[test]
    fn a_scan_scores_every_move_without_the_main_analysis() {
        let (state, ids) = state_with(&[], &[START, SCHOLAR]);
        let (events, rx) = events();
        scan(&state, &events, state.assist.ask(), ids[0]).unwrap();
        let s = scores_where(&rx, |s| s.finished);
        assert_eq!((s.session, s.fen.as_str(), s.moves.len()), (ids[0], START, 20));
        // The same engine goes on to another game.
        scan(&state, &events, state.assist.ask(), ids[1]).unwrap();
        let s = scores_where(&rx, |s| s.finished && s.session == ids[1]);
        let pos = position::from_fen(SCHOLAR).unwrap();
        assert_eq!((s.fen.as_str(), s.moves.len()), (SCHOLAR, pos.legal_moves().len()));
        assert!(state.analysis.lock().unwrap().is_none());
    }

    #[test]
    fn an_overtaken_request_and_a_finished_game_start_no_engine() {
        let mated = "rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3";
        let (state, ids) = state_with(&[], &[START, mated]);
        let (events, _rx) = events();
        let old = state.assist.ask();
        state.assist.ask();
        scan(&state, &events, old, ids[0]).unwrap();
        scan(&state, &events, state.assist.ask(), ids[1]).unwrap();
        assert!(state.assist.take().is_none());
    }

    #[test]
    fn a_failed_engine_says_so_and_the_next_scan_starts_another() {
        let (state, ids) = state_with(&[("CrashOnGo", "true")], &[START]);
        let (events, rx) = events();
        scan(&state, &events, state.assist.ask(), ids[0]).unwrap();
        assert_eq!(scores_where(&rx, |s| s.error.is_some()).session, ids[0]);
        // Its options changed meanwhile: the new ones count.
        state.update_settings(|s| s.engines[0].options.clear());
        scan(&state, &events, state.assist.ask(), ids[0]).unwrap();
        assert_eq!(scores_where(&rx, |s| s.finished).moves.len(), 20);
        // Removing another engine leaves it; removing its own doesn't.
        state.assist.drop_engine("other");
        assert!(state.assist.scan.lock().unwrap().is_some());
        state.assist.drop_engine("fake");
        assert!(state.assist.take().is_none());
    }

    #[test]
    fn an_engine_that_loads_is_let_go_at_once() {
        let dir = tempfile::tempdir().unwrap();
        for remove in [true, false] {
            let state = AppState::default();
            let path = scripted_fake_uci(dir.path(), "load:20000 load:20000");
            state.update_settings(|s| s.engines.push(config(path, &[])));
            let id = state.add_session(session_at(START)).expect("a session");
            let (events, _rx) = events();
            std::thread::scope(|s| {
                let scanning = s.spawn(|| scan(&state, &events, state.assist.ask(), id));
                std::thread::sleep(Duration::from_millis(500));
                let since = Instant::now();
                if remove {
                    state.update_settings(|s| s.engines.clear());
                    state.assist.drop_engine("fake");
                } else {
                    state.assist.stop();
                }
                assert!(since.elapsed() < Duration::from_secs(5), "{:?}", since.elapsed());
                assert!(scanning.join().unwrap().is_ok(), "no error for what nobody wants");
            });
        }
    }

    #[test]
    fn without_an_engine_a_scan_is_refused() {
        let (state, ids) = (AppState::default(), 1);
        let (events, _rx) = events();
        assert!(scan(&state, &events, state.assist.ask(), ids).is_err());
    }
}
