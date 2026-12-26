//! A server standing in for Lichess's tablebase (NET-07), for
//! `tests/tablebase.rs` and, through `examples/tablebase_standin.rs`, for
//! smoke runs of the app. It answers `GET /standard?fen=` like
//! tablebase.lichess.ovh does (the positions it knows were answered by
//! the real server, kept as they came, 2026-12-25) and logs every request.
//! `rate_limit` makes the next requests 429 (with a `Retry-After` of
//! `retry_after` seconds if set), `fail` the next one a 500, and `delay`
//! holds answers back (to see a stale one arrive late).

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// White to move: a rook up, `Rb1` to mate in 14 plies.
pub const KRK_FEN: &str = "8/8/8/8/8/k7/8/K1R5 w - - 0 1";
/// White to move: a drawn king and pawn endgame.
pub const KPK_FEN: &str = "8/8/8/4k3/8/8/4P3/4K3 w - - 0 1";
/// The same as `KRK_FEN` with Black to move: a loss for the side to move.
pub const LOSS_FEN: &str = "8/8/8/8/8/k7/8/K1R5 b - - 0 1";
/// White to move: a win the 50-move rule frustrates (cursed), with a blessed loss for Black.
pub const CURSED_FEN: &str = "8/8/8/8/1p2P3/4P3/1k6/3K4 w - - 0 1";
/// White to move: `Rh8#` mates.
pub const MATING_FEN: &str = "k7/8/1K6/8/8/8/8/7R w - - 0 1";
/// Black is mated.
pub const MATED_FEN: &str = "k6R/8/1K6/8/8/8/8/8 b - - 0 1";
/// A won position whose DTZ the server only rounds (`precise_dtz` null).
pub const ROUNDED_FEN: &str = "6N1/5KR1/2n5/8/8/8/2n5/1k6 w - - 0 1";
/// Two bare kings.
pub const BARE_FEN: &str = "8/8/8/8/8/k7/8/K7 w - - 0 1";

/// Answered with a 500 the first time it's asked (then like `BARE_FEN`).
pub const FLAKY_FEN: &str = "8/8/8/8/8/k7/8/K7 b - - 0 1";
/// Answered with a 429 (`Retry-After: 1`) the first time it's asked (then like `BARE_FEN`).
pub const LIMITED_FEN: &str = "8/8/8/8/8/1k6/8/K7 w - - 0 1";

/// The positions it knows, with the real answers.
const KNOWN: [(&str, &str); 8] = [
    (KRK_FEN, include_str!("tablebase_krk.json")),
    (KPK_FEN, include_str!("tablebase_kpk.json")),
    (LOSS_FEN, include_str!("tablebase_loss.json")),
    (CURSED_FEN, include_str!("tablebase_cursed.json")),
    (MATING_FEN, include_str!("tablebase_mating.json")),
    (MATED_FEN, include_str!("tablebase_mated.json")),
    (ROUNDED_FEN, include_str!("tablebase_rounded.json")),
    (BARE_FEN, include_str!("tablebase_bare.json")),
];

#[derive(Default)]
pub struct State {
    /// The path and query of every request, in order.
    pub requests: Vec<String>,
    /// The next this many requests get a 429.
    pub rate_limit: usize,
    pub retry_after: Option<u64>,
    /// The next this many requests get a 500.
    pub fail: usize,
    pub delay: Duration,
    /// The special positions already asked for once.
    pub asked: Vec<String>,
}

pub struct Tablebase {
    pub url: String,
    pub state: Arc<Mutex<State>>,
}

fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'+' => out.push(b' '),
            b'%' if b.len() > i + 2 => {
                let hex = std::str::from_utf8(&b[i + 1..i + 3]).unwrap_or("");
                out.push(u8::from_str_radix(hex, 16).unwrap_or(b'?'));
                i += 2;
            }
            c => out.push(c),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn key(fen: &str) -> String {
    fen.split_whitespace().take(5).collect::<Vec<_>>().join(" ")
}

impl Tablebase {
    pub fn start(port: u16) -> Tablebase {
        let listener = TcpListener::bind(("127.0.0.1", port)).expect("bind");
        let url = format!("http://{}", listener.local_addr().expect("addr"));
        let state = Arc::new(Mutex::new(State::default()));
        let shared = state.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let shared = shared.clone();
                std::thread::spawn(move || answer(stream, &shared));
            }
        });
        Tablebase { url, state }
    }

    pub fn requests(&self) -> Vec<String> {
        self.state.lock().expect("state").requests.clone()
    }
}

fn answer(mut out: TcpStream, state: &Mutex<State>) {
    let Ok(clone) = out.try_clone() else { return };
    let mut input = BufReader::new(clone);
    let mut line = String::new();
    if input.read_line(&mut line).unwrap_or(0) == 0 {
        return;
    }
    loop {
        let mut h = String::new();
        if input.read_line(&mut h).unwrap_or(0) == 0 || h == "\r\n" {
            break;
        }
    }
    let target = line.split_whitespace().nth(1).unwrap_or("").to_owned();
    let (delay, canned) = {
        let mut st = state.lock().expect("state");
        st.requests.push(target.clone());
        let fen = target
            .split_once("?fen=")
            .map(|(_, q)| decode(q.split('&').next().unwrap_or("")))
            .unwrap_or_default();
        let first = |st: &mut State, special: &str| {
            let new = key(&fen) == key(special) && !st.asked.iter().any(|a| a == special);
            if new {
                st.asked.push(special.to_owned());
            }
            new
        };
        let canned = if first(&mut st, FLAKY_FEN) {
            Some((500, None))
        } else if first(&mut st, LIMITED_FEN) {
            Some((429, Some(1)))
        } else if st.rate_limit > 0 {
            st.rate_limit -= 1;
            Some((429, st.retry_after))
        } else if st.fail > 0 {
            st.fail -= 1;
            Some((500, None))
        } else {
            None
        };
        (st.delay, canned)
    };
    std::thread::sleep(delay);
    let (status, extra, body) = match canned {
        Some((429, retry)) => (
            "429 Too Many Requests",
            retry.map(|s| format!("Retry-After: {s}\r\n")).unwrap_or_default(),
            "Too many requests".to_owned(),
        ),
        Some(_) => ("500 Internal Server Error", String::new(), "oops".to_owned()),
        None => {
            let fen = target
                .split_once("?fen=")
                .map(|(_, q)| decode(q.split('&').next().unwrap_or("")))
                .unwrap_or_default();
            let known =
                if key(&fen) == key(FLAKY_FEN) || key(&fen) == key(LIMITED_FEN) { BARE_FEN } else { &fen };
            match KNOWN.iter().find(|(f, _)| key(f) == key(known)) {
                Some((_, body)) if target.starts_with("/standard") => {
                    ("200 OK", String::new(), (*body).to_owned())
                }
                _ => ("400 Bad Request", String::new(), "illegal position".to_owned()),
            }
        }
    };
    let content = if status.starts_with("200") { "application/json" } else { "text/plain" };
    let _ = write!(
        out,
        "HTTP/1.1 {status}\r\nContent-Type: {content}\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
}
