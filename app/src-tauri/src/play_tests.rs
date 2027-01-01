//! Tests of the Play zone's game, against the toy engine.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, channel};

use super::*;
use crate::engines::testing::{config, fake_uci, scripted_fake_uci};

/// White can hang the queen on d5.
const HANGS: &str = "4k3/8/4p3/8/8/8/8/3QK3 w - - 0 1";

struct Rig {
    zone: Arc<Zone>,
    events: Receiver<PlayDto>,
    lines: Receiver<AnalysisDto>,
    saved: Arc<Mutex<Vec<Game>>>,
    rated: Arc<Mutex<Vec<PlayRatedGameDto>>>,
}

fn rig() -> Rig {
    let (tx, events) = channel();
    let (tell, lines) = channel();
    let saved: Arc<Mutex<Vec<Game>>> = Arc::default();
    let into = saved.clone();
    let rated: Arc<Mutex<Vec<PlayRatedGameDto>>> = Arc::default();
    let (read, add) = (rated.clone(), rated.clone());
    let zone = Zone::new(Hooks {
        changed: Box::new(move |dto| drop(tx.send(dto))),
        lines: Arc::new(move |dto| drop(tell.send(dto))),
        save: Box::new(move |game, home| {
            let mut games = into.lock().unwrap();
            let at = home.map_or(games.len(), |h| usize::from(h.uid.to_bytes()[0]));
            if at < games.len() {
                games[at] = game.clone()
            } else {
                games.push(game.clone())
            }
            let uid = chess_db::GameUid::from_bytes([at as u8; 16]);
            Ok(GameHome { path: "Played games.chessdb".into(), uid })
        }),
        ratings: Box::new(move || Ok(read.lock().unwrap().clone())),
        rate: Box::new(move |game| {
            add.lock().unwrap().push(game.clone());
            Ok(())
        }),
    });
    Rig { zone, events, lines, saved, rated }
}

impl Rig {
    /// The next state sent for which `is` holds.
    fn wait(&self, what: &str, is: impl Fn(&PlayDto) -> bool) -> PlayDto {
        let until = Instant::now() + Duration::from_secs(20);
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let dto = self.events.recv_timeout(left).unwrap_or_else(|_| panic!("timed out: {what}"));
            if is(&dto) {
                return dto;
            }
        }
    }

    fn start(&self, setup: PlaySetupDto) -> PlayDto {
        self.zone.start(config(fake_uci(), &[]), &setup).unwrap()
    }

    fn play(&self, text: &str) -> PlayDto {
        let sq = |s: &str| s.parse().unwrap();
        match self.zone.play(sq(&text[..2]), sq(&text[2..4]), None).unwrap() {
            PlayAnswerDto::Played { state } => *state,
            other => panic!("{text}: {other:?}"),
        }
    }

    fn saved(&self) -> usize {
        self.saved.lock().unwrap().len()
    }
}

fn setup(white: bool) -> PlaySetupDto {
    PlaySetupDto {
        start: None,
        white,
        pace: PlayPaceDto::MoveTime { ms: 100 },
        elo: None,
        engine: None,
        opponent: None,
        bonus_ms: 0,
        coach: false,
        name: "Ana".into(),
        date: "2026.12.30".into(),
        rated: false,
        fast: false,
    }
}

fn from(fen: &str, white: bool) -> PlaySetupDto {
    let start = PlayStartDto { fen: Some(fen.into()), ..PlayStartDto::default() };
    PlaySetupDto { start: Some(start), ..setup(white) }
}

/// The engine thinks for ages: it answers only when told to move.
fn slow(setup: PlaySetupDto) -> PlaySetupDto {
    PlaySetupDto { pace: PlayPaceDto::MoveTime { ms: 60_000 }, ..setup }
}

#[test]
fn the_engine_answers_and_starts_with_white() {
    let r = rig();
    let first = r.start(setup(false));
    assert_eq!((first.player.as_str(), first.moves.len()), ("black", 0));
    let dto = r.wait("the engine's first move", |d| d.moves.len() == 1);
    assert_eq!(dto.turn, "black");
    let mine = r.play("e7e5");
    assert_eq!((mine.moves.len(), mine.turn.as_str()), (2, "white"));
    let dto = r.wait("its answer", |d| d.moves.len() == 3);
    assert!(dto.seq > mine.seq && dto.error.is_none());
    assert!(matches!(r.zone.play(Square::A1, Square::A8, None), Ok(PlayAnswerDto::Illegal)));
}

/// PLAY-14: on the engine's turn it hurries; on the player's it plays for
/// them and the sides swap, until the move is taken back.
#[test]
fn move_now_works_for_both_sides() {
    let r = rig();
    // The toy engine's Delay is per depth, three of them.
    let slow = config(fake_uci(), &[("Delay", "2000")]);
    r.zone.start(slow, &setup(true)).unwrap();
    r.play("e2e4");
    std::thread::sleep(Duration::from_millis(200));
    let asked = Instant::now();
    r.zone.move_now().unwrap();
    let dto = r.wait("the hurried move", |d| d.moves.len() == 2);
    assert_eq!(dto.player, "white");
    assert!(asked.elapsed() < Duration::from_secs(5));

    let r = rig();
    r.start(setup(true));
    r.zone.move_now().unwrap();
    let dto = r.wait("a move for the player", |d| d.moves.len() == 1);
    assert_eq!((dto.player.as_str(), dto.turn.as_str()), ("black", "black"));
    let back = r.zone.take_back().unwrap();
    assert_eq!((back.player.as_str(), back.moves.len()), ("white", 0));
}

#[test]
fn moving_the_engines_piece_takes_over_its_side() {
    let r = rig();
    r.zone.start(config(fake_uci(), &[("Delay", "1000")]), &slow(setup(true))).unwrap();
    r.play("e2e4");
    let dto = r.play("c7c5");
    assert_eq!((dto.player.as_str(), dto.moves.len(), dto.turn.as_str()), ("black", 2, "white"));
    let dto = r.wait("the engine as White", |d| d.moves.len() == 3);
    assert_eq!(dto.moves[1].san, "c5");
}

#[test]
fn the_coach_asks_before_a_blunder() {
    let r = rig();
    r.start(PlaySetupDto { coach: true, ..from(HANGS, true) });
    let dto = r.play("d1d5");
    let ask = dto.ask.expect("a question");
    assert_eq!((ask.san.as_str(), ask.reply_san.as_deref()), ("Qd5", Some("exd5")));
    assert_eq!(ask.reply_piece.as_deref(), Some("pawn on e6"));
    assert_eq!(dto.moves.len(), 0, "not played yet");
    assert!(r.zone.take_back().is_err() && r.zone.move_now().is_err(), "the answer comes first");
    let dto = r.zone.answer(false).unwrap();
    assert!(dto.ask.is_none() && dto.moves.is_empty());
    // A sound move isn't asked about; the same blunder kept is played.
    assert!(r.play("d1d5").ask.is_some());
    assert_eq!(r.zone.answer(true).unwrap().moves.len(), 1);
    let dto = r.wait("the answer", |d| d.moves.len() == 2);
    assert_eq!(dto.moves[1].san, "exd5");
}

/// A blunder with the engine's piece, taken back, doesn't take its side.
#[test]
fn a_move_taken_back_with_the_coach_leaves_the_engine_its_side() {
    let r = rig();
    r.zone.start(config(fake_uci(), &[("Delay", "1000")]), &from(HANGS, false)).unwrap();
    r.zone.set_coach(true).unwrap();
    let dto = r.play("d1d5");
    assert_eq!((dto.ask.is_some(), dto.player.as_str()), (true, "white"));
    assert_eq!(r.zone.answer(false).unwrap().player, "black");
    r.wait("the engine's own move", |d| d.moves.len() == 1);
}

#[test]
fn hints_and_threats_are_for_the_players_turn() {
    let r = rig();
    r.start(from("4k3/8/4p3/3Q4/8/8/8/4K3 b - - 0 1", false));
    let hint = r.zone.hint().unwrap();
    assert_eq!((hint.san.as_str(), hint.piece.as_str()), ("exd5", "pawn on e6"));
    let threat = r.zone.threat().unwrap().expect("a threat");
    assert!(threat.san.starts_with("Qxe6"), "{threat:?}");
    r.start(slow(setup(false)));
    assert!(r.zone.hint().is_err(), "the engine's turn");
}

#[test]
fn a_finished_game_is_saved_once() {
    let r = rig();
    r.start(from("6k1/5ppp/8/8/8/8/5PPP/3R2K1 w - - 0 1", true));
    let dto = r.play("d1d8");
    let end = dto.outcome.unwrap();
    assert_eq!((end.result.as_str(), end.won), ("1-0", Some(true)));
    let dto = r.wait("the save", |d| d.saved_in.is_some());
    assert_eq!(dto.saved_in.as_deref(), Some("Played games"));
    r.start(setup(true));
    r.zone.close().unwrap();
    let saved = r.saved.lock().unwrap();
    assert_eq!(saved.len(), 1, "nor the empty game after it");
    let headers = &saved[0].headers;
    assert_eq!((headers.white.as_str(), headers.date.as_str()), ("Ana", "2026.12.30"));
    assert_eq!(headers.result, GameResult::WhiteWins);
}

#[test]
fn an_unfinished_game_is_saved_when_it_goes() {
    let r = rig();
    r.start(setup(true));
    r.play("e2e4");
    r.wait("an answer", |d| d.moves.len() == 2);
    r.start(setup(true));
    assert_eq!(r.saved(), 0, "two moves aren't a game");
    r.play("e2e4");
    r.wait("an answer", |d| d.moves.len() == 2);
    r.play("d2d4");
    r.wait("an answer", |d| d.moves.len() == 4);
    r.zone.close().unwrap();
    assert_eq!(r.saved(), 1);
    assert_eq!(r.saved.lock().unwrap()[0].headers.result, GameResult::Unknown);
    assert!(r.zone.view().is_none());
}

/// What's played on from a finished game is another game.
#[test]
fn taking_back_a_finished_game_keeps_the_saved_one() {
    let r = rig();
    r.start(setup(true));
    r.play("e2e4");
    r.wait("an answer", |d| d.moves.len() == 2);
    r.zone.resign().unwrap();
    r.wait("the save", |d| d.saved_in.is_some());
    let dto = r.zone.take_back().unwrap();
    assert!(dto.outcome.is_none() && dto.saved_in.is_none());
    r.play("d2d4");
    r.zone.resign().unwrap();
    r.wait("the other save", |d| d.saved_in.is_some());
    assert_eq!(r.saved(), 2);
}

#[test]
fn a_clock_that_runs_out_ends_the_game() {
    let r = rig();
    let stages = vec![PlayStageDto { moves: None, time_ms: 1200, inc_ms: 0 }];
    r.start(PlaySetupDto { pace: PlayPaceDto::Clock { stages }, ..setup(true) });
    r.play("e2e4");
    let dto = r.wait("the end", |d| d.outcome.is_some());
    assert_eq!(dto.outcome.unwrap().how, "on time");
    assert_eq!(dto.clocks.white_ms, 0);
    let none = PlayPaceDto::Clock { stages: Vec::new() };
    assert!(r.zone.start(config(fake_uci(), &[]), &PlaySetupDto { pace: none, ..setup(true) }).is_err());
}

#[test]
fn stopped_clocks_hold_the_engine_too() {
    let r = rig();
    r.zone.start(config(fake_uci(), &[("Delay", "300")]), &setup(true)).unwrap();
    r.play("e2e4");
    assert!(r.zone.stop_clocks(true).unwrap().clocks.stopped);
    assert!(r.events.recv_timeout(Duration::from_millis(1500)).is_err(), "no move meanwhile");
    r.zone.stop_clocks(false).unwrap();
    r.wait("its move", |d| d.moves.len() == 2);
}

/// An engine that dies says so, and Move now tries again.
#[test]
fn a_failed_engine_can_be_tried_again() {
    let dir = tempfile::tempdir().unwrap();
    let r = rig();
    r.zone.start(config(scripted_fake_uci(dir.path(), "refuse ok"), &[]), &setup(true)).unwrap();
    r.play("e2e4");
    let dto = r.wait("the failure", |d| d.error.is_some());
    assert_eq!(dto.moves.len(), 1);
    r.zone.move_now().unwrap();
    let dto = r.wait("its move", |d| d.moves.len() == 2);
    assert!(dto.error.is_none());
}

/// A zone whose saves fail while `.1` is set, with what was saved.
fn failing() -> (Arc<Zone>, Arc<AtomicBool>, Arc<Mutex<Vec<Game>>>) {
    let fails = Arc::new(AtomicBool::new(true));
    let saved: Arc<Mutex<Vec<Game>>> = Arc::default();
    let (failing, into) = (fails.clone(), saved.clone());
    let zone = Zone::new(Hooks {
        changed: Box::new(|_| {}),
        lines: Arc::new(|_| {}),
        save: Box::new(move |game, _| {
            if failing.load(Ordering::SeqCst) {
                return Err(AppError::invalid("disk full"));
            }
            into.lock().unwrap().push(game.clone());
            Ok(GameHome { path: "Played games.chessdb".into(), uid: chess_db::GameUid::from_bytes([7; 16]) })
        }),
        ratings: Box::new(|| Ok(Vec::new())),
        rate: Box::new(|_| Ok(())),
    });
    (zone, fails, saved)
}

fn until(what: &str, is: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !is() {
        assert!(Instant::now() < end, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// A game that couldn't be saved stays, whatever comes next, until it can.
#[test]
fn a_game_that_cant_be_saved_is_kept_for_later() {
    let (zone, fails, saved) = failing();
    let error = || zone.view().and_then(|d| d.save_error).unwrap_or_default();
    zone.start(config(fake_uci(), &[]), &setup(true)).unwrap();
    zone.play(Square::E2, Square::E4, None).unwrap();
    zone.resign().unwrap();
    until("the failure", || error() == "disk full");
    // Neither taking back nor a new game loses it.
    zone.take_back().unwrap();
    zone.start(config(fake_uci(), &[]), &setup(true)).unwrap();
    until("the next game to say so", || error().contains("earlier game") && error().contains("disk full"));
    assert!(zone.close().is_err());
    assert!(zone.view().is_some(), "the window may stay open");
    fails.store(false, Ordering::SeqCst);
    zone.close().unwrap();
    let saved = saved.lock().unwrap();
    assert_eq!((saved.len(), saved[0].headers.result), (1, GameResult::BlackWins));
}

/// An unfinished game that couldn't be saved comes back, with its clocks
/// stopped, and is saved once in the end.
#[test]
fn a_close_that_fails_gives_the_game_back() {
    let (zone, fails, saved) = failing();
    zone.start(config(fake_uci(), &[]), &setup(true)).unwrap();
    for (n, (from, to)) in [(Square::E2, Square::E4), (Square::D2, Square::D4)].into_iter().enumerate() {
        zone.play(from, to, None).unwrap();
        until("an answer", || zone.view().unwrap().moves.len() == 2 * n + 2);
    }
    assert!(zone.close().is_err());
    let dto = zone.view().unwrap();
    assert_eq!((dto.moves.len(), dto.clocks.stopped), (4, true));
    zone.play(Square::A2, Square::A3, None).unwrap();
    until("the game going on", || zone.view().unwrap().moves.len() == 6);
    fails.store(false, Ordering::SeqCst);
    zone.close().unwrap();
    let saved = saved.lock().unwrap();
    assert_eq!(saved.len(), 1);
    assert!(zone.view().is_none());
}

/// A slow save doesn't hold a new game up, nor let the old one go on.
#[test]
fn the_old_game_is_over_when_a_new_one_starts() {
    let saved: Arc<Mutex<Vec<Game>>> = Arc::default();
    let into = saved.clone();
    let zone = Zone::new(Hooks {
        changed: Box::new(|_| {}),
        lines: Arc::new(|_| {}),
        save: Box::new(move |game, _| {
            std::thread::sleep(Duration::from_millis(800));
            into.lock().unwrap().push(game.clone());
            Ok(GameHome { path: "Played games.chessdb".into(), uid: chess_db::GameUid::from_bytes([7; 16]) })
        }),
        ratings: Box::new(|| Ok(Vec::new())),
        rate: Box::new(|_| Ok(())),
    });
    zone.start(config(fake_uci(), &[]), &setup(true)).unwrap();
    for (n, (from, to)) in [(Square::E2, Square::E4), (Square::D2, Square::D4)].into_iter().enumerate() {
        zone.play(from, to, None).unwrap();
        until("an answer", || zone.view().unwrap().moves.len() == 2 * n + 2);
    }
    let asked = Instant::now();
    let dto = zone.start(config(fake_uci(), &[]), &setup(true)).unwrap();
    assert!(asked.elapsed() < Duration::from_millis(700) && dto.moves.is_empty());
    zone.resign().unwrap();
    zone.close().unwrap();
    assert_eq!(saved.lock().unwrap().len(), 1, "the old game once, and not the empty one");
}

/// Replaying the move that ended a game doesn't save it again.
#[test]
fn the_same_end_is_saved_once() {
    let r = rig();
    r.start(from("6k1/5ppp/8/8/8/8/5PPP/3R2K1 w - - 0 1", true));
    r.play("d1d8");
    r.wait("the save", |d| d.saved_in.is_some());
    assert!(r.zone.take_back().unwrap().saved_in.is_none());
    let dto = r.zone.replay().unwrap();
    assert!(dto.outcome.is_some() && dto.saved_in.is_some());
    r.zone.close().unwrap();
    assert_eq!(r.saved(), 1);
}

/// The engine's error goes when it moves again, however it came to.
#[test]
fn an_error_goes_when_the_engine_is_back() {
    let dir = tempfile::tempdir().unwrap();
    let r = rig();
    r.zone.start(config(scripted_fake_uci(dir.path(), "refuse ok"), &[]), &setup(true)).unwrap();
    r.play("e2e4");
    r.wait("the failure", |d| d.error.is_some());
    r.zone.stop_clocks(true).unwrap();
    r.zone.stop_clocks(false).unwrap();
    let dto = r.wait("its move", |d| d.moves.len() == 2);
    assert!(dto.error.is_none() && r.zone.is_playing());
}

/// The engine's score is of the side it has, and of this position.
#[test]
fn a_draw_isnt_agreed_on_an_old_score() {
    let r = rig();
    let start = from("4k3/8/8/8/8/8/4P3/4K3 w - - 0 60", true);
    r.start(slow(PlaySetupDto { ..start }));
    r.play("e2e4");
    r.zone.lock().current.as_mut().unwrap().score = Some(Score::Cp(-900));
    // The engine's side now has the better game.
    r.play("e8e7");
    assert_eq!(r.zone.lock().current.as_ref().unwrap().score, Some(Score::Cp(900)));
    assert!(!r.zone.offer_draw().unwrap().0);
    r.zone.take_back().unwrap();
    assert_eq!(r.zone.lock().current.as_ref().unwrap().score, None);
}

#[test]
fn the_window_hears_that_the_coach_looks() {
    let r = rig();
    r.start(PlaySetupDto { coach: true, ..setup(true) });
    r.play("e2e4");
    let dto = r.wait("the check", |d| d.checking);
    assert!(!dto.clocks.running && dto.moves.is_empty());
}

#[test]
fn the_engines_thoughts_and_scores_are_shown() {
    let r = rig();
    r.start(setup(true));
    r.play("e2e4");
    let dto = r.wait("its move", |d| d.moves.len() == 2);
    assert!(dto.moves[0].eval.is_none() && dto.moves[1].eval.is_some());
    let last = r.lines.try_iter().last().expect("its thoughts");
    assert_eq!(last.fen, dto.moves[0].fen);
    assert_eq!(last.lines[0].moves[0].uci, dto.moves[1].uci);
    assert!(r.zone.take_back().unwrap().moves.is_empty());
}

/// Infinite analysis: both sides are moved, one at a time, the clocks stand
/// and the lines follow the position; then the game goes on.
#[test]
fn an_analysis_follows_the_board_and_the_game_goes_on() {
    let r = rig();
    r.start(setup(true));
    let dto = r.zone.set_mode(PlayModeDto::Analysis).unwrap();
    assert!(dto.clocks.stopped && r.zone.is_playing());
    let lines = |fen: &str| {
        let until = Instant::now() + Duration::from_secs(20);
        while let Ok(l) = r.lines.recv_timeout(until.saturating_duration_since(Instant::now())) {
            assert_eq!(l.error, None);
            if l.fen == fen && !l.lines.is_empty() {
                return;
            }
        }
        panic!("no lines for {fen}");
    };
    r.zone.analyse(None).unwrap();
    lines(&dto.start_fen);
    r.play("e2e4");
    let dto = r.play("e7e5");
    assert_eq!((dto.moves.len(), dto.player.as_str()), (2, "white"), "nobody takes a side over");
    r.zone.analyse(Some(1)).unwrap();
    lines(&dto.moves[0].fen);
    assert!(r.zone.resign().is_err() && r.zone.hint().is_err());
    assert_eq!(r.zone.take_back().unwrap().moves.len(), 1, "one move");
    assert_eq!(r.zone.replay().unwrap().moves.len(), 2);
    r.zone.take_back().unwrap();
    let dto = r.zone.set_mode(PlayModeDto::Play).unwrap();
    assert_eq!((dto.player.as_str(), dto.clocks.stopped), ("black", false), "the side to move is yours");
    assert!(r.zone.watch.lock().unwrap().is_none(), "its engine quit");
    r.play("e7e5");
    r.wait("the engine as White", |d| d.moves.len() == 3);
}

#[test]
fn a_switched_off_engine_doesnt_answer() {
    let r = rig();
    r.start(setup(true));
    r.zone.set_mode(PlayModeDto::Off).unwrap();
    assert_eq!(r.play("e2e4").player, "white");
    assert!(r.events.recv_timeout(Duration::from_millis(900)).is_err());
    let details = PlayDetailsDto { event: "Club".into(), ..PlayDetailsDto::default() };
    r.zone.set_details(details).unwrap();
    assert_eq!(r.zone.game().unwrap().headers.event, "Club");
    r.zone.set_mode(PlayModeDto::Play).unwrap();
    r.wait("its answer", |d| d.moves.len() == 2);
}

fn note(text: &str, nags: &[u8]) -> PlayNoteDto {
    PlayNoteDto { text: text.into(), nags: nags.to_vec() }
}

/// Waits for a save of the zone's own thread.
fn eventually(what: &str, f: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !f() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn a_game_saved_by_hand_is_replaced_at_its_end_with_its_notes() {
    let r = rig();
    r.start(setup(true));
    assert!(r.zone.save_now().is_err(), "nothing to save");
    r.play("e2e4");
    r.wait("its answer", |d| d.moves.len() == 2);
    r.zone.save_now().unwrap();
    r.zone.set_note(1, note("Best by test", &[1])).unwrap();
    r.zone.set_medals(Medals::from_tag("Tactics").unwrap()).unwrap();
    eventually("notes saved", || r.saved.lock().unwrap()[0].headers.get_extra(MEDALS_TAG).is_some());
    r.zone.resign().unwrap();
    r.wait("saved", |d| d.saved_in.is_some());
    r.zone.set_note(0, note("A blitz game", &[])).unwrap();
    eventually("the last note", || !r.saved.lock().unwrap()[0].root().comment_after.is_empty());
    let saved = r.saved.lock().unwrap();
    assert_eq!(saved.len(), 1, "one game");
    let first = saved[0].node(saved[0].root().children[0]);
    assert_eq!((first.comment_after.as_str(), first.nags.as_slice()), ("Best by test", &[Nag(1)][..]));
    assert_eq!(saved[0].headers.result, GameResult::BlackWins);
}

#[test]
fn notes_go_with_the_moves_they_are_about() {
    let r = rig();
    r.start(setup(true));
    r.zone.set_mode(PlayModeDto::Off).unwrap();
    r.play("e2e4");
    r.zone.set_note(1, note("x", &[])).unwrap();
    r.zone.take_back().unwrap();
    assert_eq!(r.zone.replay().unwrap().moves[0].note.text, "x");
    r.zone.take_back().unwrap();
    let PlayAnswerDto::Played { state } = r.zone.play(Square::D2, Square::D4, None).unwrap() else {
        panic!()
    };
    assert_eq!(state.moves[0].note.text, "", "another move");
}

const LOADED: &str = "[White \"Tal\"]\n[Black \"Smyslov\"]\n[Result \"1-0\"]\n\n1. e4 {King} (1. d4) c6 1-0";

#[test]
fn a_loaded_game_keeps_its_variations_until_its_played_on() {
    let r = rig();
    let game = chess_core::pgn::read_pgn_str(LOADED).remove(0);
    let dto = r.zone.load(config(fake_uci(), &[]), &setup(true), game, Medals::default(), None).unwrap();
    assert_eq!((dto.white.as_str(), dto.result.as_deref()), ("Tal", Some("1-0")));
    assert!(dto.loaded && dto.mode == PlayModeDto::Off && dto.moves[0].note.text == "King");
    r.zone.set_note(2, note("Caro-Kann", &[])).unwrap();
    r.zone.save_now().unwrap();
    assert_eq!(r.saved.lock().unwrap()[0].root().children.len(), 2, "the variation too");
    let dto = r.zone.set_mode(PlayModeDto::Play).unwrap();
    assert_eq!((dto.white.as_str(), dto.loaded), ("Ana", false), "the player's game now");
    r.play("d2d4");
    r.wait("its answer", |d| d.moves.len() == 4);
    r.zone.save_now().unwrap();
    assert_eq!(r.saved.lock().unwrap().len(), 2, "another game");
}

#[test]
fn a_game_the_database_app_has_isnt_written_over() {
    let r = rig();
    r.start(setup(true));
    r.zone.set_mode(PlayModeDto::Off).unwrap();
    r.play("e2e4");
    r.zone.save_now().unwrap();
    r.zone.hand_over();
    r.zone.set_mode(PlayModeDto::Play).unwrap();
    r.zone.resign().unwrap();
    r.wait("saved", |d| d.saved_in.is_some());
    assert_eq!(r.saved.lock().unwrap().len(), 2);
    r.zone.hand_over();
    assert!(r.zone.set_note(1, note("x", &[])).is_err());
}

#[test]
fn the_engine_plays_from_its_book_and_the_player_has_a_bonus() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.bin");
    let mut pos = Chess::default();
    pos.play_unchecked(parse_uci(&pos, "e2e4").unwrap());
    let reply = chess_core::polyglot::encode_move(parse_uci(&pos, "a7a6").unwrap()).unwrap();
    let mut file = File::create(&path).unwrap();
    chess_core::polyglot::write_position(&mut file, chess_core::polyglot::key(&pos), &mut [(reply, 5)])
        .unwrap();
    let r = rig();
    r.zone.set_book(Some(PlayBook { path, until: 10 }));
    let stages = vec![PlayStageDto { moves: None, time_ms: 60_000, inc_ms: 0 }];
    let pace = PlayPaceDto::Clock { stages };
    let dto = r.start(PlaySetupDto { pace, bonus_ms: 30_000, ..setup(true) });
    assert_eq!((dto.clocks.white_ms, dto.clocks.black_ms), (90_000, 60_000));
    r.play("e2e4");
    let dto = r.wait("the book's move", |d| d.moves.len() == 2);
    assert_eq!(dto.moves[1].san, "a6");
    assert_eq!(r.zone.take_back().unwrap().clocks.white_ms, 90_000);
}

/// TRN-08: lines are entered while the game goes on, legal or not; nothing
/// is told before the game is over, and then they're saved with it.
#[test]
fn calculations_are_kept_scored_and_saved() {
    let r = rig();
    let at = |s: &str| (s[..2].parse().unwrap(), s[2..4].parse().unwrap());
    let calc = |text: &str| {
        let (from, to) = at(text);
        match r.zone.calc_move(from, to, None).unwrap() {
            PlayAnswerDto::Played { state } => *state,
            other => panic!("{text}: {other:?}"),
        }
    };
    assert!(r.zone.calc_move(Square::E2, Square::E4, None).is_err(), "no game");
    r.start(slow(from(HANGS, true)));
    assert!(r.zone.calculate(None).unwrap().calculations[0].open);
    let before = calc("d1d5");
    assert_eq!((before.moves.len(), before.dests.is_empty()), (0, false), "the game stands");
    // The pawn takes, then the queen that's gone moves on.
    calc("e6d5");
    let dto = calc("d5d8");
    let c = &dto.calculations[0];
    assert_eq!(c.steps.iter().map(|s| s.san.as_str()).collect::<Vec<_>>(), ["Qd5", "exd5", "d8"]);
    assert_eq!(c.steps[1].uci, "e6d5");
    assert!(c.steps.iter().all(|s| s.legal.is_none() && s.grade.is_none()), "nothing is told");
    assert!(c.board.starts_with("3pk3/"), "as imagined: {}", c.board);
    r.zone.calc_goto(0).unwrap();
    let dto = calc("d1d2");
    assert_eq!(dto.calculations[0].steps[3].parent, 0, "another line");
    assert!(calc("a5a6").calculations[0].steps.len() == 5);
    assert_eq!(r.zone.calc_undo().unwrap().calculations[0].steps.len(), 4);
    r.zone.calc_peek().unwrap();
    let done = r.zone.calc_done(false).unwrap();
    let c = &done.calculations[0];
    assert!(!c.open && !c.scoring && !c.scored && c.peeks == 1, "it waits for the end");
    let pgn = chess_core::pgn::write_game(&r.zone.game().unwrap());
    assert!(
        pgn.contains("d5d8") && !pgn.contains("illegal") && !pgn.contains("Qd5"),
        "nor in its PGN: {pgn}"
    );
    // Played, and the game given up: now it's scored.
    r.play("d1d2");
    r.zone.resign().unwrap();
    let dto = r.wait("the score", |d| d.calculations[0].scored);
    let c = &dto.calculations[0];
    assert_eq!((c.steps[0].legal, c.steps[2].legal, c.illegal), (Some(true), Some(false), 1));
    assert_eq!(c.steps[2].san, "d8 (d5–d8)");
    assert!(c.steps[0].grade.is_some() && c.steps[2].grade.is_none() && c.most == 9, "{c:?}");
    // Saved again with it, once.
    let until = Instant::now() + Duration::from_secs(10);
    let pgn = loop {
        let pgn = r.saved.lock().unwrap().last().map(chess_core::pgn::write_game).unwrap_or_default();
        if pgn.contains("points") || Instant::now() > until {
            break pgn;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let line = pgn.replace('\n', " ");
    assert!(line.contains("( { Calculated: ") || line.contains("({Calculated: "), "{line}");
    assert!(line.contains("1. Qd2") && line.contains("exd5") && line.contains("but illegal: d8"), "{line}");
    assert_eq!(r.saved(), 1);
    // Entered after that, and the game left without Done: kept too.
    r.zone.calculate(Some(1)).unwrap();
    calc("h1h8");
    r.start(slow(setup(true)));
    let until = Instant::now() + Duration::from_secs(10);
    let kept = || chess_core::pgn::write_game(r.saved.lock().unwrap().last().unwrap()).contains("h1h8");
    while !kept() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(kept());
}

#[test]
fn a_calculation_goes_with_the_position() {
    let r = rig();
    r.start(slow(setup(true)));
    r.zone.set_mode(PlayModeDto::Off).unwrap();
    r.play("e2e4");
    r.zone.calculate(None).unwrap();
    r.zone.calc_move(Square::E7, Square::E5, None).unwrap();
    assert!(r.zone.calc_hint().unwrap().is_some());
    // Put away, it isn't scored, and gone on with it has its lines.
    let c = r.zone.calc_done(true).unwrap().calculations.remove(0);
    assert!(c.minimized && !c.open && !c.scoring && !c.scored);
    let c = r.zone.calculate(None).unwrap().calculations.remove(0);
    assert!(c.open && !c.minimized && c.steps.len() == 1);
    // Nobody to give it away to: scored at once. At the game's end it's a comment.
    r.zone.calc_done(false).unwrap();
    r.wait("the score", |d| d.calculations.first().is_some_and(|c| c.scored));
    let game = r.zone.game().unwrap();
    assert_eq!(game.mainline_len(), 1, "not a move of the game");
    let pgn = chess_core::pgn::write_game(&game);
    assert!(pgn.contains("1...e5"), "{pgn}");
    // Another move instead: the position is gone, and what was calculated there.
    r.zone.take_back().unwrap();
    assert!(r.zone.view().unwrap().calculations.is_empty());
    assert_eq!(r.zone.replay().unwrap().calculations.len(), 1, "and back");
    r.zone.take_back().unwrap();
    assert!(r.play("d2d4").calculations.is_empty());
    // Taken back while it's scored: it's scored for the position it was made in.
    r.zone.calculate(None).unwrap();
    r.zone.calc_move(Square::D7, Square::D5, None).unwrap();
    r.zone.calc_done(false).unwrap();
    r.zone.take_back().unwrap();
    std::thread::sleep(Duration::from_millis(100));
    let mut dto = r.zone.replay().unwrap();
    let until = Instant::now() + Duration::from_secs(20);
    // The score may have come while the position was gone: no event is due then.
    while !dto.calculations[0].scored && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(20));
        dto = r.zone.view().unwrap();
    }
    let c = &dto.calculations[0];
    assert!(c.scored && c.steps[0].grade.is_some() && c.error.is_none(), "{c:?}");
    // An empty one isn't kept.
    r.zone.calculate(Some(0)).unwrap();
    assert_eq!(r.zone.calc_done(false).unwrap().calculations.len(), 1, "only the scored one");
}

/// PLAY-05: the same engine, whose moves the style chooses.
#[test]
fn an_opponent_has_its_style_its_openings_and_its_name() {
    let r = rig();
    let hyper = PlaySetupDto { opponent: Some(PlayOpponentDto::Hypermodern), ..setup(false) };
    let first = r.start(hyper);
    assert_eq!(first.opponent, Some(PlayOpponentDto::Hypermodern));
    assert!(first.white.starts_with("Hypermodern ("), "{}", first.white);
    let dto = r.wait("its first move", |d| d.moves.len() == 1);
    assert!(["g1f3", "b2b3"].contains(&dto.moves[0].uci.as_str()), "{}", dto.moves[0].uci);

    // The queens can be traded: the endgame player does, at the same score.
    let fen = "3qk3/8/8/8/8/8/8/3QK2R w K - 0 1";
    r.start(PlaySetupDto { opponent: Some(PlayOpponentDto::Endgame), ..from(fen, false) });
    let dto = r.wait("its move", |d| d.moves.len() == 1);
    assert!(dto.error.is_none() && dto.moves[0].eval.is_some());
    assert_eq!(dto.moves[0].uci, "d1d8");
    while let Ok(lines) = r.lines.try_recv() {
        assert!(lines.lines.len() <= 1, "only its own line is shown");
    }

    // An engine that shows one line only plays as it is.
    let mut plain = config(fake_uci(), &[]);
    plain.declared.retain(|o| o.name() != "MultiPV");
    let dto = r.zone.start(plain, &PlaySetupDto { opponent: Some(PlayOpponentDto::Timid), ..setup(true) });
    assert_eq!(dto.unwrap().opponent, None);
}

/// Another engine plays, and the default one still helps.
#[test]
fn the_engine_that_plays_isnt_the_one_that_helps() {
    let dir = tempfile::tempdir().unwrap();
    let r = rig();
    // This one can be started once: as the opponent, not as the coach too.
    let plays =
        EngineConfig { name: "Mine".into(), ..config(scripted_fake_uci(dir.path(), "ok refuse"), &[]) };
    let helps = EngineConfig { name: "Helper".into(), ..config(fake_uci(), &[]) };
    let first = r.zone.start(Engines { plays, helps }, &setup(false)).unwrap();
    assert_eq!((first.white.as_str(), first.helper.as_str()), ("Mine", "Helper"));
    let dto = r.wait("its move", |d| d.moves.len() == 1);
    assert!(dto.error.is_none());
    assert!(r.zone.hint().is_ok(), "the other engine advises");
}

/// Leela takes seconds to load its network, and that isn't thinking.
#[test]
fn an_engine_that_loads_loses_no_time() {
    for script in ["slow:1800", "load:1800"] {
        let dir = tempfile::tempdir().unwrap();
        let r = rig();
        let stage = PlayStageDto { moves: None, time_ms: 1000, inc_ms: 0 };
        let blitz = PlaySetupDto { pace: PlayPaceDto::Clock { stages: vec![stage] }, ..setup(true) };
        r.zone.start(config(scripted_fake_uci(dir.path(), script), &[]), &blitz).unwrap();
        r.play("e2e4");
        let dto = r.wait("its move, or the end", |d| d.moves.len() == 2 || d.outcome.is_some());
        assert!(dto.outcome.is_none(), "{script}: {:?}", dto.outcome);
        assert!(dto.clocks.black_ms > 500, "{script}: {}", dto.clocks.black_ms);
        assert!(dto.clocks.running, "the player's clock goes");
    }
}

/// Nothing waits for an engine that loads once it isn't wanted any more.
#[test]
fn an_engine_that_loads_holds_nothing_up() {
    let dir = tempfile::tempdir().unwrap();
    let loads = || {
        let path = dir.path().join("loads");
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir(&path).unwrap();
        config(scripted_fake_uci(&path, "load:20000"), &[])
    };
    let soon = |since: Instant, what: &str| assert!(since.elapsed() < Duration::from_secs(5), "{what}");
    let wait = || std::thread::sleep(Duration::from_millis(300));

    // The opponent's, when another plays instead.
    let r = rig();
    r.zone.start(loads(), &setup(false)).unwrap();
    wait();
    let since = Instant::now();
    r.start(setup(false));
    r.wait("the other engine's move", |d| d.moves.len() == 1);
    soon(since, "another opponent");

    // And when the window closes.
    r.zone.start(loads(), &setup(false)).unwrap();
    wait();
    let since = Instant::now();
    r.zone.close().unwrap();
    soon(since, "closing with the opponent loading");

    // The coach's and the analysis's.
    let engines = Engines { plays: config(fake_uci(), &[]), helps: loads() };
    r.zone.start(engines, &setup(true)).unwrap();
    std::thread::scope(|s| {
        s.spawn(|| assert!(r.zone.hint().is_err()));
        wait();
        let since = Instant::now();
        r.zone.close().unwrap();
        soon(since, "closing with the coach loading");
    });
    let engines = Engines { plays: config(fake_uci(), &[]), helps: loads() };
    r.zone.start(engines, &setup(true)).unwrap();
    r.zone.set_mode(PlayModeDto::Analysis).unwrap();
    std::thread::scope(|s| {
        s.spawn(|| r.zone.analyse(None).unwrap());
        wait();
        let since = Instant::now();
        r.zone.set_mode(PlayModeDto::Play).unwrap();
        soon(since, "ending an analysis that loads");
    });
}

/// The window closes after 3 s, whatever its engines do.
#[test]
fn a_game_is_saved_before_its_engines_stop() {
    let dir = tempfile::tempdir().unwrap();
    let r = rig();
    // It hangs before it says anything.
    let helps = config(scripted_fake_uci(dir.path(), "slow:20000"), &[]);
    r.zone.start(Engines { plays: config(fake_uci(), &[]), helps }, &setup(true)).unwrap();
    for (mv, moves) in [("e2e4", 2), ("d2d4", 4), ("a2a3", 6)] {
        r.play(mv);
        r.wait("its answer", |d| d.moves.len() == moves);
    }
    std::thread::scope(|s| {
        s.spawn(|| assert!(r.zone.hint().is_err()));
        std::thread::sleep(Duration::from_millis(300));
        let since = Instant::now();
        r.zone.close().unwrap();
        assert!(since.elapsed() < Duration::from_secs(3), "{:?}", since.elapsed());
    });
    assert_eq!(r.saved(), 1);

    // With an engine that can't be interrupted, it's saved all the same.
    r.start(setup(true));
    for (mv, moves) in [("e2e4", 2), ("d2d4", 4), ("a2a3", 6)] {
        r.play(mv);
        r.wait("its answer", |d| d.moves.len() == moves);
    }
    let busy = r.zone.player.lock().unwrap();
    std::thread::scope(|s| {
        s.spawn(|| r.zone.close().unwrap());
        until("the game is saved", || r.saved() == 2);
        drop(busy);
    });
}

/// The window counts down by itself: it must hear that the clock goes again.
#[test]
fn the_clock_goes_on_screen_when_the_engine_is_ready() {
    for script in ["ok", "load:100"] {
        let dir = tempfile::tempdir().unwrap();
        let r = rig();
        let stage = PlayStageDto { moves: None, time_ms: 60_000, inc_ms: 0 };
        let blitz = PlaySetupDto { pace: PlayPaceDto::Clock { stages: vec![stage] }, ..setup(true) };
        let plays = config(scripted_fake_uci(dir.path(), script), &[("Delay", "1000")]);
        r.zone.start(plays, &blitz).unwrap();
        r.play("e2e4");
        r.wait("the clock to stand", |d| d.moves.len() == 1 && !d.clocks.running);
        r.wait("the clock to go", |d| d.moves.len() == 1 && d.clocks.running);
    }
}

// ---- rated games (PLAY-06) -------------------------------------------------------

fn rated(white: bool) -> PlaySetupDto {
    let stages = vec![PlayStageDto { moves: None, time_ms: 300_000, inc_ms: 0 }];
    PlaySetupDto {
        pace: PlayPaceDto::Clock { stages },
        elo: Some(1600),
        coach: true,
        rated: true,
        ..setup(white)
    }
}

#[test]
fn a_rated_game_changes_the_rating_once() {
    let r = rig();
    let dto = r.start(rated(true));
    let counts = dto.rated.unwrap();
    assert_eq!((counts.rating, counts.after, counts.can_cancel), (1500, None, true));
    assert!(!dto.coach, "no coach");
    r.play("e2e4");
    r.wait("the answer", |d| d.moves.len() == 2);
    let over = r.zone.resign().unwrap();
    // 200 × the 36 % expected against 1600.
    assert_eq!(over.rated.unwrap().after, Some(1428));
    r.wait("its rating saved", |d| d.saved_in.is_some() && d.rated.as_ref().is_some_and(|x| x.recorded));
    let games = r.rated.lock().unwrap().clone();
    assert_eq!(games.len(), 1);
    assert_eq!((games[0].score, games[0].elo, games[0].after), (PlayScoreDto::Lost, 1600, 1428));
    let saved = r.saved.lock().unwrap()[0].headers.clone();
    assert_eq!(
        (saved.white_elo, saved.black_elo, saved.event.as_str()),
        (Some(1500), Some(1600), "Rated game")
    );

    // Taken back and lost again, it's a casual game.
    let back = r.zone.take_back().unwrap();
    assert!(back.rated.is_none());
    r.zone.hint().expect("help again");
    r.play("d2d4");
    r.wait("the answer", |d| d.moves.len() == 2);
    r.zone.resign().unwrap();
    eventually("the second game saved", || r.saved() == 2);
    assert_eq!(r.rated.lock().unwrap().len(), 1);

    // The next one starts from the new rating.
    assert_eq!(r.start(rated(false)).rated.unwrap().rating, 1428);
}

#[test]
fn a_rated_game_allows_no_help() {
    let r = rig();
    r.start(rated(true));
    r.play("e2e4");
    let dto = r.wait("the answer", |d| d.moves.len() == 2);
    assert!(dto.moves.iter().all(|m| m.eval.is_none()), "no scores");
    assert!(r.lines.try_recv().is_err(), "nor thoughts");
    let z = &r.zone;
    assert!(z.hint().is_err() && z.threat().is_err() && z.calculate(None).is_err());
    assert!(z.take_back().is_err() && z.move_now().is_err() && z.stop_clocks(true).is_err());
    assert!(z.set_mode(PlayModeDto::Analysis).is_err() && z.set_coach(true).is_err());
    assert!(z.check_casual().is_err() && z.cancel().is_err());
    assert!(z.start(config(fake_uci(), &[]), &setup(true)).is_err(), "no other game meanwhile");
    assert_eq!(z.view().unwrap().moves.len(), 2, "it goes on");
    assert!(!z.view().unwrap().clocks.stopped);
    let over = z.resign().unwrap();
    assert!(over.moves[1].eval.is_some(), "the scores are there after it");
}

#[test]
fn the_engines_pieces_are_its_own_in_a_rated_game() {
    let r = rig();
    r.zone.start(config(fake_uci(), &[("Delay", "1000")]), &rated(true)).unwrap();
    assert!(r.play("e2e4").dests.is_empty());
    assert!(matches!(r.zone.play(Square::E7, Square::E5, None), Ok(PlayAnswerDto::Illegal)));
}

#[test]
fn a_rated_game_can_be_cancelled_before_it_counts() {
    let r = rig();
    r.zone.start(config(fake_uci(), &[("Delay", "1000")]), &rated(true)).unwrap();
    r.play("e2e4");
    assert!(r.zone.resign().is_err());
    r.zone.cancel().unwrap();
    assert!(r.zone.view().is_none());
    assert_eq!((r.saved(), r.rated.lock().unwrap().len()), (0, 0));
}

#[test]
fn closing_the_window_loses_a_rated_game() {
    let r = rig();
    r.start(rated(true));
    r.play("e2e4");
    r.wait("the answer", |d| d.moves.len() == 2);
    r.zone.close().unwrap();
    assert_eq!(r.rated.lock().unwrap()[0].score, PlayScoreDto::Lost);
    assert_eq!(r.saved(), 1);
}

#[test]
fn a_rated_game_needs_clocks_a_rating_and_the_usual_position() {
    let r = rig();
    let refused = |s: PlaySetupDto| assert!(r.zone.start(config(fake_uci(), &[]), &s).is_err());
    refused(PlaySetupDto { pace: PlayPaceDto::MoveTime { ms: 100 }, ..rated(true) });
    refused(PlaySetupDto { elo: None, ..rated(true) });
    refused(PlaySetupDto { start: from(HANGS, true).start, ..rated(true) });
    let strong = r.start(PlaySetupDto { elo: Some(3900), bonus_ms: 60_000, ..rated(true) });
    assert_eq!(strong.elo, Some(2500), "as strong as the engine can be held to");
    assert_eq!(strong.clocks.white_ms, 300_000, "no bonus");
}

#[test]
fn a_clock_that_runs_out_before_both_moved_doesnt_count() {
    let stages = vec![PlayStageDto { moves: None, time_ms: 1000, inc_ms: 0 }];
    let short = |white| PlaySetupDto { pace: PlayPaceDto::Clock { stages: stages.clone() }, ..rated(white) };
    let r = rig();
    r.start(short(false));
    let over = r.wait("the player's flag", |d| d.outcome.is_some());
    assert_eq!((over.moves.len(), over.rated.unwrap().after), (1, None));
    r.zone.start(config(fake_uci(), &[("Delay", "100000")]), &short(true)).unwrap();
    r.play("e2e4");
    let over =
        r.wait("the engine's flag", |d| d.outcome.is_some() && d.moves.len() == 1 && d.player == "white");
    assert_eq!(over.rated.unwrap().after, None);
    r.zone.close().unwrap();
    assert!(r.rated.lock().unwrap().is_empty());
    assert!(r.saved.lock().unwrap().iter().all(|g| g.headers.event == "Play zone"));
}

/// The engine's score is from before the player's last move until it answers.
#[test]
fn a_draw_in_a_rated_game_is_offered_on_the_players_turn() {
    let r = rig();
    // Rated games start from the usual position: this one is made one later.
    let st = PlaySetupDto { rated: false, coach: false, ..rated(true) };
    let start = from("q3k3/8/4p3/8/8/8/7P/3QK3 b - - 0 30", true).start;
    r.zone.start(config(fake_uci(), &[("Delay", "1000")]), &PlaySetupDto { start, ..st }).unwrap();
    r.zone.lock().current.as_mut().unwrap().rated = Some(Rated {
        speed: Speed::Blitz,
        rating: 1500,
        games: 0,
        after: None,
        recorded: false,
        error: None,
        failed: false,
        refused: None,
    });
    r.wait("its move", |d| d.moves.len() == 1);
    r.play("d1d5");
    assert!(r.zone.offer_draw().is_err(), "it's thinking");
    r.wait("its answer", |d| d.moves.len() == 3);
    r.zone.lock().current.as_mut().unwrap().score = Some(Score::Cp(500));
    assert!(!r.zone.offer_draw().unwrap().0, "it's better");
    assert!(r.zone.offer_draw().is_err(), "not again at once");
}

/// A zone whose ratings can't be saved while the flag is set; the games it
/// saved, each with whether it replaced one.
#[allow(clippy::type_complexity)]
fn unrated() -> (Arc<Zone>, Arc<AtomicBool>, Arc<Mutex<Vec<(Game, bool)>>>) {
    let bad = Arc::new(AtomicBool::new(true));
    let saves: Arc<Mutex<Vec<(Game, bool)>>> = Arc::default();
    let (fails, into) = (bad.clone(), saves.clone());
    let zone = Zone::new(Hooks {
        changed: Box::new(|_| {}),
        lines: Arc::new(|_| {}),
        save: Box::new(move |game, home| {
            into.lock().unwrap().push((game.clone(), home.is_some()));
            Ok(GameHome { path: "P.chessdb".into(), uid: chess_db::GameUid::from_bytes([7; 16]) })
        }),
        ratings: Box::new(|| Ok(Vec::new())),
        rate: Box::new(move |_| match fails.load(Ordering::SeqCst) {
            true => Err(AppError::invalid("disk full")),
            false => Ok(()),
        }),
    });
    (zone, bad, saves)
}

#[test]
fn a_rating_that_cant_be_saved_doesnt_hold_up_games() {
    let (zone, bad, _) = unrated();
    zone.start(config(fake_uci(), &[]), &rated(true)).unwrap();
    zone.play(Square::E2, Square::E4, None).unwrap();
    until("the answer", || zone.view().unwrap().moves.len() == 2);
    zone.resign().unwrap();
    let told = || zone.view().unwrap().rated.unwrap();
    until("the reason", || told().error.is_some());
    let over = zone.view().unwrap();
    assert!(over.saved_in.is_some() && over.save_error.is_none() && !told().recorded);

    zone.start(config(fake_uci(), &[]), &setup(true)).unwrap();
    zone.play(Square::D2, Square::D4, None).unwrap();
    until("the answer", || zone.view().unwrap().moves.len() == 2);
    zone.save_now().expect("the casual game is saved");
    assert!(zone.close().unwrap_err().message.contains("rated game"));
    bad.store(false, Ordering::SeqCst);
    zone.close().unwrap();
}

#[test]
fn a_rated_game_can_be_left_until_a_failed_engine_moves_again() {
    let r = rig();
    r.start(rated(true));
    r.play("e2e4");
    r.wait("the answer", |d| d.moves.len() == 2);
    let engine = |options| r.zone.lock().current.as_mut().unwrap().config = config(fake_uci(), options);
    engine(&[("CrashOnGo", "true")]);
    r.play("d2d4");
    r.wait("the failure", |d| d.error.is_some());
    engine(&[("Delay", "1500")]);
    assert!(r.zone.move_now().unwrap().rated.unwrap().can_cancel, "it may hang");
    let dto = r.wait("its move", |d| d.moves.len() == 4);
    assert!(!dto.rated.unwrap().can_cancel);
}

#[test]
fn a_rated_game_taken_back_and_replayed_is_the_same_one() {
    let r = rig();
    r.start(rated(true));
    r.play("e2e4");
    r.wait("the answer", |d| d.moves.len() == 2);
    r.zone.resign().unwrap();
    r.wait("its rating saved", |d| d.saved_in.is_some() && d.rated.as_ref().is_some_and(|x| x.recorded));
    assert!(r.zone.take_back().unwrap().rated.is_none());
    r.zone.replay().unwrap();
    let again = r.zone.resign().unwrap().rated.unwrap();
    assert_eq!((again.after, again.recorded), (Some(1428), true));
    r.zone.close().unwrap();
    assert_eq!((r.rated.lock().unwrap().len(), r.saved()), (1, 1));
    assert_eq!(r.saved.lock().unwrap()[0].headers.event, "Rated game");
}

/// The window stays open as the rating isn't saved, but the game was.
#[test]
fn a_game_saved_by_a_close_that_failed_isnt_saved_twice() {
    let (zone, bad, saves) = unrated();
    zone.start(config(fake_uci(), &[]), &rated(true)).unwrap();
    zone.play(Square::E2, Square::E4, None).unwrap();
    until("the answer", || zone.view().unwrap().moves.len() == 2);
    assert!(zone.close().is_err());
    let over = zone.view().unwrap();
    assert_eq!(
        (over.saved_in.as_deref(), over.rated.unwrap().error.as_deref()),
        (Some("P"), Some("disk full"))
    );
    zone.save_now().unwrap();
    assert_eq!(saves.lock().unwrap().len(), 1);

    // An unfinished one goes on, and its end replaces what was saved.
    zone.start(config(fake_uci(), &[]), &setup(true)).unwrap();
    for (n, (from, to)) in [(Square::E2, Square::E4), (Square::D2, Square::D4)].into_iter().enumerate() {
        zone.play(from, to, None).unwrap();
        until("an answer", || zone.view().unwrap().moves.len() == 2 * n + 2);
    }
    assert!(zone.close().is_err());
    bad.store(false, Ordering::SeqCst);
    zone.play(Square::A2, Square::A3, None).unwrap();
    until("the game going on", || zone.view().unwrap().moves.len() == 6);
    zone.resign().unwrap();
    until("its end saved", || zone.view().unwrap().saved_in.is_some());
    let replaced: Vec<bool> = saves.lock().unwrap().iter().map(|(_, replaced)| *replaced).collect();
    assert_eq!(replaced, [false, false, true]);
}

#[test]
fn a_rating_saved_while_its_game_is_taken_back_shows_no_error() {
    let (zone, bad, _) = unrated();
    zone.start(config(fake_uci(), &[]), &rated(true)).unwrap();
    zone.play(Square::E2, Square::E4, None).unwrap();
    until("the answer", || zone.view().unwrap().moves.len() == 2);
    zone.resign().unwrap();
    until("the reason", || zone.view().unwrap().rated.unwrap().error.is_some());
    zone.take_back().unwrap();
    bad.store(false, Ordering::SeqCst);
    zone.rated_games().unwrap();
    zone.replay().unwrap();
    let again = zone.resign().unwrap().rated.unwrap();
    assert_eq!((again.recorded, again.error), (true, None));
}

#[test]
fn a_game_that_didnt_count_still_doesnt_when_it_ends_again() {
    let r = rig();
    let stages = vec![PlayStageDto { moves: None, time_ms: 1000, inc_ms: 0 }];
    r.start(PlaySetupDto { pace: PlayPaceDto::Clock { stages }, ..rated(false) });
    r.wait("the flag", |d| d.outcome.is_some());
    let seq = r.zone.take_back().unwrap().seq;
    let again = r.wait("the flag again", |d| d.outcome.is_some() && d.seq > seq);
    assert_eq!(again.details.event, "Play zone");
    assert!(again.rated.is_none_or(|x| x.after.is_none() && !x.recorded));
    assert!(r.rated.lock().unwrap().is_empty());
}

/// A style (PLAY-05) would make the opponent's rating untrue.
#[test]
fn a_rated_game_is_against_the_engine_itself() {
    let r = rig();
    let styled = |s| PlaySetupDto { opponent: Some(PlayOpponentDto::Attacker), ..s };
    assert!(r.zone.start(config(fake_uci(), &[]), &styled(rated(true))).is_err());
    assert!(r.zone.view().is_none());

    let engines = || Engines {
        plays: EngineConfig { name: "Mine".into(), ..config(fake_uci(), &[]) },
        helps: config(fake_uci(), &[]),
    };
    let dto = r.zone.start(engines(), &rated(true)).unwrap();
    assert_eq!((dto.black.as_str(), dto.opponent), ("Mine", None));
    r.play("e2e4");
    r.wait("the answer", |d| d.moves.len() == 2);
    // Another opponent is for after it.
    assert!(r.zone.start(engines(), &styled(setup(true))).is_err());
    assert_eq!(r.zone.view().unwrap().game, dto.game);
    r.zone.resign().unwrap();
    eventually("its rating saved", || r.rated.lock().unwrap().len() == 1);
    assert_eq!(r.rated.lock().unwrap()[0].opponent, "Mine");
    let next = r.zone.start(engines(), &styled(setup(true))).unwrap();
    assert!(next.rated.is_none() && next.opponent == Some(PlayOpponentDto::Attacker));
}

#[test]
fn an_engine_that_loads_in_a_rated_game_gives_nobody_time_or_help() {
    let dir = tempfile::tempdir().unwrap();
    let r = rig();
    let stages = vec![PlayStageDto { moves: None, time_ms: 1000, inc_ms: 0 }];
    let short = PlaySetupDto { pace: PlayPaceDto::Clock { stages }, ..rated(true) };
    r.zone.start(config(scripted_fake_uci(dir.path(), "load:1800"), &[]), &short).unwrap();
    r.play("e2e4");
    let dto = r.wait("its clock to stand", |d| d.moves.len() == 1 && !d.clocks.running);
    assert!(!dto.clocks.stopped && dto.rated.unwrap().can_cancel);
    assert!(r.zone.move_now().is_err() && r.zone.stop_clocks(true).is_err() && r.zone.hint().is_err());
    let dto = r.wait("its move, or the end", |d| d.moves.len() == 2 || d.outcome.is_some());
    assert!(dto.outcome.is_none() && dto.clocks.running);
    assert!(dto.clocks.white_ms <= 1000);
    assert!(r.lines.try_recv().is_err(), "no thoughts");
    // The player's goes on, and the game counts now.
    let over = r.wait("the player's flag", |d| d.outcome.is_some());
    assert_eq!(over.outcome.unwrap().won, Some(false));
    assert!(over.rated.unwrap().after.is_some());
}

#[test]
fn a_rated_game_can_be_left_while_its_engine_loads_or_cant() {
    let dir = tempfile::tempdir().unwrap();
    let scripted = |name: &str, script: &str| {
        let path = dir.path().join(name);
        std::fs::create_dir(&path).unwrap();
        config(scripted_fake_uci(&path, script), &[])
    };
    let soon = |since: Instant| assert!(since.elapsed() < Duration::from_secs(5), "it waited");
    let wait = || std::thread::sleep(Duration::from_millis(300));
    let r = rig();
    let none = || assert!(r.rated.lock().unwrap().is_empty() && r.zone.view().is_none());

    r.zone.start(scripted("cancel", "load:20000"), &rated(true)).unwrap();
    r.play("e2e4");
    wait();
    let since = Instant::now();
    r.zone.cancel().unwrap();
    none();
    // The engine that loaded is out of the next one's way.
    r.start(rated(false));
    r.wait("the next game's first move", |d| d.moves.len() == 1 && d.player == "black");
    soon(since);
    r.zone.cancel().unwrap();

    r.zone.start(scripted("close", "load:20000"), &rated(true)).unwrap();
    r.play("e2e4");
    wait();
    let since = Instant::now();
    r.zone.close().unwrap();
    soon(since);
    none();

    // One that fails in a game that counts, and then loads for ages.
    r.start(rated(true));
    r.play("e2e4");
    r.wait("the answer", |d| d.moves.len() == 2);
    let engine = |c| r.zone.lock().current.as_mut().unwrap().config = c;
    engine(scripted("refuse", "refuse"));
    r.play("d2d4");
    let dto = r.wait("the failure", |d| d.error.is_some());
    assert!(dto.rated.unwrap().can_cancel && !dto.clocks.running);
    engine(scripted("again", "load:20000"));
    r.zone.move_now().unwrap();
    wait();
    assert!(r.zone.view().unwrap().rated.unwrap().can_cancel);
    let since = Instant::now();
    r.zone.close().unwrap();
    soon(since);
    none();
}
