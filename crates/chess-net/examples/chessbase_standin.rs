//! Serves the tests' stand-in for ChessBase's cloud (NET-15) to a smoke run
//! (`scripts/smoke/chessbase.js`): prints its addresses, then runs until
//! killed. The login is "tester" with the password "secret".

#[path = "../tests/standin_chessbase/mod.rs"]
mod standin_chessbase;

use standin_chessbase::{State, game, start};

fn main() {
    let lines = (1..=40).map(|i| game(&format!("Line {i}"), "e2e4 c7c5 {the Sicilian} (e7e5) g1f3", i));
    let state = State {
        databases: vec![
            (11, "Repertoire".into(), lines.collect()),
            (12, "My games".into(), vec![game("Tester, T", "d2d4 g8f6 c2c4 e7e6", 1)]),
            (13, "cloudclip".into(), vec![game("Clip", "g1f3", 1)]),
        ],
        load_delay_ms: 30,
        ..State::default()
    };
    let s = start(state);
    println!("export CHESSDB_CHESSBASE_LOGIN={} CHESSDB_CHESSBASE_SOCKET={}", s.login_url, s.socket_url);
    // Once Repertoire is downloaded, its first game changes and it gets a new one.
    loop {
        std::thread::sleep(std::time::Duration::from_millis(100));
        let mut st = s.state.lock().unwrap();
        let games = st.databases[0].2.len();
        if games == 40 && st.loads.iter().filter(|l| l.0 == 11).count() >= 40 {
            st.databases[0].2[0] = game("Line 1", "e2e4 c7c5 g1f3 d7d6", 1000);
            st.databases[0].2.push(game("Line 41", "c2c4 e7e5", 1001));
        }
    }
}
