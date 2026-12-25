//! A game as ChessBase's cloud sends it: a short header, then the moves
//! with variations and annotations (`docs/chessbase-cloud.md`).

use chess_core::game::{Game, GameResult, Headers, NodeId};
use chess_core::pgn::decode_text;
use chess_core::position::find_move;
use chess_core::shakmaty::{Chess, File, Position, Rank, Role, Square};
use chess_db::cb::annotations::apply_to_nodes;

use super::{Bytes, changed};
use crate::NetError;

/// Variations inside variations: no real game comes near it.
const MAX_DEPTH: usize = 200;
/// The kind of list entry that is a game.
const GAME_ENTRY: u16 = 1;
const DELETED: u16 = 1;

/// What a cloud entry holds.
#[derive(Debug)]
pub struct CloudGame {
    pub game: Game,
    /// Lines cut short, in words.
    pub problems: Vec<String>,
}

/// A name or a place: a length with the closing zero in it, then the text.
fn short_text(b: &mut Bytes) -> Result<String, NetError> {
    let n = usize::from(b.u8()?);
    let bytes = b.take(n)?;
    let end = bytes.iter().position(|&c| c == 0).unwrap_or(n);
    Ok(decode_text(&bytes[..end]).trim().to_owned())
}

fn player(b: &mut Bytes) -> Result<String, NetError> {
    let (last, first) = (short_text(b)?, short_text(b)?);
    Ok(match (last.is_empty(), first.is_empty()) {
        (false, false) => format!("{last}, {first}"),
        (false, true) => last,
        _ => first,
    })
}

fn date(n: u32) -> String {
    let (y, m, d) = (n >> 9, n >> 5 & 15, n & 31);
    if y == 0 || y > 9999 {
        return String::new();
    }
    let part = |n: u32| if n == 0 { "??".to_owned() } else { format!("{n:02}") };
    format!("{y:04}.{}.{}", part(m), part(d))
}

fn eco(n: u16) -> String {
    match n >> 7 {
        n @ 1..=500 => {
            let n = n - 1;
            format!("{}{:02}", char::from(b'A' + (n / 100) as u8), n % 100)
        }
        _ => String::new(),
    }
}

/// The header's fields and its flags.
pub(super) fn header(bytes: &[u8]) -> Result<(Headers, u16), NetError> {
    let mut b = Bytes::new(bytes);
    let mut h = Headers::default();
    let kind = b.u16()?;
    if kind != GAME_ENTRY {
        return Err(changed(format!("it isn't a game but an entry of kind {kind}")));
    }
    b.u32()?; // its number
    h.white = player(&mut b)?;
    h.black = player(&mut b)?;
    h.site = short_text(&mut b)?;
    h.event = short_text(&mut b)?;
    b.take(12)?; // the event's date, kind, nation, category, flags, rounds
    let elo = |n: u16| (1..=4000).contains(&n).then_some(n);
    h.white_elo = elo(b.u16()?);
    h.black_elo = elo(b.u16()?);
    h.result = match b.take(3)?[0] {
        0 => GameResult::BlackWins,
        1 => GameResult::Draw,
        2 => GameResult::WhiteWins,
        _ => GameResult::Unknown, // a line, or unfinished
    };
    h.date = date(b.u32()?);
    b.u16()?; // plies
    h.round = match (b.u8()?, b.u8()?) {
        (0, _) => String::new(),
        (r, 0) => r.to_string(),
        (r, s) => format!("{r}.{s}"),
    };
    b.take(8)?; // what annotations it has
    h.eco = eco(b.u16()?);
    let flags = b.u16()?;
    Ok((h, flags))
}

/// Whether the header is of a game marked as deleted.
pub(super) fn is_deleted(bytes: &[u8]) -> Result<bool, NetError> {
    Ok(header(bytes)?.1 & DELETED != 0)
}

/// What tells the content of a game: its body without the number it has in
/// the database, which changes when the database is reorganised.
pub(super) fn content(body: &[u8]) -> Vec<u8> {
    numberless(body, 4)
}

/// A header at `at`, and what follows it, without the game's number.
pub(super) fn numberless(bytes: &[u8], at: usize) -> Vec<u8> {
    let mut out = bytes.to_vec();
    if let Some(number) = out.get_mut(at + 2..at + 6) {
        number.fill(0);
    }
    out
}

fn square(n: u8) -> Square {
    Square::from_coords(File::new(u32::from(n >> 3 & 7)), Rank::new(u32::from(n & 7)))
}

/// A set-up position: 64 squares, the side to move, en passant, castling
/// and the move number.
fn setup(b: &mut Bytes) -> Result<Option<Chess>, NetError> {
    let board = b.take(64)?;
    let black = b.i32()? != 0;
    let en_passant = b.u8()?; // the file from 1, 0 for none
    let castling = b.u8()?;
    b.u16()?;
    let number = b.u16()?.max(1);
    if b.u8()? != 0 {
        return Ok(None); // the usual start position after all
    }
    let mut fen = String::new();
    for rank in (0..8).rev() {
        let mut empty = 0;
        for file in 0..8 {
            let letter = match board[file * 8 + rank] & 7 {
                1 => 'K',
                2 => 'Q',
                3 => 'N',
                4 => 'B',
                5 => 'R',
                6 => 'P',
                _ => {
                    empty += 1;
                    continue;
                }
            };
            if empty > 0 {
                fen.push_str(&empty.to_string());
                empty = 0;
            }
            fen.push(if board[file * 8 + rank] & 8 != 0 { letter.to_ascii_lowercase() } else { letter });
        }
        if empty > 0 {
            fen.push_str(&empty.to_string());
        }
        if rank > 0 {
            fen.push('/');
        }
    }
    let rights: String = [(2, 'K'), (1, 'Q'), (8, 'k'), (4, 'q')]
        .iter()
        .filter(|r| castling & r.0 != 0)
        .map(|r| r.1)
        .collect();
    let rights = if rights.is_empty() { "-".to_owned() } else { rights };
    let ep = match en_passant {
        f @ 1..=8 => format!("{}{}", char::from(b'a' + f - 1), if black { 3 } else { 6 }),
        _ => "-".to_owned(),
    };
    let fen = format!("{fen} {} {rights} {ep} 0 {number}", if black { 'b' } else { 'w' });
    chess_core::position::from_fen(&fen).map(Some).map_err(|e| changed(e.to_string()))
}

/// An annotation as it came: where, its type and its data.
pub(super) type Item<'a> = (NodeId, u16, &'a [u8]);

struct Moves<'a, 'b> {
    b: &'b mut Bytes<'a>,
    game: Game,
    items: Vec<Item<'a>>,
    problems: Vec<String>,
}

impl<'a> Moves<'a, '_> {
    fn annotations(&mut self, node: Option<NodeId>) -> Result<(), NetError> {
        for _ in 0..self.b.u8()? {
            let mut a = self.b.sized_with_itself()?;
            let kind = a.u16()?.swap_bytes();
            a.u16()?; // the size again
            if let Some(node) = node {
                self.items.push((node, kind, a.left()));
            }
        }
        Ok(())
    }

    /// A line from `at` on; after a move that can't be played the rest of
    /// it is read (`None`) but not kept.
    fn line(&mut self, mut at: Option<(NodeId, Chess)>, depth: usize) -> Result<(), NetError> {
        if depth > MAX_DEPTH {
            return Err(changed("variations go too deep"));
        }
        let n = match self.b.u8()? {
            hi if hi & 0x80 != 0 => u32::from(hi & 0x7f) << 8 | u32::from(self.b.u8()?),
            n => u32::from(n),
        };
        for _ in 0..n {
            let (from, to, flags) = (self.b.u8()?, self.b.u8()?, self.b.u8()?);
            let before = at.clone();
            at = match at {
                Some((node, position)) => self.play(node, position, from, to),
                None => None,
            };
            if flags & 1 != 0 {
                self.annotations(at.as_ref().map(|a| a.0))?;
            }
            if flags & 2 != 0 {
                for _ in 0..self.b.u8()? {
                    self.line(before.clone(), depth + 1)?;
                }
            }
        }
        Ok(())
    }

    fn play(&mut self, node: NodeId, mut position: Chess, from: u8, to: u8) -> Option<(NodeId, Chess)> {
        let promotion = (from & 0x40 != 0).then_some(match to >> 6 {
            0 => Role::Queen,
            1 => Role::Knight,
            2 => Role::Bishop,
            _ => Role::Rook,
        });
        match find_move(&position, square(from), square(to), promotion) {
            Some(mv) => {
                position.play_unchecked(mv);
                Some((self.game.add_child(node, mv), position))
            }
            None => {
                let line = if self.game.variation_start(node).is_some() { "A variation" } else { "A line" };
                let what = if (from, to) == (0, 0) {
                    "a null move, which can't be imported yet".to_owned()
                } else {
                    format!("{}{}, which can't be played", square(from), square(to))
                };
                let plies = self.game.path(node).len();
                self.problems.push(format!("{line} stops after {plies} half-moves at {what}."));
                None
            }
        }
    }
}

impl<'a> Bytes<'a> {
    /// A part whose length counts itself.
    fn sized_with_itself(&mut self) -> Result<Bytes<'a>, NetError> {
        // The length is 4 bytes, but only 2 of them are counted.
        let n = (self.u32()? as usize).checked_sub(2).filter(|n| *n >= 4);
        Ok(Bytes::new(self.take(n.ok_or_else(|| changed("an annotation's size is wrong"))?)?))
    }
}

/// Reads a game's body: everything after the database's id and its number.
pub fn read(body: &[u8]) -> Result<CloudGame, NetError> {
    Ok(read_with_items(body)?.0)
}

/// The same with every annotation as it came, also those the game can't
/// hold.
pub(super) fn read_with_items<'a>(body: &'a [u8]) -> Result<(CloudGame, Vec<Item<'a>>), NetError> {
    let mut b = Bytes::new(body);
    let (headers, _) = header(b.sized()?.left())?;
    b.u32()?;
    let start = if b.u8()? != 0 { None } else { setup(&mut b)? };
    let mut m = Moves { b: &mut b, game: Game::new(headers, start), items: Vec::new(), problems: Vec::new() };
    m.annotations(Some(NodeId::ROOT))?;
    let position = m.game.start_position();
    m.line(Some((NodeId::ROOT, position)), 0)?;
    let Moves { mut game, items, problems, .. } = m;
    let known = |&(node, kind, data): &Item<'a>| {
        // Before the first move there's one place for a comment.
        let kind = if node == NodeId::ROOT && kind == 0x82 { 0x02 } else { kind };
        Some((node, u8::try_from(kind).ok()?, data))
    };
    apply_to_nodes(&mut game, &items.iter().filter_map(known).collect::<Vec<_>>());
    Ok((CloudGame { game, problems }, items))
}
