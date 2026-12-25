//! A stand-in for ChessBase's cloud (NET-15): its login and its WebSocket,
//! as much as the app uses, over plain HTTP. It holds games as text (a name
//! and moves), or as the bytes that were sent to it.
//! `examples/chessbase_standin.rs` serves it to smoke runs.
#![allow(dead_code, clippy::result_large_err)]

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

use tungstenite::Message;

pub const USER: &str = "tester";
pub const PASSWORD: &str = "secret";
pub const TOKEN: &str = "tok/en+1";

#[derive(Clone)]
pub struct Entry {
    pub white: String,
    pub black: String,
    /// `e2e4 e7e5 {a comment} (d7d5) g1f3`: UCI moves; a comment or
    /// variations belong to the move before.
    pub moves: String,
    pub stamp: u64,
    pub deleted: bool,
    /// A game sent here: what a load answers, instead of the above.
    pub raw: Option<Vec<u8>>,
}

pub fn game(white: &str, moves: &str, stamp: u64) -> Entry {
    Entry {
        white: white.into(),
        black: "Black, B".into(),
        moves: moves.into(),
        stamp,
        deleted: false,
        raw: None,
    }
}

#[derive(Default)]
pub struct State {
    pub databases: Vec<(u64, String, Vec<Entry>)>,
    /// The token isn't taken any more.
    pub expired: bool,
    /// Games loaded: (database, number).
    pub loads: Vec<(u64, u32)>,
    /// Messages that change something, or that it doesn't know.
    pub writes: Vec<i16>,
    /// The connection breaks after this many loads.
    pub break_after: Option<usize>,
    pub load_delay_ms: u64,
    /// Games sent cut short: (database, number).
    pub garbled: Vec<(u64, u32)>,
    /// Games whose load is never answered.
    pub silent: Vec<(u64, u32)>,
    /// List entries sent cut short.
    pub bad_entries: Vec<(u64, u32)>,
    /// The list of databases comes a byte at a time, this far apart.
    pub trickle_ms: u64,
    /// Databases that may only be read.
    pub read_only: Vec<u64>,
    /// It takes games without keeping them.
    pub loses_games: bool,
    /// It writes other plies in the headers it's sent.
    pub rewrites: bool,
    /// What a new database is answered (0: made).
    pub create_result: i32,
    /// Once this many games were saved, it takes one more and breaks.
    pub break_after_saves: Option<usize>,
    /// A message came before the answer to a save: the real server then
    /// stores games in any order.
    pub hurried: bool,
}

pub struct Standin {
    pub state: Arc<Mutex<State>>,
    pub login_url: String,
    pub socket_url: String,
}

pub fn start(state: State) -> Standin {
    let state = Arc::new(Mutex::new(state));
    let http = TcpListener::bind("127.0.0.1:0").unwrap();
    let ws = TcpListener::bind("127.0.0.1:0").unwrap();
    let login_url = format!("http://{}", http.local_addr().unwrap());
    let socket_url = format!("ws://{}", ws.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in http.incoming().flatten() {
            log_in(s);
        }
    });
    let shared = state.clone();
    std::thread::spawn(move || {
        for s in ws.incoming().flatten() {
            let state = shared.clone();
            std::thread::spawn(move || {
                // A test that ends the connection is no error here.
                let _ = serve(s, &state);
            });
        }
    });
    Standin { state, login_url, socket_url }
}

fn log_in(mut s: TcpStream) {
    let mut request = Vec::new();
    let mut buf = [0u8; 4096];
    loop {
        let n = s.read(&mut buf).unwrap_or(0);
        request.extend(&buf[..n]);
        let text = String::from_utf8_lossy(&request);
        let Some((head, body)) = text.split_once("\r\n\r\n") else {
            if n == 0 {
                return;
            }
            continue;
        };
        let length = head
            .lines()
            .find_map(|l| {
                l.to_ascii_lowercase().strip_prefix("content-length:")?.trim().parse::<usize>().ok()
            })
            .unwrap_or(0);
        if n > 0 && body.len() < length {
            continue;
        }
        // "tester" and "secret" in base64, percent-encoded or not.
        let good = body.contains("user=dGVzdGVy&") && body.contains("pass=c2VjcmV0&");
        let answer = if good {
            r#"{"ResultType":1,"Token":"tok%2Fen%2B1","userId":"Tester"}"#
        } else {
            r#"{"ResultType":3,"Result":"no"}"#
        };
        let _ = write!(
            s,
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
            answer.len()
        );
        return;
    }
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes(b[i..i + 4].try_into().unwrap())
}

fn u64_at(b: &[u8], i: usize) -> u64 {
    u64::from_le_bytes(b[i..i + 8].try_into().unwrap())
}

fn string(out: &mut Vec<u8>, s: &str) {
    out.extend((s.len() as u32).to_le_bytes());
    out.extend(s.as_bytes());
}

fn sized(out: &mut Vec<u8>, part: &[u8]) {
    out.extend((part.len() as u32).to_le_bytes());
    out.extend(part);
}

fn serve(s: TcpStream, state: &Mutex<State>) -> Result<(), Box<dyn std::error::Error>> {
    let mut origin = false;
    let mut ws = tungstenite::accept_hdr(
        s,
        |r: &tungstenite::handshake::server::Request, resp: tungstenite::handshake::server::Response| {
            origin = r.headers().contains_key("Origin");
            Ok(resp)
        },
    )
    .map_err(|e| e.to_string())?;
    assert!(origin, "the real server never answers without an Origin");
    let answer = |ws: &mut tungstenite::WebSocket<TcpStream>, kind: i16, sub: i16, data: &[u8]| {
        let mut m = Vec::new();
        m.extend(kind.to_be_bytes());
        m.extend(0i32.to_be_bytes());
        m.extend(1i32.to_be_bytes());
        m.extend(sub.to_be_bytes());
        m.extend(7i32.to_be_bytes());
        sized(&mut m, data);
        ws.send(Message::binary(m))
    };
    let mut sent = 0;
    loop {
        let Message::Binary(m) = ws.read()? else { continue };
        let kind = i16::from_be_bytes([m[0], m[1]]);
        let sub = i16::from_be_bytes([m[10], m[11]]);
        if kind == 7002 {
            let token = String::from_utf8_lossy(&m).contains(TOKEN);
            if !token || state.lock().unwrap().expired {
                answer(&mut ws, 7005, 0, &[])?;
                return Ok(());
            }
            let mut d = Vec::new();
            for n in [0i32, 0, 7, 0] {
                d.extend(n.to_le_bytes());
            }
            string(&mut d, "session");
            d.extend(0i16.to_le_bytes());
            string(&mut d, "Tester");
            answer(&mut ws, 7004, 0, &d)?;
            answer(&mut ws, 7013, 0, &[])?;
            answer(&mut ws, 7001, 0, &[])?; // asks whether we're alive
            continue;
        }
        // The sequence number, then the data, then its checksum: the real
        // server drops a message that has them wrong.
        sent += 1;
        assert_eq!(i32::from_be_bytes(m[16..20].try_into()?), sent);
        let n = u32_at(&m, 20) as usize;
        let d = &m[24..24 + n];
        let sum: usize = d.iter().enumerate().map(|(i, &b)| usize::from(b) + i).sum();
        assert_eq!(i16::from_be_bytes(m[24 + n..26 + n].try_into()?) as usize, sum % 32767);
        match (kind, sub) {
            (7003, _) => return Ok(()),
            (7015, _) | (7400, 1615) => {}
            (7400, 1600) => {
                let s = state.lock().unwrap();
                let mut out = (s.databases.len() as u32).to_le_bytes().to_vec();
                for (id, name, games) in &s.databases {
                    let mut e = Vec::new();
                    string(&mut e, name);
                    string(&mut e, name);
                    string(&mut e, "Tester");
                    e.extend((games.len() as u32).to_le_bytes());
                    e.extend([0; 8]);
                    e.extend(id.to_le_bytes());
                    e.extend([0; 12]);
                    let rights: i32 = if s.read_only.contains(id) { 0x6_0000 } else { 0x20_0000 };
                    e.extend(rights.to_le_bytes());
                    e.extend([0; 4]);
                    sized(&mut out, &e);
                }
                out.extend([0; 20]);
                let trickle = s.trickle_ms;
                drop(s);
                if trickle > 0 {
                    // One frame that takes far longer than anyone waits.
                    let raw = ws.get_mut();
                    raw.write_all(&[0x82, 126, 0x10, 0])?;
                    for _ in 0..0x1000 {
                        raw.write_all(&[0])?;
                        std::thread::sleep(std::time::Duration::from_millis(trickle));
                    }
                }
                answer(&mut ws, 7400, 1601, &out)?;
            }
            (7400, 1602) => {
                let items: Vec<(u64, u32)> = (0..u32_at(d, 0) as usize)
                    .map(|i| (u64_at(d, 8 + 24 * i), u32_at(d, 16 + 24 * i)))
                    .collect();
                // In two bunches, and the empty end the real one sends.
                for (bunch, part) in items.chunks(items.len().div_ceil(2).max(1)).enumerate() {
                    let mut out = 5u64.to_le_bytes().to_vec();
                    out.extend((bunch as u64 + 1).to_le_bytes());
                    sized(&mut out, &[0]);
                    out.extend((part.len() as u32).to_le_bytes());
                    let s = state.lock().unwrap();
                    for &(id, number) in part {
                        let g = &s.databases.iter().find(|d| d.0 == id).unwrap().2[number as usize - 1];
                        let mut e = (id as u32).to_le_bytes().to_vec();
                        e.extend(number.to_le_bytes());
                        e.extend(0u32.to_le_bytes());
                        let mut h = header(g, number);
                        if s.bad_entries.contains(&(id, number)) {
                            h.truncate(12);
                        }
                        sized(&mut e, &h);
                        e.extend(g.stamp.to_le_bytes());
                        sized(&mut out, &e);
                    }
                    drop(s);
                    answer(&mut ws, 7400, 1603, &out)?;
                }
                let mut end = 5u64.to_le_bytes().to_vec();
                end.extend(0u64.to_le_bytes());
                sized(&mut end, &[0; 9]);
                answer(&mut ws, 7400, 1603, &end)?;
            }
            (7400, 1604) => {
                let (id, number) = (u64_at(d, 0), u32_at(d, 8));
                let mut s = state.lock().unwrap();
                if s.break_after.is_some_and(|n| s.loads.len() >= n) {
                    return Ok(());
                }
                s.loads.push((id, number));
                let delay = s.load_delay_ms;
                if s.silent.contains(&(id, number)) {
                    continue;
                }
                let garbled = s.garbled.contains(&(id, number));
                let g = s.databases.iter().find(|d| d.0 == id).unwrap().2[number as usize - 1].clone();
                drop(s);
                std::thread::sleep(std::time::Duration::from_millis(delay));
                let mut out = id.to_le_bytes().to_vec();
                out.extend(number.to_le_bytes());
                out.extend(body(&g, number));
                if garbled {
                    out.truncate(out.len() - 2);
                }
                answer(&mut ws, 7400, 1605, &out)?;
            }
            (7400, 1616) => {
                let mut s = state.lock().unwrap();
                s.writes.push(sub);
                let n = u32_at(d, 0) as usize;
                assert_eq!(d.len(), 4 + n + 4 + 16);
                let name = String::from_utf8(d[4..4 + n].to_vec())?;
                let id = 900 + s.databases.len() as u64;
                let mut out = s.create_result.to_le_bytes().to_vec();
                if s.create_result == 0 {
                    s.databases.push((id, name.clone(), Vec::new()));
                }
                drop(s);
                out.extend(id.to_le_bytes());
                string(&mut out, &name);
                answer(&mut ws, 7400, 1617, &out)?;
            }
            (7400, 1606) => {
                let mut s = state.lock().unwrap();
                s.writes.push(sub);
                let (id, number) = (u64_at(d, 0), u32_at(d, 8) as usize);
                assert_eq!(u64_at(d, 28), 0);
                assert!(!s.read_only.contains(&id));
                let mut raw = d[36..].to_vec();
                let (loses, rewrites) = (s.loses_games, s.rewrites);
                let saves = s.writes.iter().filter(|w| **w == 1606).count();
                let breaks = s.break_after_saves.is_some_and(|n| saves > n);
                let games = &mut s.databases.iter_mut().find(|d| d.0 == id).unwrap().2;
                assert!(number <= games.len(), "a game over none");
                if rewrites {
                    let end = 4 + u32_at(&raw, 0) as usize;
                    raw[end - 16..end - 14].fill(9);
                }
                let at = if number == 0 { games.len() + 1 } else { number };
                raw[6..10].copy_from_slice(&(at as u32).to_le_bytes());
                let stamp = 5000 + saves as u64;
                let entry = Entry { raw: Some(raw), ..self::game("", "", stamp) };
                match number {
                    _ if loses => {}
                    0 => games.push(entry),
                    n => games[n - 1] = entry,
                }
                if breaks {
                    return Ok(());
                }
                drop(s);
                std::thread::sleep(std::time::Duration::from_millis(3));
                let tcp = ws.get_ref();
                tcp.set_nonblocking(true)?;
                let more = tcp.peek(&mut [0]).is_ok();
                tcp.set_nonblocking(false)?;
                state.lock().unwrap().hurried |= more;
                let mut out = id.to_le_bytes().to_vec();
                out.extend([0; 4]);
                answer(&mut ws, 7400, 1613, &out)?;
            }
            _ => state.lock().unwrap().writes.push(sub),
        }
    }
}

fn short(out: &mut Vec<u8>, s: &str) {
    out.push(s.len() as u8 + 1);
    out.extend(s.as_bytes());
    out.push(0);
}

pub fn header(g: &Entry, number: u32) -> Vec<u8> {
    if let Some(raw) = &g.raw {
        return raw[4..4 + u32_at(raw, 0) as usize].to_vec();
    }
    let mut h = 1u16.to_le_bytes().to_vec();
    h.extend(number.to_le_bytes());
    for name in [&g.white, &g.black] {
        let (last, first) = name.split_once(", ").unwrap_or((name, ""));
        short(&mut h, last);
        short(&mut h, first);
    }
    short(&mut h, "Berlin");
    short(&mut h, "Test Open");
    h.extend([0; 12]);
    h.extend(2700u16.to_le_bytes());
    h.extend(0u16.to_le_bytes());
    h.extend([2, 0, 0]);
    h.extend(((2024u32 << 9) | (3 << 5)).to_le_bytes()); // March 2024
    h.extend([0, 0, 4, 1]); // plies, round 4.1
    h.extend([0; 8]);
    h.extend((((2 * 100 + 41 + 1) << 7) as u16).to_le_bytes()); // C41
    h.extend(u16::from(g.deleted).to_le_bytes());
    h.extend([0; 4]);
    h
}

/// What a load answers after the database's id and the number.
pub fn body(g: &Entry, number: u32) -> Vec<u8> {
    if let Some(raw) = &g.raw {
        return raw.clone();
    }
    let mut out = Vec::new();
    sized(&mut out, &header(g, number));
    out.extend([0; 4]);
    out.push(1); // the usual start position
    out.push(0); // no annotations before move 1
    let tokens = tokens(&g.moves);
    let (line, _) = line(&tokens);
    out.extend(line);
    out
}

fn tokens(moves: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = moves.trim();
    while let Some(c) = rest.chars().next() {
        let end = match c {
            '{' => rest.find('}').unwrap() + 1,
            '(' | ')' => 1,
            _ => rest.find([' ', '(', ')', '{']).unwrap_or(rest.len()),
        };
        out.push(rest[..end].to_owned());
        rest = rest[end..].trim_start();
    }
    out
}

/// A line's bytes, and how many tokens it took.
fn line(t: &[String]) -> (Vec<u8>, usize) {
    let (mut moves, mut n, mut i) = (Vec::new(), 0u8, 0);
    while i < t.len() && t[i] != ")" {
        let m = t[i].as_bytes();
        let square = |f: u8, r: u8| (f - b'a') * 8 + (r - b'1');
        let (mut from, mut to) = if m == b"--" { (0, 0) } else { (square(m[0], m[1]), square(m[2], m[3])) };
        if let Some(p) = m.get(4) {
            from |= 0x40;
            to |= (b"qnbr".iter().position(|c| c == p).unwrap() as u8) << 6;
        }
        i += 1;
        let mut flags = 0;
        let mut extra = Vec::new();
        if let Some(c) = t.get(i).and_then(|c| c.strip_prefix('{')) {
            let text = c.trim_end_matches('}').as_bytes();
            flags |= 1;
            extra.push(1);
            let size = text.len() as u32 + 8;
            extra.extend(size.to_le_bytes());
            extra.extend(2u16.to_be_bytes());
            extra.extend((size as u16).to_be_bytes());
            extra.extend([0, 0]);
            extra.extend(text);
            i += 1;
        }
        let mut variations = Vec::new();
        while t.get(i).is_some_and(|c| c == "(") {
            let (v, used) = line(&t[i + 1..]);
            variations.push(v);
            i += used + 2;
        }
        if !variations.is_empty() {
            flags |= 2;
            extra.push(variations.len() as u8);
            extra.extend(variations.concat());
        }
        moves.extend([from, to, flags]);
        moves.extend(extra);
        n += 1;
    }
    (std::iter::once(n).chain(moves).collect(), i)
}
