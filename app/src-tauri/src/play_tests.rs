//! Tests of the Play zone's game, against the toy engine.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{Receiver, channel};

use super::*;
use crate::engines::testing::{config, fake_uci, scripted_fake_uci};

/// White can hang the queen on d5.
const HANGS: &str = "4k3/8/4p3/8/8/8/8/3QK3 w - - 0 1";

struct Rig {
    zone: Arc<Zone>,
    events: Receiver<PlayDto>,
    saved: Arc<Mutex<Vec<Game>>>,
}

fn rig() -> Rig {
    let (tx, events) = channel();
    let saved: Arc<Mutex<Vec<Game>>> = Arc::default();
    let into = saved.clone();
    let zone = Zone::new(Hooks {
        changed: Box::new(move |dto| drop(tx.send(dto))),
        save: Box::new(move |game| {
            into.lock().unwrap().push(game.clone());
            let uid = chess_db::GameUid::from_bytes([7; 16]);
            Ok(GameHome { path: "Played games.chessdb".into(), uid })
        }),
    });
    Rig { zone, events, saved }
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
        coach: false,
        name: "Ana".into(),
        date: "2026.12.30".into(),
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
    r.zone.close();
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
    r.zone.close();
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

/// A database that can't take a game: the next game says so.
#[test]
fn a_game_that_cant_be_saved_is_not_lost_silently() {
    let tries = Arc::new(AtomicU32::new(0));
    let count = tries.clone();
    let zone = Zone::new(Hooks {
        changed: Box::new(|_| {}),
        save: Box::new(move |_| {
            count.fetch_add(1, Ordering::SeqCst);
            Err(AppError::invalid("disk full"))
        }),
    });
    zone.start(config(fake_uci(), &[]), &setup(true)).unwrap();
    zone.play(Square::E2, Square::E4, None).unwrap();
    zone.resign().unwrap();
    let dto = zone.start(config(fake_uci(), &[]), &setup(true)).unwrap();
    assert!(dto.save_error.is_some_and(|e| e.contains("disk full")));
    assert!(tries.load(Ordering::SeqCst) >= 1);
}
