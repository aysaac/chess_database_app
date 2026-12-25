//! A database's copy of ChessBase cloud databases (NET-15): the first
//! download, and the updates that bring in what changed there. An update
//! sends nothing: that's [`super::send`].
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
//! - deleted here: it stays deleted, and catches up if it's restored.
//!
//! A number alone never says which game is which: a deleted game's number
//! can go to another once the cloud is reorganised. A changed game takes
//! the place of the one here only if it's recognisably the same
//! ([`Updater::same_game`]); in doubt it comes in as new, and the one here
//! stays: a game twice is better than a game lost.
//!
//! A game being sent is noted first ([`Sending`]), by the content it will
//! have there. ChessBase confirms nothing; the update that finds that
//! content links it to the game here, also after a crash.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chess_core::game::{Game, Headers};
use chess_core::pgn::write_game;
use chess_core::shakmaty::fen::Fen;
use chess_core::shakmaty::{CastlingMode, EnPassantMode, Move};
use chess_db::{Database, GameId, GameUid, PreparedGame, Progress};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::game::{self, CloudGame};
use super::write::keep_untold;
use super::{CloudHeader, Session};
use crate::NetError;

const FILE: &str = "chessbase.json";
const VERSION: u32 = 1;
/// Of a game's main line, the moves a link keeps to know it by.
const LINE: usize = 60;
/// Moves the same all through that make it the same game under other names.
const TELLING: usize = 10;
/// A line with fewer moves is short.
const SHORT: usize = 4;
/// New games go into the database this often during a download.
const BATCH: usize = 50;
const BATCH_AGE: Duration = Duration::from_secs(2);
const MAX_PROBLEMS: usize = 200;

#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Links {
    version: u32,
    /// By the cloud database's id.
    pub databases: HashMap<u64, Vec<Link>>,
    /// Games sent and not seen there yet, the same way.
    #[serde(default)]
    pub sending: HashMap<u64, Vec<Sending>>,
}

/// A game sent to the cloud, as its link will be once it's there.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Sending {
    pub uid: String,
    /// What it will be there, as [`digest`] tells it.
    pub cloud: String,
    /// The game it will be, whatever ChessBase makes of its other bytes.
    there: String,
    here: String,
    exact: String,
    who: String,
    line: Line,
}

impl Sending {
    /// `here` as it is here, `body` as it's sent.
    pub fn new(uid: String, here: &Game, body: &[u8]) -> Result<Sending, NetError> {
        let there = game::read(body)?.game;
        Ok(Sending {
            uid,
            cloud: digest(body),
            there: exact_digest(&there),
            here: local_digest(here),
            exact: exact_digest(here),
            who: who(&there.headers),
            line: Line::of(&there),
        })
    }
}

impl Default for Links {
    fn default() -> Links {
        Links { version: VERSION, databases: HashMap::new(), sending: HashMap::new() }
    }
}

/// A cloud game and the game here that is it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Link {
    pub uid: String,
    pub number: u32,
    stamp: u64,
    /// The cloud's content, as [`digest`] tells it.
    pub cloud: String,
    /// The game here as the last update left it ([`local_digest`]): another
    /// now means it was edited here.
    here: String,
    /// The same, with the comments to the letter, which `here` isn't.
    #[serde(default)]
    exact: Option<String>,
    /// It's no longer in the cloud.
    #[serde(default)]
    pub gone: bool,
    /// It changed there while the game here was deleted.
    #[serde(default)]
    pub behind: bool,
    // What the cloud last sent, to know the game by. Notes from before
    // these get them at their next update.
    /// Its entry in the cloud's list, a digest.
    #[serde(default)]
    entry: Option<String>,
    /// Its players, event, site, date and round, a digest.
    #[serde(default)]
    who: Option<String>,
    #[serde(default)]
    line: Option<Line>,
}

/// The start of a game's main line.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Line {
    /// The position it starts from, if it's a set-up one.
    from: Option<String>,
    moves: Vec<String>,
}

fn uci(m: Move) -> String {
    m.to_uci(CastlingMode::Standard).to_string()
}

impl Line {
    fn of(game: &Game) -> Line {
        let mut moves = Vec::new();
        let mut at = game.root();
        while let Some(&next) = at.children.first()
            && moves.len() < LINE
        {
            at = game.node(next);
            moves.extend(at.mv.map(uci));
        }
        Line { from: Line::start(game), moves }
    }

    fn start(game: &Game) -> Option<String> {
        let setup = game.setup.as_ref()?;
        Some(Fen::from_position(setup, EnPassantMode::Always).to_string())
    }

    /// How many of its moves can be followed in `game`, main line or not.
    fn shared(&self, game: &Game) -> usize {
        if self.from != Line::start(game) {
            return 0;
        }
        let mut at = game.root();
        for (i, m) in self.moves.iter().enumerate() {
            let next = at.children.iter().map(|&c| game.node(c)).find(|n| n.mv.map(uci).as_ref() == Some(m));
            match next {
                Some(n) => at = n,
                None => return i,
            }
        }
        self.moves.len()
    }

    /// Whether `game` may be this one changed: it still has half of the
    /// line, and all of a very short one, which says little.
    fn kept_in(&self, game: &Game) -> bool {
        let (all, shared) = (self.moves.len(), self.shared(game));
        if self.from != Line::start(game) {
            return false;
        }
        if all == 0 {
            // Without a position either, nothing tells it from any other.
            return self.from.is_some() || game.root().children.is_empty();
        }
        shared * 2 >= all && (all >= SHORT || shared == all)
    }
}

fn who(h: &Headers) -> String {
    let all = [&h.white, &h.black, &h.event, &h.site, &h.date, &h.round];
    hex(&Sha256::digest(all.map(|s| s.as_str()).join("\n")))
}

/// What an update did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Update {
    pub added: u64,
    pub updated: u64,
    /// Changed on both sides: ChessBase's version is in as a game of its own.
    pub both: u64,
    /// Sent from here, and now seen there.
    pub arrived: u64,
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

impl Link {
    /// Whether the game here is as the last update left it.
    pub fn unedited(&self, here: &Game) -> bool {
        match &self.exact {
            Some(e) => *e == exact_digest(here),
            None => self.here == local_digest(here),
        }
    }

    /// The game here is as it should be: what differs has no place there.
    pub fn settled(&mut self, here: &Game) {
        (self.here, self.exact) = (local_digest(here), Some(exact_digest(here)));
    }

    /// The cloud has the same content as `g`.
    fn is_now(&mut self, g: &Loaded) {
        (self.number, self.stamp, self.gone) = (g.number, g.stamp, false);
        self.entry = Some(g.entry.clone());
    }
}

impl Update {
    fn problem(&mut self, text: String) {
        self.problem_count += 1;
        if self.problems.len() < MAX_PROBLEMS {
            self.problems.push(text);
        }
    }
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) fn digest(body: &[u8]) -> String {
    hex(&Sha256::digest(game::content(body)))
}

/// A game here, told by its PGN. (A release whose PGN writer writes a game
/// differently would take it for edited, which only costs a second copy
/// when ChessBase changes it too: raise `VERSION` and convert if that comes.)
fn local_digest(game: &Game) -> String {
    hex(&Sha256::digest(write_game(game)))
}

/// The same with its comments to the letter: the PGN writer joins their
/// lines and changes braces.
fn exact_digest(game: &Game) -> String {
    let mut all = Sha256::new_with_prefix(write_game(game));
    for id in game.preorder() {
        let n = game.node(id);
        for c in [&n.comment_before, &n.comment_after] {
            all.update((c.len() as u64).to_le_bytes());
            all.update(c);
        }
    }
    hex(&all.finalize())
}

pub(super) fn file_of(db: &Database) -> PathBuf {
    db.path().join(FILE)
}

fn io(e: std::io::Error) -> NetError {
    NetError::Db(e.into())
}

pub(super) fn read_links(path: &Path) -> Result<Links, NetError> {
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

pub(super) fn write_links(path: &Path, links: &Links) -> Result<(), NetError> {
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
    entry: String,
    cloud: String,
    game: Game,
}

struct Updater<'a> {
    db: &'a Mutex<Database>,
    id: u64,
    path: PathBuf,
    links: Links,
    /// The numbers the cloud has marked as deleted.
    deleted: HashSet<u32>,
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
                let here = db.read_game(id)?;
                noted.push(Link {
                    uid: db.uid(id)?.to_string(),
                    number: g.number,
                    stamp: g.stamp,
                    cloud: g.cloud,
                    here: local_digest(&here),
                    exact: Some(exact_digest(&here)),
                    gone: false,
                    behind: false,
                    entry: Some(g.entry),
                    who: Some(who(&g.game.headers)),
                    line: Some(Line::of(&g.game)),
                });
            }
        }
        self.mine().extend(noted);
        write_links(&self.path, &self.links)
    }

    /// Decodes a loaded game; one that can't be read is a problem, and is
    /// asked for again by the next update.
    fn read(&mut self, h: &CloudHeader, body: Option<&[u8]>) -> Option<Loaded> {
        let number = h.number;
        let Some(body) = body else {
            self.done.problem(format!("Game {number}: ChessBase sent no answer for it"));
            return None;
        };
        match game::read(body) {
            Ok(CloudGame { game, problems }) => {
                for p in problems {
                    self.done.problem(format!("Game {number}: {p}"));
                }
                Some(Loaded { number, stamp: h.stamp, entry: h.entry.clone(), cloud: digest(body), game })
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

    /// The game here that a link is of, and whether it's deleted; none once
    /// it's compacted away.
    fn local(db: &mut Database, link: &Link) -> Result<Option<(GameId, bool)>, NetError> {
        let uid: GameUid = link.uid.parse()?;
        let Some(id) = db.game_by_uid(uid)? else { return Ok(None) };
        Ok(Some((id, db.row(id)?.deleted)))
    }

    /// Links a game that was sent from here; which link it is, if it's one.
    fn arrived(&mut self, g: &Loaded) -> Option<usize> {
        let sent = self.links.sending.get_mut(&self.id)?;
        if sent.is_empty() {
            return None;
        }
        let its = exact_digest(&g.game);
        let at = sent.iter().position(|s| s.cloud == g.cloud);
        let s = sent.remove(at.or_else(|| sent.iter().position(|s| s.there == its))?);
        let link = Link {
            uid: s.uid,
            number: g.number,
            stamp: g.stamp,
            cloud: g.cloud.clone(),
            here: s.here,
            exact: Some(s.exact),
            gone: false,
            behind: false,
            entry: Some(g.entry.clone()),
            who: Some(s.who),
            line: Some(s.line),
        };
        self.done.arrived += 1;
        let links = self.mine();
        let at = links.iter().position(|l| l.uid == link.uid).unwrap_or(links.len());
        if at < links.len() {
            links[at] = link
        } else {
            links.push(link)
        }
        Some(at)
    }

    /// Fills in what links from an earlier version lack, from the game
    /// here where it's still what the cloud sent.
    fn know(&mut self, links: &[usize]) -> Result<(), NetError> {
        let db = self.db;
        let mut db = db.lock().expect("db lock");
        for &i in links {
            let link = &mut self.mine()[i];
            if link.who.is_some() {
                continue;
            }
            if let Some((id, _)) = Self::local(&mut db, link)? {
                let here = db.read_game(id)?;
                if link.unedited(&here) {
                    link.exact = Some(exact_digest(&here));
                    link.who = Some(who(&here.headers));
                    link.line = Some(Line::of(&here));
                }
            }
        }
        Ok(())
    }

    /// Whether `new` is the changed game of link `i`, which had its number.
    /// `left`: the links it could be instead; `came`: the changed games by
    /// number. Anything unclear is a no: the game here then stays.
    fn same_game(&self, i: usize, new: &Loaded, left: &[usize], came: &HashMap<u32, &Loaded>) -> bool {
        let links = &self.links.databases[&self.id];
        let (Some(names), Some(line)) = (&links[i].who, &links[i].line) else { return false };
        let new_names = who(&new.game.headers);
        let now = Line::of(&new.game);
        let named = *names == new_names;
        // Under other names, the moves must say it all.
        let telling = |l: &Line| *l == now && now.moves.len() >= TELLING;
        if !(if named { line.kept_in(&new.game) } else { telling(line) }) {
            return false;
        }
        let shared = line.shared(&new.game);
        left.iter().filter(|&&o| o != i).all(|&o| {
            let other = &links[o];
            let g = came.get(&other.number);
            // Notes from an earlier version, of a game edited here.
            let Some(l) = &other.line else { return g.is_some() };
            let its_names = other.who.as_ref() == Some(&new_names);
            if !telling(l) && !(its_names && l.kept_in(&new.game)) {
                return !its_names || l.shared(&new.game) <= shared;
            }
            // It fits as well: only if it's settled what became of it, and
            // it's no closer.
            (named || !its_names)
                && l.shared(&new.game) <= shared
                && (self.deleted.contains(&other.number)
                    || g.is_some_and(|g| {
                        other.who.as_ref() == Some(&who(&g.game.headers)) && l.kept_in(&g.game)
                    }))
        })
    }

    /// Whether link `o` could be the game that link `i` is of, by what the
    /// cloud last sent of both.
    fn alike(&self, i: usize, o: usize) -> bool {
        let links = &self.links.databases[&self.id];
        let (a, b) = (&links[i], &links[o]);
        a.who.is_none() || b.who.is_none() || a.who == b.who || a.line == b.line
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
        let mut now = Link {
            number: new.number,
            stamp: new.stamp,
            cloud: new.cloud.clone(),
            gone: false,
            behind: false,
            entry: Some(new.entry.clone()),
            who: Some(who(&new.game.headers)),
            line: Some(Line::of(&new.game)),
            ..old.clone()
        };
        let mut db = self.db.lock().expect("db lock");
        let here = Self::local(&mut db, &old)?;
        // Deleted here (compacted away too): it stays so.
        now.behind = here.is_some_and(|(_, deleted)| deleted);
        if let Some((id, false)) = here {
            let local = db.read_game(id)?;
            // What ChessBase has no place for stays.
            let mut game = new.game.clone();
            keep_untold(&local.headers, &mut game.headers);
            // Edited here, and not the same way there.
            if !old.unedited(&local) && exact_digest(&local) != exact_digest(&game) {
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
            db.replace(id, &game)?;
            let local = db.read_game(id)?;
            (now.here, now.exact) = (local_digest(&local), Some(exact_digest(&local)));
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
    let mut up = Updater { db, id, path, links, deleted: HashSet::new(), done: Update::default() };

    let total = u64::from(games) + 1;
    let headers = session.headers(id, games, |_| progress.report(0, total))?;
    up.deleted = headers.iter().filter(|h| h.deleted).map(|h| h.number).collect();
    up.done.deleted_there = up.deleted.len() as u64;
    let live: Vec<_> = headers.into_iter().filter(|h| !h.deleted).collect();

    // The cloud games that are as they were, and the links left to match.
    let by_number: HashMap<u32, usize> =
        up.mine().iter().enumerate().filter(|(_, l)| !l.gone).map(|(i, l)| (l.number, i)).collect();
    let mut left: HashSet<usize> = (0..up.mine().len()).collect();
    let mut wanted = Vec::new();
    let mut older = Vec::new();
    for h in &live {
        let Some(&i) = by_number.get(&h.number) else {
            wanted.push(h.number);
            continue;
        };
        let link = &mut up.mine()[i];
        // The entry too: games may share a stamp.
        let same = link.stamp == h.stamp && link.entry.as_ref().is_none_or(|e| *e == h.entry);
        let link = link.clone();
        if !same || (link.behind && restored(db, &link)?) {
            wanted.push(h.number);
            continue;
        }
        left.remove(&i);
        if link.entry.is_none() {
            up.mine()[i].entry = Some(h.entry.clone());
            older.push(i);
        }
    }
    older.extend(left.iter().copied());
    up.know(&older)?;
    let by_header: HashMap<u32, &CloudHeader> = live.iter().map(|h| (h.number, h)).collect();
    let before = total - wanted.len() as u64;
    progress.report(before, total);

    // With no link left to match, every game is new, or one that was gone:
    // they go in as they come, and a download cut short keeps them.
    let straight_in = left.iter().all(|&i| up.mine()[i].gone);
    let mut back: HashMap<String, Vec<usize>> = HashMap::new();
    if straight_in {
        for &i in &left {
            back.entry(up.mine()[i].cloud.clone()).or_default().push(i);
        }
    }
    let mut batch: Vec<Loaded> = Vec::new();
    let mut since = Instant::now();
    let mut came = 0;
    let mut unread = HashSet::new();
    let mut settled = Vec::new();
    let loaded = session.load(id, &wanted, |number, body| {
        came += 1;
        match up.read(by_header[&number], body.as_deref()) {
            Some(g) if let Some(i) = up.arrived(&g) => settled.push(i),
            Some(g) => match back.get_mut(&g.cloud).and_then(|same| take(same, up.mine(), g.number)) {
                Some(i) => up.mine()[i].is_now(&g),
                None => batch.push(g),
            },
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

    left.retain(|i| !settled.contains(i));
    if !straight_in {
        // Whatever ends it, the games replaced so far are noted.
        let settled = settle(&mut up, batch, &unread, left, open, progress);
        write_links(&up.path, &up.links)?;
        settled?;
    }
    write_links(&up.path, &up.links)?;
    Ok(up.done)
}

/// Whether a link's game was deleted here and isn't any more.
fn restored(db: &Mutex<Database>, link: &Link) -> Result<bool, NetError> {
    let here = Updater::local(&mut db.lock().expect("db lock"), link)?;
    Ok(here.is_some_and(|(_, deleted)| !deleted))
}

/// Of links with equal content, takes the one with `number`, or else the last.
fn take(places: &mut Vec<usize>, links: &[Link], number: u32) -> Option<usize> {
    let at = places.iter().position(|&i| links[i].number == number).or(places.len().checked_sub(1))?;
    Some(places.remove(at))
}

/// Matches the games that came with the links left, and does what each
/// match asks for. `unread`: numbers whose game came but couldn't be read,
/// so nothing is said of the links that had them.
fn settle(
    up: &mut Updater,
    came: Vec<Loaded>,
    unread: &HashSet<u32>,
    mut left: HashSet<usize>,
    open: &dyn Fn() -> Vec<GameId>,
    progress: &dyn Progress,
) -> Result<(), NetError> {
    // The same content first, wherever it is now.
    let mut same: HashMap<String, Vec<usize>> = HashMap::new();
    let mut order: Vec<usize> = left.iter().copied().collect();
    order.sort_unstable_by(|a, b| b.cmp(a));
    for i in order {
        let cloud = up.mine()[i].cloud.clone();
        same.entry(cloud).or_default().push(i);
    }
    let mut changes = Vec::new();
    let mut pairs = Vec::new();
    for g in came {
        let links = up.links.databases.entry(up.id).or_default();
        let Some(i) = same.get_mut(&g.cloud).and_then(|places| take(places, links, g.number)) else {
            changes.push(g);
            continue;
        };
        left.remove(&i);
        links[i].is_now(&g);
        if links[i].behind {
            pairs.push((i, g));
        }
    }
    // Then the same number, if it's the same game.
    let links = up.mine();
    let numbers: HashMap<u32, usize> =
        left.iter().filter(|&&i| !links[i].gone).map(|&i| (links[i].number, i)).collect();
    let others: Vec<usize> = left.iter().copied().filter(|&i| !links[i].gone).collect();
    let came: HashMap<u32, &Loaded> = changes.iter().map(|g| (g.number, g)).collect();
    let its: Vec<Option<usize>> = changes
        .iter()
        .map(|g| numbers.get(&g.number).copied().filter(|&i| up.same_game(i, g, &others, &came)))
        .collect();
    let mut new = Vec::new();
    for (g, link) in changes.into_iter().zip(its) {
        match link {
            Some(i) => {
                left.remove(&i);
                pairs.push((i, g));
            }
            None => new.push(g),
        }
    }
    // A game that couldn't be read may be any that is like the one that had
    // its number: which of them is gone shows once it can be.
    let unsure: Vec<usize> =
        left.iter().copied().filter(|&i| unread.contains(&up.links.databases[&up.id][i].number)).collect();
    for l in left {
        if unsure.iter().any(|&i| i == l || up.alike(i, l)) {
            continue;
        }
        let link = &mut up.mine()[l];
        if !link.gone {
            link.gone = true;
            up.done.gone += 1;
        }
    }
    up.done.added += new.len() as u64;
    // From the last on: a link taken out moves only those after it.
    pairs.sort_unstable_by_key(|p| std::cmp::Reverse(p.0));
    for (n, (i, g)) in pairs.into_iter().enumerate() {
        if progress.is_cancelled() {
            // The rest are as they were, for the next update.
            up.done.added = 0;
            up.done.cancelled = true;
            return Ok(());
        }
        up.change(i, g, &mut new, open)?;
        // A crash before this is no loss: a game that is what the cloud
        // has doesn't count as edited.
        if n % BATCH == BATCH - 1 {
            write_links(&up.path, &up.links)?;
        }
    }
    up.add(&mut new)
}
