//! Native chess database storage: the on-disk format (see
//! `docs/file-format.md`), PGN import/export, copying games between
//! databases and sorted game lists.

pub mod blob;
mod book;
/// The little-endian, varint and string encoding of the stored files, for
/// other crates' blobs kept in a database (NET-13's local-only layer).
pub mod bytes;
pub mod cb;
mod check;
mod copy;
pub mod course;
pub mod cross;
pub mod crosstable;
mod database;
pub mod dossier;
mod duplicates;
mod export;
mod import;
mod io;
mod links;
mod marks;
mod material;
mod medals;
mod names;
pub mod plans;
pub mod positions;
pub mod record;
pub mod reference;
mod search;
mod sort;
mod tags;
mod uid;
mod uid_table;

use std::path::PathBuf;

pub use book::{BookOptions, BookSummary, BookWeights, build_book};
pub use cb::import::{import_cb, import_cb_resumable};
pub use check::{
    Change, CheckReport, Finding, FindingKind, Remedy, RepairOutcome, Severity, check_database, check_path,
    repair_database, repair_path,
};
pub use copy::{CopySummary, OnceSummary, copy_games, copy_games_as_new, copy_games_once, copy_listed};
pub use cross::{CrossPage, CrossSource, SortedIds, merge_page, merged_total, search_many, sorted_ids};
pub use database::{
    CompactSummary, Database, DbInfo, DbSummary, EXTENSION, GameRow, GameStat, NameKind, PreparedGame,
};
pub use dossier::{
    Dossier, Opponent, PlayerGames, PlayerTree, Tally, YearScore, player_dossier, player_tree,
};
pub use duplicates::{
    DeletedCopies, DuplicateGroup, DuplicateOptions, Duplicates, Filled, delete_copies, fill_kept_games,
    find_duplicates, unfill,
};
pub use export::export_pgn;
pub use import::{
    Checkpoint, ImportResume, ImportSummary, ImportWarning, game_label, import_pgn, import_pgn_resumable,
    import_reader,
};
pub use links::{LinkedGame, MAX_LINK_ID, StudyLink, SyncMode};
pub use marks::{Mark, Marks};
pub use material::search_material;
pub use medals::{MEDALS_TAG, Medal, Medals};
pub use names::NameTable;
pub use plans::{Plan, PlanKey, PlanStats, Plans, plan_games, plan_tree};
pub use positions::{
    IndexPlan, IndexSummary, PositionHits, PositionIndex, PositionTree, TreeStats, find_position,
    position_tree, rebuild_position_index, scan_position, update_position_index,
};
pub use reference::{
    BestPlayer, Hot, Line, LineStats, ReferenceLines, ReferenceMove, ReferenceOverview, TopGame, Trend,
    game_mainline, reference_lines, reference_overview,
};
pub use search::{EloMode, GameSet, HeaderQuery, ResultFilter, fold, games_with_name, search_headers};
pub use sort::{
    SortKey, SortSpec, build_sort, ensure_sort, list_id, order_id, page_ids, sorted_subset, subset_in,
};
pub use tags::{TaggedGame, scan_tags};
pub use uid::GameUid;

/// Zero-based index (slot) of a game in its database: what lists, sorts,
/// the position index and every other hot path use. A compaction changes
/// it ([`CompactSummary::mapping`]); what must outlive one keeps the game's
/// permanent id ([`GameUid`], [`Database::uid`]) instead.
pub type GameId = u32;

#[derive(Debug, thiserror::Error)]
pub enum DbError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("database is open in another process: {}", .0.display())]
    Locked(PathBuf),
    #[error("not a chess database: {}", .0.display())]
    NotADatabase(PathBuf),
    #[error("already exists: {}", .0.display())]
    AlreadyExists(PathBuf),
    #[error("unsupported format version {0}")]
    UnsupportedVersion(u32),
    #[error("database is corrupt: {0}")]
    Corrupt(String),
    #[error("game {0} not found")]
    NotFound(GameId),
    /// The game ids a caller has are of before a compaction
    /// ([`Database::check_numbering`]).
    #[error("the database was compacted meanwhile, which renumbers its games: select them again")]
    Compacted,
    #[error("sort order not built yet")]
    NotSorted,
    #[error("cancelled")]
    Cancelled,
    #[error("{0}")]
    Invalid(String),
}

/// Progress sink for long operations; implemented for job contexts.
pub trait Progress {
    fn report(&self, done: u64, total: u64);
    fn is_cancelled(&self) -> bool;

    fn check_cancelled(&self) -> Result<(), DbError> {
        if self.is_cancelled() { Err(DbError::Cancelled) } else { Ok(()) }
    }
}

/// Progress sink that ignores reports and never cancels.
pub struct NoProgress;

impl Progress for NoProgress {
    fn report(&self, _done: u64, _total: u64) {}
    fn is_cancelled(&self) -> bool {
        false
    }
}

impl Progress for chess_jobs::JobContext {
    fn report(&self, done: u64, total: u64) {
        self.progress(done, total);
    }
    fn is_cancelled(&self) -> bool {
        chess_jobs::JobContext::is_cancelled(self)
    }
}
