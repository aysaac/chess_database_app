//! Databases kept up to date from where their games come from (NET-01,
//! IO-10, NET-03): a player's games on Lichess or Chess.com, a Lichess
//! study, a database on the self-hosted server. And the sign-in to that
//! server.

use serde::{Deserialize, Deserializer, Serialize};
use ts_rs::TS;

use super::{OnlineSiteDto, SpeedDto};

/// Which side of the board: only the games the player had it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ColorDto {
    White,
    Black,
}

impl From<ColorDto> for chess_net::Color {
    fn from(c: ColorDto) -> chess_net::Color {
        match c {
            ColorDto::White => chess_net::Color::White,
            ColorDto::Black => chess_net::Color::Black,
        }
    }
}

/// What a database does when its games reach its limit.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LimitPolicyDto {
    /// Updates stop bringing games in: the limit is a ceiling.
    #[default]
    Stop,
    /// Updates go on, and the oldest games over the limit are marked as
    /// deleted (until the database is compacted).
    KeepLatest,
}

/// Where a database kept up to date gets its games, with how far its last
/// update got (the app fills that in: a new source leaves it out).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(tag = "kind", rename_all = "camelCase")]
#[ts(export)]
pub enum SyncSourceDto {
    /// A player's games (NET-01): each update downloads the new ones.
    #[serde(rename_all = "camelCase")]
    Player {
        site: OnlineSiteDto,
        username: String,
        /// Empty: all of the site's time controls.
        #[serde(default)]
        speeds: Vec<SpeedDto>,
        #[serde(default)]
        rated_only: bool,
        /// Only the games the player had this color; none: both.
        #[serde(default)]
        color: Option<ColorDto>,
        /// Only games from this time on and up to this one (ms since the
        /// epoch, the first day's start and the last day's end where the
        /// user is).
        #[serde(default)]
        #[ts(type = "number | null")]
        since: Option<i64>,
        #[serde(default)]
        #[ts(type = "number | null")]
        until: Option<i64>,
        /// Only the newest this many games (the first update takes them
        /// newest first; later ones bring every game since).
        #[serde(default)]
        latest: Option<u32>,
        /// When the newest game the last update brought started (Lichess)
        /// or ended (Chess.com), ms since the epoch: the next one starts
        /// there.
        #[serde(default)]
        #[ts(type = "number | null")]
        reached: Option<i64>,
    },
    /// A Lichess study, or one chapter of it (IO-10): each update imports
    /// the chapters the database lacks, once Lichess says it changed.
    #[serde(rename_all = "camelCase")]
    Study {
        /// The study's id.
        study: String,
        #[serde(default)]
        chapter: Option<String>,
        name: String,
        /// The study's `Last-Modified` at the last update.
        #[serde(default)]
        last_modified: Option<String>,
    },
    /// A database on the self-hosted server (NET-03): each update takes the
    /// games changed there (edits, deletions) and those added since, and
    /// sends back the games edited here.
    #[serde(rename_all = "camelCase")]
    Server {
        /// The server's address, as `server_url` writes it.
        url: String,
        /// The account it's read with.
        username: String,
        /// Its id there.
        database: String,
        name: String,
        /// The first game number the last update didn't take, and the
        /// server's numbering then.
        #[serde(default)]
        next: Option<u32>,
        #[serde(default)]
        #[ts(type = "number | null")]
        epoch: Option<u64>,
        /// The change of the server's journal of changed games the copy
        /// has; none for a copy made before it had one.
        #[serde(default)]
        #[ts(type = "number | null")]
        seq: Option<u64>,
    },
    /// A database in ChessBase's cloud (NET-15): each update brings in what
    /// changed there. How far it got is in the database's own folder.
    #[serde(rename_all = "camelCase")]
    ChessBase {
        /// The account it's read with.
        user: String,
        /// Its id there: a number, as text.
        database: String,
        name: String,
    },
}

impl SyncSourceDto {
    /// Changes made here can be sent to it. (A study's go through the
    /// database's link to it, NET-13.)
    pub fn takes_changes(&self) -> bool {
        matches!(self, SyncSourceDto::Server { .. } | SyncSourceDto::ChessBase { .. })
    }

    /// The same source: the same games, whatever its updates noted.
    pub fn same(&self, other: &SyncSourceDto) -> bool {
        use SyncSourceDto::*;
        match (self, other) {
            (
                Player { site, username, speeds, rated_only, color, since, until, latest, .. },
                Player {
                    site: s2,
                    username: u2,
                    speeds: sp2,
                    rated_only: r2,
                    color: c2,
                    since: f2,
                    until: t2,
                    latest: l2,
                    ..
                },
            ) => {
                let sorted = |v: &[SpeedDto]| {
                    let mut v = v.to_vec();
                    v.sort_unstable();
                    v.dedup();
                    v
                };
                site == s2
                    && username.eq_ignore_ascii_case(u2)
                    && sorted(speeds) == sorted(sp2)
                    && rated_only == r2
                    && color == c2
                    && since == f2
                    && until == t2
                    && latest == l2
            }
            (Study { study, chapter, .. }, Study { study: s2, chapter: c2, .. }) => {
                study == s2 && chapter == c2
            }
            (Server { url, database, .. }, Server { url: u2, database: d2, .. }) => {
                url == u2 && database == d2
            }
            (ChessBase { database, .. }, ChessBase { database: d2, .. }) => database == d2,
            _ => false,
        }
    }

    /// The same source, as written now, with how far `old` (the same one)
    /// got.
    pub fn keeping_progress_of(mut self, old: &SyncSourceDto) -> SyncSourceDto {
        match (&mut self, old) {
            (SyncSourceDto::Player { reached, .. }, SyncSourceDto::Player { reached: r, .. }) => {
                *reached = *r
            }
            (SyncSourceDto::Study { last_modified, .. }, SyncSourceDto::Study { last_modified: l, .. }) => {
                last_modified.clone_from(l)
            }
            (
                SyncSourceDto::Server { next, epoch, seq, .. },
                SyncSourceDto::Server { next: n, epoch: e, seq: q, .. },
            ) => (*next, *epoch, *seq) = (*n, *e, *q),
            _ => {}
        }
        self
    }

    /// The source as a new one: nothing noted yet.
    pub fn fresh(mut self) -> SyncSourceDto {
        match &mut self {
            SyncSourceDto::Player { reached, .. } => *reached = None,
            SyncSourceDto::Study { last_modified, .. } => *last_modified = None,
            SyncSourceDto::Server { next, epoch, seq, .. } => (*next, *epoch, *seq) = (None, None, None),
            SyncSourceDto::ChessBase { .. } => {}
        }
        self
    }

    /// What it is, in a few words: "DrNykterstein's Lichess games".
    pub fn describe(&self) -> String {
        match self {
            SyncSourceDto::Player { site, username, .. } => {
                format!("{username}'s {} games", chess_net::Site::from(*site).name())
            }
            SyncSourceDto::Study { name, .. } => format!("the study {name}"),
            SyncSourceDto::Server { name, url, .. } => format!("{name} on {}", host_of(url)),
            SyncSourceDto::ChessBase { name, .. } => format!("{name} in ChessBase's cloud"),
        }
    }
}

/// A server's address without its scheme, as people say it.
pub fn host_of(url: &str) -> &str {
    url.split_once("://").map_or(url, |(_, rest)| rest)
}

/// How a database keeps up to date. Kept in the settings too, so fields a
/// newer version adds must be optional for this one to read them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(default, rename_all = "camelCase")]
#[ts(export)]
pub struct DbSyncDto {
    #[serde(deserialize_with = "known_sources")]
    pub sources: Vec<SyncSourceDto>,
    /// Updated when the app starts and when the database is opened.
    pub auto: bool,
    /// The most games the database holds, over all its sources (live ones:
    /// those marked as deleted don't count, and games added by hand do);
    /// none: no limit. Only for databases of players' games.
    pub limit: Option<u32>,
    pub limit_policy: LimitPolicyDto,
    /// When its last update ended (ms since the epoch); `None`: never.
    #[ts(type = "number | null")]
    pub last_update: Option<i64>,
    /// What the last update said.
    pub last_result: Option<String>,
    /// The last update failed for at least one of the sources.
    pub last_failed: bool,
}

/// Which way a sync goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SyncWayDto {
    /// Update: brings in what's new, and sends what changed here.
    Both,
    Pull,
    Push,
    /// The update of a database as it's opened: a pull, but a server copy's
    /// edits go too. New games aren't sent without being asked.
    Opened,
}

impl SyncWayDto {
    pub fn pulls(self) -> bool {
        self != SyncWayDto::Push
    }
    /// Sends everything that's new or changed here.
    pub fn pushes(self) -> bool {
        matches!(self, SyncWayDto::Both | SyncWayDto::Push)
    }
}

/// What a push would send, by the last sync (it asks nobody).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct OutgoingDto {
    /// There's somewhere to send changes to.
    pub can_push: bool,
    pub new: u32,
    pub edited: u32,
}

/// The sources this version knows: one a newer version wrote is left out
/// rather than the settings with it.
fn known_sources<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<SyncSourceDto>, D::Error> {
    let raw = Vec::<serde_json::Value>::deserialize(d)?;
    Ok(raw.into_iter().filter_map(|v| serde_json::from_value(v).ok()).collect())
}

/// The sign-in to the self-hosted server (NET-03).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ServerAccountDto {
    /// `None`: not signed in.
    pub url: Option<String>,
    pub username: Option<String>,
    /// The token is in the OS's credential store, so the sign-in lasts
    /// after the app closes; otherwise it lasts until then.
    pub kept: bool,
    /// Not signed in: the address to offer (the last one this session).
    pub suggested_url: Option<String>,
}

/// A database one may read on the server.
#[derive(Debug, Clone, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ServerDbDto {
    pub id: String,
    pub name: String,
    pub owner: String,
    /// `read`, `write` or `owner`.
    pub access: String,
    pub games: u32,
}

impl From<chess_net::server::ServerDb> for ServerDbDto {
    fn from(d: chess_net::server::ServerDb) -> ServerDbDto {
        ServerDbDto { id: d.id, name: d.name, owner: d.owner, access: d.access, games: d.games }
    }
}
