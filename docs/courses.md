# ChessBase courses (TRN-07)

`chess_db::course` reads a ChessBase video course's texts, games and
links. **Open course…** in the library picks the course's folder; the course
then opens in an editor window, beside the board. Checked on one real course
(12 sections, 134 games, 21 links to games) and on the made-up one in
`testdata/course/`. Never commit a real course: they're sold under copyright.

## What a course is

A folder ChessBase downloads after the purchase, with:

| File | Holds | Here |
|---|---|---|
| `data-utf8.json` | Sections, chapters (texts as HTML), links, databases, authors | Read |
| `assets/dbs/*.pgn` | The databases, with the author's comments | Imported |
| `*.mp4` | The videos | Not used |
| `*.txt` beside them, and the exercises | When the board moves, and the exercises' positions | Encrypted; not read |

## What the app makes of it

`<Documents>/Chess courses/<title>.chesscourse/`: one ordinary `.chessdb` per
database and a small JSON file with the outline. It's built under a temporary
name and renamed once complete, and it no longer needs the original folder.
Adding a course again finds the one already there, by ChessBase's id and the
title. If that one can't be read, adding it says so rather than make a second.

- **Links to games** are kept as permanent ids (`GameUid`), so they survive
  compaction. `data-utf8.json` names a game by its players, event, date and
  round. It's found in the PGN by the players and date, and the round and event
  pick between several.
- **Texts** become plain blocks (paragraphs and lists, with bold and italic).
  No HTML from the course reaches the UI, and only `https` links open.
- **"Play it out" links** hold a FEN, which is set up on the board here.

## What isn't read

The board's sync with the video and the exercises are encrypted, and only a
licensed ChessBase opens them. That's a copy protection: this project doesn't
work around it. Videos and exercises are listed with a note to use ChessBase.
