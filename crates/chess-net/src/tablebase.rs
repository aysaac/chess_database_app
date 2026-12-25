//! Online tablebase lookup (NET-07): Lichess's Syzygy and Lichess-DTM
//! tablebase server, <https://tablebase.lichess.ovh>, which knows every
//! standard position of 7 pieces or fewer. For a position it says who wins
//! (and whether the 50-move rule turns it into a draw), how far the
//! conversion (DTZ) and the mate (DTM) are, and the same for each legal
//! move.
//!
//! [`TbPosition`] is the answer in a form that doesn't depend on where it
//! came from, so ENG-08's local Syzygy probing can fill the same type: every
//! result is from the point of view of **the side that moves** (for a move,
//! the side that makes it), and distances are in plies, positive for a win.
//!
//! Blocking like the rest of the crate, with its own agent and error type.
//! A position with more than [`MAX_PIECES`] pieces is never asked for
//! ([`TbError::TooManyPieces`]). Answers are kept per position (a bounded
//! cache, so stepping through a game back and forth asks once), and after a
//! 429 the client doesn't ask again until the time the server named has
//! passed: it answers [`TbError::RateLimited`] at once, without a request.

use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::Deserialize;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig};

const USER_AGENT: &str = concat!("chess-database-app/", env!("CARGO_PKG_VERSION"), " (desktop app)");
/// The most pieces (kings included) the server has tablebases for.
pub const MAX_PIECES: u32 = 7;
/// Answers kept, oldest dropped first.
const CACHE_SIZE: usize = 256;
/// How long a client that got a 429 without a `Retry-After` stays quiet;
/// Lichess asks for a minute.
const DEFAULT_WAIT: Duration = Duration::from_secs(60);
/// The longest an answer can be (a position has at most 218 moves).
const BODY_LIMIT: u64 = 2 << 20;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TbError {
    #[error("the tablebase knows positions with up to {MAX_PIECES} pieces; this one has {0}")]
    TooManyPieces(u32),
    #[error("\"{0}\" isn't a position the tablebase can be asked about")]
    BadFen(String),
    #[error("the tablebase server has had too many requests from this computer. Try again in {0} seconds")]
    RateLimited(u64),
    #[error("couldn't reach the tablebase server ({0}). Check the internet connection and try again")]
    Unreachable(String),
    #[error("the tablebase server answered with an error (HTTP {0}). Try again later")]
    Status(u16),
    #[error("the tablebase server sent an answer that can't be read ({0}). Try again later")]
    BadData(String),
}

/// A position's (or a move's) result, for the side it's about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TbCategory {
    Win,
    /// Won, but the 50-move rule makes it a draw against best play.
    CursedWin,
    Draw,
    /// Lost, but the 50-move rule saves the side from it.
    BlessedLoss,
    Loss,
    /// Won or drawn, depending on how the 50-move counter stands (the
    /// server is sure of the result only without it).
    MaybeWin,
    MaybeLoss,
    Unknown,
}

impl TbCategory {
    /// The result for the other side.
    pub fn flipped(self) -> TbCategory {
        match self {
            TbCategory::Win => TbCategory::Loss,
            TbCategory::CursedWin => TbCategory::BlessedLoss,
            TbCategory::Draw => TbCategory::Draw,
            TbCategory::BlessedLoss => TbCategory::CursedWin,
            TbCategory::Loss => TbCategory::Win,
            TbCategory::MaybeWin => TbCategory::MaybeLoss,
            TbCategory::MaybeLoss => TbCategory::MaybeWin,
            TbCategory::Unknown => TbCategory::Unknown,
        }
    }

    /// From the server's name for it (`syzygy-win` is a win known from the
    /// Syzygy tables only; here it's a win).
    pub fn from_lichess(name: &str) -> TbCategory {
        match name {
            "win" | "syzygy-win" => TbCategory::Win,
            "cursed-win" => TbCategory::CursedWin,
            "draw" => TbCategory::Draw,
            "blessed-loss" => TbCategory::BlessedLoss,
            "loss" | "syzygy-loss" => TbCategory::Loss,
            "maybe-win" => TbCategory::MaybeWin,
            "maybe-loss" => TbCategory::MaybeLoss,
            _ => TbCategory::Unknown,
        }
    }

    /// A short name, as a program refers to it.
    pub fn name(self) -> &'static str {
        match self {
            TbCategory::Win => "win",
            TbCategory::CursedWin => "cursed-win",
            TbCategory::Draw => "draw",
            TbCategory::BlessedLoss => "blessed-loss",
            TbCategory::Loss => "loss",
            TbCategory::MaybeWin => "maybe-win",
            TbCategory::MaybeLoss => "maybe-loss",
            TbCategory::Unknown => "unknown",
        }
    }
}

/// One legal move and what it leads to, for the side that makes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TbMove {
    pub uci: String,
    pub san: String,
    pub category: TbCategory,
    /// Plies to the next capture or pawn move, positive when the mover
    /// wins, negative when they lose (none when not known).
    pub dtz: Option<i32>,
    /// Plies to mate, signed the same way.
    pub dtm: Option<i32>,
    /// The move captures or moves a pawn (resets the 50-move counter).
    pub zeroing: bool,
}

/// What a tablebase says of a position, from the side to move.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TbPosition {
    pub category: TbCategory,
    pub dtz: Option<i32>,
    pub dtm: Option<i32>,
    pub checkmate: bool,
    pub stalemate: bool,
    pub insufficient_material: bool,
    /// The best moves first, as the server sends them.
    pub moves: Vec<TbMove>,
}

/// The pieces on the board in a FEN (its first field), kings included.
pub fn piece_count(fen: &str) -> u32 {
    fen.split_whitespace().next().unwrap_or("").chars().filter(char::is_ascii_alphabetic).count() as u32
}

/// The FEN's first five fields (pieces, side, castling, en passant, halfmove clock): what
/// decides a position's result, and what the cache is keyed by.
fn position_key(fen: &str) -> String {
    fen.split_whitespace().take(5).collect::<Vec<_>>().join(" ")
}

#[derive(Deserialize)]
struct Answer {
    category: String,
    #[serde(default)]
    dtz: Option<i32>,
    #[serde(default)]
    dtm: Option<i32>,
    #[serde(default)]
    checkmate: bool,
    #[serde(default)]
    stalemate: bool,
    #[serde(default)]
    insufficient_material: bool,
    #[serde(default)]
    moves: Vec<AnswerMove>,
}

#[derive(Deserialize)]
struct AnswerMove {
    uci: String,
    san: String,
    category: String,
    #[serde(default)]
    dtz: Option<i32>,
    #[serde(default)]
    dtm: Option<i32>,
    #[serde(default)]
    zeroing: bool,
}

impl Answer {
    /// The server's moves are from the point of view of the side that
    /// replies (the position after the move); here they're the mover's.
    fn into_position(self) -> TbPosition {
        TbPosition {
            category: TbCategory::from_lichess(&self.category),
            dtz: self.dtz,
            dtm: self.dtm,
            checkmate: self.checkmate,
            stalemate: self.stalemate,
            insufficient_material: self.insufficient_material,
            moves: self
                .moves
                .into_iter()
                .map(|m| TbMove {
                    uci: m.uci,
                    san: m.san,
                    category: TbCategory::from_lichess(&m.category).flipped(),
                    dtz: m.dtz.map(|d| -d),
                    dtm: m.dtm.map(|d| -d),
                    zeroing: m.zeroing,
                })
                .collect(),
        }
    }
}

#[derive(Default)]
struct Memory {
    answers: HashMap<String, TbPosition>,
    order: VecDeque<String>,
    /// No requests before this (a 429 said so).
    quiet_until: Option<Instant>,
}

/// Talks to the tablebase server (or, in tests, one standing in for it).
/// Cheap to clone; clones share their cache.
#[derive(Clone)]
pub struct Tablebase {
    agent: Agent,
    base: String,
    memory: Arc<Mutex<Memory>>,
    default_wait: Duration,
}

impl Default for Tablebase {
    fn default() -> Tablebase {
        Tablebase::new()
    }
}

impl Tablebase {
    /// The real server.
    pub fn new() -> Tablebase {
        Tablebase::with_base("https://tablebase.lichess.ovh")
    }

    /// Another server, as `scheme://host[:port]` (tests).
    pub fn with_base(base: &str) -> Tablebase {
        let agent = Agent::config_builder()
            .user_agent(USER_AGENT)
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(20)))
            .tls_config(TlsConfig::builder().root_certs(RootCerts::PlatformVerifier).build())
            .build()
            .into();
        Tablebase {
            agent,
            base: base.trim_end_matches('/').to_owned(),
            memory: Arc::default(),
            default_wait: DEFAULT_WAIT,
        }
    }

    /// The same, staying quiet for `wait` after a 429 that names no time
    /// (tests; a minute otherwise).
    pub fn with_default_wait(mut self, wait: Duration) -> Tablebase {
        self.default_wait = wait;
        self
    }

    fn memory(&self) -> std::sync::MutexGuard<'_, Memory> {
        // A panic while holding it leaves nothing half-done worth refusing.
        self.memory.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// What the tablebase says of the position `fen` (a standard chess FEN).
    /// A position seen before comes from the cache; one with too many pieces
    /// or a FEN that isn't one is refused without a request.
    pub fn lookup(&self, fen: &str) -> Result<TbPosition, TbError> {
        let fen = fen.trim();
        let board = fen.split_whitespace().next().unwrap_or("");
        if board.split('/').count() != 8 || fen.split_whitespace().count() < 2 {
            return Err(TbError::BadFen(fen.to_owned()));
        }
        let pieces = piece_count(fen);
        if pieces > MAX_PIECES {
            return Err(TbError::TooManyPieces(pieces));
        }
        let key = position_key(fen);
        {
            let memory = self.memory();
            if let Some(hit) = memory.answers.get(&key) {
                return Ok(hit.clone());
            }
            if let Some(until) = memory.quiet_until {
                let left = until.saturating_duration_since(Instant::now());
                if !left.is_zero() {
                    return Err(TbError::RateLimited(left.as_secs() + 1));
                }
            }
        }
        let found = self.fetch(fen)?;
        let mut memory = self.memory();
        if memory.answers.insert(key.clone(), found.clone()).is_none() {
            memory.order.push_back(key);
            while memory.order.len() > CACHE_SIZE {
                if let Some(old) = memory.order.pop_front() {
                    memory.answers.remove(&old);
                }
            }
        }
        Ok(found)
    }

    fn fetch(&self, fen: &str) -> Result<TbPosition, TbError> {
        let mut resp = self
            .agent
            .get(&format!("{}/standard", self.base))
            .query("fen", fen)
            .header("Accept", "application/json")
            .call()
            .map_err(|e| TbError::Unreachable(e.to_string()))?;
        let code = resp.status().as_u16();
        match code {
            200 => {}
            429 => {
                let wait = resp
                    .headers()
                    .get("retry-after")
                    .and_then(|v| v.to_str().ok())
                    .and_then(|v| v.trim().parse::<u64>().ok())
                    .map(Duration::from_secs)
                    .unwrap_or(self.default_wait);
                self.memory().quiet_until = Some(Instant::now() + wait);
                return Err(TbError::RateLimited(wait.as_secs().max(1)));
            }
            400 => return Err(TbError::BadFen(fen.to_owned())),
            code => return Err(TbError::Status(code)),
        }
        let mut body = Vec::new();
        resp.body_mut()
            .with_config()
            .limit(BODY_LIMIT)
            .reader()
            .read_to_end(&mut body)
            .map_err(|e| TbError::Unreachable(e.to_string()))?;
        let answer: Answer = serde_json::from_slice(&body).map_err(|e| TbError::BadData(e.to_string()))?;
        Ok(answer.into_position())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_pieces_in_the_board_field_only() {
        assert_eq!(piece_count("8/8/8/8/8/2k5/8/K1R5 w - - 0 1"), 3);
        assert_eq!(piece_count("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"), 32);
    }

    #[test]
    fn category_flips_both_ways() {
        for c in [
            TbCategory::Win,
            TbCategory::CursedWin,
            TbCategory::Draw,
            TbCategory::BlessedLoss,
            TbCategory::Loss,
            TbCategory::MaybeWin,
            TbCategory::MaybeLoss,
            TbCategory::Unknown,
        ] {
            assert_eq!(c.flipped().flipped(), c);
            assert_eq!(TbCategory::from_lichess(c.name()), c);
        }
        assert_eq!(TbCategory::Win.flipped(), TbCategory::Loss);
    }

    #[test]
    fn the_key_ignores_the_move_number() {
        assert_eq!(
            position_key("8/8/8/8/8/2k5/8/K1R5 w - - 0 1"),
            position_key("8/8/8/8/8/2k5/8/K1R5 w - - 0 40")
        );
    }
}
