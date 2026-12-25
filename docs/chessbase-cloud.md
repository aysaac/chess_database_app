# ChessBase cloud databases

NET-15 (`chess_net::chessbase`) reads the cloud over way B, below. Sources: the cache ChessBase 16 left in the user's Windows VM, the
public script of the My Games web app (`mygames.chessbase.com/all-classes.js`)
ChessBase's help pages, and a read-only test against the server.

## Ways in

| | How | Gets | State |
|---|---|---|---|
| A | Read the local cache | Games ChessBase has already downloaded | Format decoded, below; not used |
| B | Talk to the cloud server | Everything, live, both ways | Reading built and in the app: NET-15. Writing too, only when the user asks |
| C | The user exports PGN, or copies to a `.cbh` | What they export | Works today with IO-01 / IO-03 |

## A. The local cache

`Documents\ChessBase\Cloud\<account>\<database>.*`. ChessBase downloads headers
when a list is shown and moves when a game is opened. "Cache Cloud Database"
(right-click) downloads every game. So a cache can lack moves: in the sample,
132 games in 8 databases have headers and 14 have moves.

| File | Holds |
|---|---|
| `.cbcloud` | Index: 6588-byte header (u32 version 2, header size, record size 224), then one record per game. Little-endian |
| `.cbclhdr` | Players, event, site, date, ratings, result, ECO; a repertoire line's name |
| `.cbclatt` | Source, annotator, federations and similar |
| `.cbclmov` | Moves, variations and annotations |
| `.ini` | View settings only |

Index record: u32 size (84); u64 offsets into hdr, att, mov (at 4, 12, 20);
u32 flags (28; bit 3 = moves cached); u32 game index (32); u32 sizes of hdr,
att, mov (36, 40, 44); FILETIMEs from 48. The rest is unread. It contains stale
memory (another database's name), so don't trust it.

A data record is u32 BE size, u32 0, then `size` bytes. The next one starts at
offset + 8 + size. Records end in filler (0x77, 0x88 or 0x99). Move records are
in the order they were opened, so always go through the index.

Move record body, nothing obfuscated:

- u32 0, then u8 1 for the normal start position (else a set-up position),
  then the annotations before move 1.
- **Line:** length as u8, or two bytes `0x80|hi, lo` from 128 up; then moves.
- **Move:** from, to, flags. Squares are `file*8 + rank` (a1=0, b1=8), as in
  `.cbg`. Castling is the king's move. Flag 1: annotations follow. Flag 2:
  variations follow (u8 count, then lines), replacing this move. Promotion:
  bit 6 of `from` set, piece = 2 + (`to` >> 6), where 2 is the queen.
- **Annotations:** u8 count, then each: u32 LE size, u16 BE type, u16 BE size,
  data (size - 6). Types seen are `.cba`'s: 0x02 and 0x82 comments, 0x03
  symbols, 0x05 arrows, plus 0x22 and 0x26, not decoded.

Checked: all 14 cached games decode to the end, 19,196 moves including
variations, every one legal; the index agrees with the files for all 132 games.
Set-up positions (64 bytes by square, piece 1-6 for K Q N B R P, +8 for Black;
i32 side; u8 en passant file from 1; u8 castling, 1 Q, 2 K, 4 q, 8 k; 2 bytes;
u16 move number; u8 1 if it's the usual position after all) were checked on 5
games from the server. Underpromotion is from the web app's reader, no sample.
A null move is `0, 0`.

## B. The server

Tested on 2026-12-23 with the user's account, read-only: log in, list the
databases (10, 356 games), load one game. Its moves were byte for byte the ones
in the local cache. Later that day the app's own client loaded all 347 games
not marked as deleted, with header batches. Writing (below) was tried on
2026-12-24, only in databases made for it; sharing is untested.

- **Login:** a form POST to `https://users.chessbase.com` (`cmd=chk`), with the
  name and password in base64 and a `key` computed from the name. It returns
  JSON with a token. The password isn't needed after that: the WebSocket takes
  the token with an empty password.
- **Socket:** `wss://cloudserver.chessbase.com:6008`, binary messages. The
  handshake gets no reply without an `Origin` header; any value does.
- **Frame:** big-endian i16 type, i32 value, i32 sender, i16 subtype, i32
  receiver (1 = server). Then the payload: u32 length and data, little-endian.
- **After logon, each message sent also needs** an i32 sequence number (from 1)
  between the header and the payload, and an i16 checksum at the end:
  `sum(byte[i] + i) % 32767` over the data. Both big-endian. Without them the
  server silently ignores the message. The logon itself has neither.
- **Order:** send logon 7002; receive 7004 (our id) and 7013 (session bound);
  then requests are answered.

| Request (type 7400) | Reply |
|---|---|
| 1600 list databases | 1601: name, title, owner, game count, id; quota |
| 1602 headers: u32 count, then per game u32 20, u64 database, u32 number, u64 0 | 1603 in bunches, each confirmed with 1615; an empty one (bunch 0) ends them |
| 1604 load game (database id, game number) | 1605: compact header, then moves as in `.cbclmov` |

Messages that change something. `Request` has only the first two:

| Message (type 7400) | Answer |
|---|---|
| 1616 create database: string name, i32 code page (1252), 16-byte client id | 1617: i32 result (0 made, -1 the name exists, -2 no space, -3 too many databases), u64 id, string name |
| 1606 save game: u64 database, i32 number (0: a new game, else over that one), 16-byte client id, u64 0, compact header, i32 0, moves | 1613: u64 database, i32 (0 seen). Saves sent before it comes are stored in any order. Clients with the database open get a notice: 1608 games changed, 1609 games added |
| 1628 save many games | 1629 |
| 1620 mark games as deleted, 1621 reorganise, 1618 delete database, 1623 copy games between databases | 1622, 1619, 1625 for the last three |

The list of databases (1601) has the account's rights in each, i32 flags after
the id (u64), a time (u64) and a date (u32): shared 1, may view `0x20000`, load
`0x40000`, save `0x80000`, administer `0x100000`, owns it `0x200000`.

- **Compact header** (sized): u16 kind, u32 number; White, Black (last, first
  each), site, event as u8 length with a closing zero; 12 bytes; u16 Elo twice;
  result (0 Black, 1 draw, 2 White, 3 a line) in 3 bytes; u32 date
  (`y<<9 | m<<5 | d`); u16 plies; u8 round, u8 subround; 8 bytes; u16 ECO
  (`(index + 1) << 7`); u16 flags (bit 0 deleted). No source or annotator.
- **Change stamp:** a u64 after each header in a 1603. The games of the cache
  that hadn't changed have the same stamp there; one edited since has a later
  one. NET-15 only compares it.
- It's undocumented and can change without notice. No public client was found.
- The account terms (dated 2015) don't mention third-party clients, bots,
  reverse engineering or export. § 4 makes the user keep the password
  confidential and be the account's only user; § 7 allows restricting or
  deleting an account for breaches of §§ 2 to 6. Newer or separate software
  licence terms weren't checked.

## What an update does (NET-15)

`chess_net::chessbase::sync`; `chessbase.json` in the database's folder notes
which game here is which cloud game (permanent id, number, stamp, a digest of
both sides at the last update). It sends nothing by itself: the ribbon's Update
(NET-16) goes on with the sending below, Pull only and opening the database
don't.

| In ChessBase | Here | What happens |
|---|---|---|
| new | | comes in |
| changed | as it was | replaced |
| changed | edited | both kept: ChessBase's version is a new game, and later updates follow that one |
| changed | open in a tab | waits for the next update |
| changed | deleted | stays deleted |
| deleted | any | stays, and the update says how many |
| same games, new numbers (reorganised) | any | only the notes change |

A number never says alone which game is which, since a reorganised cloud gives
a deleted game's number to another. A game counts as unchanged if its number,
stamp and list entry (a digest) are, and as moved if its whole content is
found under another number. A changed one replaces the game here only if it is
recognisably the same: the same players, event, site, date and round, and at
least half of its main line still there (all of it if it has under 4 half-
moves); or other headers and the very same main line of 10 half-moves or more.
If another game fits as well, that one must have come under its own number
too, or be marked as deleted there. In doubt it comes in as new and the one
here stays, counted as deleted there: also a game cut to under half, or whose
first moves changed. What stays possible: a game deleted, the cloud
reorganised and a new game with the same headers and a similar line added
under its number, all between two updates.

A game that can't be read, or that the server doesn't answer, is reported and
asked for again next time; the others come in.

## Sending games (NET-15)

`chess_net::chessbase::send` and `write`. In the app it only happens on
request: the ribbon's Update and Push only (NET-16) or, in Keep up to date…,
Send to ChessBase, for a copy (new games only if it's a copy of one cloud
database), and Make it in ChessBase and send for a database with no sources.
From a database the account may only read nothing goes, and the notice says so.

1. An update first, so a game changed on both sides is two games before
   anything is sent, and ChessBase's version isn't written over.
2. Games here without a cloud game are added there; games edited here go over
   theirs, each only if the one there, loaded right before, is still what the
   last update saw. (Between that load and the save, a moment, someone else's
   change would be lost: the server has no "save if unchanged".) A game deleted
   on either side isn't sent, and nothing is ever deleted there.
3. Games go one at a time, each once the one before is answered, so they keep
   their order. The answer doesn't say that a game is there. So each game is noted in `chessbase.json`
   before it goes, by the content it will have there; the update that finds
   that content links it to the game here. After a crash or a lost connection
   the next one finds it the same way, and nothing goes twice. If the first
   games can't be found, no more are sent.

What a game here can't have there: other tags and the annotator (they stay
here, also when ChessBase's version replaces the game), a round such as 3.1.2,
the half-move clock. A game is not sent at all, and named, if ChessBase has no
place for some of its content: more than three symbols on a move, blue arrows
or squares, names over 50 letters a part, lines over 2048 moves, Chess960
castling. `write::body` reads what it wrote and compares before anything goes.

What ChessBase has and isn't shown here (medals, training questions, media,
evaluations…) goes back as it came: a game over an earlier version starts from
its bytes, and only the notes changed here are written anew. Refused, since it
would lose something: changing a comment that is there in several languages,
and any change to a game with lines that couldn't be read (null moves).

To try it without the app: `cargo run -p chess-net --example chessbase_cloud`
(the name and password from `CHESSBASE_USER` and `CHESSBASE_PASSWORD`). `check` reads every game and
writes it again without sending it; `try-write` makes a new cloud database and
sends only to that. Tests
and the smoke run use a stand-in (`tests/standin_chessbase/`).
