//! The tablebase client (NET-07) against a server on 127.0.0.1 standing in
//! for tablebase.lichess.ovh.

#[path = "standin/tablebase.rs"]
mod standin;

use std::time::Duration;

use chess_net::tablebase::{MAX_PIECES, Tablebase, TbCategory, TbError};
use standin::{BARE_FEN, CURSED_FEN, KPK_FEN, KRK_FEN, LOSS_FEN, MATED_FEN, MATING_FEN, ROUNDED_FEN};

fn pair() -> (standin::Tablebase, Tablebase) {
    let server = standin::Tablebase::start(0);
    let client = Tablebase::with_base(&server.url);
    (server, client)
}

#[test]
fn a_won_position_has_its_distances_and_its_moves_from_the_movers_side() {
    let (server, tb) = pair();
    let p = tb.lookup(KRK_FEN).unwrap();
    assert_eq!(p.category, TbCategory::Win);
    assert_eq!((p.dtz, p.dtm), (Some(15), Some(15)));
    assert!(!p.checkmate && !p.stalemate && !p.insufficient_material);
    assert_eq!(p.moves.len(), 14);
    // The server rates a move for the side that replies (a loss); here it's
    // the mover's: the move keeps the win, and its distance is positive.
    let best = &p.moves[0];
    assert_eq!((best.san.as_str(), best.uci.as_str()), ("Rb1", "c1b1"));
    assert_eq!(best.category, TbCategory::Win);
    assert_eq!((best.dtz, best.dtm), (Some(14), Some(14)));
    assert!(!best.zeroing);
    assert!(p.moves.iter().all(|m| m.category == TbCategory::Win));
    let request = &server.requests()[0];
    assert!(request.starts_with("/standard?fen="), "{request}");
    assert!(request.contains("k7"), "{request}");
}

#[test]
fn a_drawn_position_and_its_zeroing_moves() {
    let (_server, tb) = pair();
    let p = tb.lookup(KPK_FEN).unwrap();
    assert_eq!(p.category, TbCategory::Draw);
    assert!(p.moves.iter().all(|m| m.category == TbCategory::Draw));
    let e3 = p.moves.iter().find(|m| m.san == "e3").unwrap();
    assert!(e3.zeroing, "a pawn move resets the 50-move counter");
}

#[test]
fn too_many_pieces_are_never_asked_for() {
    let (server, tb) = pair();
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    assert_eq!(tb.lookup(start), Err(TbError::TooManyPieces(32)));
    let eight = "8/8/8/8/8/k7/pp6/K1R1RRR1 w - - 0 1";
    assert_eq!(tb.lookup(eight), Err(TbError::TooManyPieces(MAX_PIECES + 1)));
    assert!(server.requests().is_empty(), "no request for either");
}

#[test]
fn nonsense_is_refused_without_a_request() {
    let (server, tb) = pair();
    for bad in ["", "hello", "8/8/8 w - - 0 1", "8/8/8/8/8/8/8/8"] {
        assert!(matches!(tb.lookup(bad), Err(TbError::BadFen(_))), "{bad}");
    }
    assert!(server.requests().is_empty());
}

#[test]
fn the_server_refusing_a_position_is_a_bad_fen() {
    let (_server, tb) = pair();
    // Legal-looking, but the stand-in only knows the positions in its table.
    assert!(matches!(tb.lookup("8/8/8/8/8/k7/8/K2R4 w - - 0 1"), Err(TbError::BadFen(_))));
}

#[test]
fn a_position_is_asked_for_once_whatever_its_move_counters() {
    let (server, tb) = pair();
    tb.lookup(KRK_FEN).unwrap();
    tb.lookup(KRK_FEN).unwrap();
    // The same position through another game: the halfmove clock is part of
    // the question (it decides the 50-move rule), the move number isn't.
    tb.lookup("8/8/8/8/8/k7/8/K1R5 w - - 0 40").unwrap();
    assert_eq!(server.requests().len(), 1);
    tb.lookup(KPK_FEN).unwrap();
    assert_eq!(server.requests().len(), 2);
    // Clones share what was learned.
    tb.clone().lookup(KPK_FEN).unwrap();
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn a_429_says_when_to_try_again_and_stops_asking_until_then() {
    let (server, tb) = pair();
    {
        let mut st = server.state.lock().unwrap();
        st.rate_limit = 1;
        st.retry_after = Some(30);
    }
    assert_eq!(tb.lookup(KRK_FEN), Err(TbError::RateLimited(30)));
    // Quiet: the next lookups don't reach the server.
    match tb.lookup(KPK_FEN) {
        Err(TbError::RateLimited(s)) => assert!((29..=31).contains(&s), "{s}"),
        other => panic!("{other:?}"),
    }
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn after_the_wait_the_lookup_goes_through_and_a_cached_answer_needs_no_wait() {
    let (server, tb) = pair();
    let tb = tb.with_default_wait(Duration::from_millis(300));
    tb.lookup(KRK_FEN).unwrap();
    server.state.lock().unwrap().rate_limit = 1;
    assert!(matches!(tb.lookup(KPK_FEN), Err(TbError::RateLimited(_))));
    // Cached positions are still answered during the wait.
    assert!(tb.lookup(KRK_FEN).is_ok());
    std::thread::sleep(Duration::from_millis(400));
    assert_eq!(tb.lookup(KPK_FEN).unwrap().category, TbCategory::Draw);
}

#[test]
fn a_server_error_isnt_remembered() {
    let (server, tb) = pair();
    server.state.lock().unwrap().fail = 1;
    assert_eq!(tb.lookup(KRK_FEN), Err(TbError::Status(500)));
    assert_eq!(tb.lookup(KRK_FEN).unwrap().category, TbCategory::Win);
}

#[test]
fn an_unreachable_server_is_said_so() {
    // Nothing listens on a port the OS just gave and closed.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let tb = Tablebase::with_base(&format!("http://127.0.0.1:{port}"));
    assert!(matches!(tb.lookup(KRK_FEN), Err(TbError::Unreachable(_))));
}

#[test]
fn a_losing_side_to_move_sees_its_moves_as_losses_with_negative_distances() {
    let (_server, tb) = pair();
    let p = tb.lookup(LOSS_FEN).unwrap();
    assert_eq!(p.category, TbCategory::Loss);
    assert_eq!((p.dtz, p.dtm), (Some(-22), Some(-22)));
    // The server rates each move for the side that replies (a win).
    assert!(!p.moves.is_empty());
    for m in &p.moves {
        assert_eq!(m.category, TbCategory::Loss, "{}", m.san);
        assert!(m.dtz.is_some_and(|d| d < 0) && m.dtm.is_some_and(|d| d < 0), "{}", m.san);
    }
    let kb3 = p.moves.iter().find(|m| m.san == "Kb3").unwrap();
    assert_eq!((kb3.dtz, kb3.dtm), (Some(-21), Some(-21)));
}

#[test]
fn cursed_wins_and_blessed_losses_flip_into_each_other() {
    let (_server, tb) = pair();
    let p = tb.lookup(CURSED_FEN).unwrap();
    assert_eq!(p.category, TbCategory::CursedWin);
    let e5 = p.moves.iter().find(|m| m.san == "e5").unwrap();
    // The server calls the reply's position a blessed loss: for White it's a cursed win.
    assert_eq!(e5.category, TbCategory::CursedWin);
    assert_eq!((e5.dtz, e5.dtm), (Some(102), Some(252)));
    assert!(p.moves.iter().any(|m| m.category == TbCategory::Draw));
}

#[test]
fn a_mating_move_and_a_mated_position() {
    let (_server, tb) = pair();
    let p = tb.lookup(MATING_FEN).unwrap();
    assert_eq!(p.category, TbCategory::Win);
    let mate = p.moves.iter().find(|m| m.san == "Rh8#").unwrap();
    assert!(mate.checkmate);
    assert_eq!((mate.category, mate.dtz, mate.dtm), (TbCategory::Win, Some(1), None));
    assert!(p.moves.iter().filter(|m| m.checkmate).count() == 1);

    let p = tb.lookup(MATED_FEN).unwrap();
    assert!(p.checkmate && p.moves.is_empty());
    assert_eq!((p.category, p.dtm), (TbCategory::Loss, None));
}

#[test]
fn a_rounded_dtz_is_marked_and_an_exact_one_isnt() {
    let (_server, tb) = pair();
    let p = tb.lookup(ROUNDED_FEN).unwrap();
    assert_eq!((p.dtz, p.dtz_rounded), (Some(484), true));
    let first = &p.moves[0];
    assert_eq!((first.san.as_str(), first.dtz, first.dtz_rounded), ("Ke6", Some(483), true));
    let draw = p.moves.iter().find(|m| m.category == TbCategory::Draw).unwrap();
    assert!(!draw.dtz_rounded);
    assert!(!tb.lookup(KRK_FEN).unwrap().dtz_rounded);
}

#[test]
fn bare_kings_are_insufficient_material() {
    let (_server, tb) = pair();
    let p = tb.lookup(BARE_FEN).unwrap();
    assert!(p.insufficient_material);
    assert_eq!(p.category, TbCategory::Draw);
}

#[test]
fn another_halfmove_clock_is_another_question() {
    let (server, tb) = pair();
    // The 50-move counter decides cursed wins, so it's part of the key.
    tb.lookup(KRK_FEN).unwrap();
    assert_eq!(server.requests().len(), 1);
    // The stand-in only knows clock 0, so this one is refused, but it was asked.
    assert!(tb.lookup("8/8/8/8/8/k7/8/K1R5 w - - 12 40").is_err());
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn a_huge_retry_after_is_capped_and_doesnt_panic() {
    let (server, tb) = pair();
    {
        let mut st = server.state.lock().unwrap();
        st.rate_limit = 1;
        st.retry_after = Some(u64::MAX);
    }
    assert_eq!(tb.lookup(KRK_FEN), Err(TbError::RateLimited(3600)));
    match tb.lookup(KPK_FEN) {
        Err(TbError::RateLimited(s)) => assert!((3599..=3601).contains(&s), "{s}"),
        other => panic!("{other:?}"),
    }
}

#[test]
fn lookups_that_come_together_ask_once() {
    let (server, tb) = pair();
    server.state.lock().unwrap().delay = Duration::from_millis(200);
    let threads: Vec<_> = (0..4)
        .map(|_| {
            let tb = tb.clone();
            std::thread::spawn(move || tb.lookup(KRK_FEN).unwrap().category)
        })
        .collect();
    for t in threads {
        assert_eq!(t.join().unwrap(), TbCategory::Win);
    }
    assert_eq!(server.requests().len(), 1);
}

#[test]
fn the_newest_lookup_of_a_scope_doesnt_wait_for_the_whole_queue() {
    let (server, tb) = pair();
    let delay = Duration::from_millis(300);
    server.state.lock().unwrap().delay = delay;
    let fens = [KRK_FEN, KPK_FEN, LOSS_FEN, CURSED_FEN, MATING_FEN];
    let started = std::time::Instant::now();
    let threads: Vec<_> = fens
        .iter()
        .map(|fen| {
            let tb = tb.clone();
            let fen = fen.to_string();
            let t = std::thread::spawn(move || {
                let found = tb.lookup_scoped(Some(1), &fen);
                (found, started.elapsed())
            });
            std::thread::sleep(Duration::from_millis(40));
            t
        })
        .collect();
    let results: Vec<_> = threads.into_iter().map(|t| t.join().unwrap()).collect();
    let (newest, took) = results.last().unwrap();
    assert_eq!(newest.as_ref().unwrap().category, TbCategory::Win);
    // The one in flight finishes (300 ms), then the newest asks (300 ms): far
    // from the five in a row (1.5 s) that waiting for everyone would take.
    assert!(*took < Duration::from_millis(1000), "{took:?}");
    let superseded = results.iter().filter(|(r, _)| *r == Err(TbError::Superseded)).count();
    assert_eq!(superseded, 3, "{results:?}");
    assert_eq!(server.requests().len(), 2);
}

#[test]
fn another_scope_isnt_superseded() {
    let (server, tb) = pair();
    server.state.lock().unwrap().delay = Duration::from_millis(150);
    let a = {
        let tb = tb.clone();
        std::thread::spawn(move || tb.lookup_scoped(Some(1), KRK_FEN))
    };
    std::thread::sleep(Duration::from_millis(30));
    let b = {
        let tb = tb.clone();
        std::thread::spawn(move || tb.lookup_scoped(Some(2), KPK_FEN))
    };
    let c = tb.lookup_scoped(Some(3), LOSS_FEN);
    assert!(a.join().unwrap().is_ok() && b.join().unwrap().is_ok() && c.is_ok());
}

#[test]
fn waiters_for_one_position_share_a_failure_but_a_later_try_asks_again() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let accepted = std::sync::Arc::new(AtomicUsize::new(0));
    let count = accepted.clone();
    // Takes the connection, keeps it a moment and drops it: unreachable.
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            count.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(400));
            drop(stream);
        }
    });
    let tb = Tablebase::with_base(&base);
    let threads: Vec<_> = (0..3)
        .map(|_| {
            let tb = tb.clone();
            let t = std::thread::spawn(move || tb.lookup(KRK_FEN));
            std::thread::sleep(Duration::from_millis(50));
            t
        })
        .collect();
    for t in threads {
        assert!(matches!(t.join().unwrap(), Err(TbError::Unreachable(_))));
    }
    assert_eq!(accepted.load(Ordering::SeqCst), 1, "the waiters shared the failure");
    assert!(matches!(tb.lookup(KRK_FEN), Err(TbError::Unreachable(_))));
    assert_eq!(accepted.load(Ordering::SeqCst), 2, "a later try asks again");
}

#[test]
fn a_position_with_too_many_pieces_still_supersedes_the_lookups_waiting() {
    let (server, tb) = pair();
    server.state.lock().unwrap().delay = Duration::from_millis(300);
    let first = {
        let tb = tb.clone();
        std::thread::spawn(move || tb.lookup_scoped(Some(1), KRK_FEN))
    };
    std::thread::sleep(Duration::from_millis(60));
    let waiting = {
        let tb = tb.clone();
        std::thread::spawn(move || tb.lookup_scoped(Some(1), KPK_FEN))
    };
    std::thread::sleep(Duration::from_millis(60));
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    assert_eq!(tb.lookup_scoped(Some(1), start), Err(TbError::TooManyPieces(32)));
    assert!(first.join().unwrap().is_ok());
    assert_eq!(waiting.join().unwrap(), Err(TbError::Superseded));
    assert_eq!(server.requests().len(), 1, "no request for the one that waited");
}

#[test]
fn a_failure_is_shared_by_waiters_asking_for_other_positions() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let accepted = std::sync::Arc::new(AtomicUsize::new(0));
    let count = accepted.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            count.fetch_add(1, Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(400));
            drop(stream);
        }
    });
    let tb = Tablebase::with_base(&base);
    let threads: Vec<_> = [KRK_FEN, KPK_FEN, LOSS_FEN]
        .into_iter()
        .map(|fen| {
            let tb = tb.clone();
            let t = std::thread::spawn(move || tb.lookup(fen));
            std::thread::sleep(Duration::from_millis(50));
            t
        })
        .collect();
    for t in threads {
        assert!(matches!(t.join().unwrap(), Err(TbError::Unreachable(_))));
    }
    assert_eq!(accepted.load(Ordering::SeqCst), 1);
}
