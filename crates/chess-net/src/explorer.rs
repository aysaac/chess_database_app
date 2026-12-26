//! Lichess's opening explorer (OPEN-02): what was played in a position, in
//! its masters database (over-the-board games of strong players) or in the
//! rated games of all Lichess players, with a few of the strongest games.
//!
//! The answers come from `explorer.lichess.org`, a server of its own:
//! `/masters` and `/lichess` (its API reference asks for a login for both;
//! on 2026-12-25 `/masters` answered without one and `/lichess` said 401).
//! Any token does, whatever its scopes, so the login the app has (NET-11)
//! is enough.
//!
//! An [`Explorer`] is made once and shared: it asks for one thing at a time
//! (Lichess asks for that), only once the board has rested on a position for
//! a moment, keeps the answers per position, and after a 429 sends nothing
//! until the wait is over, however often it's asked. A lookup that's no
//! longer wanted (`stop`) gives up before it's sent; one already sent is
//! read to its end, as its answer is kept for when the board comes back.

use std::collections::HashMap;
use std::hash::Hash;
use std::sync::{Arc, Mutex, MutexGuard, TryLockError};
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde::de::DeserializeOwned;
use ureq::Body;
use ureq::http::Response;

use crate::http::{read_bytes, read_json, status_error, unreachable};
use crate::oauth::Token;
use crate::{Client, NetError, Site, Speed};

const SERVER: &str = "https://explorer.lichess.org";
/// Moves asked for (the explorer gives 12 unless told).
const MOVES: u32 = 30;
/// Games asked for: the most each database gives.
const MASTER_GAMES: u32 = 15;
const LICHESS_GAMES: u32 = 4;
/// How long an answer is good for: what the explorer's `Cache-Control` says.
const FRESH: Duration = Duration::from_secs(3 * 3600);
const KEPT_TREES: usize = 2000;
const KEPT_GAMES: usize = 200;
/// The longest wait after a 429.
const MAX_WAIT: Duration = Duration::from_secs(600);
/// How often a waiting lookup looks whether it's still wanted.
const POLL: Duration = Duration::from_millis(20);

/// The rating groups of the players' database: each goes up to the next one,
/// the last has no end. A game's group is its players' average rating.
pub const RATINGS: [u16; 9] = [0, 1000, 1200, 1400, 1600, 1800, 2000, 2200, 2500];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    /// Over-the-board games of strong players.
    Masters,
    /// Rated games played on Lichess.
    Lichess,
}

/// What to look up.
#[derive(Debug, Clone)]
pub struct Query {
    pub source: Source,
    /// The position's FEN. Its move counters don't matter.
    pub fen: String,
    /// Time controls of the players' games; empty: all.
    pub speeds: Vec<Speed>,
    /// Rating groups of the players' games (see [`RATINGS`]); empty: all.
    pub ratings: Vec<u16>,
}

/// A query as it's sent, and as its answer is kept: the counters of the FEN
/// and what the database doesn't use left out, the filters in order.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
struct Key {
    source: Source,
    fen: String,
    speeds: String,
    ratings: String,
}

impl Key {
    fn new(q: &Query) -> Key {
        let mut fen: Vec<&str> = q.fen.split_whitespace().take(4).collect();
        fen.extend(["0", "1"]);
        let (mut speeds, mut ratings) = (Vec::new(), Vec::new());
        if q.source == Source::Lichess {
            // UltraBullet counts as bullet, as for the downloads (NET-01).
            let named = [
                (Speed::Bullet, "ultraBullet,bullet"),
                (Speed::Blitz, "blitz"),
                (Speed::Rapid, "rapid"),
                (Speed::Classical, "classical"),
                (Speed::Correspondence, "correspondence"),
            ];
            speeds = named.iter().filter(|(s, _)| q.speeds.contains(s)).map(|(_, n)| *n).collect();
            ratings = RATINGS.iter().filter(|r| q.ratings.contains(r)).map(u16::to_string).collect();
        }
        Key { source: q.source, fen: fen.join(" "), speeds: speeds.join(","), ratings: ratings.join(",") }
    }
}

/// An opening's name, as Lichess has it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Opening {
    pub eco: String,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExplorerMove {
    /// The move. Castling is the king taking its rook (`e1h1`).
    pub uci: String,
    pub average_rating: Option<u32>,
    pub white: u64,
    pub draws: u64,
    pub black: u64,
    /// The opening the move leads to, where that has a name.
    pub opening: Option<Opening>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Player {
    pub name: String,
    pub rating: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct ExplorerGame {
    pub id: String,
    /// `white` or `black`; none for a draw.
    pub winner: Option<String>,
    pub white: Player,
    pub black: Player,
    pub year: Option<u16>,
    /// `bullet`, `blitz`… (the players' database only).
    pub speed: Option<String>,
}

/// What the explorer has at a position.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tree {
    pub white: u64,
    pub draws: u64,
    pub black: u64,
    /// The most played first.
    pub moves: Vec<ExplorerMove>,
    #[serde(default)]
    pub top_games: Vec<ExplorerGame>,
    pub opening: Option<Opening>,
}

/// What came of a lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Found(Arc<Tree>),
    /// The database is only for users logged in to Lichess.
    NeedsLogin,
    /// Lichess had too many requests: nothing is sent for this long.
    Wait(Duration),
}

/// Answers by what was asked, the longest unused going first.
struct Kept<K, V> {
    entries: HashMap<K, Entry<V>>,
    most: usize,
    uses: u64,
}

struct Entry<V> {
    value: V,
    at: Instant,
    used: u64,
}

impl<K: Eq + Hash + Clone, V: Clone> Kept<K, V> {
    fn new(most: usize) -> Kept<K, V> {
        Kept { entries: HashMap::new(), most, uses: 0 }
    }

    /// The answer kept for `key` and its age.
    fn get(&mut self, key: &K) -> Option<(V, Duration)> {
        self.uses += 1;
        let entry = self.entries.get_mut(key)?;
        entry.used = self.uses;
        Some((entry.value.clone(), entry.at.elapsed()))
    }

    fn put(&mut self, key: K, value: V) {
        self.uses += 1;
        self.entries.insert(key, Entry { value, at: Instant::now(), used: self.uses });
        if self.entries.len() > self.most {
            let oldest = self.entries.iter().min_by_key(|(_, e)| e.used).map(|(k, _)| k.clone());
            oldest.map(|k| self.entries.remove(&k));
        }
    }
}

/// The wait after a 429.
#[derive(Default)]
struct Backoff {
    until: Option<Instant>,
    /// 429s in a row.
    refused: u32,
}

/// Asks Lichess's opening explorer. See the module's comment.
pub struct Explorer {
    client: Client,
    server: String,
    /// How long a position must stay wanted before it's asked for.
    settle: Duration,
    /// The wait after a first 429 that doesn't say how long; it doubles
    /// with each one after.
    wait: Duration,
    timeout: Duration,
    fresh: Duration,
    /// Held while a request is under way.
    turn: Mutex<()>,
    backoff: Mutex<Backoff>,
    trees: Mutex<Kept<Key, Arc<Tree>>>,
    games: Mutex<Kept<(Source, String), String>>,
}

impl Explorer {
    /// The explorer of the Lichess `client` talks to. A server standing in
    /// for Lichess (tests, smoke runs) stands in for the explorer too.
    pub fn new(client: &Client) -> Explorer {
        let lichess = client.lichess_url();
        let server = if lichess == "https://lichess.org" { SERVER } else { lichess };
        Explorer {
            client: client.clone(),
            server: server.to_owned(),
            settle: Duration::from_millis(200),
            wait: Duration::from_secs(60),
            timeout: Duration::from_secs(20),
            fresh: FRESH,
            turn: Mutex::new(()),
            backoff: Mutex::default(),
            trees: Mutex::new(Kept::new(KEPT_TREES)),
            games: Mutex::new(Kept::new(KEPT_GAMES)),
        }
    }

    /// The same with other times (tests): before a position is asked for,
    /// after a 429 that doesn't say, and how long an answer is good for.
    pub fn with_times(mut self, settle: Duration, wait: Duration, fresh: Duration) -> Explorer {
        (self.settle, self.wait, self.fresh) = (settle, wait, fresh);
        self
    }

    /// The same, giving up on a request after `timeout` (tests; 20 seconds
    /// otherwise).
    pub fn with_timeout(mut self, timeout: Duration) -> Explorer {
        self.timeout = timeout;
        self
    }

    /// What was played in a position. An answer kept from before comes at
    /// once, also an old one when Lichess can't be asked now.
    ///
    /// [`NetError::Cancelled`] once `stop` says the answer isn't wanted any
    /// more, and [`NetError::TokenRejected`] when the explorer didn't take
    /// `token` (whether Lichess still knows it is for the caller to check).
    pub fn lookup(
        &self,
        query: &Query,
        token: Option<&Token>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Answer, NetError> {
        let key = Key::new(query);
        if let Some(tree) = self.kept(&key, self.fresh) {
            return Ok(Answer::Found(tree));
        }
        // Before saying a login is needed, too: the caller may have to ask
        // the user for it, not at every position the board passes.
        pause(self.settle, stop)?;
        if key.source == Source::Lichess && token.is_none() {
            return Ok(Answer::NeedsLogin);
        }
        let _turn = self.turn(stop)?;
        // Another window may have asked for it meanwhile.
        if let Some(tree) = self.kept(&key, self.fresh) {
            return Ok(Answer::Found(tree));
        }
        let old = || self.kept(&key, Duration::MAX).map(Answer::Found);
        if let Some(wait) = self.waiting() {
            return Ok(old().unwrap_or(Answer::Wait(wait)));
        }
        let mut params = vec![("fen", key.fen.clone()), ("moves", MOVES.to_string())];
        let path = match key.source {
            Source::Masters => {
                params.push(("topGames", MASTER_GAMES.to_string()));
                "masters"
            }
            Source::Lichess => {
                params.push(("topGames", LICHESS_GAMES.to_string()));
                params.push(("recentGames", "0".to_owned()));
                let filters = [("speeds", &key.speeds), ("ratings", &key.ratings)];
                params
                    .extend(filters.into_iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k, v.clone())));
                "lichess"
            }
        };
        let url = format!("{}/{path}", self.server);
        let mut resp = match self.send(&url, &params, "application/json", token) {
            Ok(resp) => resp,
            Err(e) => return old().ok_or(e),
        };
        match resp.status().as_u16() {
            200 => {}
            401 if token.is_some() => return Err(NetError::TokenRejected),
            401 => return Ok(Answer::NeedsLogin),
            429 => {
                let wait = self.refused(&resp);
                return Ok(old().unwrap_or(Answer::Wait(wait)));
            }
            _ => return old().ok_or_else(|| status_error(Site::Lichess, &resp)),
        }
        let tree = match json::<Tree>(&mut resp) {
            Ok(tree) => Arc::new(tree),
            Err(e) => return old().ok_or(e),
        };
        self.answered();
        self.trees.lock().expect("explorer trees").put(key, tree.clone());
        Ok(Answer::Found(tree))
    }

    /// The PGN of one of a [`Tree`]'s games; `None` when it takes a login
    /// (`token`, which only the masters' games are asked for with).
    pub fn game_pgn(
        &self,
        source: Source,
        id: &str,
        token: Option<&Token>,
        stop: &dyn Fn() -> bool,
    ) -> Result<Option<String>, NetError> {
        if !(1..=16).contains(&id.len()) || !id.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return Err(NetError::BadData { site: Site::Lichess, reason: format!("{id:?} is no game's id") });
        }
        let key = (source, id.to_owned());
        let kept = || self.games.lock().expect("explorer games").get(&key).map(|(pgn, _)| pgn);
        if let Some(pgn) = kept() {
            return Ok(Some(pgn));
        }
        pause(self.settle, stop)?;
        let _turn = self.turn(stop)?;
        if let Some(pgn) = kept() {
            return Ok(Some(pgn));
        }
        if self.waiting().is_some() {
            return Err(NetError::RateLimited(Site::Lichess));
        }
        // A public game's export needs no login, so it isn't sent one.
        let (url, token) = match source {
            Source::Masters => (format!("{}/masters/pgn/{id}", self.server), token),
            Source::Lichess => (format!("{}/game/export/{id}", self.client.lichess_url()), None),
        };
        let mut resp = self.send(&url, &[], "application/x-chess-pgn", token)?;
        match resp.status().as_u16() {
            200 => {}
            401 if token.is_some() => return Err(NetError::TokenRejected),
            401 if source == Source::Masters => return Ok(None),
            429 => {
                self.refused(&resp);
                return Err(NetError::RateLimited(Site::Lichess));
            }
            _ => return Err(status_error(Site::Lichess, &resp)),
        }
        let pgn = String::from_utf8_lossy(&read_bytes(Site::Lichess, &mut resp, 1 << 20)?).into_owned();
        self.answered();
        self.games.lock().expect("explorer games").put(key.clone(), pgn.clone());
        Ok(Some(pgn))
    }

    fn kept(&self, key: &Key, at_most: Duration) -> Option<Arc<Tree>> {
        let kept = self.trees.lock().expect("explorer trees").get(key);
        kept.filter(|(_, age)| *age <= at_most).map(|(tree, _)| tree)
    }

    /// Waits until no other request is under way.
    fn turn(&self, stop: &dyn Fn() -> bool) -> Result<MutexGuard<'_, ()>, NetError> {
        loop {
            if stop() {
                return Err(NetError::Cancelled);
            }
            match self.turn.try_lock() {
                Ok(turn) => return Ok(turn),
                // It guards no data: a panic holding it broke nothing.
                Err(TryLockError::Poisoned(p)) => return Ok(p.into_inner()),
                Err(TryLockError::WouldBlock) => std::thread::sleep(POLL),
            }
        }
    }

    /// What's left of the wait after a 429.
    fn waiting(&self) -> Option<Duration> {
        let until = self.backoff.lock().expect("explorer backoff").until?;
        until.checked_duration_since(Instant::now()).filter(|d| !d.is_zero())
    }

    /// Notes a 429: how long nothing is sent now. That's what its
    /// `Retry-After` says, or a minute; for the next one in a row at least
    /// twice that minute, and so on.
    fn refused(&self, resp: &Response<Body>) -> Duration {
        let mut b = self.backoff.lock().expect("explorer backoff");
        let asked = resp.headers().get("Retry-After").and_then(|v| v.to_str().ok()?.trim().parse().ok());
        // A 0 says nothing: the server has just refused.
        let asked = asked.filter(|&s| s > 0).map(Duration::from_secs);
        let ours = self.wait.saturating_mul(1 << b.refused.min(10));
        let wait = match asked {
            Some(asked) if b.refused == 0 => asked,
            Some(asked) => asked.max(ours),
            None => ours,
        };
        let wait = wait.min(MAX_WAIT);
        b.refused += 1;
        b.until = Some(Instant::now() + wait);
        log::info!("Lichess's explorer: 429, waiting {} s", wait.as_secs());
        wait
    }

    fn answered(&self) {
        *self.backoff.lock().expect("explorer backoff") = Backoff::default();
    }

    fn send(
        &self,
        url: &str,
        params: &[(&str, String)],
        accept: &str,
        token: Option<&Token>,
    ) -> Result<Response<Body>, NetError> {
        let mut req = self.client.agent.get(url).header("Accept", accept);
        if let Some(token) = token {
            req = req.header("Authorization", token.bearer());
        }
        for (k, v) in params {
            req = req.query(*k, v);
        }
        let req = req.config().timeout_global(Some(self.timeout)).build();
        req.call().map_err(|e| unreachable(Site::Lichess, &e))
    }
}

fn json<T: DeserializeOwned>(resp: &mut Response<Body>) -> Result<T, NetError> {
    read_json(Site::Lichess, resp, 1 << 20)
}

fn pause(wait: Duration, stop: &dyn Fn() -> bool) -> Result<(), NetError> {
    let until = Instant::now() + wait;
    loop {
        if stop() {
            return Err(NetError::Cancelled);
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Ok(());
        }
        std::thread::sleep(left.min(POLL));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_has_one_key() {
        let q = |fen: &str, source, speeds: &[Speed], ratings: &[u16]| {
            Key::new(&Query { source, fen: fen.into(), speeds: speeds.into(), ratings: ratings.into() })
        };
        let (a, b) = ("8/8/8/8/8/8/8/K1k5 w - - 0 1", "8/8/8/8/8/8/8/K1k5 w - - 12 60");
        let blitz_rapid = q(a, Source::Lichess, &[Speed::Blitz, Speed::Rapid], &[2200, 2000]);
        assert_eq!(blitz_rapid, q(b, Source::Lichess, &[Speed::Rapid, Speed::Blitz], &[2000, 2200, 7]));
        assert_eq!((blitz_rapid.speeds.as_str(), blitz_rapid.ratings.as_str()), ("blitz,rapid", "2000,2200"));
        assert_ne!(blitz_rapid, q(a, Source::Lichess, &[], &[]));
        // The masters have no such filters.
        assert_eq!(q(a, Source::Masters, &[Speed::Blitz], &[2000]), q(b, Source::Masters, &[], &[]));
    }

    #[test]
    fn the_longest_unused_goes_first() {
        let mut kept = Kept::new(2);
        kept.put("a", 1);
        kept.put("b", 2);
        assert_eq!(kept.get(&"a").map(|(v, _)| v), Some(1));
        kept.put("c", 3);
        assert!(kept.get(&"b").is_none());
        assert!(kept.get(&"a").is_some() && kept.get(&"c").is_some());
    }
}
