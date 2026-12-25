//! Sends a local copy's changes to its cloud database (NET-15): games it
//! hasn't, and games edited here.
//!
//! - An update comes first, so what changed there is here: a game changed
//!   on both sides is then two games ([`super::sync`]), and nothing of
//!   ChessBase's is written over.
//! - An edited game goes over the one in ChessBase only if that one,
//!   loaded right before, is still what the last update saw.
//! - What a game can't hold there it isn't sent without ([`write::body`]):
//!   it stays here and is told of.
//! - Nothing is deleted: not a game deleted here, and one deleted there
//!   isn't sent again.
//!
//! An update after it finds the games that were sent.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chess_core::game::Game;
use chess_db::{Database, GameId, Progress};

use super::sync::{Link, Sending, Update, digest, file_of, read_links, update, write_links};
use super::{CloudDb, Session, write};
use crate::NetError;

/// New games noted at a time, then sent one after the other.
const AT_ONCE: usize = 25;
const PAUSE: Duration = Duration::from_millis(500);

/// What a sending did.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Sent {
    /// The update before it.
    pub update: Update,
    /// Games new in ChessBase, and changed there, that were seen there.
    pub added: u64,
    pub changed: u64,
    /// Games that weren't sent, or weren't seen there, in words.
    pub problems: Vec<String>,
    /// The account may only read the database: this many stay here.
    pub kept: u64,
    pub cancelled: bool,
}

/// A game to send: over the cloud's game `over`, or new.
struct Job {
    uid: String,
    game: Game,
    over: Option<u32>,
    /// What the last update saw there.
    cloud: String,
}

impl Job {
    fn name(&self) -> String {
        let h = &self.game.headers;
        let or = |s: &str| if s.is_empty() { "?".to_owned() } else { s.to_owned() };
        format!("{} – {}", or(&h.white), or(&h.black))
    }
}

/// The games here that ChessBase's database `id` hasn't as they are.
fn jobs(id: u64, db: &Mutex<Database>, add_new: bool) -> Result<Vec<Job>, NetError> {
    let mut db = db.lock().expect("db lock");
    let links = read_links(&file_of(&db))?;
    // By game: its link to this database, and whether another has it.
    let mut known: HashMap<&str, (Option<&Link>, bool)> = HashMap::new();
    for (of, its) in &links.databases {
        for l in its {
            let k = known.entry(l.uid.as_str()).or_default();
            if *of == id { k.0 = Some(l) } else { k.1 = true }
        }
    }
    let deleted: Vec<bool> = db.game_stats()?.iter().map(|g| g.deleted).collect();
    let mut jobs = Vec::new();
    for at in 0..db.count() {
        if deleted[at as usize] {
            continue;
        }
        let uid = db.uid(at)?.to_string();
        let (mine, elsewhere) = known.get(uid.as_str()).copied().unwrap_or_default();
        let game = match mine {
            Some(l) if l.gone || l.behind => continue,
            // Another cloud database's.
            None if elsewhere || !add_new => continue,
            _ => db.read_game(at)?,
        };
        if mine.is_some_and(|l| l.unedited(&game)) {
            continue;
        }
        let cloud = mine.map(|l| l.cloud.clone()).unwrap_or_default();
        jobs.push(Job { uid, game, over: mine.map(|l| l.number), cloud });
    }
    Ok(jobs)
}

/// How many games a sending would add and change, by the last update.
pub fn count(id: u64, db: &Mutex<Database>, add_new: bool) -> Result<(u64, u64), NetError> {
    let jobs = jobs(id, db, add_new)?;
    let changed = jobs.iter().filter(|j| j.over.is_some()).count();
    Ok(((jobs.len() - changed) as u64, changed as u64))
}

struct Sender<'a, 's> {
    session: &'a mut Session<'s>,
    id: u64,
    db: &'a Mutex<Database>,
    done: Sent,
}

impl Sender<'_, '_> {
    fn database(&mut self) -> Result<CloudDb, NetError> {
        let id = self.id;
        self.session.databases()?.into_iter().find(|d| d.id == id).ok_or(NetError::NoSuchCloudDb)
    }

    /// The bytes to send for a job; none if there's nothing to send.
    fn body(&mut self, job: &Job) -> Result<Option<Vec<u8>>, NetError> {
        let mut old = None;
        if let Some(number) = job.over {
            self.session.load(self.id, &[number], |_, body| {
                old = body;
                Ok(true)
            })?;
            if old.as_deref().map(digest).as_ref() != Some(&job.cloud) {
                self.done.problems.push(format!(
                    "{}: it changed in ChessBase meanwhile. Update again, then send it",
                    job.name()
                ));
                return Ok(None);
            }
        }
        match write::body(&job.game, old.as_deref()) {
            Ok(body) => Ok(Some(body)),
            Err(why) => {
                self.done.problems.push(format!("{}: {why}", job.name()));
                Ok(None)
            }
        }
    }

    /// Notes a few games, then sends them.
    fn send(&mut self, jobs: &[Job]) -> Result<(), NetError> {
        let mut going = Vec::new();
        for job in jobs {
            if let Some(body) = self.body(job)? {
                going.push((job, body));
            }
        }
        {
            let db = self.db.lock().expect("db lock");
            let path = file_of(&db);
            let mut links = read_links(&path)?;
            // Changed only in what ChessBase has no place for: it has it.
            going.retain(|(job, body)| {
                if job.over.is_none() || digest(body) != job.cloud {
                    return true;
                }
                let its = links.databases.entry(self.id).or_default();
                if let Some(l) = its.iter_mut().find(|l| l.uid == job.uid) {
                    l.settled(&job.game);
                }
                false
            });
            let sending = links.sending.entry(self.id).or_default();
            for (job, body) in &going {
                sending.push(Sending::new(job.uid.clone(), &job.game, body)?);
            }
            write_links(&path, &links)?;
        }
        for (job, body) in &going {
            self.session.save(self.id, job.over, body)?;
        }
        Ok(())
    }

    /// Games noted as sent and not seen there yet.
    fn waiting(&self) -> Result<Vec<Sending>, NetError> {
        let links = read_links(&file_of(&self.db.lock().expect("db lock")))?;
        Ok(links.sending.get(&self.id).cloned().unwrap_or_default())
    }
}

impl Sender<'_, '_> {
    /// Updates until the games sent are seen there, or it takes too long;
    /// those that weren't.
    fn arrive(&mut self, open: &dyn Fn() -> Vec<GameId>) -> Result<Vec<Sending>, NetError> {
        let until = Instant::now() + self.session.patience;
        loop {
            if self.waiting()?.is_empty() {
                return Ok(Vec::new());
            }
            // Not the caller's progress: a Cancel mustn't leave out what
            // was sent.
            update(self.session, self.id, self.db, open, &chess_db::NoProgress)?;
            let left = self.waiting()?;
            if left.is_empty() || Instant::now() > until {
                return Ok(left);
            }
            std::thread::sleep(PAUSE);
        }
    }
}

/// Brings `db`'s copy of the cloud database `id` up to date, then sends
/// what is edited here and, with `add_new`, new. (A copy of several cloud
/// databases can't say which of them a new game is for.)
pub fn send(
    session: &mut Session,
    id: u64,
    db: &Mutex<Database>,
    add_new: bool,
    open: &dyn Fn() -> Vec<GameId>,
    progress: &dyn Progress,
) -> Result<Sent, NetError> {
    let first = update(session, id, db, open, progress)?;
    let mut s = Sender { session, id, db, done: Sent { update: first, ..Sent::default() } };
    if s.done.update.cancelled {
        s.done.cancelled = true;
        return Ok(s.done);
    }
    if !s.database()?.may_write {
        s.done.kept = jobs(id, db, add_new)?.len() as u64;
        return Ok(s.done);
    }
    // Sent before and still not there: they are sent again.
    if !s.waiting()?.is_empty() {
        let db = db.lock().expect("db lock");
        let path = file_of(&db);
        let mut links = read_links(&path)?;
        links.sending.remove(&id);
        write_links(&path, &links)?;
    }

    let mut jobs = jobs(id, db, add_new)?;
    jobs.sort_by_key(|j| j.over.is_none()); // the edited first
    let (edited, new) = jobs.split_at(jobs.partition_point(|j| j.over.is_some()));
    let total = jobs.len() as u64;
    let mut sent = 0;
    let mut gone = Vec::new();
    let mut left = Vec::new();
    // Edited ones one by one: each is checked right before it goes.
    for part in edited.chunks(1).chain(new.chunks(AT_ONCE)) {
        progress.report(sent, total);
        if progress.is_cancelled() {
            s.done.cancelled = true;
            break;
        }
        s.send(part)?;
        sent += part.len() as u64;
        // The first ones show whether ChessBase takes them as they're
        // written: if not, no more go.
        if gone.is_empty() {
            gone = s.waiting()?;
            left = s.arrive(open)?;
            if !left.is_empty() {
                break;
            }
        }
    }

    let over: Vec<&str> = edited.iter().map(|j| j.uid.as_str()).collect();
    if left.is_empty() {
        gone.extend(s.waiting()?);
        left = s.arrive(open)?;
    }
    let changed = |all: &[Sending]| all.iter().filter(|g| over.contains(&g.uid.as_str())).count() as u64;
    s.done.changed = changed(&gone) - changed(&left);
    s.done.added = (gone.len() - left.len()) as u64 - s.done.changed;
    if !left.is_empty() {
        s.done.problems.push(format!(
            "{} of the games sent can't be seen in ChessBase yet. The next update looks for them",
            left.len()
        ));
    }
    progress.report(total, total);
    Ok(s.done)
}
