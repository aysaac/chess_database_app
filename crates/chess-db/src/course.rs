//! ChessBase video courses (TRN-07), without the video: the chapter texts,
//! and the games and databases they link to.
//!
//! A course is a folder with an index, `data-utf8.json`, next to its
//! databases as PGN. [`add`] reads the index and imports the databases into
//! a folder of our own, `<title>.chesscourse`: `course.json` (a [`Course`])
//! and a `.chessdb` for each database. The course's folder isn't needed
//! after that.
//!
//! What moves the board along with a video is encrypted and tied to the
//! user's ChessBase licence. It isn't read here, and mustn't be.

use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::record::pack_date;
use crate::{Database, DbError, EXTENSION, GameRow, Progress, import_pgn};

/// The index of a course as ChessBase ships it.
const INDEX: &str = "data-utf8.json";
/// The extension of the folders [`add`] makes.
pub const COURSE_EXTENSION: &str = "chesscourse";
/// Our own copy of the index, in such a folder.
const COURSE_FILE: &str = "course.json";
/// What follows a course's name while it's being added, then the run's number.
const BUILDING: &str = " (building) ";
const VERSION: u32 = 1;

/// A course added to the app: what `course.json` holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Course {
    version: u32,
    /// The course's id at ChessBase, to know it when it's added again.
    source_id: u64,
    pub title: String,
    pub authors: Vec<String>,
    pub databases: Vec<CourseDatabase>,
    pub sections: Vec<Section>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CourseDatabase {
    pub title: String,
    /// The database's folder name, in the course's folder.
    pub file: String,
    pub games: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub title: String,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Item {
    pub kind: ItemKind,
    pub title: String,
    pub text: Vec<Block>,
    pub links: Vec<Link>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    Text,
    /// A video lesson: only its title and links; the video plays in ChessBase.
    Video,
    /// An exercise with video answers, which only ChessBase plays.
    Exercise,
    /// Only links: a position, a database or a web page.
    Link,
}

/// Where a link of a course goes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Link {
    pub title: String,
    pub target: Target,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Target {
    /// The game with the permanent id `uid` in `databases[database]`.
    Game {
        database: usize,
        uid: String,
    },
    Database {
        database: usize,
    },
    Position {
        fen: String,
    },
    Web {
        url: String,
    },
}

/// A paragraph or list item of a text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Block {
    /// How deep in lists it is; 0 for a paragraph.
    pub level: u8,
    pub spans: Vec<Span>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Span {
    pub text: String,
    pub bold: bool,
    pub italic: bool,
}

fn invalid(what: impl Into<String>) -> DbError {
    DbError::Invalid(what.into())
}

// ---- the index ChessBase ships ----------------------------------------------

fn text<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or("").trim()
}

/// The entry `id` of one of the index's tables. They're objects keyed by id;
/// an empty one is written as an empty list.
fn entry<'a>(index: &'a Value, table: &str, id: &Value) -> Option<&'a Value> {
    index[table].get(id.as_u64()?.to_string())
}

fn list<'a>(v: &'a Value, key: &str) -> impl Iterator<Item = &'a Value> {
    v[key].as_array().into_iter().flatten()
}

/// A file named by the index, which must be inside the course's folder.
fn inside(dir: &Path, name: &str) -> Result<PathBuf, DbError> {
    let rel = PathBuf::from(name.replace('\\', "/"));
    if name.is_empty() || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return Err(invalid(format!("the course names a file outside its folder: {name}")));
    }
    // A symbolic link in the course mustn't lead out of it either.
    let path = dir.join(rel);
    if let (Ok(real), Ok(dir)) = (fs::canonicalize(&path), fs::canonicalize(dir))
        && !real.starts_with(dir)
    {
        return Err(invalid(format!("the course names a file outside its folder: {name}")));
    }
    Ok(path)
}

fn read_index(dir: &Path) -> Result<Value, DbError> {
    let path = dir.join(INDEX);
    if !path.is_file() {
        return Err(invalid(format!(
            "{} isn't a course: it has no {INDEX}. Pick the course's own folder, in ChessBase's Shop folder",
            dir.display()
        )));
    }
    let bytes = fs::read(&path)?;
    let json = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    let index: Value =
        serde_json::from_slice(json).map_err(|e| invalid(format!("couldn't read {INDEX}: {e}")))?;
    if text(&index["trainer"], "title").is_empty() || !index["trainer"]["sections"].is_array() {
        return Err(invalid(format!("{INDEX} isn't laid out like a course's")));
    }
    Ok(index)
}

/// `title` as a file name on every platform.
fn file_name(title: &str) -> String {
    let clean: String =
        title.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
    // File systems allow 255 bytes, also with what's added to it.
    let mut end = clean.len().min(120);
    while !clean.is_char_boundary(end) {
        end -= 1;
    }
    let clean = clean[..end].trim().trim_end_matches(['.', ' ']);
    // Windows keeps these for devices, whatever follows the first dot.
    let stem = clean.split('.').next().unwrap_or("").trim_end().to_ascii_uppercase();
    let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.as_bytes()[3].is_ascii_digit());
    match clean {
        "" => "Course".to_owned(),
        _ if device => format!("_{clean}"),
        _ => clean.to_owned(),
    }
}

/// Where the course in `source` is, or would be, in the folder `courses`:
/// the course's title and folder, and whether it was added already.
pub fn locate(source: &Path, courses: &Path) -> Result<(String, PathBuf, bool), DbError> {
    let index = read_index(source)?;
    let title = text(&index["trainer"], "title").to_owned();
    let id = index["trainer"]["id"].as_u64().unwrap_or(0);
    let name = file_name(&title);
    for n in 1.. {
        let name = if n == 1 { name.clone() } else { format!("{name} {n}") };
        let path = courses.join(format!("{name}.{COURSE_EXTENSION}"));
        if !path.exists() {
            return Ok((title, path, false));
        }
        // Another course with the same title keeps its own folder. One that
        // can't be read is an error: a second copy would hide the user's own.
        if path.join(COURSE_FILE).exists() {
            let course = read(&path)
                .map_err(|e| invalid(format!("“{title}” was added before, but can't be read ({e})")))?;
            if course.source_id == id && course.title == title {
                return Ok((title, path, true));
            }
        }
    }
    unreachable!("some name is free")
}

/// Adds the course in `source` as the folder `dest`, which mustn't exist: it
/// appears once it's complete.
pub fn add(source: &Path, dest: &Path, progress: &dyn Progress) -> Result<Course, DbError> {
    let index = read_index(source)?;
    if dest.exists() {
        return Err(DbError::AlreadyExists(dest.to_owned()));
    }
    let parent = dest.parent().ok_or_else(|| invalid("a course needs a folder"))?;
    let name = dest.file_name().ok_or_else(|| invalid("a course needs a name"))?.to_string_lossy();
    fs::create_dir_all(parent)?;
    remove_abandoned(parent);
    // Its own folder, so that two runs adding the same course can't mix
    // theirs: the second one to finish finds `dest` taken.
    static RUN: AtomicU32 = AtomicU32::new(0);
    let run = RUN.fetch_add(1, Ordering::Relaxed);
    let building = parent.join(format!("{name}{BUILDING}{}-{run}", std::process::id()));
    fs::create_dir(&building)?;
    let built = build(&index, source, &building, progress)
        .and_then(|course| fs::rename(&building, dest).map(|()| course).map_err(DbError::from));
    if built.is_err()
        && let Err(e) = fs::remove_dir_all(&building)
    {
        log::warn!("couldn't remove {}: {e}", building.display());
    }
    built
}

/// Removes what a run that never finished (a crash) left in `parent`: our
/// own folders, untouched for a day, so not one another run is filling.
fn remove_abandoned(parent: &Path) {
    let Ok(entries) = fs::read_dir(parent) else { return };
    let mark = format!(".{COURSE_EXTENSION}{BUILDING}");
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .ok()
            .filter(|m| m.is_dir())
            .and_then(|m| m.modified().ok()?.elapsed().ok())
            .is_some_and(|age| age > Duration::from_secs(24 * 60 * 60));
        if old
            && entry.file_name().to_string_lossy().contains(&mark)
            && let Err(e) = fs::remove_dir_all(entry.path())
        {
            log::warn!("couldn't remove {}: {e}", entry.path().display());
        }
    }
}

/// Reads a course that [`add`] made.
pub fn read(dir: &Path) -> Result<Course, DbError> {
    let bytes = fs::read(dir.join(COURSE_FILE))
        .map_err(|e| invalid(format!("{} isn't a course of this app: {e}", dir.display())))?;
    let course: Course =
        serde_json::from_slice(&bytes).map_err(|e| invalid(format!("couldn't read {COURSE_FILE}: {e}")))?;
    if course.version != VERSION {
        return Err(DbError::UnsupportedVersion(course.version));
    }
    // A database is a folder right inside the course's.
    for db in &course.databases {
        if Path::new(&db.file).components().count() != 1 {
            return Err(invalid(format!("{COURSE_FILE} names a database outside the course")));
        }
        inside(dir, &db.file)?;
    }
    Ok(course)
}

/// The courses in the folder `courses`, by title.
pub fn list_courses(courses: &Path) -> Vec<(PathBuf, Course)> {
    let Ok(entries) = fs::read_dir(courses) else { return Vec::new() };
    let mut found: Vec<(PathBuf, Course)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == COURSE_EXTENSION))
        .filter_map(|p| read(&p).inspect_err(|e| log::warn!("{}: {e}", p.display())).ok().map(|c| (p, c)))
        .collect();
    found.sort_by_key(|(_, c)| c.title.to_lowercase());
    found
}

struct Imported {
    id: u64,
    db: Mutex<Database>,
    rows: Vec<GameRow>,
}

/// Imports the databases and writes `course.json` into `dir`.
fn build(index: &Value, source: &Path, dir: &Path, progress: &dyn Progress) -> Result<Course, DbError> {
    let mut tables: Vec<&Value> = match &index["databases"] {
        Value::Object(map) => map.values().collect(),
        Value::Array(list) => list.iter().collect(),
        _ => Vec::new(),
    };
    tables.sort_by_key(|d| d["id"].as_u64());

    let mut databases = Vec::new();
    let mut imported = Vec::new();
    let mut taken = HashSet::new();
    for table in tables {
        progress.check_cancelled()?;
        let (Some(id), pgn) = (table["id"].as_u64(), text(table, "pgn_file")) else { continue };
        if pgn.is_empty() {
            log::warn!("the course's database {id} has no PGN file");
            continue;
        }
        let title = match text(table, "title") {
            "" => "Games",
            title => title,
        };
        let base = file_name(title);
        let name = (1..)
            .map(|n| if n == 1 { base.clone() } else { format!("{base} {n}") })
            .find(|n| taken.insert(n.to_lowercase()))
            .expect("unbounded");
        let file = format!("{name}.{EXTENSION}");
        let db = Mutex::new(Database::create(&dir.join(&file))?);
        let summary = import_pgn(&db, &inside(source, pgn)?, progress)?;
        if summary.cancelled {
            return Err(DbError::Cancelled);
        }
        if summary.skipped > 0 || summary.warning_count > 0 {
            log::warn!("{pgn}: {} skipped, {} warnings", summary.skipped, summary.warning_count);
        }
        let rows = {
            let db = db.lock().expect("db lock");
            db.rows(&(0..db.count()).collect::<Vec<_>>())?
        };
        databases.push(CourseDatabase { title: title.to_owned(), file, games: rows.len() as u32 });
        imported.push(Imported { id, db, rows });
    }

    let trainer = &index["trainer"];
    let sections = list(trainer, "sections")
        .filter_map(|id| entry(index, "sections", id))
        .map(|s| Section {
            title: text(s, "title").to_owned(),
            items: list(s, "chapters")
                .filter_map(|id| entry(index, "chapters", id))
                .map(|c| item(index, c, &imported))
                .collect(),
        })
        .collect();
    let course = Course {
        version: VERSION,
        source_id: trainer["id"].as_u64().unwrap_or(0),
        title: text(trainer, "title").to_owned(),
        authors: list(trainer, "authors")
            .filter_map(|id| entry(index, "authors", id))
            .map(|a| text(a, "name").to_owned())
            .filter(|n| !n.is_empty())
            .collect(),
        databases,
        sections,
    };
    let json = serde_json::to_vec_pretty(&course).map_err(|e| invalid(e.to_string()))?;
    fs::write(dir.join(COURSE_FILE), json)?;
    // The databases close here: Windows can't rename a folder with open files.
    Ok(course)
}

fn item(index: &Value, chapter: &Value, dbs: &[Imported]) -> Item {
    let kind = match text(chapter, "type") {
        "TEXT" => ItemKind::Text,
        "VIDEO" => ItemKind::Video,
        "TEST" => ItemKind::Exercise,
        _ => ItemKind::Link,
    };
    // What the chapter itself points to, then its attachments.
    let links = std::iter::once(chapter)
        .chain(list(chapter, "attachments").filter_map(|id| entry(index, "attachments", id)))
        .filter_map(|v| {
            let target = target(index, v, dbs);
            if target.is_none() && (v["game_id"].is_u64() || v["database_id"].is_u64()) {
                log::warn!("a link of the course goes nowhere: {}", text(v, "title"));
            }
            Some(Link { title: text(v, "title").to_owned(), target: target? })
        })
        .collect();
    Item { kind, title: text(chapter, "title").to_owned(), text: parse_html(text(chapter, "text")), links }
}

fn target(index: &Value, v: &Value, dbs: &[Imported]) -> Option<Target> {
    let position = |id: u64| dbs.iter().position(|d| d.id == id);
    if v["game_id"].is_u64() {
        let game = entry(index, "games", &v["game_id"])?;
        let database = position(game["database_id"].as_u64()?)?;
        let Imported { db, rows, .. } = &dbs[database];
        let row = find_game(rows, game)?;
        let uid = db.lock().expect("db lock").uid(row.id).ok()?.to_string();
        return Some(Target::Game { database, uid });
    }
    if let Some(id) = v["database_id"].as_u64() {
        return Some(Target::Database { database: position(id)? });
    }
    let url = text(v, "link");
    if let Some(fen) = fen_in(url) {
        return Some(Target::Position { fen });
    }
    is_web(url).then(|| Target::Web { url: url.to_owned() })
}

/// Whether `url` is a web page, which is all a course may open.
pub fn is_web(url: &str) -> bool {
    url.starts_with("https://") && !url.chars().any(|c| c.is_control() || c.is_whitespace())
}

/// The game of the index's entry `game`: the one with its players and date
/// that agrees most on the round and event.
fn find_game<'a>(rows: &'a [GameRow], game: &Value) -> Option<&'a GameRow> {
    let name = |color: &str| {
        let (last, first) =
            (text(game, &format!("{color}_last_name")), text(game, &format!("{color}_first_name")));
        if first.is_empty() { last.to_owned() } else { format!("{last}, {first}") }
    };
    let (white, black) = (name("white"), name("black"));
    let date = pack_date(text(game, "date"));
    // "Last,First" is "Last, First".
    let tidy = |s: &str| s.trim_matches('?').split(',').map(str::trim).collect::<Vec<_>>().join(", ");
    let same = |a: &str, b: &str| tidy(a) == tidy(b);
    rows.iter()
        .filter(|r| same(&r.white, &white) && same(&r.black, &black) && pack_date(&r.date) == date)
        // The first of equals: `max_by_key` takes the last.
        .rev()
        .max_by_key(|r| (same(&r.round, text(game, "round")), same(&r.event, text(game, "event"))))
}

/// The position in a link to ChessBase's Fritz page (`…?fen=…`), if it's a
/// legal one.
fn fen_in(url: &str) -> Option<String> {
    let query = url.split_once('?')?.1;
    let fen = query.split('&').find_map(|p| p.strip_prefix("fen="))?;
    let fen = percent_decode(fen)?;
    chess_core::position::from_fen(&fen).ok()?;
    Some(fen)
}

fn percent_decode(s: &str) -> Option<String> {
    let mut out = Vec::with_capacity(s.len());
    let mut bytes = s.bytes();
    while let Some(b) = bytes.next() {
        out.push(match b {
            b'%' => {
                let hex = [bytes.next()?, bytes.next()?];
                u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?
            }
            b'+' => b' ',
            b => b,
        });
    }
    String::from_utf8(out).ok()
}

// ---- the texts ----------------------------------------------------------------

/// A course's HTML as paragraphs and list items of plain, bold and italic
/// text. Everything else in it is dropped, so no markup of a course's ever
/// reaches the app's page.
fn parse_html(html: &str) -> Vec<Block> {
    let mut out = Text::default();
    let mut rest = html;
    while !rest.is_empty() {
        if let Some(comment) = rest.strip_prefix("<!--") {
            rest = comment.find("-->").map_or("", |at| &comment[at + 3..]);
        } else if rest.starts_with('<')
            && !rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || matches!(c, '/' | '!' | '?'))
        {
            // A "less than", not a tag.
            out.push("<");
            rest = &rest[1..];
        } else if rest.starts_with('<') {
            let Some(end) = rest.find('>') else {
                out.push(rest);
                break;
            };
            let tag = &rest[1..end];
            rest = &rest[end + 1..];
            let closing = tag.starts_with('/');
            let name: String = tag
                .trim_start_matches('/')
                .chars()
                .take_while(char::is_ascii_alphanumeric)
                .map(|c| c.to_ascii_lowercase())
                .collect();
            if !closing && matches!(name.as_str(), "script" | "style") {
                // Its content isn't text.
                let close = format!("</{name}");
                rest = rest
                    .as_bytes()
                    .windows(close.len())
                    .position(|w| w.eq_ignore_ascii_case(close.as_bytes()))
                    .map_or("", |at| &rest[at..]);
                continue;
            }
            out.tag(&name, closing);
        } else {
            let end = rest.find('<').unwrap_or(rest.len());
            out.push(&unescape(&rest[..end]));
            rest = &rest[end..];
        }
    }
    out.end_block();
    out.blocks
}

#[derive(Default)]
struct Text {
    blocks: Vec<Block>,
    spans: Vec<Span>,
    bold: u32,
    italic: u32,
    lists: u8,
    /// The level of the block being read.
    level: u8,
}

impl Text {
    fn tag(&mut self, name: &str, closing: bool) {
        let step = |n: &mut u32| *n = if closing { n.saturating_sub(1) } else { *n + 1 };
        match name {
            "strong" | "b" => step(&mut self.bold),
            "em" | "i" => step(&mut self.italic),
            "ul" | "ol" => {
                self.end_block();
                self.lists =
                    if closing { self.lists.saturating_sub(1) } else { self.lists.saturating_add(1) };
                self.level = 0;
            }
            "li" => {
                self.end_block();
                self.level = if closing { 0 } else { self.lists.max(1) };
            }
            "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
                self.end_block();
                step(&mut self.bold);
            }
            "div" | "p" | "br" | "tr" | "table" | "blockquote" => self.end_block(),
            _ => {}
        }
    }

    /// Adds text, its white space collapsed as HTML does.
    fn push(&mut self, s: &str) {
        let (bold, italic) = (self.bold > 0, self.italic > 0);
        for c in s.chars() {
            // Non-breaking spaces too: they only pad these texts.
            let c = if c.is_whitespace() { ' ' } else { c };
            let after_space = self.spans.last().is_none_or(|l| l.text.ends_with(' '));
            if c == ' ' && after_space {
                continue;
            }
            match self.spans.last_mut() {
                Some(l) if l.bold == bold && l.italic == italic => l.text.push(c),
                _ => self.spans.push(Span { text: c.to_string(), bold, italic }),
            }
        }
    }

    fn end_block(&mut self) {
        let mut spans = std::mem::take(&mut self.spans);
        while let Some(last) = spans.last_mut() {
            last.text.truncate(last.text.trim_end().len());
            if !last.text.is_empty() {
                break;
            }
            spans.pop();
        }
        if !spans.is_empty() {
            self.blocks.push(Block { level: self.level, spans });
        }
    }
}

/// `s` with its character references resolved; unknown ones stay as written.
fn unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at..];
        // Only as far as a name goes, or a text full of `&` takes forever.
        let known = rest.bytes().take(11).position(|b| b == b';').and_then(|end| {
            let name = &rest[1..end];
            let c = match name {
                "amp" => '&',
                "lt" => '<',
                "gt" => '>',
                "quot" => '"',
                "apos" => '\'',
                "nbsp" => ' ',
                "ndash" => '–',
                "mdash" => '—',
                "hellip" => '…',
                "lsquo" => '‘',
                "rsquo" => '’',
                "ldquo" => '“',
                "rdquo" => '”',
                _ => {
                    let n = name.strip_prefix('#')?;
                    let code = match n.strip_prefix(['x', 'X']) {
                        Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                        None => n.parse().ok()?,
                    };
                    char::from_u32(code)?
                }
            };
            Some((c, end))
        });
        match known {
            Some((c, end)) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NoProgress;

    fn sample() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../testdata/course/sample-course")
    }

    fn plain(blocks: &[Block]) -> Vec<(u8, String)> {
        blocks.iter().map(|b| (b.level, b.spans.iter().map(|s| s.text.as_str()).collect())).collect()
    }

    fn game(course: &Course, dir: &Path, target: &Target) -> GameRow {
        let Target::Game { database, uid } = target else { panic!("{target:?} isn't a game") };
        let mut db = Database::open(&dir.join(&course.databases[*database].file)).unwrap();
        let id = db.game_by_uid(uid.parse().unwrap()).unwrap().unwrap();
        db.row(id).unwrap()
    }

    #[test]
    fn adds_a_course() {
        let dir = tempfile::tempdir().unwrap();
        let courses = dir.path().join("Chess courses");
        assert!(list_courses(&courses).is_empty());
        let (title, dest, there) = locate(&sample(), &courses).unwrap();
        assert_eq!((title.as_str(), there), ("Sample course: the Alapin", false));
        assert_eq!(dest, courses.join("Sample course_ the Alapin.chesscourse"));

        let course = add(&sample(), &dest, &NoProgress).unwrap();
        assert_eq!(read(&dest).unwrap(), course);
        assert_eq!(list_courses(&courses), [(dest.clone(), course.clone())]);
        assert_eq!(locate(&sample(), &courses).unwrap(), (title, dest.clone(), true));
        assert!(matches!(add(&sample(), &dest, &NoProgress), Err(DbError::AlreadyExists(_))));

        assert_eq!(course.authors, ["Sample Author"]);
        let dbs: Vec<_> = course.databases.iter().map(|d| (d.file.as_str(), d.games)).collect();
        assert_eq!(dbs, [("Analysis.chessdb", 3), ("Tactics.chessdb", 1)]);
        let titles: Vec<_> = course.sections.iter().map(|s| (s.title.as_str(), s.items.len())).collect();
        assert_eq!(titles, [("Introduction", 2), ("Chapter 1 - 2...d5", 3), ("Practice", 5)]);

        // Links go to the right games: the second is one of two between the
        // same players on the same day.
        let lessons = &course.sections[1].items;
        assert_eq!(lessons[1].kind, ItemKind::Video);
        assert_eq!(game(&course, &dest, &lessons[1].links[0].target).white, "01 Ideas");
        let model = game(&course, &dest, &lessons[2].links[0].target);
        assert_eq!((model.white.as_str(), model.round.as_str()), ("Alpha, Anna", "4"));
        assert_eq!(lessons[2].links[1].target, Target::Database { database: 0 });

        let practice = &course.sections[2].items;
        assert_eq!(practice[0].kind, ItemKind::Exercise);
        assert!(matches!(&practice[1].links[0].target, Target::Web { url } if url.ends_with("?rep=1")));
        assert_eq!(
            practice[2].links[0].target,
            Target::Position { fen: "6k1/5ppp/8/8/8/8/5PPP/3R2K1 w - - 0 1".to_owned() }
        );
        assert_eq!(practice[3].links[0].target, Target::Database { database: 1 });
        assert!(practice[4].links.is_empty(), "a script link is dropped");
    }

    #[test]
    fn another_course_with_the_same_title_gets_its_own_folder() {
        let dir = tempfile::tempdir().unwrap();
        let (_, dest, _) = locate(&sample(), dir.path()).unwrap();
        fs::create_dir_all(&dest).unwrap();
        let (_, second, there) = locate(&sample(), dir.path()).unwrap();
        assert_eq!(second, dir.path().join("Sample course_ the Alapin 2.chesscourse"));
        assert!(!there);
    }

    #[test]
    fn texts_keep_only_their_words_and_emphasis() {
        let index = read_index(&sample()).unwrap();
        let blocks = parse_html(text(&index["chapters"]["100"], "text"));
        assert_eq!(
            plain(&blocks),
            [
                (0, "Welcome to the sample & more".to_owned()),
                (0, "What’s inside:".to_owned()),
                (1, "2...d5 at once".to_owned()),
                (1, "Plans".to_owned()),
                (2, "a deeper one".to_owned()),
            ]
        );
        let styles: Vec<_> = blocks[0].spans.iter().map(|s| (s.text.as_str(), s.bold, s.italic)).collect();
        assert_eq!(
            styles,
            [
                ("Welcome", true, false),
                (" to the ", false, false),
                ("sample", false, true),
                (" & more", false, false)
            ]
        );
        // Escaped markup is text, and broken markup doesn't lose what follows.
        assert_eq!(
            plain(&parse_html("&lt;b&gt; &#33;&#x21; &unknown; a & b")),
            [(0, "<b> !! &unknown; a & b".to_owned())]
        );
        assert_eq!(plain(&parse_html("one<br>two < three")), [(0, "one".into()), (0, "two < three".into())]);
        assert!(parse_html("<div>&nbsp;<br></div>").is_empty());
    }

    #[test]
    fn refuses_what_isnt_a_course() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("src");
        let dest = dir.path().join("x.chesscourse");
        fs::create_dir(&src).unwrap();
        let err = add(&src, &dest, &NoProgress).unwrap_err().to_string();
        assert!(err.contains("isn't a course"), "{err}");
        fs::write(src.join(INDEX), "{}").unwrap();
        assert!(add(&src, &dest, &NoProgress).is_err());
        // A database outside the course's folder is refused, and nothing is left.
        let index = r#"{"trainer":{"id":1,"title":"x","sections":[]},
            "databases":{"1":{"id":1,"title":"a","pgn_file":"../a.pgn"}}}"#;
        fs::write(src.join(INDEX), index).unwrap();
        fs::write(dir.path().join("a.pgn"), "*").unwrap();
        let err = add(&src, &dest, &NoProgress).unwrap_err().to_string();
        assert!(err.contains("outside its folder"), "{err}");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 2, "only src and a.pgn");
    }

    /// The real course, when it's there: `COURSE_DIR=… cargo test -p chess-db
    /// course -- --ignored`.
    #[test]
    #[ignore = "needs a ChessBase course (COURSE_DIR)"]
    fn a_real_course_has_no_dead_links() {
        let source = PathBuf::from(std::env::var_os("COURSE_DIR").expect("COURSE_DIR"));
        let index = read_index(&source).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let dest = dir.path().join("real.chesscourse");
        let course = add(&source, &dest, &NoProgress).unwrap();
        let items: Vec<&Item> = course.sections.iter().flat_map(|s| &s.items).collect();
        let links: Vec<&Link> = items.iter().flat_map(|i| &i.links).collect();
        let count = |f: fn(&Target) -> bool| links.iter().filter(|l| f(&l.target)).count();
        let attached = |kind: &str| {
            index["attachments"].as_object().unwrap().values().filter(|a| text(a, "type") == kind).count()
        };
        let chapters = index["chapters"].as_object().unwrap();
        println!(
            "{} sections, {} items, {} games, {} databases, {} positions, {} pages; {:?}",
            course.sections.len(),
            items.len(),
            count(|t| matches!(t, Target::Game { .. })),
            count(|t| matches!(t, Target::Database { .. })),
            count(|t| matches!(t, Target::Position { .. })),
            count(|t| matches!(t, Target::Web { .. })),
            course.databases
        );
        assert_eq!(items.len(), chapters.len());
        assert_eq!(count(|t| matches!(t, Target::Game { .. })), attached("GAME"));
        let with_text = chapters.values().filter(|c| !text(c, "text").is_empty()).count();
        assert_eq!(items.iter().filter(|i| !i.text.is_empty()).count(), with_text);
        let markup = |s: &str| s.contains('<') || s.contains("&nbsp");
        assert!(!items.iter().flat_map(|i| &i.text).flat_map(|b| &b.spans).any(|s| markup(&s.text)));
        for link in &links {
            if let Target::Game { .. } = link.target {
                game(&course, &dest, &link.target);
            }
        }
    }

    #[test]
    fn odd_texts_keep_their_words_and_take_no_time() {
        let plain = |html: &str| {
            parse_html(html).iter().flat_map(|b| &b.spans).map(|s| s.text.as_str()).collect::<String>()
        };
        assert_eq!(plain("if 1 < 2 then <b>bold</b> end"), "if 1 < 2 then bold end");
        assert_eq!(plain("a<!-- x > y <b> -->b &unknown; &"), "ab &unknown; &");
        let start = std::time::Instant::now();
        assert_eq!(plain(&"&".repeat(1 << 20)).len(), 1 << 20);
        assert_eq!(plain(&"<script></SCRIPT>".repeat(1 << 16)), "");
        assert!(start.elapsed().as_secs() < 5, "took {:?}", start.elapsed());
    }

    #[test]
    fn names_are_file_names_everywhere() {
        let long = file_name(&"Ж".repeat(125));
        assert!(long.len() <= 120 && long.starts_with('Ж'), "{long}");
        for (title, name) in
            [("aux", "_aux"), ("Con.x", "_Con.x"), ("COM1", "_COM1"), ("Comb", "Comb"), (" . ", "Course")]
        {
            assert_eq!(file_name(title), name);
        }
    }

    /// The user's own copy isn't replaced by a second one because this
    /// version can't read it.
    #[test]
    fn a_course_that_cant_be_read_is_not_added_again() {
        let dir = tempfile::tempdir().unwrap();
        let (_, dest, _) = locate(&sample(), dir.path()).unwrap();
        add(&sample(), &dest, &NoProgress).unwrap();
        let file = dest.join(COURSE_FILE);
        let json = fs::read_to_string(&file).unwrap();
        fs::write(&file, json.replacen("\"version\": 1", "\"version\": 99", 1)).unwrap();
        let err = locate(&sample(), dir.path()).unwrap_err().to_string();
        assert!(err.contains("Sample course: the Alapin") && err.contains("99"), "{err}");
    }

    #[test]
    fn adding_a_course_twice_at_once_makes_one_whole_course() {
        let dir = tempfile::tempdir().unwrap();
        for round in 0..20 {
            let dest = dir.path().join(format!("{round}.{COURSE_EXTENSION}"));
            let added = std::thread::scope(|s| {
                let run = || s.spawn(|| add(&sample(), &dest, &NoProgress).is_ok());
                let runs = [run(), run()];
                runs.into_iter().map(|r| r.join().unwrap()).filter(|&ok| ok).count()
            });
            assert_eq!(added, 1);
            let course = read(&dest).unwrap();
            for link in course.sections.iter().flat_map(|s| &s.items).flat_map(|i| &i.links) {
                if let Target::Game { database, uid } = &link.target {
                    let mut db = Database::open(&dest.join(&course.databases[*database].file)).unwrap();
                    assert!(db.game_by_uid(uid.parse().unwrap()).unwrap().is_some());
                }
            }
        }
        let left = fs::read_dir(dir.path()).unwrap().count();
        assert_eq!(left, 20, "nothing left behind");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_course_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let course = dir.path().join("course");
        fs::create_dir(&course).unwrap();
        fs::write(dir.path().join("secret.pgn"), "*").unwrap();
        std::os::unix::fs::symlink(dir.path().join("secret.pgn"), course.join("a.pgn")).unwrap();
        assert!(inside(&course, "a.pgn").is_err());
        assert!(inside(&course, "missing.pgn").is_ok(), "reading it says it's missing");
    }
}
