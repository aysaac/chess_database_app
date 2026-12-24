//! A database's copy of ChessBase cloud databases (NET-15): the first
//! download, and the updates that bring in what changed there. Nothing is
//! sent.
//!
//! The database keeps, in `chessbase.json` in its folder, which of its
//! games is which cloud game: the permanent id ([`GameUid`]), the number
//! and change stamp in the cloud, and what the game was on both sides when
//! it last came over. An update asks for the cloud's list, loads the games
//! whose number or stamp is new, and then:
//!
//! - the same content under another number: the cloud was reorganised, and
//!   only the note changes;
//! - changed there, not here: the game here is replaced;
//! - changed on both sides: the game here stays as it is, and ChessBase's
//!   version comes in as a game of its own, which later updates follow;
//! - changed there, open in a tab: left for the next update;
//! - gone there: the game here stays, and is only counted;
//! - deleted here: it stays deleted.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chess_core::game::Game;
use chess_core::pgn::write_game;
use chess_db::{Database, GameId, GameUid, PreparedGame, Progress};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::Session;
use super::game::{self, CloudGame};
use crate::NetError;

const FILE: &str = "chessbase.json";
const VERSION: u32 = 1;
/// New games go into the database this often during a download.
const BATCH: usize = 50;
const BATCH_AGE: Duration = Duration::from_secs(2);
const MAX_PROBLEMS: usize = 200;

#[derive(Debug, Serialize, Deserialize)]
struct Links {
    version: u32,
    /// By the cloud database's id.
    databases: HashMap<u64, Vec<Link>>,
}

impl Default for Links {
    fn default() -> Links {
        Links { version: VERSION, databases: HashMap::new() }
    }
}

/// A cloud game and the game here that is it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Link {
    uid: String,
    number: u32,
    stamp: u64,
    /// The cloud's content, as [`digest`] tells it.
    cloud: String,
    /// The game here as the last update left it ([`local_digest`]): another
    /// now means it was edited here.
    here: String,
    /// It's no longer in the cloud.
    #[serde(default)]
    gone: bool,
}

/// What an update did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Update {
    pub added: u64,
    pub updated: u64,
    /// Changed on both sides: ChessBase's version is in as a game of its own.
    pub both: u64,
    /// No longer in ChessBase since the last update; kept here.
    pub gone: u64,
    /// Changed in ChessBase but open in a tab: left for the next update.
    pub open: u64,
    /// Marked as deleted in ChessBase, so never brought in.
    pub deleted_there: u64,
    /// Games that couldn't be read, or only in part, in words.
    pub problems: Vec<String>,
    pub problem_count: u64,
    /// Stopped by a Cancel; what came before it is in.
    pub cancelled: bool,
}

impl Update {
    fn problem(&mut self, text: String) {
        self.problem_count += 1;
        if self.problems.len() < MAX_PROBLEMS {
            self.problems.push(text);
        }
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn digest(body: &[u8]) -> String {
    hex(&Sha256::digest(game::content(body)))
}

/// A game here, told by its PGN. (A release whose PGN writer writes a game
/// differently would take it for edited, which only costs a second copy
/// when ChessBase changes it too: raise `VERSION` and convert if that comes.)
fn local_digest(db: &Database, id: GameId) -> Result<String, NetError> {
    Ok(hex(&Sha256::digest(write_game(&db.read_game(id)?))))
}

fn file_of(db: &Database) -> PathBuf {
    db.path().join(FILE)
}

fn io(e: std::io::Error) -> NetError {
    NetError::Db(e.into())
}

fn read_links(path: &Path) -> Result<Links, NetError> {
    let bad = |why: String| {
        NetError::Db(chess_db::DbError::Corrupt(format!("{} can't be read ({why})", path.display())))
    };
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Links::default()),
        Err(e) => return Err(io(e)),
    };
    let links: Links = serde_json::from_slice(&bytes).map_err(|e| bad(e.to_string()))?;
    if links.version > VERSION {
        return Err(bad("a newer version of the app wrote it".into()));
    }
    Ok(links)
}

fn write_links(path: &Path, links: &Links) -> Result<(), NetError> {
    let bytes = serde_json::to_vec(links).map_err(|e| io(e.into()))?;
    let temp = path.with_extension("json.tmp");
    let mut f = std::fs::File::create(&temp).map_err(io)?;
    std::io::Write::write_all(&mut f, &bytes).and_then(|()| f.sync_all()).map_err(io)?;
    drop(f);
    std::fs::rename(&temp, path).map_err(io)
}

/// A game loaded from the cloud.
struct Loaded {
    number: u32,
    stamp: u64,
    cloud: String,
    game: Game,
}

struct Updater<'a> {
    db: &'a Mutex<Database>,
    id: u64,
    path: PathBuf,
    links: Links,
    done: Update,
}

impl Updater<'_> {
    fn mine(&mut self) -> &mut Vec<Link> {
        self.links.databases.entry(self.id).or_default()
    }

    /// Puts new games in and notes them, in that order: a crash between the
    /// two brings those games again, never loses one.
    fn add(&mut self, games: &mut Vec<Loaded>) -> Result<(), NetError> {
        if games.is_empty() {
            return Ok(());
        }
        let prepared: Vec<PreparedGame> = games.iter().map(|g| PreparedGame::new(&g.game)).collect();
        let mut noted = Vec::with_capacity(games.len());
        {
            let mut db = self.db.lock().expect("db lock");
            let ids = db.append_prepared(&prepared)?;
            for (id, g) in ids.zip(games.drain(..)) {
                noted.push(Link {
                    uid: db.uid(id)?.to_string(),
                    number: g.number,
                    stamp: g.stamp,
                    cloud: g.cloud,
                    here: local_digest(&db, id)?,
                    gone: false,
                });
            }
        }
        self.mine().extend(noted);
        write_links(&self.path, &self.links)
    }

    /// Decodes a loaded game; one that can't be read is a problem, and is
    /// asked for again by the next update.
    fn read(&mut self, number: u32, stamp: u64, body: &[u8]) -> Option<Loaded> {
        match game::read(body) {
            Ok(CloudGame { game, problems }) => {
                for p in problems {
                    self.done.problem(format!("Game {number}: {p}"));
                }
                Some(Loaded { number, stamp, cloud: digest(body), game })
            }
            Err(e) => {
                let why = match e {
                    NetError::ChessBaseChanged(why) => why,
                    e => e.to_string(),
                };
                self.done.problem(format!("Game {number} can't be read: {why}"));
                None
            }
        }
    }

    /// Brings a cloud game that changed to the game here that was it.
    fn change(
        &mut self,
        link: usize,
        new: Loaded,
        apart: &mut Vec<Loaded>,
        open: &dyn Fn() -> Vec<GameId>,
    ) -> Result<(), NetError> {
        let old = self.mine()[link].clone();
        let uid: GameUid = old.uid.parse()?;
        let mut now =
            Link { number: new.number, stamp: new.stamp, cloud: new.cloud.clone(), gone: false, ..old };
        let mut db = self.db.lock().expect("db lock");
        // Deleted here (compacted away too): it stays so.
        let here = match db.game_by_uid(uid)? {
            Some(id) if !db.row(id)?.deleted => Some(id),
            _ => None,
        };
        if let Some(id) = here {
            let local = local_digest(&db, id)?;
            // Edited here, and not the same way there.
            if local != now.here && local != hex(&Sha256::digest(write_game(&new.game))) {
                drop(db);
                self.done.both += 1;
                self.mine().remove(link);
                apart.push(new);
                return Ok(());
            }
            if open().contains(&id) {
                // Saving the tab would undo it: next time.
                self.done.open += 1;
                return Ok(());
            }
            db.replace(id, &new.game)?;
            now.here = local_digest(&db, id)?;
            self.done.updated += 1;
        }
        drop(db);
        self.mine()[link] = now;
        Ok(())
    }
}

/// Brings `db`'s copy of the cloud database `id` up to date: all of its
/// games the first time. `open` gives the games open in tabs; it's asked
/// under `db`'s lock.
pub fn update(
    session: &mut Session,
    id: u64,
    db: &Mutex<Database>,
    open: &dyn Fn() -> Vec<GameId>,
    progress: &dyn Progress,
) -> Result<Update, NetError> {
    let games = session.databases()?.into_iter().find(|d| d.id == id).ok_or(NetError::NoSuchCloudDb)?.games;
    let path = file_of(&db.lock().expect("db lock"));
    let links = read_links(&path)?;
    let mut up = Updater { db, id, path, links, done: Update::default() };

    let total = u64::from(games) + 1;
    let headers = session.headers(id, games, |_| progress.report(0, total))?;
    up.done.deleted_there = headers.iter().filter(|h| h.deleted).count() as u64;
    let live: Vec<_> = headers.into_iter().filter(|h| !h.deleted).collect();

    // The cloud games that are as they were, and the links left to match.
    let by_number: HashMap<u32, usize> =
        up.mine().iter().enumerate().filter(|(_, l)| !l.gone).map(|(i, l)| (l.number, i)).collect();
    let mut left: HashSet<usize> = (0..up.mine().len()).collect();
    let mut wanted = Vec::new();
    for h in &live {
        match by_number.get(&h.number) {
            Some(&i) if up.mine()[i].stamp == h.stamp => {
                left.remove(&i);
            }
            _ => wanted.push(h.number),
        }
    }
    let stamps: HashMap<u32, u64> = live.iter().map(|h| (h.number, h.stamp)).collect();
    let before = total - wanted.len() as u64;
    progress.report(before, total);

    // With no link left to match, every game is new: they go in as they
    // come, and a download cut short keeps them.
    let straight_in = left.is_empty();
    let mut batch: Vec<Loaded> = Vec::new();
    let mut since = Instant::now();
    let mut came = 0;
    let mut unread = HashSet::new();
    let loaded = session.load(id, &wanted, |number, body| {
        came += 1;
        match up.read(number, stamps[&number], &body) {
            Some(g) => batch.push(g),
            None => _ = unread.insert(number),
        }
        if straight_in && (batch.len() >= BATCH || since.elapsed() > BATCH_AGE) {
            up.done.added += batch.len() as u64;
            up.add(&mut batch)?;
            since = Instant::now();
        }
        progress.report(before + came, total);
        Ok(!progress.is_cancelled())
    });
    let cancelled = match loaded {
        Ok(()) => came < wanted.len() as u64,
        Err(NetError::Cancelled) => true,
        Err(e) => {
            if straight_in {
                up.add(&mut batch)?;
            }
            return Err(e);
        }
    };
    if straight_in {
        up.done.added += batch.len() as u64;
        up.add(&mut batch)?;
    }
    if cancelled {
        up.done.cancelled = true;
        return Ok(up.done);
    }

    if !straight_in {
        settle(&mut up, batch, &unread, left, games, open)?;
    }
    write_links(&up.path, &up.links)?;
    Ok(up.done)
}

/// Matches the games that came with the links left, and does what each
/// match asks for. `unread`: numbers whose game came but couldn't be read,
/// so nothing is said of the links that had them.
fn settle(
    up: &mut Updater,
    came: Vec<Loaded>,
    unread: &HashSet<u32>,
    mut left: HashSet<usize>,
    games: u32,
    open: &dyn Fn() -> Vec<GameId>,
) -> Result<(), NetError> {
    // The same content first, wherever it is now.
    let mut same: HashMap<String, Vec<usize>> = HashMap::new();
    let mut order: Vec<usize> = left.iter().copied().collect();
    order.sort_unstable_by(|a, b| b.cmp(a));
    for i in order {
        let cloud = up.mine()[i].cloud.clone();
        same.entry(cloud).or_default().push(i);
    }
    let mut moved = up.mine().iter().any(|l| !l.gone && l.number > games);
    let mut changes = Vec::new();
    for g in came {
        let Some(places) = same.get_mut(&g.cloud).filter(|p| !p.is_empty()) else {
            changes.push(g);
            continue;
        };
        // Equal games: the one with the same number, if there is one.
        let links = up.links.databases.entry(up.id).or_default();
        let at = places.iter().position(|&i| links[i].number == g.number).unwrap_or(places.len() - 1);
        let i = places.remove(at);
        left.remove(&i);
        let l = &mut links[i];
        moved |= l.number != g.number;
        (l.number, l.stamp, l.gone) = (g.number, g.stamp, false);
    }
    // Then the same number, unless the cloud was reorganised: a number may
    // be another game now, so the names must agree too.
    let links = up.mine();
    let numbers: HashMap<u32, usize> =
        left.iter().filter(|&&i| !links[i].gone).map(|&i| (links[i].number, i)).collect();
    let mut pairs = Vec::new();
    let mut new = Vec::new();
    for g in changes {
        let link = match numbers.get(&g.number) {
            Some(&i) if !moved || same_players(up, i, &g.game)? => Some(i),
            _ => None,
        };
        match link {
            Some(i) => {
                left.remove(&i);
                pairs.push((i, g));
            }
            None => new.push(g),
        }
    }
    for l in left {
        let link = &mut up.mine()[l];
        if !link.gone && !unread.contains(&link.number) {
            link.gone = true;
            up.done.gone += 1;
        }
    }
    up.done.added += new.len() as u64;
    // From the last on: a link taken out moves only those after it.
    pairs.sort_unstable_by_key(|p| std::cmp::Reverse(p.0));
    for (i, g) in pairs {
        up.change(i, g, &mut new, open)?;
        // At once: a game replaced here but not noted would look edited.
        write_links(&up.path, &up.links)?;
    }
    up.add(&mut new)
}

fn same_players(up: &mut Updater, link: usize, game: &Game) -> Result<bool, NetError> {
    let uid: GameUid = up.mine()[link].uid.parse()?;
    let mut db = up.db.lock().expect("db lock");
    let Some(id) = db.game_by_uid(uid)? else { return Ok(false) };
    let row = db.row(id)?;
    Ok((row.white, row.black) == (game.headers.white.clone(), game.headers.black.clone()))
}
