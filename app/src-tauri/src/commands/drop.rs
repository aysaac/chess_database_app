//! Files dropped on a window from the file manager (IO-09): what each one is.
//! The page then opens or imports them (`app/src/lib/stores/fileDrop.svelte.ts`).

use std::collections::HashSet;
use std::ffi::OsString;
use std::io::Read;
use std::path::{Path, PathBuf};

use chess_db::Database;

use crate::dto::drop::{DroppedFileDto, DroppedKind};
use crate::error::AppResult;

/// How much of a file is read to tell what it is.
const SNIFF_BYTES: u64 = 64 * 1024;

/// The files that come with a `.cbh`: it's the one to open (IO-03).
const CBH_COMPANIONS: &[&str] = &[
    "cba", "cbb", "cbc", "cbe", "cbg", "cbgi", "cbj", "cbl", "cbm", "cbp", "cbs", "cbt", "cbtt", "cko",
    "cpo", "ini",
];
const ARCHIVES: &[&str] = &["zip", "zst", "gz", "bz2", "xz", "7z", "rar", "tar"];

/// Tells what each dropped file is, in the order dropped. The files that
/// come with a dropped `.cbh` are left out, and so are repeated paths.
#[tauri::command]
pub async fn inspect_files(paths: Vec<String>) -> AppResult<Vec<DroppedFileDto>> {
    Ok(inspect(&paths.into_iter().map(PathBuf::from).collect::<Vec<_>>()))
}

fn inspect(paths: &[PathBuf]) -> Vec<DroppedFileDto> {
    // ChessBase's names don't depend on case (`GAMES.CBG` goes with `Games.cbh`).
    let stem = |p: &Path| p.with_extension("").into_os_string().to_ascii_lowercase();
    let cbh: HashSet<OsString> = paths.iter().filter(|p| extension(p) == "cbh").map(|p| stem(p)).collect();
    let mut seen = HashSet::new();
    paths
        .iter()
        .filter(|p| seen.insert(p.as_path()))
        .filter(|p| !(CBH_COMPANIONS.contains(&extension(p).as_str()) && cbh.contains(&stem(p))))
        .map(|p| {
            let (kind, problem) = match classify(p) {
                Ok(kind) => (kind, None),
                Err(problem) => (DroppedKind::Unsupported, Some(problem)),
            };
            let name = p.file_name().unwrap_or(p.as_os_str()).to_string_lossy().into_owned();
            DroppedFileDto { path: p.to_string_lossy().into_owned(), name, kind, problem }
        })
        .collect()
}

fn extension(path: &Path) -> String {
    path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).unwrap_or_default()
}

/// What the file at `path` is, or why the app can't open it.
fn classify(path: &Path) -> Result<DroppedKind, String> {
    let meta = std::fs::metadata(path).map_err(|e| format!("It couldn't be read: {e}."))?;
    if meta.is_dir() {
        return if Database::is_database(path) {
            Ok(DroppedKind::Database)
        } else {
            Err("It's a folder, but not a database. Drop the files in it instead.".into())
        };
    }
    // Reading a pipe or a device could wait forever.
    if !meta.is_file() {
        return Err("It isn't a regular file.".into());
    }
    let ext = extension(path);
    match ext.as_str() {
        "cbh" => return Ok(DroppedKind::Cbh),
        "cbv" => {
            return Err("It's a ChessBase archive. Unpack it in ChessBase, then drop its .cbh file.".into());
        }
        e if ARCHIVES.contains(&e) => {
            return Err("It's compressed. Unpack it, then drop the file inside.".into());
        }
        // `.ini` is anyone's, so it only counts next to its `.cbh`.
        e if e != "ini" && CBH_COMPANIONS.contains(&e) => {
            return Err("It's one part of a ChessBase database. Drop the .cbh file of the same name.".into());
        }
        _ => {}
    }
    let mut head = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(SNIFF_BYTES).read_to_end(&mut head))
        .map_err(|e| format!("It couldn't be read: {e}."))?;
    if ext == "pgn" {
        // The importer takes any text, headers or not.
        return if head.contains(&0) {
            Err("Its name ends in .pgn, but it isn't a plain text file.".into())
        } else {
            Ok(DroppedKind::Pgn)
        };
    }
    if looks_like_pgn(&head) {
        return Ok(DroppedKind::Pgn);
    }
    Err("The app opens PGN files, ChessBase databases (.cbh) and its own databases (.chessdb folders)."
        .into())
}

/// Whether text starts as a PGN game does: a `[Name "value"]` line, after
/// any blank lines and `%` or `;` comments.
fn looks_like_pgn(head: &[u8]) -> bool {
    if head.contains(&0) {
        return false;
    }
    let head = head.strip_prefix(b"\xef\xbb\xbf").unwrap_or(head);
    let first = head
        .split(|&b| b == b'\n' || b == b'\r')
        .map(|l| l.trim_ascii())
        .find(|l| !l.is_empty() && !l.starts_with(b"%") && !l.starts_with(b";"));
    let Some(tag) = first.and_then(|l| l.strip_prefix(b"[")) else { return false };
    let name = tag.iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_').count();
    let rest = &tag[name..];
    name > 0 && rest.starts_with(b" ") && rest.trim_ascii_start().starts_with(b"\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kind_of(dir: &Path, name: &str, content: &[u8]) -> Result<DroppedKind, String> {
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        classify(&path)
    }

    #[test]
    fn files_are_told_by_name_and_content() {
        let dir = tempfile::tempdir().unwrap();
        let dir = dir.path();
        let game = b"[Event \"?\"]\n\n1. e4 *\n";
        assert_eq!(kind_of(dir, "a.pgn", game), Ok(DroppedKind::Pgn));
        assert_eq!(kind_of(dir, "A.PGN", b"1. e4 e5 *"), Ok(DroppedKind::Pgn), "moves alone");
        assert_eq!(kind_of(dir, "latin1.pgn", b"[White \"M\xfcller\"]\r\n"), Ok(DroppedKind::Pgn));
        assert_eq!(kind_of(dir, "games.txt", game), Ok(DroppedKind::Pgn), "PGN under another name");
        assert_eq!(kind_of(dir, "no-extension", game), Ok(DroppedKind::Pgn));
        assert_eq!(kind_of(dir, "Base.CBH", b""), Ok(DroppedKind::Cbh));

        let problem = |name: &str, content: &[u8]| kind_of(dir, name, content).unwrap_err();
        assert!(problem("fake.pgn", b"PK\x03\x04\0\0").contains("isn't a plain text file"));
        assert!(problem("notes.txt", b"Buy milk").contains("opens PGN files"));
        assert!(problem("empty.txt", b"").contains("opens PGN files"));
        assert!(problem("games.pgn.zst", b"").contains("compressed"));
        assert!(problem("base.cbv", b"").contains("ChessBase archive"));
        assert!(problem("base.cbg", b"").contains(".cbh file of the same name"));
        assert!(problem("setup.ini", b"[Section]\nkey=1").contains("opens PGN files"));
        assert!(classify(&dir.join("gone.pgn")).unwrap_err().contains("couldn't be read"));
    }

    #[test]
    fn pgn_is_told_by_its_first_line() {
        assert!(looks_like_pgn(b"\xef\xbb\xbf\r\n% made by x\r\n; note\r\n [Event  \"x\"]"));
        assert!(!looks_like_pgn(b"[package]\nname = \"x\""));
        assert!(!looks_like_pgn(b"[\"json\", 1]"));
        assert!(!looks_like_pgn(b"text\n[Event \"x\"]"));
        assert!(!looks_like_pgn(b"[Event \"x\"]\0"));
    }

    #[test]
    fn a_database_folder_is_told_from_any_other() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("Mine.chessdb");
        let open = Database::create(&path).unwrap();
        assert_eq!(classify(&path), Ok(DroppedKind::Database), "also while it's open");
        drop(open);
        assert!(classify(dir.path()).unwrap_err().contains("not a database"));
    }

    #[test]
    fn a_chessbase_database_dropped_whole_is_one_file() {
        let dir = tempfile::tempdir().unwrap();
        let paths: Vec<PathBuf> =
            ["z.pgn", "Base.cbg", "Base.cbh", "BASE.CBA", "Base.ini", "Other.cbg", "z.pgn"]
                .iter()
                .map(|n| dir.path().join(n))
                .collect();
        for p in &paths {
            std::fs::write(p, "").unwrap();
        }
        let got: Vec<_> = inspect(&paths).into_iter().map(|f| (f.name, f.kind)).collect();
        assert_eq!(
            got,
            [
                ("z.pgn".to_owned(), DroppedKind::Pgn),
                ("Base.cbh".to_owned(), DroppedKind::Cbh),
                ("Other.cbg".to_owned(), DroppedKind::Unsupported),
            ]
        );
    }
}
