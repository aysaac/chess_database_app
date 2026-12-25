//! A game as ChessBase's cloud takes it (NET-15): [`super::game`]'s
//! inverse, so that games can be sent.
//!
//! The cloud keeps more than a game here holds (medals, training
//! questions, media, notes in several languages…). So a game sent over an
//! earlier version starts from that version's bytes: whatever wasn't
//! changed here goes back exactly as it came, and only what was is written
//! anew. What is written is read again before it's sent ([`body`]): if it
//! isn't the game, nothing goes.

use std::collections::HashMap;

use chess_core::game::{Game, GameResult, Headers, Node, NodeId, Shape, ShapeColor};
use chess_core::pgn::decode_text;
use chess_core::shakmaty::{CastlingMode, Color, EnPassantMode, Move, Position, Role, Square};

use super::game::{self, header, read_with_items};
use super::{Bytes, Out};

const COMMENT: u16 = 0x02;
const COMMENT_BEFORE: u16 = 0x82;
const SYMBOLS: u16 = 0x03;
const SQUARES: u16 = 0x04;
const ARROWS: u16 = 0x05;
/// The web app reads no longer lines, nor more variations of a move.
const MAX_LINE: usize = 2048;
const MAX_VARIATIONS: usize = 127;

/// The body a save sends for `game`, over `old` (the body the cloud has)
/// or as a new game. The error says in words why it can't be sent.
pub fn body(game: &Game, old: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let before = match old {
        Some(b) => {
            let (cloud, items) = read_with_items(b).map_err(|e| e.to_string())?;
            if !cloud.problems.is_empty() {
                return Err(
                    "ChessBase's version has lines that can't be read here, and they would be lost".into()
                );
            }
            Some(Before::new(b, cloud.game, items))
        }
        None => None,
    };
    let mut out = Out::default().sized(&head(&game.headers, plies(game, before.as_ref()), old)?).u32(0);
    out = match &before {
        Some(b) if b.game.start_position() == game.start_position() => out.raw(b.start),
        _ => start(game, out)?,
    };
    let w = Writer { game, before };
    out = w.annotations(NodeId::ROOT, out)?;
    out = w.line(game.root().children.clone(), out, 0)?;
    let again = game::read(&out.0).map_err(|e| e.to_string())?;
    if !again.problems.is_empty() {
        return Err("it can't be written as ChessBase would read it".into());
    }
    differs(game, &again.game).map_or(Ok(out.0), Err)
}

/// What of `a`'s moves and notes `b` hasn't, in words.
fn differs(a: &Game, b: &Game) -> Option<String> {
    let (ours, theirs) = (a.preorder(), b.preorder());
    let place = |g: &Game, id: NodeId| -> Vec<Option<Move>> {
        g.path(id).into_iter().map(|n| g.node(n).mv).collect()
    };
    let notes: HashMap<Vec<Option<Move>>, &Node> =
        theirs.iter().map(|&id| (place(b, id), b.node(id))).collect();
    if ours.len() != theirs.len() || a.start_position() != b.start_position() {
        return Some("ChessBase has no place for some of its moves".into());
    }
    for id in ours {
        let n = a.node(id);
        let at = || format!("the move {}", a.path(id).len());
        let Some(m) = notes.get(&place(a, id)) else {
            return Some(format!("ChessBase has no place for {}", at()));
        };
        let what = if comments(n, id) != comments(m, id) {
            "comment"
        } else if symbols(n) != symbols(m) {
            "symbols"
        } else if shapes(n, true) != shapes(m, true) || shapes(n, false) != shapes(m, false) {
            "arrows or coloured squares"
        } else {
            continue;
        };
        return Some(format!("ChessBase has no place for the {what} of {}", at()));
    }
    None
}

/// Its comments, as ChessBase would give them back: there's one place for
/// one before the first move.
fn comments(n: &Node, id: NodeId) -> (String, String) {
    let plain = |s: &str| s.replace("\r\n", "\n").trim().to_owned();
    let (before, after) = (plain(&n.comment_before), plain(&n.comment_after));
    if id == NodeId::ROOT {
        return (String::new(), format!("{before} {after}").trim().to_owned());
    }
    (before, after)
}

fn symbols(n: &Node) -> Vec<u8> {
    let mut s: Vec<u8> = n.nags.iter().map(|n| n.0).filter(|&n| n != 0).collect();
    s.sort_unstable();
    s
}

fn shapes(n: &Node, arrows: bool) -> Vec<Shape> {
    n.shapes.iter().filter(|s| s.to.is_some() == arrows).cloned().collect()
}

/// The version in the cloud.
struct Before<'a> {
    game: Game,
    /// Its start position's bytes.
    start: &'a [u8],
    items: HashMap<NodeId, Vec<(u16, &'a [u8])>>,
}

impl<'a> Before<'a> {
    fn new(body: &'a [u8], game: Game, all: Vec<game::Item<'a>>) -> Before<'a> {
        let mut items: HashMap<NodeId, Vec<(u16, &[u8])>> = HashMap::new();
        for (node, kind, data) in all {
            items.entry(node).or_default().push((kind, data));
        }
        let mut b = Bytes::new(body);
        // It was read once already.
        let start = (|| {
            b.sized()?;
            b.u32()?;
            let rest = b.left();
            let usual = b.u8()? != 0;
            Ok::<_, crate::NetError>(&rest[..if usual { 1 } else { 1 + 64 + 4 + 2 + 2 + 2 + 1 }])
        })()
        .unwrap_or(&[1]);
        Before { game, start, items }
    }
}

struct Writer<'a> {
    game: &'a Game,
    before: Option<Before<'a>>,
}

impl Writer<'_> {
    /// The node of the version before that is `id`: after the same moves.
    fn was(&self, id: NodeId) -> Option<NodeId> {
        let old = &self.before.as_ref()?.game;
        self.game
            .path(id)
            .into_iter()
            .filter(|&n| n != NodeId::ROOT)
            .try_fold(NodeId::ROOT, |at, n| old.find_child(at, self.game.node(n).mv?))
    }

    /// Moves in a row; `children`: the move that starts it and, after it,
    /// the others that could be played there.
    fn line(&self, mut children: Vec<NodeId>, out: Out, depth: usize) -> Result<Out, String> {
        if depth > 100 {
            return Err("its variations go too deep".into());
        }
        let mut length = 0;
        let mut moves = Out::default();
        while let Some((&main, others)) = children.split_first() {
            length += 1;
            let node = self.game.node(main);
            let (from, to) = squares(node.mv.expect("non-root node has a move"));
            if others.len() > MAX_VARIATIONS {
                return Err("it has more variations of a move than ChessBase takes".into());
            }
            let notes = self.annotations(main, Out::default())?;
            let annotated = notes.0 != [0];
            moves = moves.raw(&[from, to, u8::from(annotated) | u8::from(!others.is_empty()) << 1]);
            if annotated {
                moves = moves.raw(&notes.0);
            }
            if !others.is_empty() {
                moves = moves.raw(&[others.len() as u8]);
                for &v in others {
                    moves = self.line_of(v, moves, depth + 1)?;
                }
            }
            children = node.children.clone();
        }
        Ok(lengthened(length, out)?.raw(&moves.0))
    }

    /// The variation that starts with `first`.
    fn line_of(&self, first: NodeId, out: Out, depth: usize) -> Result<Out, String> {
        self.line(vec![first], out, depth)
    }

    /// A count, and the notes of `id`: those that are as they were in the
    /// cloud's own bytes.
    fn annotations(&self, id: NodeId, out: Out) -> Result<Out, String> {
        let now = self.game.node(id);
        let mut all: Vec<(u16, Vec<u8>)> = Vec::new();
        let old = self.before.as_ref().and_then(|b| {
            let was = self.was(id)?;
            Some((b.game.node(was), b.items.get(&was).map(Vec::as_slice).unwrap_or_default(), was))
        });
        let (mut text, mut marks, mut squares, mut arrows) = (true, true, true, true);
        if let Some((was, items, at)) = old {
            text = comments(now, id) != comments(was, at);
            marks = symbols(now) != symbols(was);
            squares = shapes(now, false) != shapes(was, false);
            arrows = shapes(now, true) != shapes(was, true);
            for &(kind, data) in items {
                let changed = match kind {
                    COMMENT | COMMENT_BEFORE => text,
                    SYMBOLS => marks,
                    SQUARES => squares,
                    ARROWS => arrows,
                    _ => false,
                };
                if !changed {
                    all.push((kind, data.to_vec()));
                }
            }
        }
        if text {
            let old = old.map(|(_, items, _)| items).unwrap_or_default();
            let mut languages: Vec<u8> = old
                .iter()
                .filter(|i| matches!(i.0, COMMENT | COMMENT_BEFORE))
                .filter_map(|i| i.1.get(1).copied())
                .collect();
            languages.dedup();
            if languages.len() > 1 {
                return Err("a comment changed here is in several languages in ChessBase".into());
            }
            let language = languages.first().copied().unwrap_or(0);
            let (before, after) = comments(now, id);
            for (kind, text) in [(COMMENT_BEFORE, before), (COMMENT, after)] {
                if !text.is_empty() {
                    // Plain text.
                    all.push((kind, [&[0, language], text.replace('\n', "\r\n").as_bytes()].concat()));
                }
            }
        }
        if marks && !symbols(now).is_empty() {
            all.push((SYMBOLS, three(&symbols(now))?));
        }
        for (kind, wanted) in [(SQUARES, squares), (ARROWS, arrows)] {
            let shapes = shapes(now, kind == ARROWS);
            if wanted && !shapes.is_empty() {
                let mut data = Vec::new();
                for s in shapes {
                    data.push(colour(s.color)?);
                    data.push(square(s.from) + 1);
                    data.extend(s.to.map(|t| square(t) + 1));
                }
                all.push((kind, data));
            }
        }
        let count = u8::try_from(all.len()).map_err(|_| "a move has too many notes")?;
        let mut out = out.raw(&[count]);
        for (kind, data) in all {
            let size = u16::try_from(data.len() + 6).map_err(|_| "a comment is too long for ChessBase")?;
            out = out.u32(size.into()).raw(&kind.to_be_bytes()).raw(&size.to_be_bytes()).raw(&data);
        }
        Ok(out)
    }
}

/// How many moves a line has: one byte, or two with the first marked.
fn lengthened(n: usize, out: Out) -> Result<Out, String> {
    match n {
        0..=127 => Ok(out.raw(&[n as u8])),
        128..=MAX_LINE => Ok(out.raw(&[(n >> 8) as u8 | 0x80, n as u8])),
        _ => Err("a line is too long for ChessBase".into()),
    }
}

/// ChessBase's squares go up the files.
fn square(s: Square) -> u8 {
    (u32::from(s.file()) * 8 + u32::from(s.rank())) as u8
}

fn squares(m: Move) -> (u8, u8) {
    // Castling is the king's move of two squares.
    let u = m.to_uci(CastlingMode::Standard);
    let (from, to) = match u {
        chess_core::shakmaty::uci::UciMove::Normal { from, to, .. } => (square(from), square(to)),
        _ => (0, 0),
    };
    match m.promotion() {
        Some(role) => {
            let n = match role {
                Role::Knight => 1,
                Role::Bishop => 2,
                Role::Rook => 3,
                _ => 0,
            };
            (from | 0x40, to | n << 6)
        }
        None => (from, to),
    }
}

fn colour(c: ShapeColor) -> Result<u8, String> {
    match c {
        ShapeColor::Green => Ok(2),
        ShapeColor::Yellow => Ok(3),
        ShapeColor::Red => Ok(4),
        _ => Err("ChessBase has only green, yellow and red arrows and squares".into()),
    }
}

/// Symbols in ChessBase's three places: of the move, of the position, and
/// what stands before the move.
fn three(symbols: &[u8]) -> Result<Vec<u8>, String> {
    let mut places = [0u8; 3];
    for &s in symbols {
        let first = match s {
            1..=9 | 22 | 23 => 0,
            140..=145 => 2,
            _ => 1,
        };
        let free = [first, 1, 2, 0].into_iter().find(|&p| places[p] == 0);
        places[free.ok_or("a move has more than three symbols, and ChessBase has places for three")?] = s;
    }
    let used = places.iter().rposition(|&p| p != 0).map_or(0, |p| p + 1);
    Ok(places[..used].to_vec())
}

fn start(game: &Game, out: Out) -> Result<Out, String> {
    let Some(p) = &game.setup else { return Ok(out.raw(&[1])) };
    let mut board = [0u8; 64];
    for (s, piece) in p.board().iter() {
        let role = match piece.role {
            Role::King => 1,
            Role::Queen => 2,
            Role::Knight => 3,
            Role::Bishop => 4,
            Role::Rook => 5,
            Role::Pawn => 6,
        };
        board[usize::from(square(s))] = role | if piece.color == Color::Black { 8 } else { 0 };
    }
    let mut castling = 0;
    for r in p.castles().castling_rights() {
        castling |= match r {
            Square::A1 => 1,
            Square::H1 => 2,
            Square::A8 => 4,
            Square::H8 => 8,
            _ => return Err("ChessBase's cloud has no place for Chess960 castling".into()),
        };
    }
    let passant = p.ep_square(EnPassantMode::Always).map_or(0, |s| u32::from(s.file()) as u8 + 1);
    let number = u16::try_from(p.fullmoves().get()).unwrap_or(1);
    Ok(out
        .raw(&[0])
        .raw(&board)
        .i32(i32::from(p.turn() == Color::Black))
        .raw(&[passant, castling, 0, 0])
        .raw(&number.to_le_bytes())
        .raw(&[0]))
}

/// Names are in the code page the login gives (Windows-1252; its letters
/// are Latin-1's), or in UTF-8 where that hasn't the letters.
fn short_text(s: &str) -> Result<Vec<u8>, String> {
    let s = s.trim();
    let latin: Option<Vec<u8>> =
        s.chars().map(|c| u8::try_from(u32::from(c)).ok().filter(|b| b.is_ascii() || *b >= 0xa0)).collect();
    let bytes = match latin {
        Some(b) if decode_text(&b) == s => b,
        _ => s.as_bytes().to_vec(),
    };
    // Its readers stop at 100 bytes, a player's at 50.
    if bytes.len() > 99 || bytes.contains(&0) {
        return Err(format!("“{s}” is too long for ChessBase"));
    }
    Ok([&[bytes.len() as u8 + 1], &bytes[..], &[0]].concat())
}

fn player(name: &str) -> Result<Vec<u8>, String> {
    let (last, first) = name.split_once(',').unwrap_or((name, ""));
    let (last, first) = (short_text(last)?, short_text(first)?);
    if last.len().max(first.len()) > 51 {
        return Err(format!("“{name}” is too long for ChessBase"));
    }
    Ok([last, first].concat())
}

fn date(text: &str) -> u32 {
    let mut parts = text.split('.').map(|p| p.parse::<u32>().unwrap_or(0));
    let mut part = |max| parts.next().filter(|&n| n <= max).unwrap_or(0);
    let (y, m, d) = (part(9999), part(12), part(31));
    if y == 0 { 0 } else { y << 9 | m << 5 | d }
}

fn eco(code: &str) -> u16 {
    let b = code.as_bytes();
    match b {
        [l @ b'A'..=b'E', t @ b'0'..=b'9', u @ b'0'..=b'9', ..] => {
            (u16::from(l - b'A') * 100 + u16::from(t - b'0') * 10 + u16::from(u - b'0') + 1) << 7
        }
        _ => 0,
    }
}

fn round(text: &str) -> [u8; 2] {
    let (r, s) = text.split_once('.').unwrap_or((text, "0"));
    match (r.parse(), s.parse()) {
        (Ok(r), Ok(s)) => [r, s],
        _ => [0, 0],
    }
}

/// The length of the main line; none if it's what it was in `before`.
fn plies(game: &Game, before: Option<&Before>) -> Option<u16> {
    let n = game.mainline_len();
    let same = before.is_some_and(|b| b.game.mainline_len() == n);
    (!same).then_some(u16::try_from(n).unwrap_or(u16::MAX))
}

/// Puts back into `new`, a game's names from ChessBase, what `here` has
/// that ChessBase has no place for: other tags, the annotator, and a field
/// said here in a way it can't write (round 3.1.2).
pub(super) fn keep_untold(here: &Headers, new: &mut Headers) {
    if new.annotator.is_empty() {
        new.annotator.clone_from(&here.annotator);
    }
    if date(&here.date) == date(&new.date) {
        new.date.clone_from(&here.date);
    }
    if round(&here.round) == round(&new.round) {
        new.round.clone_from(&here.round);
    }
    if eco(&here.eco) == eco(&new.eco) {
        new.eco.clone_from(&here.eco);
    }
    for (name, value) in &here.extra {
        if !new.extra.iter().any(|e| e.0 == *name) {
            new.extra.push((name.clone(), value.clone()));
        }
    }
}

/// The short header, on `old`'s: a field that says there what the game
/// says stays as it is, with all that has no place in a game here.
fn head(h: &Headers, plies: Option<u16>, old: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let bad = |e: crate::NetError| e.to_string();
    let before = match old {
        Some(b) => {
            let bytes = Bytes::new(b).sized().map_err(bad)?.left();
            Some((header(bytes).map_err(bad)?.0, Fields::of(bytes).map_err(bad)?))
        }
        None => None,
    };
    let keep = |same: fn(&Headers, &Headers) -> bool, field: usize, new: Vec<u8>| match &before {
        Some((was, f)) if same(was, h) => f.0[field].to_vec(),
        _ => new,
    };
    let elo = |n: Option<u16>| n.unwrap_or(0).to_le_bytes().to_vec();
    let result = match h.result {
        GameResult::BlackWins => 0,
        GameResult::Draw => 1,
        GameResult::WhiteWins => 2,
        GameResult::Unknown => 3,
    };
    let kept = |field: usize, new: Vec<u8>| before.as_ref().map_or(new, |(_, f)| f.0[field].to_vec());
    let parts = [
        [&1u16.to_le_bytes()[..], &[0; 4]].concat(),
        keep(|a, b| a.white == b.white, 1, player(&h.white)?),
        keep(|a, b| a.black == b.black, 2, player(&h.black)?),
        keep(|a, b| a.site == b.site, 3, short_text(&h.site)?),
        keep(|a, b| a.event == b.event, 4, short_text(&h.event)?),
        kept(5, vec![0; 12]),
        keep(|a, b| a.white_elo == b.white_elo, 6, elo(h.white_elo)),
        keep(|a, b| a.black_elo == b.black_elo, 7, elo(h.black_elo)),
        keep(|a, b| a.result == b.result, 8, vec![result, 0, 0]),
        keep(|a, b| a.date == b.date, 9, date(&h.date).to_le_bytes().to_vec()),
        match plies {
            Some(n) => n.to_le_bytes().to_vec(),
            None => kept(10, vec![0; 2]),
        },
        keep(|a, b| a.round == b.round, 11, round(&h.round).to_vec()),
        kept(12, vec![0; 8]),
        keep(|a, b| a.eco == b.eco, 13, eco(&h.eco).to_le_bytes().to_vec()),
        kept(14, vec![0; 2]),
    ];
    Ok(parts.concat())
}

/// A short header cut into its fields; the last has whatever follows.
struct Fields<'a>([&'a [u8]; 15]);

impl<'a> Fields<'a> {
    fn of(bytes: &'a [u8]) -> Result<Fields<'a>, crate::NetError> {
        let mut b = Bytes::new(bytes);
        let texts = |b: &mut Bytes<'a>, n: usize| -> Result<&'a [u8], crate::NetError> {
            let all = b.left();
            for _ in 0..n {
                let size = usize::from(b.u8()?);
                b.take(size)?;
            }
            Ok(&all[..all.len() - b.left().len()])
        };
        Ok(Fields([
            b.take(6)?,
            texts(&mut b, 2)?,
            texts(&mut b, 2)?,
            texts(&mut b, 1)?,
            texts(&mut b, 1)?,
            b.take(12)?,
            b.take(2)?,
            b.take(2)?,
            b.take(3)?,
            b.take(4)?,
            b.take(2)?,
            b.take(2)?,
            b.take(8)?,
            b.take(2)?,
            b.left(),
        ]))
    }
}
