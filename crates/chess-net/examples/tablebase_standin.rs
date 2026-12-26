//! A server standing in for Lichess's tablebase, for smoke runs of the app
//! (NET-07): the same one the tests use (`tests/standin/tablebase.rs`). Point
//! the app at it with `CHESSDB_TABLEBASE_URL` (debug builds):
//!
//! ```sh
//! cargo run -p chess-net --example tablebase_standin -- 18456 &
//! CHESSDB_TABLEBASE_URL=http://127.0.0.1:18456 scripts/smoke/run.sh scripts/smoke/tablebase.js  # with `--delay 800` on the stand-in
//! ```
//!
//! It knows two positions: `8/8/8/8/8/k7/8/K1R5 w - - 0 1` (a win) and
//! `8/8/8/4k3/8/8/4P3/4K3 w - - 0 1` (a draw). Every request is printed.
//! A smoke run that needs a 429 starts it with `--rate-limit N`, and one that
//! needs slow answers (stale ones arriving late) with `--delay MILLISECONDS`.

#[path = "../tests/standin/tablebase.rs"]
mod tablebase;

use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let port: u16 = args.first().and_then(|p| p.parse().ok()).unwrap_or(0);
    let server = tablebase::Tablebase::start(port);
    if let Some(n) = args.iter().position(|a| a == "--rate-limit").and_then(|i| args.get(i + 1)) {
        let mut st = server.state.lock().expect("state");
        st.rate_limit = n.parse().unwrap_or(0);
        st.retry_after = Some(2);
    }
    if let Some(ms) = args.iter().position(|a| a == "--delay").and_then(|i| args.get(i + 1)) {
        server.state.lock().expect("state").delay = Duration::from_millis(ms.parse().unwrap_or(0));
    }
    println!("ready {}", server.url);
    let mut seen = 0;
    loop {
        std::thread::sleep(Duration::from_millis(200));
        let requests = server.requests();
        for r in &requests[seen..] {
            println!("GET {r}");
        }
        seen = requests.len();
    }
}
