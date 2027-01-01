//! UCI engine host (ENG-01): runs engines as child processes, parses the
//! protocol, drives interactive analysis (ENG-02) and batch annotation such
//! as the blunder check (ANL-01), works out threats (ENG-07), scores every
//! move of a position (ENG-10), judges guessed moves (TRN-03), keeps the rules
//! of a game against the engine (PLAY-01) and gives that engine a playing
//! style (PLAY-05).
//!
//! No UI dependencies: engines are plain processes, and results are plain
//! data for the caller to present.

mod analysis;
pub mod calculation;
mod engine;
pub mod play;
pub mod rating;
pub mod review;
pub mod scan;
pub mod style;
pub mod threat;
pub mod training;
pub mod uci;

use std::path::PathBuf;

pub use analysis::{AnalysisRequest, AnalysisUpdate, Analyzer, AnalyzerEvent};
pub use engine::{ClockLimits, Engine, EngineId, Limits, SearchEvent, SearchPosition, SearchResult};
pub use uci::{Bound, Info, Score, UciOption};

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("couldn't start the engine {}: {source}", path.display())]
    Spawn { path: PathBuf, source: std::io::Error },
    #[error("the engine exited ({0})")]
    Exited(String),
    #[error("the engine didn't answer {0} in time")]
    Timeout(String),
    #[error("the engine has no option {0:?}")]
    UnknownOption(String),
    #[error("{value:?} isn't a valid value for the engine option {name:?}")]
    BadOptionValue { name: String, value: String },
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("cancelled")]
    Cancelled,
}
