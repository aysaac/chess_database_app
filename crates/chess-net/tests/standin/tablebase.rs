//! A server standing in for Lichess's tablebase (NET-07), for
//! `tests/tablebase.rs` and, through `examples/tablebase_standin.rs`, for
//! smoke runs of the app. It answers `GET /standard?fen=` like
//! tablebase.lichess.ovh does (the two positions it knows were answered by
//! the real server, kept as they came, 2026-12-25) and logs every request.
//! `rate_limit` makes the next requests 429 (with a `Retry-After` of
//! `retry_after` seconds if set), `fail` the next one a 500, and `delay`
//! holds answers back (to see a stale one arrive late).

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// White to move: a rook up, `Rb1` to mate in 15 plies.
pub const KRK_FEN: &str = "8/8/8/8/8/k7/8/K1R5 w - - 0 1";
const KRK: &str = include_str!("tablebase_krk.json");
/// White to move: a drawn king and pawn endgame.
pub const KPK_FEN: &str = "8/8/8/4k3/8/8/4P3/4K3 w - - 0 1";
const KPK: &str = include_str!("tablebase_kpk.json");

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
    fen.split_whitespace().take(4).collect::<Vec<_>>().join(" ")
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
        let canned = if st.rate_limit > 0 {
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
            if target.starts_with("/standard") && key(&fen) == key(KRK_FEN) {
                ("200 OK", String::new(), KRK.to_owned())
            } else if target.starts_with("/standard") && key(&fen) == key(KPK_FEN) {
                ("200 OK", String::new(), KPK.to_owned())
            } else {
                ("400 Bad Request", String::new(), "illegal position".to_owned())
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
