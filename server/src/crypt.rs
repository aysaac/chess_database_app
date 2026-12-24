//! Encrypted backups (NET-03): encryption at rest for the copies of the
//! server's data that leave its disk. With `CHESS_SERVER_BACKUP_KEY_FILE`
//! set, every file of a backup is written encrypted, as `<name>.enc`, and
//! the plain store copy never reaches the backup folder (it's made in the
//! data directory's `tmp/` and encrypted from there).
//!
//! - **The key**: 32 random bytes, written as 64 hex digits in a file of
//!   its own (`chess-server backup key FILE`), kept away from the backups:
//!   whoever has both reads everything. Its id (the first 8 bytes of its
//!   SHA-256, in hex) is in each backup's `ENCRYPTED` file, to tell which
//!   key it needs.
//! - **A file**: `CHSBKE01`, a random 19-byte nonce, then the content in
//!   chunks of 64 KiB, each sealed with XChaCha20-Poly1305 in the STREAM
//!   construction (a counter and a last-chunk flag in each nonce), with the
//!   backup's random id and the file's path in the backup as associated
//!   data. A changed, cut short or reordered file, or one put in another
//!   file's place or taken from another backup, fails to decrypt; nothing
//!   is written from a chunk before its tag is checked.
//! - **The set of files**: a sealed list of them (`BACKUP.enc`), written
//!   last, so a backup with a file missing or added is refused too: its
//!   files are each sound, but together they aren't the backup that was made.
//! - **Restoring**: `chess-server backup decrypt KEYFILE BACKUP OUT`
//!   writes the plain backup to a new folder, then it's restored as any
//!   other (`docs/server.md`, Backups).
//!
//! The live data directory isn't encrypted by this: the server reads its
//! databases at every request. Put it on an encrypted disk (LUKS, BitLocker,
//! FileVault) for that.

use std::fs::File;
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};

use chacha20poly1305::aead::stream::{DecryptorBE32, EncryptorBE32};
use chacha20poly1305::aead::{KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305};
use sha2::{Digest, Sha256};

const MAGIC: &[u8; 8] = b"CHSBKE01";
/// XChaCha20's 24-byte nonce less STREAM's 5 bytes (counter and flag).
const NONCE: usize = 19;
const CHUNK: usize = 64 * 1024;
const TAG: usize = 16;
/// The suffix of an encrypted file, and the file saying a backup is one.
pub const SUFFIX: &str = ".enc";
pub const MARKER: &str = "ENCRYPTED";
/// The sealed list of a backup's files, as `BACKUP.enc` at its top.
pub const MANIFEST: &str = "BACKUP";

/// A backup key.
#[derive(Clone)]
pub struct BackupKey {
    key: [u8; 32],
}

impl std::fmt::Debug for BackupKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "BackupKey({})", self.id())
    }
}

fn bad(message: impl Into<String>) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, message.into())
}

impl BackupKey {
    pub fn generate() -> BackupKey {
        let mut key = [0u8; 32];
        getrandom::fill(&mut key).expect("the OS random number generator works");
        BackupKey { key }
    }

    /// The key as its file holds it: 64 hex digits.
    pub fn to_text(&self) -> String {
        self.key.iter().map(|b| format!("{b:02x}")).collect()
    }

    pub fn from_text(text: &str) -> io::Result<BackupKey> {
        let text = text.trim();
        let wrong = || bad("a backup key is 64 hex digits (made by `chess-server backup key FILE`)");
        if text.len() != 64 || !text.is_ascii() {
            return Err(wrong());
        }
        let mut key = [0u8; 32];
        for (i, b) in key.iter_mut().enumerate() {
            *b = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).map_err(|_| wrong())?;
        }
        Ok(BackupKey { key })
    }

    pub fn from_file(path: &Path) -> io::Result<BackupKey> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
        BackupKey::from_text(&text).map_err(|e| bad(format!("{}: {e}", path.display())))
    }

    /// Writes a new key file at `path` (refusing to replace one), readable
    /// by its owner only where the system has such permissions.
    pub fn write_new(path: &Path) -> io::Result<BackupKey> {
        let key = BackupKey::generate();
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file =
            options.open(path).map_err(|e| io::Error::new(e.kind(), format!("{}: {e}", path.display())))?;
        file.write_all(format!("{}\n", key.to_text()).as_bytes())?;
        file.sync_all()?;
        Ok(key)
    }

    /// Which key it is, without giving it away: the first 8 bytes of its
    /// SHA-256, in hex.
    pub fn id(&self) -> String {
        Sha256::digest(self.key)[..8].iter().map(|b| format!("{b:02x}")).collect()
    }

    fn cipher(&self) -> XChaCha20Poly1305 {
        XChaCha20Poly1305::new(Key::from_slice(&self.key))
    }
}

/// Reads up to `buf.len()` bytes, fewer only at the end.
fn fill(reader: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match reader.read(&mut buf[n..]) {
            Ok(0) => break,
            Ok(k) => n += k,
            Err(e) if e.kind() == ErrorKind::Interrupted => {}
            Err(e) => return Err(e),
        }
    }
    Ok(n)
}

/// Encrypts `from` into a new file `to`, its path in the backup (`aad`,
/// with `/` between folders) bound to it. Synced.
pub fn encrypt_file(key: &BackupKey, from: &Path, to: &Path, aad: &str) -> io::Result<()> {
    let mut input = File::open(from)?;
    let mut out = File::create(to)?;
    let mut nonce = [0u8; NONCE];
    getrandom::fill(&mut nonce).expect("the OS random number generator works");
    out.write_all(MAGIC)?;
    out.write_all(&nonce)?;
    let mut stream = EncryptorBE32::from_aead(key.cipher(), (&nonce).into());
    let seal = |e| io::Error::other(format!("encrypting {aad}: {e}"));
    // One chunk ahead, so the last one is known to be the last.
    let mut current = vec![0u8; CHUNK];
    let mut next = vec![0u8; CHUNK];
    let mut len = fill(&mut input, &mut current)?;
    loop {
        if len < CHUNK {
            let sealed =
                stream.encrypt_last(Payload { msg: &current[..len], aad: aad.as_bytes() }).map_err(seal)?;
            out.write_all(&sealed)?;
            break;
        }
        let next_len = fill(&mut input, &mut next)?;
        if next_len == 0 {
            let sealed = stream.encrypt_last(Payload { msg: &current, aad: aad.as_bytes() }).map_err(seal)?;
            out.write_all(&sealed)?;
            break;
        }
        let sealed = stream.encrypt_next(Payload { msg: &current, aad: aad.as_bytes() }).map_err(seal)?;
        out.write_all(&sealed)?;
        std::mem::swap(&mut current, &mut next);
        len = next_len;
    }
    out.sync_all()?;
    Ok(())
}

/// Decrypts `from` (made by [`encrypt_file`] for `aad`) into a new file
/// `to`; an error if it was made with another key, for another path, or
/// changed since (`to` is then removed).
pub fn decrypt_file(key: &BackupKey, from: &Path, to: &Path, aad: &str) -> io::Result<()> {
    let result = (|| {
        let mut input = File::open(from)?;
        let mut head = [0u8; 8 + NONCE];
        if fill(&mut input, &mut head)? != head.len() || &head[..8] != MAGIC {
            return Err(bad(format!("{aad}: not an encrypted backup file")));
        }
        let nonce: [u8; NONCE] = head[8..].try_into().expect("19 bytes");
        let mut stream = DecryptorBE32::from_aead(key.cipher(), (&nonce).into());
        let mut out = File::create(to)?;
        let refused = || bad(format!("{aad}: can't be decrypted: another key, or the file was changed"));
        let mut current = vec![0u8; CHUNK + TAG];
        let mut next = vec![0u8; CHUNK + TAG];
        let mut len = fill(&mut input, &mut current)?;
        loop {
            let next_len = if len == CHUNK + TAG { fill(&mut input, &mut next)? } else { 0 };
            if next_len == 0 {
                let plain = stream
                    .decrypt_last(Payload { msg: &current[..len], aad: aad.as_bytes() })
                    .map_err(|_| refused())?;
                out.write_all(&plain)?;
                break;
            }
            let plain = stream
                .decrypt_next(Payload { msg: &current[..len], aad: aad.as_bytes() })
                .map_err(|_| refused())?;
            out.write_all(&plain)?;
            std::mem::swap(&mut current, &mut next);
            len = next_len;
        }
        out.sync_all()?;
        Ok(())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(to);
    }
    result
}

/// A new backup's id: 16 random bytes as 32 hex digits. It's in every
/// file's associated data, so files of one backup don't pass for another's.
pub fn new_backup_id() -> String {
    let mut id = [0u8; 16];
    getrandom::fill(&mut id).expect("the OS random number generator works");
    id.iter().map(|b| format!("{b:02x}")).collect()
}

/// The marker file's text for backup `backup_id`, made with `key`.
pub fn marker(key: &BackupKey, backup_id: &str) -> String {
    format!("chess-server encrypted backup, version 2\nkey {}\nbackup {backup_id}\n", key.id())
}

fn marker_field(backup: &Path, field: &str) -> Option<String> {
    let text = std::fs::read_to_string(backup.join(MARKER)).ok()?;
    let prefix = format!("{field} ");
    text.lines().find_map(|l| l.strip_prefix(prefix.as_str())).map(|k| k.trim().to_owned())
}

/// The id of the key a backup's marker names, if the backup is encrypted.
pub fn marker_key(backup: &Path) -> Option<String> {
    marker_field(backup, "key")
}

/// A file's associated data: the backup's id, then its path in the backup
/// (`rel`, parts joined by `/`, the same on every system).
pub fn aad(backup_id: &str, rel: &str) -> String {
    format!("{backup_id}/{rel}")
}

/// The files under `dir`, as paths relative to it, folders first.
fn files_under(dir: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(dir.join(rel))?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let path = rel.join(e.file_name());
        if e.file_type()?.is_dir() {
            files_under(dir, &path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

/// A relative path as associated data: its parts joined by `/`, the same
/// on every system.
pub fn aad_of(rel: &Path) -> String {
    rel.components().map(|c| c.as_os_str().to_string_lossy()).collect::<Vec<_>>().join("/")
}

/// The encrypted files of `backup` (not the manifest), as the paths the
/// manifest lists, sorted.
fn sealed_files(backup: &Path) -> io::Result<Vec<String>> {
    let mut files = Vec::new();
    files_under(backup, Path::new(""), &mut files)?;
    let manifest = format!("{MANIFEST}{SUFFIX}");
    let mut names: Vec<String> = files
        .iter()
        .map(|rel| aad_of(rel))
        .filter(|name| name.ends_with(SUFFIX) && *name != manifest)
        .collect();
    names.sort();
    Ok(names)
}

/// Seals the list of `backup`'s encrypted files, as its last file.
pub fn seal_manifest(key: &BackupKey, backup_id: &str, backup: &Path) -> io::Result<()> {
    let list = sealed_files(backup)?.join("\n");
    let plain = backup.join(format!("{MANIFEST}.list"));
    std::fs::write(&plain, list)?;
    let result =
        encrypt_file(key, &plain, &backup.join(format!("{MANIFEST}{SUFFIX}")), &aad(backup_id, MANIFEST));
    let _ = std::fs::remove_file(&plain);
    result
}

/// Decrypts the encrypted backup `backup` into the new folder `out`, as a
/// plain backup to restore from; how many files. `out` must not exist (it's
/// written as `<out>.partial` and renamed once complete).
pub fn decrypt_backup(key: &BackupKey, backup: &Path, out: &Path) -> io::Result<u64> {
    let Some(id) = marker_key(backup) else {
        return Err(bad(format!("{} isn't an encrypted backup (it has no {MARKER} file)", backup.display())));
    };
    if id != key.id() {
        return Err(bad(format!("{} was made with key {id}; this key is {}", backup.display(), key.id())));
    }
    if out.exists() {
        return Err(io::Error::new(ErrorKind::AlreadyExists, format!("{} exists already", out.display())));
    }
    let Some(backup_id) = marker_field(backup, "backup") else {
        return Err(bad(format!("{}: its {MARKER} file has no backup id", backup.display())));
    };
    let mut partial = out.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    if partial.exists() {
        // A run cut short left it, or it's someone's: not ours to delete.
        return Err(io::Error::new(
            ErrorKind::AlreadyExists,
            format!("{} exists already: remove it, or choose another folder", partial.display()),
        ));
    }
    let result = (|| {
        std::fs::create_dir_all(&partial)?;
        // The list of files first: what's there must be what was made.
        let list = partial.join(format!("{MANIFEST}.list"));
        let manifest = backup.join(format!("{MANIFEST}{SUFFIX}"));
        if !manifest.exists() {
            return Err(bad(format!(
                "{}: the list of its files ({MANIFEST}{SUFFIX}) is missing",
                backup.display()
            )));
        }
        decrypt_file(key, &manifest, &list, &aad(&backup_id, MANIFEST))?;
        let listed: Vec<String> = std::fs::read_to_string(&list)?.lines().map(str::to_owned).collect();
        std::fs::remove_file(&list)?;
        let found = sealed_files(backup)?;
        if let Some(name) = listed.iter().find(|n| !found.contains(n)) {
            return Err(bad(format!("{name} is missing from the backup")));
        }
        if let Some(name) = found.iter().find(|n| !listed.contains(n)) {
            return Err(bad(format!("{name} isn't part of the backup")));
        }
        let mut n = 0;
        for name in &listed {
            let plain_name = name.strip_suffix(SUFFIX).expect("listed files end in the suffix");
            let to = partial.join(plain_name);
            if let Some(parent) = to.parent() {
                std::fs::create_dir_all(parent)?;
            }
            decrypt_file(key, &backup.join(name), &to, &aad(&backup_id, plain_name))?;
            n += 1;
        }
        std::fs::create_dir_all(partial.join("dbs"))?;
        Ok(n)
    })();
    match result {
        Ok(n) => {
            std::fs::rename(&partial, out)?;
            Ok(n)
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&partial);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(len: usize) {
        let dir = tempfile::tempdir().unwrap();
        let key = BackupKey::generate();
        let data: Vec<u8> = (0..len).map(|i| (i * 7 + i / 300) as u8).collect();
        let (plain, sealed, back) = (dir.path().join("p"), dir.path().join("s"), dir.path().join("b"));
        std::fs::write(&plain, &data).unwrap();
        encrypt_file(&key, &plain, &sealed, "dbs/x/games.blob").unwrap();
        let bytes = std::fs::read(&sealed).unwrap();
        assert_eq!(bytes.len(), 8 + NONCE + len + TAG * len.div_ceil(CHUNK).max(1), "{len}");
        if len > 64 {
            assert!(!bytes.windows(64).any(|w| w == &data[..64]), "no plain text in it");
        }
        decrypt_file(&key, &sealed, &back, "dbs/x/games.blob").unwrap();
        assert_eq!(std::fs::read(&back).unwrap(), data, "{len}");
        std::fs::remove_file(&back).unwrap();
        // Another path, another key: refused, nothing left behind.
        assert!(decrypt_file(&key, &sealed, &back, "dbs/x/games.idx").is_err());
        assert!(decrypt_file(&BackupKey::generate(), &sealed, &back, "dbs/x/games.blob").is_err());
        assert!(!back.exists());
    }

    #[test]
    fn files_go_round_at_any_length() {
        for len in [0, 1, 1000, CHUNK - 1, CHUNK, CHUNK + 1, 3 * CHUNK, 3 * CHUNK + 17] {
            round_trip(len);
        }
    }

    #[test]
    fn a_changed_cut_or_lengthened_file_is_refused() {
        let dir = tempfile::tempdir().unwrap();
        let key = BackupKey::generate();
        let (plain, sealed, back) = (dir.path().join("p"), dir.path().join("s"), dir.path().join("b"));
        std::fs::write(&plain, vec![5u8; 3 * CHUNK + 10]).unwrap();
        encrypt_file(&key, &plain, &sealed, "f").unwrap();
        let good = std::fs::read(&sealed).unwrap();
        let chunk = CHUNK + TAG;
        let flipped = |at: usize| {
            let mut b = good.clone();
            b[at] ^= 1;
            b
        };
        let cases = [
            flipped(8 + NONCE + 5),
            flipped(good.len() - 1),
            flipped(10),
            good[..8 + NONCE + chunk].to_vec(),
            good[..good.len() - 1].to_vec(),
            [good.clone(), vec![0; 20]].concat(),
            [
                &good[..8 + NONCE],
                &good[8 + NONCE + chunk..8 + NONCE + 2 * chunk],
                &good[8 + NONCE..8 + NONCE + chunk],
                &good[8 + NONCE + 2 * chunk..],
            ]
            .concat(),
        ];
        for (i, bytes) in cases.iter().enumerate() {
            std::fs::write(&sealed, bytes).unwrap();
            assert!(decrypt_file(&key, &sealed, &back, "f").is_err(), "case {i}");
            assert!(!back.exists(), "case {i}");
        }
    }

    /// A tiny encrypted backup in `dir`, as `backup.rs` makes one.
    fn make_backup(key: &BackupKey, dir: &Path, content: &[(&str, &[u8])]) -> String {
        let id = new_backup_id();
        std::fs::create_dir_all(dir.join("dbs/x")).unwrap();
        std::fs::write(dir.join(MARKER), marker(key, &id)).unwrap();
        let scratch = dir.join("scratch");
        for (rel, data) in content {
            std::fs::write(&scratch, data).unwrap();
            encrypt_file(key, &scratch, &dir.join(format!("{rel}{SUFFIX}")), &aad(&id, rel)).unwrap();
        }
        std::fs::remove_file(&scratch).unwrap();
        seal_manifest(key, &id, dir).unwrap();
        id
    }

    #[test]
    fn a_backup_with_files_missing_added_or_from_another_backup_is_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let key = BackupKey::generate();
        let files: [(&str, &[u8]); 3] =
            [("server.sqlite", b"store"), ("dbs/x/games.idx", b"index"), ("dbs/x/games.blob", b"blobs")];
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        make_backup(&key, &a, &files);
        make_backup(&key, &b, &files);
        // As made: 3 files, whole.
        assert_eq!(decrypt_backup(&key, &a, &tmp.path().join("out")).unwrap(), 3);
        assert_eq!(std::fs::read(tmp.path().join("out/dbs/x/games.blob")).unwrap(), b"blobs");
        // A file taken from another backup of the same data: every file is sound, not in this one.
        let spliced = tmp.path().join("spliced");
        copy_tree(&a, &spliced);
        std::fs::copy(b.join("dbs/x/games.idx.enc"), spliced.join("dbs/x/games.idx.enc")).unwrap();
        assert!(decrypt_backup(&key, &spliced, &tmp.path().join("o1")).is_err());
        // A file missing, or one added.
        let missing = tmp.path().join("missing");
        copy_tree(&a, &missing);
        std::fs::remove_file(missing.join("dbs/x/games.blob.enc")).unwrap();
        let err = decrypt_backup(&key, &missing, &tmp.path().join("o2")).unwrap_err();
        assert!(err.to_string().contains("missing"), "{err}");
        let added = tmp.path().join("added");
        copy_tree(&a, &added);
        std::fs::copy(a.join("dbs/x/games.idx.enc"), added.join("dbs/x/extra.enc")).unwrap();
        assert!(decrypt_backup(&key, &added, &tmp.path().join("o3")).is_err());
        // No list at all.
        let bare = tmp.path().join("bare");
        copy_tree(&a, &bare);
        std::fs::remove_file(bare.join(format!("{MANIFEST}{SUFFIX}"))).unwrap();
        assert!(decrypt_backup(&key, &bare, &tmp.path().join("o4")).is_err());
        for o in ["o1", "o2", "o3", "o4"] {
            assert!(!tmp.path().join(o).exists() && !tmp.path().join(format!("{o}.partial")).exists(), "{o}");
        }
        // Another run's leftover isn't merged in.
        std::fs::create_dir_all(tmp.path().join("left.partial")).unwrap();
        assert!(decrypt_backup(&key, &a, &tmp.path().join("left")).is_err());
        assert!(tmp.path().join("left.partial").exists(), "not ours to delete");
    }

    fn copy_tree(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap() {
            let e = e.unwrap();
            let target = to.join(e.file_name());
            if e.file_type().unwrap().is_dir() {
                copy_tree(&e.path(), &target);
            } else {
                std::fs::copy(e.path(), target).unwrap();
            }
        }
    }

    #[test]
    fn keys_are_written_read_and_named() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("backup.key");
        let key = BackupKey::write_new(&path).unwrap();
        assert!(BackupKey::write_new(&path).is_err(), "an existing key is never replaced");
        let read = BackupKey::from_file(&path).unwrap();
        assert_eq!((read.to_text(), read.id()), (key.to_text(), key.id()));
        assert_eq!(key.id().len(), 16);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        for bad in ["", "abc", &"g".repeat(64), &"a".repeat(63)] {
            assert!(BackupKey::from_text(bad).is_err(), "{bad}");
        }
        assert!(!format!("{key:?}").contains(&key.to_text()));
    }
}
