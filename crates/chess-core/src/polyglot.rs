//! Polyglot opening books (IO-06, `.bin`): the format, looking a position
//! up and writing.
//!
//! A book is 16-byte big-endian entries sorted by position key: key (u64),
//! move (u16), weight (u16) and learn (u32). There is no header. A move
//! packs, from bit 0 up in threes, the target file and rank, the origin file
//! and rank and the promotion piece (1 knight … 4 queen); castling is the
//! king taking its own rook. Format and test positions:
//! <http://hgm.nubati.net/book_format.html>.

use std::io::{self, Read, Seek, SeekFrom, Write};

use shakmaty::zobrist::Zobrist64;
use shakmaty::{Chess, EnPassantMode, Move, Position, Role, Square};

use crate::position::find_move;

/// Bytes of one entry.
pub const ENTRY: usize = 16;
/// Entries read for one position at most: no position has more legal moves
/// than 218, so a file with more isn't a sane book.
const MAX_MOVES: usize = 256;
/// Entries [`Book::open`] looks at to tell a book from another file.
const SAMPLES: u64 = 256;

/// One entry of a book.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Entry {
    pub key: u64,
    /// The packed move ([`encode_move`]).
    pub mv: u16,
    pub weight: u16,
    /// Used by engines that learn; 0 in most books.
    pub learn: u32,
}

impl Entry {
    pub fn to_bytes(self) -> [u8; ENTRY] {
        let mut b = [0; ENTRY];
        b[..8].copy_from_slice(&self.key.to_be_bytes());
        b[8..10].copy_from_slice(&self.mv.to_be_bytes());
        b[10..12].copy_from_slice(&self.weight.to_be_bytes());
        b[12..].copy_from_slice(&self.learn.to_be_bytes());
        b
    }

    pub fn from_bytes(b: &[u8; ENTRY]) -> Entry {
        let n = u128::from_be_bytes(*b);
        Entry { key: (n >> 64) as u64, mv: (n >> 48) as u16, weight: (n >> 32) as u16, learn: n as u32 }
    }
}

/// The key of a position in a book. Not [`crate::position::hash`]: Polyglot
/// counts en passant whenever a pawn stands next to the one that just moved
/// two squares, even if it's pinned and can't take, while the app's own hash
/// counts it only when the capture is legal. They differ only there.
pub fn key(pos: &Chess) -> u64 {
    pos.zobrist_hash::<Zobrist64>(EnPassantMode::PseudoLegal).0
}

/// A move as books pack it.
pub fn encode_move(m: Move) -> Option<u16> {
    // `to` of a castling move is the rook's square, as Polyglot has it.
    let (from, to) = (u16::from(m.from()?), u16::from(m.to()));
    let promotion = match m.promotion() {
        Some(Role::Knight) => 1,
        Some(Role::Bishop) => 2,
        Some(Role::Rook) => 3,
        Some(Role::Queen) => 4,
        _ => 0,
    };
    Some(promotion << 12 | from << 6 | to)
}

/// The legal move of `pos` that `mv` packs, if there is one. Castling is
/// also accepted as the king's own two squares, which some tools write.
pub fn decode_move(pos: &Chess, mv: u16) -> Option<Move> {
    let square = |n: u16| Square::new(u32::from(n & 63));
    let promotion = match mv >> 12 {
        0 => None,
        1 => Some(Role::Knight),
        2 => Some(Role::Bishop),
        3 => Some(Role::Rook),
        4 => Some(Role::Queen),
        _ => return None,
    };
    find_move(pos, square(mv >> 6), square(mv), promotion)
}

/// A book's move for a position.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BookMove {
    pub mv: Move,
    /// How often to play it, against the weights of the position's others;
    /// 0 is a move to know but not to play.
    pub weight: u32,
    pub learn: u32,
}

/// A book being read. Nothing is kept in memory: a lookup is a binary
/// search in the file.
pub struct Book<R> {
    file: R,
    entries: u64,
}

impl<R: Read + Seek> Book<R> {
    /// Opens a book. Fails with `InvalidData`, saying why, when the file
    /// can't be one: not whole entries, none, or not sorted by key (checked
    /// on a sample).
    pub fn open(mut file: R) -> io::Result<Book<R>> {
        let bad = |why: &str| Err(io::Error::new(io::ErrorKind::InvalidData, why));
        let len = file.seek(SeekFrom::End(0))?;
        if len == 0 {
            return bad("the file is empty");
        }
        if !len.is_multiple_of(ENTRY as u64) {
            return bad("it isn't a Polyglot book");
        }
        let mut book = Book { file, entries: len / ENTRY as u64 };
        let samples = book.entries.min(SAMPLES);
        let mut last = 0;
        for i in 0..samples {
            let key = book.entry(i * book.entries / samples)?.key;
            if key < last {
                return bad("it isn't a Polyglot book (its positions aren't in order)");
            }
            last = key;
        }
        Ok(book)
    }

    /// Entries in the book: a move of a position each.
    pub fn len(&self) -> u64 {
        self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries == 0
    }

    fn entry(&mut self, index: u64) -> io::Result<Entry> {
        self.file.seek(SeekFrom::Start(index * ENTRY as u64))?;
        let mut b = [0; ENTRY];
        self.file.read_exact(&mut b)?;
        Ok(Entry::from_bytes(&b))
    }

    /// The entries of a position key, as the file has them.
    pub fn entries(&mut self, key: u64) -> io::Result<Vec<Entry>> {
        let (mut from, mut to) = (0, self.entries);
        while from < to {
            let mid = from + (to - from) / 2;
            if self.entry(mid)?.key < key {
                from = mid + 1;
            } else {
                to = mid;
            }
        }
        let mut found = Vec::new();
        while from < self.entries && found.len() < MAX_MOVES {
            let e = self.entry(from)?;
            if e.key != key {
                break;
            }
            found.push(e);
            from += 1;
        }
        Ok(found)
    }

    /// The book's moves for `pos`, the heaviest first. Entries that aren't a
    /// legal move there are left out, and a move listed twice counts once,
    /// with both weights.
    pub fn moves(&mut self, pos: &Chess) -> io::Result<Vec<BookMove>> {
        let mut moves: Vec<BookMove> = Vec::new();
        for e in self.entries(key(pos))? {
            let Some(mv) = decode_move(pos, e.mv) else { continue };
            match moves.iter_mut().find(|m| m.mv == mv) {
                Some(m) => m.weight += u32::from(e.weight),
                None => moves.push(BookMove { mv, weight: u32::from(e.weight), learn: e.learn }),
            }
        }
        moves.sort_by_key(|m| std::cmp::Reverse(m.weight));
        Ok(moves)
    }
}

/// Writes one position's moves, the heaviest first, scaling weights down
/// together when the largest doesn't fit 16 bits (a move keeps at least 1).
/// A book needs its positions written in ascending key order.
pub fn write_position(out: &mut impl Write, key: u64, moves: &mut [(u16, u64)]) -> io::Result<()> {
    moves.sort_unstable_by_key(|&(mv, weight)| (std::cmp::Reverse(weight), mv));
    let most = moves.first().map_or(0, |m| m.1);
    let limit = u64::from(u16::MAX);
    for &mut (mv, weight) in moves {
        let scaled = if most <= limit {
            weight
        } else {
            let scaled = (u128::from(weight) * u128::from(limit) / u128::from(most)) as u64;
            scaled.max(u64::from(weight > 0))
        };
        out.write_all(&Entry { key, mv, weight: scaled as u16, learn: 0 }.to_bytes())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::io::Cursor;

    use proptest::prelude::*;

    use super::*;
    use crate::notation::uci;
    use crate::position::{from_fen, hash, parse_uci};

    /// The test positions published with the format.
    #[test]
    fn keys_match_the_published_ones() {
        for (fen, expected) in [
            ("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1", 0x463b96181691fc9c),
            ("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1", 0x823c9b50fd114196),
            ("rnbqkbnr/ppp1pppp/8/3p4/4P3/8/PPPP1PPP/RNBQKBNR w KQkq d6 0 2", 0x0756b94461c50fb0),
            ("rnbqkbnr/ppp1pppp/8/3pP3/8/8/PPPP1PPP/RNBQKBNR b KQkq - 0 2", 0x662fafb965db29d4),
            ("rnbqkbnr/ppp1p1pp/8/3pPp2/8/8/PPPP1PPP/RNBQKBNR w KQkq f6 0 3", 0x22a48b5a8e47ff78),
            ("rnbqkbnr/ppp1p1pp/8/3pPp2/8/8/PPPPKPPP/RNBQ1BNR b kq - 0 3", 0x652a607ca3f242c1),
            ("rnbq1bnr/ppp1pkpp/8/3pPp2/8/8/PPPPKPPP/RNBQ1BNR w - - 0 4", 0x00fdd303c946bdd9),
            ("rnbqkbnr/p1pppppp/8/8/PpP4P/8/1P1PPPP1/RNBQKBNR b KQkq c3 0 3", 0x3c8123ea7b067637),
            ("rnbqkbnr/p1pppppp/8/8/P6P/R1p5/1P1PPPP1/1NBQKBNR b Kkq - 0 4", 0x5c3f9b829b279560),
        ] {
            let pos = from_fen(fen).unwrap();
            assert_eq!(key(&pos), expected, "{fen}");
            // None of them has a pinned en passant pawn: CORE-04's hash agrees.
            assert_eq!(hash(&pos), expected, "{fen}");
        }
    }

    #[test]
    fn a_pinned_en_passant_pawn_counts_in_the_key() {
        // exd6 would open the fifth rank to the rook, so it isn't legal.
        let with = from_fen("8/8/8/K2pP2r/8/8/8/7k w - d6 0 2").unwrap();
        let without = from_fen("8/8/8/K2pP2r/8/8/8/7k w - - 0 2").unwrap();
        assert!(parse_uci(&with, "e5d6").is_none());
        assert_ne!(key(&with), key(&without));
        assert_eq!(key(&without), hash(&without));
        assert_eq!(hash(&with), hash(&without));
    }

    #[test]
    fn moves_are_packed_as_published() {
        let start = Chess::default();
        let e2e4 = parse_uci(&start, "e2e4").unwrap();
        // e4 = file 4, rank 3; e2 = file 4, rank 1.
        assert_eq!(encode_move(e2e4), Some(1 << 9 | 4 << 6 | 3 << 3 | 4));
        assert_eq!(decode_move(&start, encode_move(e2e4).unwrap()), Some(e2e4));

        let pos = from_fen("r3k2r/1P6/8/8/8/8/8/R3K2R w KQkq - 0 1").unwrap();
        // Castling: the king (e1 = 4) takes its rook (h1 = 7, a1 = 0).
        let (short, long) = (parse_uci(&pos, "e1g1").unwrap(), parse_uci(&pos, "e1c1").unwrap());
        assert_eq!(encode_move(short), Some(4 << 6 | 7));
        assert_eq!(encode_move(long), Some(4 << 6));
        assert_eq!(decode_move(&pos, 4 << 6 | 7), Some(short));
        assert_eq!(decode_move(&pos, 4 << 6), Some(long));
        assert_eq!(decode_move(&pos, 4 << 6 | 6), Some(short), "written as e1g1");
        // b7 = 49, a8 = 56, b8 = 57.
        for (piece, code) in [("n", 1), ("b", 2), ("r", 3), ("q", 4)] {
            let m = parse_uci(&pos, &format!("b7a8{piece}")).unwrap();
            assert_eq!(encode_move(m), Some(code << 12 | 49 << 6 | 56));
            assert_eq!(decode_move(&pos, code << 12 | 49 << 6 | 56), Some(m));
        }
        // Not legal: no promotion piece, a bad one, another side's move.
        assert_eq!(decode_move(&pos, 49 << 6 | 57), None);
        assert_eq!(decode_move(&pos, 5 << 12 | 49 << 6 | 57), None);
        assert_eq!(decode_move(&pos, 60 << 6 | 63), None);
        // A rook going e1-h1 isn't castling.
        let rook = from_fen("3k4/8/8/8/8/8/K7/4R3 w - - 0 1").unwrap();
        assert_eq!(uci(decode_move(&rook, 4 << 6 | 7).unwrap()), "e1h1");
    }

    fn book(entries: &[Entry]) -> io::Result<Book<Cursor<Vec<u8>>>> {
        Book::open(Cursor::new(entries.iter().flat_map(|e| e.to_bytes()).collect()))
    }

    #[test]
    fn looks_a_position_up() {
        let start = Chess::default();
        let mv = |u: &str| encode_move(parse_uci(&start, u).unwrap()).unwrap();
        let k = key(&start);
        let e = |key, mv, weight| Entry { key, mv, weight, learn: 7 };
        let mut b = book(&[
            e(1, 5, 1),
            e(k, mv("d2d4"), 3),
            e(k, mv("e2e4"), 9),
            e(k, 63 << 6, 50), // not a legal move
            e(k, mv("d2d4"), 2),
            e(k, mv("a2a3"), 0),
            e(u64::MAX, 5, 1),
        ])
        .unwrap();
        assert_eq!(b.len(), 7);
        let moves = b.moves(&start).unwrap();
        let found: Vec<_> = moves.iter().map(|m| (uci(m.mv), m.weight, m.learn)).collect();
        assert_eq!(found, [("e2e4".into(), 9, 7), ("d2d4".into(), 5, 7), ("a2a3".into(), 0, 7)]);
        // The first and last keys, and ones before, between and after.
        assert_eq!(b.entries(1).unwrap().len(), 1);
        assert_eq!(b.entries(u64::MAX).unwrap().len(), 1);
        assert!(b.entries(0).unwrap().is_empty());
        assert!(b.entries(k + 1).unwrap().is_empty());
    }

    #[test]
    fn other_files_are_refused() {
        let err = |bytes: &[u8]| Book::open(Cursor::new(bytes.to_vec())).err().unwrap().to_string();
        assert!(err(b"").contains("empty"));
        assert!(err(b"[Event \"x\"]").contains("isn't a Polyglot book"));
        let text = b"1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. Ba4 Nf6 5. O-O ";
        assert_eq!(text.len() % ENTRY, 0);
        assert!(err(text).contains("in order"));
    }

    #[test]
    fn large_weights_are_scaled_together() {
        let mut out = Vec::new();
        write_position(&mut out, 1, &mut [(10, 1), (11, 200_000), (12, 100_000), (13, 0)]).unwrap();
        let entries = book_entries(&out);
        let weights: Vec<_> = entries.iter().map(|e| (e.mv, e.weight)).collect();
        assert_eq!(weights, [(11, 65535), (12, 32767), (10, 1), (13, 0)]);
    }

    fn book_entries(bytes: &[u8]) -> Vec<Entry> {
        bytes.as_chunks::<ENTRY>().0.iter().map(Entry::from_bytes).collect()
    }

    proptest! {
        #[test]
        fn entries_round_trip(key: u64, mv: u16, weight: u16, learn: u32) {
            let e = Entry { key, mv, weight, learn };
            prop_assert_eq!(Entry::from_bytes(&e.to_bytes()), e);
        }

        /// Random games written as a book and read back: every position has
        /// its moves with their weights.
        #[test]
        fn books_round_trip(games in prop::collection::vec(prop::collection::vec((0usize..256, 1u64..400), 1..60), 1..8)) {
            let mut wanted: BTreeMap<u64, (Chess, BTreeMap<u16, u64>)> = BTreeMap::new();
            for game in games {
                let mut pos = Chess::default();
                for (pick, weight) in game {
                    let legal = pos.legal_moves();
                    if legal.is_empty() {
                        break;
                    }
                    let m = legal[pick % legal.len()];
                    let mv = encode_move(m).unwrap();
                    prop_assert_eq!(decode_move(&pos, mv), Some(m));
                    let at = wanted.entry(key(&pos)).or_insert_with(|| (pos.clone(), BTreeMap::new()));
                    *at.1.entry(mv).or_default() += weight;
                    pos.play_unchecked(m);
                }
            }
            let mut out = Vec::new();
            for (&key, (_, moves)) in &wanted {
                write_position(&mut out, key, &mut moves.iter().map(|(&m, &w)| (m, w)).collect::<Vec<_>>()).unwrap();
            }
            let mut book = Book::open(Cursor::new(out)).unwrap();
            for (pos, moves) in wanted.values() {
                let found = book.moves(pos).unwrap();
                prop_assert!(found.is_sorted_by(|a, b| a.weight >= b.weight));
                let found: BTreeMap<u16, u64> =
                    found.iter().map(|m| (encode_move(m.mv).unwrap(), u64::from(m.weight))).collect();
                prop_assert_eq!(&found, moves);
            }
        }
    }
}
