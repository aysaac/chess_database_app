//! Persistent user settings (INF-02): configured engines, recent databases
//! (DB-07), how each database's game list looked (QOL-07), whether the
//! welcome guide ran (QOL-08) and the frontend's own preferences, stored as
//! JSON in the app's config directory. `CHESSDB_CONFIG_DIR` overrides the
//! directory, so test runs don't touch the user's settings.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};

use crate::dto::material::MaterialQueryDto;
use crate::dto::sync::{DbSyncDto, LimitPolicyDto, SyncSourceDto};
use crate::dto::{HeaderQueryDto, NameKindDto, OnlineSiteDto, SortKeyDto, SortSpecDto, SpeedDto};

const FILE: &str = "settings.json";
/// Room for a ChessBase account's databases (NET-15: up to 20, all added at
/// once) next to the user's own: the library lists these. Menus show fewer.
const MAX_RECENT: usize = 60;
/// Databases whose list view is remembered; the least recently used go.
const MAX_VIEWS: usize = 50;
/// Downloads remembered per database (NET-01), the most recent first.
const MAX_MARKS: usize = 20;

/// One step of a game-list filter (QOL-07): enough to make the filter again
/// when the database is reopened, since game ids don't last (compaction
/// renumbers them) and new games may match. Steps after the first searched
/// within the results of the ones before (SRCH-14).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
// A saved filter has a step or two: boxing the query would save nothing.
#[allow(clippy::large_enum_variant)]
pub enum FilterStep {
    /// A header search (SRCH-01), or the quick filter box (SRCH-02).
    #[serde(rename_all = "camelCase")]
    Header {
        query: HeaderQueryDto,
        #[serde(default)]
        quick: bool,
    },
    /// The games of one player, event, site or annotator (DB-04), by name.
    #[serde(rename_all = "camelCase")]
    Name { table: NameKindDto, name: String },
    /// The games reaching a position (SRCH-03); `full` searched every game
    /// at any depth instead of the position index.
    #[serde(rename_all = "camelCase")]
    Position {
        fen: String,
        #[serde(default)]
        full: bool,
    },
    /// The games with some material (SRCH-06).
    #[serde(rename_all = "camelCase")]
    Material { query: MaterialQueryDto },
    /// A step this version doesn't know (a newer one saved it). The filter
    /// is dropped when the settings are read, and the rest of them kept:
    /// failing to read the whole file would lose them at the next save.
    #[serde(other)]
    Unknown,
}

/// A filter to make again when its database is reopened.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedFilter {
    pub steps: Vec<FilterStep>,
    /// As the filter bar showed it.
    pub description: String,
}

/// How the game list of one database looked (QOL-07): its sort order, the
/// column widths the user chose and its filter.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct DbView {
    /// The database folder (canonical, as `AppState` keeps it).
    pub path: PathBuf,
    /// `None` for the natural order (by game number), and for one that has a
    /// field of its own below: read and set it with `sort` and `set_sort`.
    /// Versions before DB-11 fail to read the whole settings file, and so
    /// lose it, over a sort key they don't know: one added since then must
    /// not be written here. This version reads one it doesn't know as `None`.
    #[serde(deserialize_with = "known_or_none")]
    pub(crate) sort: Option<SortSpecDto>,
    /// Sorted by marks (DB-11).
    #[serde(deserialize_with = "known_or_none", skip_serializing_if = "Option::is_none")]
    pub(crate) marks_sort: Option<MarksSort>,
    /// Widths in CSS pixels of the columns the user resized, by column id.
    pub columns: BTreeMap<String, u32>,
    pub filter: Option<SavedFilter>,
    /// How far each download of a player's online games into it got
    /// (NET-01), for "new ones only".
    pub downloads: Vec<DownloadMark>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MarksSort {
    descending: bool,
}

/// Reads a value, or `None` for one this version doesn't understand.
fn known_or_none<'de, D: Deserializer<'de>, T: DeserializeOwned>(d: D) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(serde_json::Value::deserialize(d)?).ok())
}

impl DbView {
    /// How the list was sorted; `None` for the natural order.
    pub fn sort(&self) -> Option<SortSpecDto> {
        let by_marks = |s: MarksSort| SortSpecDto { key: SortKeyDto::Marks, descending: s.descending };
        self.marks_sort.map(by_marks).or(self.sort)
    }

    pub fn set_sort(&mut self, sort: Option<SortSpecDto>) {
        let marks = sort.filter(|s| s.key == SortKeyDto::Marks);
        self.marks_sort = marks.map(|s| MarksSort { descending: s.descending });
        self.sort = if marks.is_some() { None } else { sort };
    }
}

/// How far downloads of a player's games got (NET-01): `reached` is when
/// the newest game of theirs from `site`, of those time controls (rated
/// only or not), that a download into the database brought started
/// (Lichess) or ended (Chess.com). "New ones only" starts there, so games
/// before it that no download asked for (one from a date) don't come with
/// it. Kept with the database's view, so a database moved or made again
/// starts over (all games, those it has skipped).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DownloadMark {
    pub site: OnlineSiteDto,
    /// In lowercase: both sites ignore case.
    pub player: String,
    /// Sorted; empty for all of the site's.
    pub speeds: Vec<SpeedDto>,
    pub rated_only: bool,
    /// Ms since the epoch.
    pub reached: i64,
}

impl DownloadMark {
    pub fn new(
        site: OnlineSiteDto,
        player: &str,
        speeds: &[SpeedDto],
        rated_only: bool,
        reached: i64,
    ) -> Self {
        use SpeedDto::*;
        let mut speeds = speeds.to_vec();
        speeds.sort_unstable();
        speeds.dedup();
        let all: &[SpeedDto] = match site {
            OnlineSiteDto::Lichess => &[Bullet, Blitz, Rapid, Classical, Correspondence],
            // Chess.com's rapid takes in classical games.
            OnlineSiteDto::ChessCom => &[Bullet, Blitz, Rapid, Correspondence],
        };
        if all.iter().all(|s| speeds.contains(s)) {
            speeds.clear();
        }
        DownloadMark { site, player: player.to_ascii_lowercase(), speeds, rated_only, reached }
    }

    fn same_games(&self, other: &DownloadMark) -> bool {
        (self.site, &self.player, &self.speeds, self.rated_only)
            == (other.site, &other.player, &other.speeds, other.rated_only)
    }

    /// Whether the games it counts take in all of `wanted`'s.
    fn covers(&self, wanted: &DownloadMark) -> bool {
        self.site == wanted.site
            && self.player == wanted.player
            && (self.speeds.is_empty()
                || (!wanted.speeds.is_empty() && wanted.speeds.iter().all(|s| self.speeds.contains(s))))
            && (!self.rated_only || wanted.rated_only)
    }
}

impl DbView {
    /// Where "new ones only" starts for the games `wanted` names (its
    /// `reached` unused): how far the downloads that took them all in got.
    pub fn download_mark(&self, wanted: &DownloadMark) -> Option<i64> {
        self.downloads.iter().filter(|m| m.covers(wanted)).map(|m| m.reached).max()
    }

    /// Notes how far a download got; a mark only moves on.
    pub fn note_download(&mut self, mark: DownloadMark) {
        let reached = match self.downloads.iter().position(|m| m.same_games(&mark)) {
            Some(i) => self.downloads.remove(i).reached.max(mark.reached),
            None => mark.reached,
        };
        self.downloads.insert(0, DownloadMark { reached, ..mark });
        self.downloads.truncate(MAX_MARKS);
    }
}

/// A configured UCI engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineConfig {
    pub id: String,
    pub name: String,
    pub path: PathBuf,
    /// Found automatically (bundled or on PATH) rather than added by hand.
    #[serde(default)]
    pub detected: bool,
    /// Options the engine declares, cached from its last start.
    #[serde(default)]
    pub declared: Vec<chess_engine::UciOption>,
    /// Option values the user changed from the defaults.
    #[serde(default)]
    pub options: Vec<(String, String)>,
}

/// A database kept up to date (NET-01, IO-10, NET-03): where its games come
/// from and how its last update went. Kept apart from the database views,
/// which go when unused: a database stays up to date however long it isn't
/// opened, until it's turned off or the database is gone.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct SyncedDb {
    /// The database folder (canonical, as `AppState` keeps it).
    pub path: PathBuf,
    pub sync: DbSyncDto,
    /// Games of a server copy edited here, to send back at the next update.
    pub pending_edits: Vec<PendingEdit>,
    /// Games made here were on their way to the server when something went
    /// wrong, so it may have some that this copy doesn't know it has.
    pub adding: bool,
    /// The account may only read the server database (as of the last push).
    pub read_only: bool,
}

/// A game of a copy of a server database (NET-03) edited here (saved,
/// deleted or restored), waiting for the next update to send it there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingEdit {
    /// The source: the server's address and the database's id there.
    pub url: String,
    pub database: String,
    /// The game's permanent id there (its origin here).
    pub uid: String,
    /// The change of the server's journal the copy was at when the game was
    /// first edited: the server refuses the edit if the game changed there
    /// after it.
    pub base_seq: u64,
}

/// Who is signed in to the self-hosted server (NET-03), while the token is
/// in the OS's credential store; the token itself is never here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerUser {
    /// As `chess_net::server::server_url` writes it.
    pub url: String,
    /// As the server writes it.
    pub username: String,
    /// The token's id there, to revoke it when signing out.
    pub token_id: i64,
}

/// The Lichess user logged in (NET-11).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LichessUser {
    /// As Lichess writes it.
    pub username: String,
    /// When the token stops working (ms since the epoch); `None`: never.
    #[serde(default)]
    pub expires: Option<i64>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub engines: Vec<EngineConfig>,
    /// The highest number an engine's id has had, also of those removed:
    /// what remembers an engine by its id must not find another (PLAY-05).
    pub last_engine: u32,
    /// Engine used for analysis and the blunder check.
    pub default_engine: Option<String>,
    /// Database folders, most recently opened first.
    pub recent_databases: Vec<PathBuf>,
    /// The reference database (DB-13) the opening tree can use.
    pub reference_database: Option<PathBuf>,
    /// The welcome guide (QOL-08) was finished or dismissed.
    pub welcome_done: bool,
    /// The game list's look per database (QOL-07), most recently used first.
    pub database_views: Vec<DbView>,
    /// Preferences owned by the frontend (board orientation, pane sizes…).
    pub ui: serde_json::Map<String, serde_json::Value>,
    /// Who is logged in to Lichess (NET-11), while the token is in the OS's
    /// credential store; the token itself is never here.
    pub lichess: Option<LichessUser>,
    /// Databases kept up to date from online sources (NET-01, IO-10,
    /// NET-03), by folder.
    pub synced_databases: Vec<SyncedDb>,
    /// Who is signed in to the self-hosted server (NET-03), while its token
    /// is in the OS's credential store.
    pub server: Option<ServerUser>,
    /// Who is logged in to ChessBase's cloud (NET-15), while the token is in
    /// the OS's credential store.
    pub chessbase: Option<String>,
    /// Counts the changes to `ui` since start-up (not saved). Every window
    /// keeps its own copy of the preferences (DB-07), and two changes to the
    /// same one can reach a window in either order, so each carries the
    /// revision it was saved at and the window keeps the newer.
    #[serde(skip)]
    pub ui_revision: u64,
}

impl Settings {
    pub fn load(dir: &Path) -> Settings {
        let path = dir.join(FILE);
        match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice::<Settings>(&bytes)
                .unwrap_or_else(|e| {
                    log::warn!("ignoring unreadable settings {}: {e}", path.display());
                    Settings::default()
                })
                .simplified(),
            Err(_) => Settings::default(),
        }
    }

    /// Drops the `\\?\` prefix Windows' `canonicalize` put on paths before
    /// they went through `dunce`, so old settings show `C:\…` and Recent
    /// doesn't list a database twice. A no-op elsewhere.
    fn simplified(mut self) -> Settings {
        let mut recent: Vec<PathBuf> = Vec::with_capacity(self.recent_databases.len());
        for p in self.recent_databases.drain(..) {
            let p = dunce::simplified(&p).to_path_buf();
            if !recent.contains(&p) {
                recent.push(p);
            }
        }
        self.recent_databases = recent;
        self.reference_database = self.reference_database.map(|p| dunce::simplified(&p).to_path_buf());
        for e in &mut self.engines {
            e.path = dunce::simplified(&e.path).to_path_buf();
        }
        let mut views: Vec<DbView> = Vec::with_capacity(self.database_views.len());
        for mut v in self.database_views.drain(..) {
            v.path = dunce::simplified(&v.path).to_path_buf();
            // One by marks in the old field (a development version's) moves.
            v.set_sort(v.sort());
            if v.filter.as_ref().is_some_and(|f| f.steps.contains(&FilterStep::Unknown)) {
                v.filter = None;
            }
            if !views.iter().any(|seen| seen.path == v.path) {
                views.push(v);
            }
        }
        self.database_views = views;
        let mut synced: Vec<SyncedDb> = Vec::with_capacity(self.synced_databases.len());
        for mut d in self.synced_databases.drain(..) {
            d.path = dunce::simplified(&d.path).to_path_buf();
            if !synced.iter().any(|seen| seen.path == d.path) {
                synced.push(d);
            }
        }
        self.synced_databases = synced;
        self
    }

    /// Writes the settings atomically (temp file + rename).
    pub fn save(&self, dir: &Path) -> std::io::Result<()> {
        std::fs::create_dir_all(dir)?;
        let json = serde_json::to_vec_pretty(self).map_err(std::io::Error::other)?;
        let tmp = dir.join(format!("{FILE}.tmp"));
        std::fs::write(&tmp, json)?;
        std::fs::rename(&tmp, dir.join(FILE))
    }

    /// Sets one frontend preference (`null` removes it) and returns the
    /// revision it's saved at (see `ui_revision`).
    pub fn set_ui(&mut self, key: String, value: serde_json::Value) -> u64 {
        if value.is_null() {
            self.ui.remove(&key);
        } else {
            self.ui.insert(key, value);
        }
        self.ui_revision += 1;
        self.ui_revision
    }

    /// Whether to open the welcome guide at start-up: on a first run, but
    /// not for someone who used the app before the guide existed (they have
    /// recent databases).
    pub fn needs_welcome(&self) -> bool {
        !self.welcome_done && self.recent_databases.is_empty()
    }

    pub fn engine(&self, id: &str) -> Option<&EngineConfig> {
        self.engines.iter().find(|e| e.id == id)
    }

    pub fn engine_mut(&mut self, id: &str) -> Option<&mut EngineConfig> {
        self.engines.iter_mut().find(|e| e.id == id)
    }

    /// The default engine, or the first one.
    pub fn preferred_engine(&self) -> Option<&EngineConfig> {
        self.default_engine.as_deref().and_then(|id| self.engine(id)).or_else(|| self.engines.first())
    }

    /// Adds the engine at `path` unless one with that path is configured.
    /// Callers probe the engine before calling this, so it checks again:
    /// two calls at once (the first `list_engines` on a fresh install, say)
    /// would otherwise both add it.
    pub fn add_engine(
        &mut self,
        path: PathBuf,
        name: String,
        declared: Vec<chess_engine::UciOption>,
        detected: bool,
    ) -> bool {
        if self.engines.iter().any(|e| e.path == path) {
            return false;
        }
        let id = self.new_engine_id();
        self.engines.push(EngineConfig { id, name, path, detected, declared, options: Vec::new() });
        true
    }

    /// An id for a new engine that none has had.
    fn new_engine_id(&mut self) -> String {
        let used = self.engines.iter().filter_map(|e| e.id.strip_prefix("engine-")?.parse().ok());
        self.last_engine = used.max().unwrap_or(0).max(self.last_engine).saturating_add(1);
        format!("engine-{}", self.last_engine)
    }

    pub fn note_recent(&mut self, path: &Path) {
        self.recent_databases.retain(|p| p != path);
        self.recent_databases.insert(0, path.to_path_buf());
        self.recent_databases.truncate(MAX_RECENT);
    }

    /// How the database at `path` keeps up to date, if it does.
    pub fn synced(&self, path: &Path) -> Option<&DbSyncDto> {
        self.synced_databases.iter().find(|d| d.path == path).map(|d| &d.sync)
    }

    /// The same to change: made if needed. A database left with no source is
    /// dropped by [`set_sources`](Settings::set_sources).
    pub fn synced_mut(&mut self, path: &Path) -> &mut DbSyncDto {
        let i = match self.synced_databases.iter().position(|d| d.path == path) {
            Some(i) => i,
            None => {
                self.synced_databases.push(SyncedDb { path: path.to_path_buf(), ..SyncedDb::default() });
                self.synced_databases.len() - 1
            }
        };
        &mut self.synced_databases[i].sync
    }

    /// Sets where the database at `path` gets its games, and whether it
    /// updates on its own. A source it had already keeps how far its
    /// updates got; a new one starts afresh. No sources: it's no longer
    /// kept up to date.
    pub fn set_sources(
        &mut self,
        path: &Path,
        sources: Vec<SyncSourceDto>,
        auto: bool,
        limit: Option<u32>,
        policy: LimitPolicyDto,
    ) {
        if sources.is_empty() {
            self.synced_databases.retain(|d| d.path != path);
            return;
        }
        let sync = self.synced_mut(path);
        let mut kept: Vec<SyncSourceDto> = Vec::with_capacity(sources.len());
        for new in sources {
            if kept.iter().any(|k| k.same(&new)) {
                continue;
            }
            // As written now (a name, the account), with how far the old one got.
            let old = sync.sources.iter().find(|old| old.same(&new));
            kept.push(match old {
                Some(old) => new.keeping_progress_of(old),
                None => new.fresh(),
            });
        }
        sync.sources = kept;
        sync.auto = auto;
        sync.limit = limit;
        sync.limit_policy = policy;
        // Edits for a server database that's no longer a source stay here.
        if let Some(d) = self.synced_databases.iter_mut().find(|d| d.path == path) {
            let sources = &d.sync.sources;
            d.pending_edits.retain(|e| {
                sources.iter().any(|s| {
                    matches!(s, SyncSourceDto::Server { url, database, .. } if *url == e.url && *database == e.database)
                })
            });
            if !sources.iter().any(|s| matches!(s, SyncSourceDto::Server { .. })) {
                (d.adding, d.read_only) = (false, false);
            }
        }
    }

    /// The server database the database at `path` is a copy of, with the
    /// journal's change it's at, when it's a copy of exactly one (edits
    /// are sent back only then) that has followed the journal.
    pub fn server_copy_of(&self, path: &Path) -> Option<(String, String, u64)> {
        let sync = self.synced(path)?;
        let mut servers = sync.sources.iter().filter_map(|s| match s {
            SyncSourceDto::Server { url, database, seq, .. } => Some((url.clone(), database.clone(), *seq)),
            _ => None,
        });
        let (url, database, seq) = servers.next()?;
        if servers.next().is_some() {
            return None;
        }
        Some((url, database, seq?))
    }

    /// Notes games of the copy at `path` edited here, by their permanent ids
    /// on the server, to send back at the next update: each with the
    /// change the copy is at now, unless it's waiting already (it keeps the
    /// earlier one, which the server compares with).
    pub fn note_local_edits(&mut self, path: &Path, uids: &[String]) {
        let Some((url, database, seq)) = self.server_copy_of(path) else { return };
        let Some(d) = self.synced_databases.iter_mut().find(|d| d.path == path) else { return };
        for uid in uids {
            let waiting =
                d.pending_edits.iter().any(|e| e.url == url && e.database == database && e.uid == *uid);
            if !waiting {
                let (url, database, uid) = (url.clone(), database.clone(), uid.clone());
                d.pending_edits.push(PendingEdit { url, database, uid, base_seq: seq });
            }
        }
    }

    /// The kept-up-to-date database at `path`, with all that's noted of it.
    pub fn synced_db(&self, path: &Path) -> Option<&SyncedDb> {
        self.synced_databases.iter().find(|d| d.path == path)
    }

    /// Changes what's noted of the server copy at `path`, if it's one.
    pub fn note_server_copy(&mut self, path: &Path, change: impl FnOnce(&mut SyncedDb)) {
        if let Some(d) = self.synced_databases.iter_mut().find(|d| d.path == path) {
            change(d);
        }
    }

    /// The edits waiting to go to server database `database` at `url` from
    /// the copy at `path`.
    pub fn pending_edits(&self, path: &Path, url: &str, database: &str) -> Vec<&PendingEdit> {
        self.synced_databases
            .iter()
            .filter(|d| d.path == path)
            .flat_map(|d| &d.pending_edits)
            .filter(|e| e.url == url && e.database == database)
            .collect()
    }

    /// Forgets the edits sent (or kept as new games) of the copy at `path`.
    pub fn drop_pending(&mut self, path: &Path, url: &str, database: &str, done: &[String]) {
        if let Some(d) = self.synced_databases.iter_mut().find(|d| d.path == path) {
            d.pending_edits.retain(|e| !(e.url == url && e.database == database && done.contains(&e.uid)));
        }
    }

    /// Notes how far an update of `source` got in the database at `path`,
    /// if it's still one of its sources (it may have been removed meanwhile).
    pub fn note_source(&mut self, path: &Path, source: &SyncSourceDto) {
        if let Some(d) = self.synced_databases.iter_mut().find(|d| d.path == path)
            && let Some(s) = d.sync.sources.iter_mut().find(|s| s.same(source))
        {
            *s = source.clone();
        }
    }

    /// The saved list view of the database at `path`, if there is one.
    pub fn db_view(&self, path: &Path) -> Option<&DbView> {
        self.database_views.iter().find(|v| v.path == path)
    }

    /// The list view of the database at `path` to change, made if needed
    /// and moved to the front. Views beyond the most recent `MAX_VIEWS` go.
    pub fn db_view_mut(&mut self, path: &Path) -> &mut DbView {
        let view = match self.database_views.iter().position(|v| v.path == path) {
            Some(i) => self.database_views.remove(i),
            None => DbView { path: path.to_path_buf(), ..DbView::default() },
        };
        self.database_views.insert(0, view);
        self.database_views.truncate(MAX_VIEWS);
        &mut self.database_views[0]
    }

    /// Forgets the list view of the database at `path` (a new database there).
    pub fn forget_db_view(&mut self, path: &Path) {
        self.database_views.retain(|v| v.path != path);
    }

    /// Lists a database created for copying games into (QOL-04) among the
    /// recent ones, second: the first is the one reopened at start-up.
    /// One that's listed already stays where it is.
    pub fn remember_database(&mut self, path: &Path) {
        if !self.recent_databases.iter().any(|p| p == path) {
            let at = self.recent_databases.len().min(1);
            self.recent_databases.insert(at, path.to_path_buf());
            self.recent_databases.truncate(MAX_RECENT);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_tolerates_garbage() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        let id = s.new_engine_id();
        s.engines.push(EngineConfig {
            id,
            name: "Stockfish".into(),
            path: "/x/stockfish".into(),
            detected: true,
            declared: vec![chess_engine::UciOption::Check { name: "Ponder".into(), default: false }],
            options: vec![("Threads".into(), "4".into())],
        });
        s.note_recent(Path::new("/a.chessdb"));
        s.note_recent(Path::new("/b.chessdb"));
        s.note_recent(Path::new("/a.chessdb"));
        s.ui.insert("orientation".into(), "black".into());
        s.welcome_done = true;
        s.save(dir.path()).unwrap();
        let mut loaded = Settings::load(dir.path());
        assert_eq!(loaded, s);
        assert_eq!(loaded.recent_databases, [PathBuf::from("/a.chessdb"), PathBuf::from("/b.chessdb")]);
        assert_eq!(loaded.new_engine_id(), "engine-2");
        // Not that of one that was removed, and settings from before count theirs.
        loaded.engines.clear();
        assert_eq!(loaded.new_engine_id(), "engine-3");
        let mut old = Settings { engines: s.engines.clone(), ..Settings::default() };
        assert_eq!(old.new_engine_id(), "engine-2");

        std::fs::write(dir.path().join(FILE), b"{ not json").unwrap();
        assert_eq!(Settings::load(dir.path()), Settings::default());
        // Unknown and missing fields are fine.
        std::fs::write(dir.path().join(FILE), br#"{"recentDatabases": ["/c"], "future": 1}"#).unwrap();
        assert_eq!(Settings::load(dir.path()).recent_databases, [PathBuf::from("/c")]);
    }

    #[test]
    fn numbers_each_change_to_the_frontend_prefs() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        assert_eq!(s.set_ui("appTheme".into(), "dark".into()), 1);
        assert_eq!(s.set_ui("libraryFavorites".into(), serde_json::json!(["/a.chessdb"])), 2);
        assert_eq!(s.set_ui("appTheme".into(), serde_json::Value::Null), 3, "a removal counts too");
        assert!(!s.ui.contains_key("appTheme"));
        assert_eq!(s.ui["libraryFavorites"], serde_json::json!(["/a.chessdb"]));

        // The revision lasts for the session only: it isn't saved.
        s.save(dir.path()).unwrap();
        let text = std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        assert!(!text.contains("uiRevision"), "{text}");
        let loaded = Settings::load(dir.path());
        assert_eq!(loaded.ui_revision, 0);
        assert_eq!(loaded.ui, s.ui);
    }

    #[test]
    fn welcomes_new_users_once() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::load(dir.path());
        assert!(s.needs_welcome(), "first run");
        s.welcome_done = true;
        s.save(dir.path()).unwrap();
        assert!(!Settings::load(dir.path()).needs_welcome(), "finished");

        // Settings from before the guide existed: someone who has opened
        // databases isn't new.
        std::fs::write(dir.path().join(FILE), br#"{"recentDatabases": ["/a.chessdb"]}"#).unwrap();
        assert!(!Settings::load(dir.path()).needs_welcome());
        std::fs::write(dir.path().join(FILE), br#"{"engines": []}"#).unwrap();
        assert!(Settings::load(dir.path()).needs_welcome());
    }

    #[test]
    fn keeps_the_list_views_of_recent_databases() {
        let dir = tempfile::tempdir().unwrap();
        let mut s = Settings::default();
        let view = s.db_view_mut(Path::new("/a.chessdb"));
        view.set_sort(Some(SortSpecDto { key: SortKeyDto::Date, descending: true }));
        view.columns.insert("white".into(), 180);
        view.filter = Some(SavedFilter {
            steps: vec![
                FilterStep::Name { table: NameKindDto::Player, name: "Kasparov, Garry".into() },
                FilterStep::Header {
                    query: HeaderQueryDto { year_from: Some(1999), ..Default::default() },
                    quick: false,
                },
                FilterStep::Position { fen: "8/8/8/8/8/8/8/K6k w - - 0 1".into(), full: true },
                FilterStep::Material {
                    query: MaterialQueryDto { from_move: Some(40), ..Default::default() },
                },
            ],
            description: "Player: Kasparov, Garry, then from 1999".into(),
        });
        s.db_view_mut(Path::new("/b.chessdb"));
        s.save(dir.path()).unwrap();
        let loaded = Settings::load(dir.path());
        assert_eq!(loaded, s);
        assert_eq!(loaded.db_view(Path::new("/a.chessdb")).unwrap().columns["white"], 180);

        // Most recently used first, and only so many.
        s.db_view_mut(Path::new("/a.chessdb"));
        assert_eq!(s.database_views[0].path, PathBuf::from("/a.chessdb"));
        assert_eq!(s.database_views[0].columns["white"], 180, "moving keeps it");
        for i in 0..MAX_VIEWS {
            s.db_view_mut(&PathBuf::from(format!("/{i}.chessdb")));
        }
        assert_eq!(s.database_views.len(), MAX_VIEWS);
        assert!(s.db_view(Path::new("/a.chessdb")).is_none(), "the oldest went");
        s.forget_db_view(Path::new("/0.chessdb"));
        assert!(s.db_view(Path::new("/0.chessdb")).is_none());

        // Old settings files have no views.
        std::fs::write(dir.path().join(FILE), br#"{"recentDatabases": ["/c"]}"#).unwrap();
        assert!(Settings::load(dir.path()).database_views.is_empty());
    }

    /// Versions before DB-11 lose the whole file over a sort key they don't
    /// know, so an order by marks isn't written where they look for one.
    #[test]
    fn an_order_other_versions_dont_know_costs_no_settings() {
        let dir = tempfile::tempdir().unwrap();
        let path = Path::new("/a.chessdb");
        let read = || std::fs::read_to_string(dir.path().join(FILE)).unwrap();
        let by_marks = SortSpecDto { key: SortKeyDto::Marks, descending: true };
        let mut s = Settings::default();
        s.note_recent(path);
        s.db_view_mut(path).set_sort(Some(by_marks));
        s.save(dir.path()).unwrap();
        let json: serde_json::Value = serde_json::from_str(&read()).unwrap();
        assert_eq!(json["databaseViews"][0]["sort"], serde_json::Value::Null);
        let loaded = Settings::load(dir.path());
        assert_eq!(loaded, s);
        assert_eq!(loaded.db_view(path).unwrap().sort(), Some(by_marks));
        // Another order since takes its place, and none does too.
        let by_date = SortSpecDto { key: SortKeyDto::Date, descending: false };
        for sort in [Some(by_date), None] {
            s.db_view_mut(path).set_sort(sort);
            s.save(dir.path()).unwrap();
            assert!(!read().contains("marksSort"));
            assert_eq!(Settings::load(dir.path()).db_view(path).unwrap().sort(), sort);
        }

        // The other way round: a key a later version saved.
        for sort in [r#"{"key": "someday", "descending": true}"#, "7"] {
            let json = format!(
                r#"{{"recentDatabases": ["/a.chessdb"], "databaseViews":
                    [{{"path": "/a.chessdb", "sort": {sort}, "columns": {{"white": 180}}}}]}}"#
            );
            std::fs::write(dir.path().join(FILE), json).unwrap();
            let loaded = Settings::load(dir.path());
            assert_eq!(loaded.recent_databases, [PathBuf::from("/a.chessdb")]);
            let view = loaded.db_view(path).unwrap();
            assert_eq!((view.sort(), view.columns["white"]), (None, 180));
        }
        // What a development version wrote.
        let json =
            r#"{"databaseViews": [{"path": "/a.chessdb", "sort": {"key": "marks", "descending": true}}]}"#;
        std::fs::write(dir.path().join(FILE), json).unwrap();
        let loaded = Settings::load(dir.path());
        assert_eq!(loaded.db_view(path).unwrap().sort(), Some(by_marks));
        loaded.save(dir.path()).unwrap();
        assert!(!read().contains("\"marks\""));
    }

    #[test]
    fn a_copy_target_is_remembered_behind_the_open_database() {
        let mut s = Settings::default();
        s.remember_database(Path::new("/clip.chessdb"));
        assert_eq!(s.recent_databases, [PathBuf::from("/clip.chessdb")]);
        s.note_recent(Path::new("/a.chessdb"));
        s.remember_database(Path::new("/new.chessdb"));
        s.remember_database(Path::new("/clip.chessdb"));
        let recent: Vec<&str> = s.recent_databases.iter().map(|p| p.to_str().unwrap()).collect();
        assert_eq!(recent, ["/a.chessdb", "/new.chessdb", "/clip.chessdb"]);
    }

    #[test]
    fn adds_an_engine_path_once() {
        let mut s = Settings::default();
        assert!(s.add_engine("/x/stockfish".into(), "Stockfish".into(), Vec::new(), true));
        assert!(!s.add_engine("/x/stockfish".into(), "Stockfish".into(), Vec::new(), true));
        assert!(s.add_engine("/y/stockfish".into(), "Stockfish".into(), Vec::new(), false));
        let ids: Vec<&str> = s.engines.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids, ["engine-1", "engine-2"]);
    }

    #[cfg(windows)]
    #[test]
    fn drops_extended_length_prefixes() {
        let dir = tempfile::tempdir().unwrap();
        let json = br#"{
            "recentDatabases": ["\\\\?\\C:\\x\\a.chessdb", "C:\\x\\a.chessdb", "C:\\x\\b.chessdb"],
            "referenceDatabase": "\\\\?\\C:\\x\\b.chessdb",
            "engines": [{"id": "engine-1", "name": "Stockfish", "path": "\\\\?\\C:\\sf\\stockfish.exe"}]
        }"#;
        std::fs::write(dir.path().join(FILE), json).unwrap();
        let s = Settings::load(dir.path());
        assert_eq!(s.recent_databases, [PathBuf::from(r"C:\x\a.chessdb"), PathBuf::from(r"C:\x\b.chessdb")]);
        assert_eq!(s.reference_database, Some(PathBuf::from(r"C:\x\b.chessdb")));
        assert_eq!(s.engines[0].path, PathBuf::from(r"C:\sf\stockfish.exe"));
    }

    /// A filter step this version doesn't know (DB-08's first draft saved a
    /// `duplicates` one) loses only that filter, not the whole file, which
    /// the next save would overwrite.
    #[test]
    fn a_filter_step_from_a_newer_version_drops_only_that_filter() {
        let dir = tempfile::tempdir().unwrap();
        let json = br#"{
            "engines": [{"id": "engine-1", "name": "Stockfish", "path": "/sf/stockfish"}],
            "recentDatabases": ["/x/a.chessdb", "/x/b.chessdb"],
            "referenceDatabase": "/x/b.chessdb",
            "welcomeDone": true,
            "databaseViews": [
                {"path": "/x/a.chessdb", "columns": {"white": 120},
                 "filter": {"steps": [{"kind": "duplicates", "fuzzy": true}], "description": "Duplicates"}},
                {"path": "/x/b.chessdb",
                 "filter": {"steps": [{"kind": "name", "table": "player", "name": "Carlsen, Magnus"},
                                      {"kind": "someday", "x": [1, 2]}], "description": "Later"}},
                {"path": "/x/c.chessdb",
                 "filter": {"steps": [{"kind": "position", "fen": "8/8/8/8/8/8/8/K1k5 w - - 0 1"}],
                            "description": "A position"}}
            ],
            "ui": {"duplicatesFuzzy": true, "theme": "dark"}
        }"#;
        std::fs::write(dir.path().join(FILE), json).unwrap();
        let s = Settings::load(dir.path());
        assert_eq!(s.engines.len(), 1);
        assert_eq!(s.recent_databases.len(), 2);
        assert_eq!(s.reference_database, Some(PathBuf::from("/x/b.chessdb")));
        assert!(s.welcome_done);
        assert_eq!(s.ui.len(), 2);
        let views = &s.database_views;
        assert_eq!(views.len(), 3);
        assert_eq!((views[0].filter.as_ref(), views[0].columns.get("white")), (None, Some(&120)));
        assert_eq!(views[1].filter, None);
        assert_eq!(views[2].filter.as_ref().map(|f| f.description.as_str()), Some("A position"));
    }

    /// NET-01: "new ones only" starts where a download of the same games,
    /// or of more, got to; never from another player's games or other
    /// time controls (review round 1).
    #[test]
    fn new_ones_start_where_the_same_games_got_to() {
        use OnlineSiteDto::{ChessCom, Lichess};
        use SpeedDto::{Blitz, Bullet};
        let wanted = |site, player: &str, speeds: &[SpeedDto], rated| {
            DownloadMark::new(site, player, speeds, rated, 0)
        };
        let mut view = DbView::default();
        view.note_download(DownloadMark::new(Lichess, "Alice", &[Blitz], false, 100));
        assert_eq!(view.download_mark(&wanted(Lichess, "alice", &[Blitz], false)), Some(100), "any case");
        assert_eq!(
            view.download_mark(&wanted(Lichess, "alice", &[Blitz], true)),
            Some(100),
            "rated: fewer games"
        );
        assert_eq!(view.download_mark(&wanted(Lichess, "bob", &[Blitz], false)), None, "her opponent");
        assert_eq!(view.download_mark(&wanted(Lichess, "alice", &[Bullet], false)), None, "other games");
        assert_eq!(view.download_mark(&wanted(Lichess, "alice", &[], false)), None, "more games");
        assert_eq!(view.download_mark(&wanted(ChessCom, "alice", &[Blitz], false)), None, "another site");
        use SpeedDto::{Classical, Correspondence, Rapid};
        let every = [Bullet, Blitz, Rapid, Classical, Correspondence];
        assert_eq!(wanted(Lichess, "a", &every, false).speeds, [], "all of them, named");
        assert_eq!(wanted(ChessCom, "a", &every[..4], false).speeds, [Bullet, Blitz, Rapid, Classical]);
        assert_eq!(wanted(ChessCom, "a", &[Bullet, Blitz, Rapid, Correspondence], false).speeds, []);

        view.note_download(DownloadMark::new(Lichess, "alice", &[], true, 200));
        assert_eq!(view.download_mark(&wanted(Lichess, "alice", &[Bullet], true)), Some(200));
        assert_eq!(view.download_mark(&wanted(Lichess, "alice", &[Bullet], false)), None, "casual games too");
        assert_eq!(view.download_mark(&wanted(Lichess, "alice", &[Blitz], true)), Some(200), "the furthest");

        // A mark only moves on, and the same games keep one mark.
        view.note_download(DownloadMark::new(Lichess, "ALICE", &[Blitz, Blitz], false, 50));
        assert_eq!(view.download_mark(&wanted(Lichess, "alice", &[Blitz], false)), Some(100));
        assert_eq!(view.downloads.len(), 2);
        assert_eq!(view.downloads[0].reached, 100);

        let json = serde_json::to_string(&view).unwrap();
        assert_eq!(serde_json::from_str::<DbView>(&json).unwrap(), view);
        assert_eq!(serde_json::from_str::<DbView>("{}").unwrap().downloads, [], "views saved before");
    }

    #[test]
    fn a_renamed_server_source_keeps_its_mark_and_takes_the_new_name() {
        let path = Path::new("/a.chessdb");
        let server = |username: &str, next| SyncSourceDto::Server {
            url: "https://x.org".into(),
            username: username.into(),
            database: "db1".into(),
            name: "Games".into(),
            next,
            epoch: next.map(|_| 3),
            seq: next.map(|_| 7),
        };
        let mut s = Settings::default();
        s.set_sources(path, vec![server("old", None)], false, None, LimitPolicyDto::Stop);
        s.note_source(path, &server("old", Some(40)));
        s.set_sources(path, vec![server("new", None)], false, None, LimitPolicyDto::Stop);
        assert_eq!(s.synced(path).unwrap().sources, [server("new", Some(40))]);
    }

    #[test]
    fn edits_of_a_server_copy_wait_with_the_change_they_were_made_at() {
        let path = Path::new("/a.chessdb");
        let server = |database: &str, seq: Option<u64>| SyncSourceDto::Server {
            url: "https://x.org".into(),
            username: "me".into(),
            database: database.into(),
            name: "Games".into(),
            next: seq.map(|_| 10),
            epoch: seq.map(|_| 0),
            seq,
        };
        let uids = |list: &[&str]| list.iter().map(|u| u.to_string()).collect::<Vec<_>>();
        let mut s = Settings::default();
        s.set_sources(path, vec![server("db1", None)], false, None, LimitPolicyDto::Stop);
        // Not copied yet: nothing to send back to.
        s.note_local_edits(path, &uids(&["a"]));
        assert!(s.pending_edits(path, "https://x.org", "db1").is_empty());
        s.note_source(path, &server("db1", Some(5)));
        s.note_local_edits(path, &uids(&["a", "b"]));
        s.note_source(path, &server("db1", Some(9)));
        s.note_local_edits(path, &uids(&["a", "c"]));
        let waiting: Vec<_> = s
            .pending_edits(path, "https://x.org", "db1")
            .iter()
            .map(|e| (e.uid.clone(), e.base_seq))
            .collect();
        assert_eq!(waiting, [("a".into(), 5), ("b".into(), 5), ("c".into(), 9)], "a keeps its first change");
        s.drop_pending(path, "https://x.org", "db1", &uids(&["a", "c"]));
        assert_eq!(s.pending_edits(path, "https://x.org", "db1").len(), 1);
        // Saved and read again.
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.pending_edits(path, "https://x.org", "db1")[0].uid, "b");
        // A copy of two server databases sends nothing back.
        let both = vec![server("db1", Some(9)), server("db2", Some(1))];
        s.set_sources(path, both, false, None, LimitPolicyDto::Stop);
        assert!(s.server_copy_of(path).is_none());
        s.note_local_edits(path, &uids(&["d"]));
        assert_eq!(s.pending_edits(path, "https://x.org", "db1").len(), 1);
        // A source taken away takes its edits.
        s.set_sources(path, vec![server("db2", Some(1))], false, None, LimitPolicyDto::Stop);
        assert!(s.pending_edits(path, "https://x.org", "db1").is_empty());
    }

    #[test]
    fn sources_keep_how_far_they_got() {
        let path = Path::new("/a.chessdb");
        let player = |reached| SyncSourceDto::Player {
            site: OnlineSiteDto::Lichess,
            username: "DrNykterstein".into(),
            speeds: vec![SpeedDto::Blitz, SpeedDto::Bullet],
            rated_only: false,
            color: None,
            since: None,
            until: None,
            latest: None,
            reached,
        };
        let mut s = Settings::default();
        s.set_sources(path, vec![player(Some(5))], true, None, LimitPolicyDto::Stop);
        assert_eq!(s.synced(path).unwrap().sources, [player(None)], "a new source starts afresh");
        s.note_source(path, &player(Some(9)));
        // The same games again (another case, speeds in another order): as written now, with how far it got.
        let mut again = player(None);
        if let SyncSourceDto::Player { username, speeds, .. } = &mut again {
            *username = "drnykterstein".into();
            speeds.reverse();
        }
        s.set_sources(path, vec![again, player(None)], false, Some(1000), LimitPolicyDto::KeepLatest);
        let sync = s.synced(path).unwrap();
        assert_eq!((sync.sources.len(), sync.auto), (1, false));
        assert_eq!((sync.limit, sync.limit_policy), (Some(1000), LimitPolicyDto::KeepLatest));
        let mut written = player(Some(9));
        if let SyncSourceDto::Player { username, speeds, .. } = &mut written {
            *username = "drnykterstein".into();
            speeds.reverse();
        }
        assert_eq!(sync.sources[0], written);
        // Other games (another color, other days) are another source: it starts afresh.
        let mut white = player(None);
        if let SyncSourceDto::Player { color, .. } = &mut white {
            *color = Some(crate::dto::sync::ColorDto::White);
        }
        s.set_sources(path, vec![player(None), white.clone()], false, None, LimitPolicyDto::Stop);
        assert_eq!(s.synced(path).unwrap().sources, [player(Some(9)), white]);
        s.set_sources(path, vec![], false, None, LimitPolicyDto::Stop);
        assert!(s.synced(path).is_none());
        // A source a newer version wrote is left out when read.
        let json = r#"{"syncedDatabases":[{"path":"/b","sync":{"sources":[{"kind":"fromTheFuture"}],"auto":true}}]}"#;
        let read: Settings = serde_json::from_str(json).unwrap();
        assert!(read.synced(Path::new("/b")).unwrap().sources.is_empty());
    }
}
