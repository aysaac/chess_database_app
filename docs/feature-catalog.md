# ChessBase + Fritz — Consolidated Feature Catalog

Starting point for the build spec. It lists every ChessBase (database / preparation) and Fritz
(play / engine / training) feature I could find, merged into one program. Each feature has a
priority tier and its dependencies so the catalog can be cut into a build order.

Reference versions: **ChessBase 18** (the current release; no CB19 exists as of Sep 2026) and **Fritz 20**
(2025), plus long-standing features from earlier versions (CB 9–17, Fritz 11–19). Where a feature
belongs to a paid ChessBase online service, §5 gives an open replacement.

---

## 0. How to read this

**Tiers** (tier = importance *in relation to the rest of the system*, not "how cool it is"):

| Tier | Meaning | Rule of thumb |
|---|---|---|
| **P0** | Foundation | Other features can't be built without it. No UI value by itself. |
| **P1** | MVP core | Needed before the app is usable as a daily chess database. |
| **P2** | v1 parity | Features serious users expect from any modern tool (SCID, En Croissant, Lichess set this bar). |
| **P3** | Power / differentiator | Features people pay ChessBase for. Deep search, prep, and reports. |
| **P4** | Later / nice-to-have | Polish, niche workflows, heavy R&D for a small payoff. |
| **P5** | Out of scope (initially) | Depends on ChessBase's commercial ecosystem or needs servers or community. |

**Source**: `CB` = ChessBase, `FR` = Fritz, `CB+FR` = both.
**Depends on**: IDs that must exist first. An ID used by many others is a **linchpin** (see §2).

---

## 1. Architecture layers (how the groups relate)

```
 ┌───────────────────────────────────────────────────────────────────────────┐
 │  L5  Experience     PLAY · TRN · AI · PUB · HW · NET(cloud/social)        │
 ├───────────────────────────────────────────────────────────────────────────┤
 │  L4  Insight        ANL (auto-analysis, reports) · REF (players, prep)    │
 │                     OPEN (tree, repertoire, books)                        │
 ├───────────────────────────────────────────────────────────────────────────┤
 │  L3  Query          SRCH (header, position, pattern, material, themes)    │
 │                     ENG (UCI engines, tablebases)                         │
 ├───────────────────────────────────────────────────────────────────────────┤
 │  L2  Storage        DB (native store, indexes, entities) · IO (PGN, CBH…) │
 ├───────────────────────────────────────────────────────────────────────────┤
 │  L1  Domain model   CORE (rules, FEN, SAN, hashing) · GAME (tree, notes)  │
 ├───────────────────────────────────────────────────────────────────────────┤
 │  L0  Infra          INF (jobs, settings, crash safety)                    │
 └───────────────────────────────────────────────────────────────────────────┘
      UI and QOL cut across every layer. They are the views onto each one.
```

Two sides of one program:
- **ChessBase side** = L1–L4 plus PUB. Data-heavy: storage, indexing, search, and preparation.
- **Fritz side** = ENG, PLAY, TRN, and AI. Engine-heavy: playing, coaching, and engine matches.
- Both sides share CORE, GAME, ENG, and the board UI. That shared core is why one program covering both is practical.

---

## 2. Linchpin features (highest fan-out: build these first and build them well)

| ID | Feature | Why it matters |
|---|---|---|
| CORE-01 | Legal move generation | Everything |
| CORE-04 | Zobrist position hashing | Position index, transpositions, repetition, tree, repertoire, novelties, prep |
| GAME-01 | Game tree with nested variations | Notation, annotation, analysis output, repertoire, PGN I/O |
| IO-01/02 | PGN read/write | Only universal interchange format; also the test fixture for everything |
| DB-01 | Native storage format | Performance ceiling for the whole product (target 10M+ games like Mega DB) |
| SRCH-04 | Position index ("Search Booster") | Unlocks position search, opening tree, repertoire scan, novelty finder, player prep |
| DB-04 | Normalized entities (players/events/…) | Player dossier, spelling cleanup, fast header search, cross-tables |
| ENG-01 | UCI engine host | All analysis, all Fritz play modes, blunder check, training |
| INF-01 | Background job system | Import, search, batch analysis, and engine matches all run in the background |
| ANL-01 | Per-move engine eval pass | Blunder check, accuracy, error report, puzzles from own games, style report |
| AI-04 | Theme/pattern classifier | Strategic theme search, AI commentary, style report, puzzle themes |

---

## 3. Feature catalog

### INF — Infrastructure (cross-cutting)

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| INF-01 | Background job system: progress, cancel, queue, notifications | CB+FR | P0 | — | Imports of millions of games; batch analysis for hours |
| INF-02 | Settings/preferences persistence (per-user, per-DB) | CB+FR | P1 | — | |
| INF-03 | Crash-safe writes (journaling / atomic appends) | CB | P1 | DB-01 | ChessBase DB corruption is a known pain point. Do better here |
| INF-04 | Logging & diagnostics (engine I/O log, error reports) | CB+FR | P1 | — | |
| INF-05 | App updates: a new version found, downloaded and installed from the app; installers that go over an installed version | CB+FR | P1 | INF-02 | Offered in the database manager, never installed by itself; from the latest published GitHub release, signed with the update key ([releasing.md](releasing.md) › App updates) |

### CORE — Chess rules & notation primitives

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| CORE-01 | Board representation, legal move gen, check/mate/stalemate, castling, e.p., promotion | CB+FR | P0 | — | Use a proven lib (shakmaty / python-chess / chess.js) |
| CORE-02 | Move formats: SAN, LAN, UCI; figurine output; localized piece letters (K/D/T/L/S etc.) | CB+FR | P0 | CORE-01 | Localized letters matter for PGN from German sources |
| CORE-03 | FEN parse/write (incl. X-FEN / Shredder-FEN for 960) | CB+FR | P0 | CORE-01 | |
| CORE-04 | Zobrist hashing; draw rules (threefold, 50-move, insufficient material) | CB+FR | P0 | CORE-01 | Same hash as Polyglot, but for a pinned en passant pawn, which only Polyglot counts: books use `polyglot::key` (IO-06) |
| CORE-05 | Chess960 support throughout (rules, FEN, UI castling) | CB+FR | P3 | CORE-01..03 | Cheap if designed in from day one, expensive to retrofit |

### GAME — Game model, notation & annotation

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| GAME-01 | Game tree: main line + arbitrarily nested variations | CB+FR | P0 | CORE-01 | |
| GAME-02 | Headers: Seven Tag Roster + extended (Elo, ECO, EventDate, Annotator, TimeControl, FIDE IDs, Round/Board, custom tags) | CB | P0 | — | |
| GAME-03 | Move entry with **variation dialog** (new variation / new main line / overwrite / insert) | CB+FR | P1 | GAME-01, UI-02 | Signature ChessBase UX. Offer a "don't ask" default too |
| GAME-04 | Variation editing: promote/demote, delete variation, delete remaining/previous moves, cut/copy/paste lines | CB | P1 | GAME-01 | |
| GAME-05 | Text comments before/after moves; multi-language comments | CB | P1 | GAME-01 | Multi-language = P4 |
| GAME-06 | Symbol annotations (NAGs): move quality, position eval (±, +−, =, ∞), prefix symbols (with idea, novelty N, better is…) | CB | P1 | GAME-01 | |
| GAME-07 | Graphical annotations: colored arrows & squares (`[%cal]`/`[%csl]`) | CB | P1 | GAME-01, UI-01 | |
| GAME-08 | Clock/time annotations (`[%clk]`, `[%emt]`), time-usage graph | CB+FR | P2 | GAME-01 | Online games all carry clocks |
| GAME-09 | Critical-position markers (opening / middlegame / endgame) | CB | P3 | GAME-01 | Used by training & reports |
| GAME-10 | Training annotations: quiz questions, multiple choice, hidden solutions, points | CB | P3 | GAME-01 | Feeds TRN-04 |
| GAME-11 | Medals per game (best game, novelty, tactics, strategy, sacrifice, endgame, blunder, user…) | CB | P2 | DB-01 | ChessBase's sixteen, per game in `games.medals` ([file format](file-format.md#gamesmedals)); given from the list's menu and the open game, a list column, a header search field; kept by copies, compaction, `.cbh` import and PGN (a `Medals` tag). In combined annotation searches: SRCH-10 |
| GAME-12 | Stored evaluation profile (eval per move) | CB+FR | P2 | GAME-01 | Output of ANL-01, drives ANL-04 graph |
| GAME-13 | Multimedia annotations (images, audio, video links) | CB | P4 | GAME-01 | |
| GAME-14 | Text documents stored in a DB (intros, tournament reports, HTML) | CB | P3 | DB-01 | ChessBase "text" entries, used for courses and magazines |
| GAME-15 | Merge games (combine many games into one tree as variations) | CB | P3 | GAME-01 | Useful for building opening surveys |
| GAME-16 | Undo/redo for all edits | CB+FR | P1 | GAME-01 | |
| GAME-17 | Games from set-up positions / fragments | CB | P1 | CORE-03 | |
| GAME-18 | Correspondence chess metadata (ICCF headers, sent/received dates) | CB | P4 | GAME-02 | |
| GAME-19 | Diagram marks: a position in the notation printed as a diagram | CB | P3 | GAME-01, PUB-01 | ChessBase's Insert Diagram |
| GAME-20 | Clear a game's annotations: comments, symbols, arrows, variations, or everything but the moves | CB | P2 | GAME-05..07, GAME-16 | ChessBase's Delete All Commentary |
| GAME-21 | Correct a game's moves: put a variation's moves in place of the game's (Exchange moves), or add missing moves and keep the rest (Insert into game) | CB | P3 | GAME-03 | The variation dialog's overwrite and insert act on one move; these take a whole line |
| GAME-22 | Null moves in the notation | CB | P3 | GAME-01, IO-02 | To show a plan or a threat. IO-03 and NET-15 can't read ChessBase's yet either |
| GAME-23 | Tidy variations: reorder them by how developed they are, merge the ones that transpose | CB | P4 | GAME-04, CORE-04 | ChessBase's Reorder Variations and Clean Up Variations |
| GAME-24 | Start a variation (take back the move and play another) and end one (back to the line it leaves) with a command | CB | P2 | GAME-03 | ChessBase's Enter and End Variation; T starts one there, but here letters type moves (UI-02) |

### IO — File formats & import/export

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| IO-01 | PGN read: tolerant, streaming (multi-GB files), recovery from malformed games | CB+FR | P0 | GAME-01/02, CORE-02 | Import speed is a headline metric |
| IO-02 | PGN write incl. comments, NAGs, variations, `%cal/%csl/%clk/%eval` | CB+FR | P0 | GAME-01 | Round-trip test suite |
| IO-03 | ChessBase **.cbh** read (+ .cbg/.cba/.cbp/.cbt/.cbs/.cbj… companions) | CB | P3 | DB-01 | Done (2026-10-08): Import games takes a `.cbh`. Moves with variations (encoding mode 0, the translation table read from the user's own ChessBase 16), comments, symbols, coloured squares and arrows, players, events, sites, annotators, dates, results, Elos, ECO. Mega Database 2019: 7,623,531 of 7,623,697 games; Chess960 and two rare modes are skipped, lines with a null move are cut. Not yet: Chess960, null moves, `.cbj`, sources, teams, guiding texts. Spec: [io-03-cbh.md](io-03-cbh.md) |
| IO-04 | .cbh write | CB | P5 | IO-03 | Low value, high risk |
| IO-05 | .cbv (compressed ChessBase archive) read | CB | P4 | IO-03 | |
| IO-06 | Opening books: Polyglot .bin read/write; ChessBase .ctg read | CB+FR | P2 (bin) / P4 (ctg) | CORE-04 | CTG is proprietary, Polyglot is open. Polyglot half done (2026-12-23): `chess_core::polyglot` reads (a binary search in the file) and writes `.bin`; `chess_db::build_book` builds one as a job from a database's games or the filtered ones, up to a move number, leaving out moves played in too few games, weighted by results (2 a win, 1 a draw, as Polyglot does) or by games. The **Book** panel tab opens a book (remembered) and shows its moves with how often it plays each; a click plays one. Build book… is in the ribbon's Database page. Not yet: editing weights (OPEN-03), engines playing from a book (ENG-12), `.ctg` |
| IO-07 | EPD read/write with opcodes (test suites, engine matches) | CB+FR | P3 | CORE-03 | |
| IO-08 | Clipboard: copy/paste FEN, PGN, whole game, position image | CB+FR | P1 | IO-01/02 | Done (2026-09-30, with UI-18): Copy game/position, Board image (QOL-06), Paste position (QOL-10) and Paste game in the ribbon; Ctrl+V takes a position or a PGN game. The clipboard is read and written in Rust |
| IO-09 | Drag-and-drop PGN/files onto the app to open/import | CB | P2 | IO-01 | Done (2026-12-23), checked on Linux: files dropped on the library or an editor window. PGN files (told by content too) and ChessBase databases (their `.cbh`, or all their files at once) go into the open database or a new one, one job each in order; a `.chessdb` folder opens; anything else is explained. Compressed files aren't read |
| IO-10 | Import from URL (Lichess/Chess.com game or study link) | — | P2 | NET-01 | Not in CB. Cheap and much liked. Study part done (2026-11-10): Import study… in the ribbon's Database page. A study's or a chapter's link (or a study id), or one of a user's studies (with the login, their private and unlisted ones too), looked up to show its chapters, then imported with comments, variations, arrows, clock times and orientation into a new database named after the study or into the open one, as a job (one at a time with NET-01's downloads; Cancel at once). Chapters are told apart by their `ChapterURL`, so importing again adds only the new ones; the import asks again with `If-Modified-Since` (a 304 when unchanged). Private and unlisted studies need the login (NET-11), which goes only with them. What a study's export has of games sent to it, checked on lichess.org (2026-11-12): [NET-13 round-trip check](#net-13-round-trip-check) › On lichess.org (no evals; ECO and Opening are Lichess's; a game with a result whose last move has no comment comes with one like `{ 1-0 White wins. }`). Not yet: a Lichess or Chess.com game link (QOL-10 takes Lichess links to a position), Lichess broadcasts (NET-04), keeping a study in step (NET-13) |
| IO-11 | Export filtered/selected games | CB | P1 | IO-02, SRCH-14 | |
| IO-12 | Text encoding handling (UTF-8, Latin-1/CP1252 legacy PGN) | CB | P1 | IO-01 | |
| IO-13 | SCID .si4/.si5 import | — | P4 | DB-01 | Migration from SCID users |

### DB — Database storage & management

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| DB-01 | Native storage format: compact move encoding, append-fast, indexed headers, soft-delete | CB | P0 | GAME-01/02 | CB18 advertises a new "accelerated data format". Speed is the product |
| DB-02 | Create/open/close/rename/delete DBs; many open simultaneously | CB | P0 | DB-01 | |
| DB-03 | Game list: virtualized (10M+ rows), custom columns, multi-column sort, flags, medals | CB | P0 | DB-01 | |
| DB-04 | Normalized entity indexes: **players, tournaments, annotators, sources, teams**, each with its own list and games-of-entity view | CB | P1 | DB-01 | Core ChessBase idea: rename a player once and every game updates |
| DB-05 | Edit headers; bulk edit / find-and-replace across selection | CB | P1 | DB-04 | |
| DB-06 | Copy/move/delete games between DBs; soft delete, undelete, pack/compact | CB | P1 | DB-01 | |
| DB-07 | Database library window: folders, favorites, icons per DB type (openings, training, corr, repertoire…), recent, properties (count/size) | CB | P1 | DB-02 | Partial: recent databases (Recent and the reference dropdown in the ribbon, the empty list), size and count in the status bar. No library window or folders; favourites are T-3 in [workspace-ui.md](workspace-ui.md) |
| DB-08 | Duplicate detection & removal (exact + fuzzy: players/date/move prefix; keep best-annotated) | CB | P2 | DB-01, CORE-04 | CB's "Double game killer". Done (2026-10-16, review fixes 2026-10-17, 2026-10-19 and 2026-10-20): Find duplicates… in the ribbon's Database page. When in doubt, two games aren't copies. Exact copies: same main line, White, Black, their ratings, Event, Site, Date, Round, Result and game ids (`Link`, `GameId`, `UTCTime`, `Board`…). Fuzzy ones optionally: players however written (the surname's last word and the first initial, one surname's words ending the other's, brackets dropped, so "Cervantes Landeiro, T." is "Thalia Cervantes Landeiro" but "Garcia Martinez" isn't "Perez Martinez", with or without commas; given names written out start alike, so "Alex" is "Alexander" but "Hao" isn't "Hui"; names with digits, such as engines, need the same words), dates, results, rounds with their board ("5.1" ≠ "5.3"), ratings, Site URLs and game ids that agree where both have them, and the same main line or one the start of the other (from 10 moves on, with the year in both); below 20 moves, or with more than the last move missing, they also share the event, the full date, or the round in the same month. Games of one move or none are exact copies only between named players (not NN/BYE) with the round or an online game's page, and fuzzy ones only as an unannotated record of a game next to the one game with moves that has the same players, event, full date, round with board and result, and starts with its move. A game that could be a copy of two different games (or of more than 64 that start alike) stays. Each group keeps the longest, then the best annotated, then the one with clock times and evals, then the most complete headers; a copy with annotations or commands the kept game lacks is never deleted. Before the others are, the kept game takes the index-record fields it lacks from them (ratings, round and board, ECO, date, event, site, result: a new blob with only Date, Round and ECO changed, and its record, committed before any copy is marked; copies that disagree on such a field stay), and Restore takes them out again while the database stays open. The annotator isn't filled in, nor the players' spelling (the kept game's own stands). A group whose kept game is open in a tab, in any window, is left as it is until the tab is closed: saving it would write over what the game took. The others are marked as deleted in a job (Restore until compacting, also after Find again), or the groups are shown in the list (a filter that isn't saved). A report goes stale when the database changes and is refused once another search replaced it. On Mega Database 2019 that leaves 13 exact groups (each one record entered twice) and, in fuzzy mode, 98 records of a game without its moves and 5 fuzzy copies (10 kept games take ratings, a round or a month), from 131 and 345; TWIC imported again as another source would have it is found at 99% without a wrong group, an annotated copy from a source without the board or ECO included. A job (`chess_db::find_duplicates`): 1M Lichess games in 0.2 s, the same file imported twice (2M) in 5 s, one players' bucket of 100,000 engine games in 0.5 s. Not yet: merging other tags (FIDE ids, EventDate…) into the kept copy, picking the kept copy by hand, skipping copies while importing (NET-06) |
| DB-09 | Name normalization: spelling database, merge player/tournament entities, typo detection | CB | P2 | DB-04 | Matters a lot when merging TWIC + Lichess |
| DB-10 | Classification keys: user-editable hierarchies for openings, themes, tactics, strategy, endgames; auto-classify | CB | P3 | DB-01, SRCH-05 | ChessBase "Keys" |
| DB-11 | Game flags / user colors / marks | CB | P2 | DB-01 | One of six colours and any of three flags (favourite, to do, checked) per game, in `games.marks` ([file format](file-format.md#gamesmarks)); set from the list's menu and the open game; the row's colour, a sortable list column, a header search field; kept by copies and compaction, left out of PGN. Medals (what a game is known for): GAME-11 |
| DB-12 | Integrity check & repair | CB | P2 | DB-01 | Done (2026-12-24): Check database… in the ribbon's Database page, and Check… in the database manager for any database, also one that no longer opens. A job (`chess_db::check_path`, `check_database`) reads the files' headers, lengths and name tables, then every game: it decodes, its list entry says what the game says, its names and permanent id exist, origins and study links are of games here, and the position index has exactly the games' positions. Damage that opening would make worse is reported before the database is opened. Repair does only what the report says it would and lists each change: deletes leftovers, writes damaged headers again, corrects list entries from the games, marks unreadable games as deleted (Restore undoes it until compacting; a server's copy isn't told), empties names that are lost, gives damaged ids new ones, drops origins and links of games not here, rebuilds the index. The format has no checksums, so damage that still makes a legal game isn't noticed. What counts as consistent: [file-format.md](file-format.md#checking-and-repairing-db-12). `examples/check.rs` does the same from the command line. Not yet: recovering lost games' moves from `games.blob`, checksums, a check on the self-hosted server |
| DB-13 | **Reference database** concept: one designated big DB that powers tree, prep, novelties | CB | P1 | DB-02 | Conceptual glue for L4 features. Chosen in the ribbon's reference dropdown since UI-18 (2026-09-30); the tree picks the open or the reference database; the Reference tab (OPEN-14) reads it |
| DB-14 | Clip database (scratch DB for collecting games quickly) | CB | P2 | DB-06 | |
| DB-15 | Physical sort / renumber DB | CB | P4 | DB-01 | |
| DB-16 | Tournament cross-tables (round-robin & Swiss), standings, performance ratings | CB | P2 | DB-04 | Built (2026-10-15): Cross-table in the Events list and in the game header opens a dialog: points, games, score, average opponent Elo, FIDE performance, Sonneborn-Berger and wins (round robins) or Buchholz cut 1 and Buchholz (Swiss); knock-outs rank by the round of the first match lost, then the third-place match (a match level on points that the games don't settle puts its players between that round's winners and losers, with a note). Detects round robin (with cycles), Swiss, knock-out (by its shape: losers play no later round), match and events without rounds; a grid by opponent or a row of rounds; clicking a result opens the game; shared places show on every row ("5–6"). Byes, forfeits (decisive, no moves), unfinished games, missing Elos and rounds are handled, and a game with a board or game number that is in the database twice counts once; an event name used for several editions is split by dates, and Show games lists the edition shown (for the session only when the event has several: that filter isn't saved). A table over 20,000 cells (rows × columns, plus results) shows the standings only, so it paints in about a second. `chess-db` `crosstable.rs` |
| DB-17 | DB statistics: results by color, Elo averages, years, ECO distribution | CB | P2 | DB-01 | |
| DB-18 | Team competitions (team index, match tables) | CB | P4 | DB-04 | |
| DB-19 | Concurrent read while importing/writing | CB | P2 | DB-01, INF-01 | |

### SRCH — Search

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| SRCH-01 | Header search: player (either/specific color), Elo ranges, date ranges, event/site, result, ECO range, move count, annotator, source | CB | P1 | DB-04 | |
| SRCH-02 | Quick filter box over any list | CB | P1 | DB-03 | |
| SRCH-03 | Exact position search (incl. transpositions) | CB | P1 | SRCH-04 | In the app: the board's position through the index, or every game (a job). On the server (NET-03): `fen=` on the game list and the export, with the header criteria, sort and paging; a job to wait for while the index is far behind |
| SRCH-04 | **Position index** (ChessBase "Search Booster"): hash → game ids | CB | P1 | CORE-04, DB-01 | Linchpin. Index size vs speed is a key design decision |
| SRCH-05 | Partial position / pattern search: piece-on-square masks, "any/none/not" squares, side to move | CB | P2 | CORE-01 | Scans games. Needs bitboard prefilter to be fast |
| SRCH-06 | Material search: exact balance, piece counts, ranges, "reached for ≥ N moves" | CB | P2 | CORE-01 | Endgame study use case. Done (2026-12-24), but for the exact balance ("a pawn up, whatever else is there"): the search dialog's Material section says how many of each piece either side has (a number or a range, minor pieces also counted together), either way round, optionally from a move on, for some half-moves in a row or only at the end. A job reads the main lines (`chess_core::material`, `chess_db::search_material`), leaving a game as soon as the material is out of reach; it combines with a header search, search within results, saved filters and several databases (SRCH-13). Not on the server yet |
| SRCH-07 | Maneuver search: piece routes (N d2–f1–g3), captures, move sequences with gaps | CB | P3 | CORE-01 | |
| SRCH-08 | Pawn-structure / similar-structure search | CB | P2 | SRCH-05 | Middlegame plan study |
| SRCH-09 | Similar-endgame search | CB | P3 | SRCH-06 | |
| SRCH-10 | Annotation search: comment text, NAGs, medals, arrows, training Qs, critical positions, eval ranges | CB | P3 | GAME-05..12 | |
| SRCH-11 | Strategic theme search (CB18: ~30 themes such as king attack, space advantage, strong knight), ranked by relevance | CB | P4 | AI-04 | R&D-heavy |
| SRCH-12 | Combined search masks (AND across header/position/material/…); saved searches | CB | P2 | SRCH-01..06 | |
| SRCH-13 | Search across multiple DBs at once | CB | P3 | SRCH-12 | Done (2026-11-11): `chess_db::cross` merges each database's results, already in one sort order and cached as its own list, into one list without copying them: a page at any offset found by a selection over all the lists (names compared as each database sorts them, then by database). In the app, the search dialog's Search in picks the open databases (any window's, and the reference database), optionally limited to the board's position; the results open in the list pane's Search results tab with a Database column, a game opening from its own database. On the server (NET-03), `GET /api/search?db=…` or `all=true`, with the game list's criteria; naming a database one may not read is 404 |
| SRCH-14 | Results as filter; search within results; filter persists while browsing games | CB | P1 | SRCH-01 | |
| SRCH-15 | Similar games by moves or tactics, most similar first | CB | P4 | SRCH-08 | Similar moves in a like structure; Similar tactics checks its finds with the engine and keeps them as training positions |

### OPEN — Openings: tree, books, repertoire

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| OPEN-01 | Opening explorer/tree for current position from any DB: moves, #games, score %, draw %, avg Elo, performance, last played | CB+FR | P1 | SRCH-04, DB-13 | Most-used panel in practice |
| OPEN-02 | Online trees (Lichess masters + Lichess players DB; CB "Live Book" / 6B Lichess games) | CB | P2 | NET-01 | Done (2026-12-25): sources of the Reference tab next to the database: Lichess's masters, and all its players by time control and rating (needs the Lichess login). Moves, top games, mini board, open a game. Free replacement for Mega + Live Book; ChessBase's own online database has no documented API, so it isn't used |
| OPEN-03 | Opening-book authoring: create from DB, edit weights, mark moves main/good/bad/forbidden | CB+FR | P2 | IO-06, OPEN-01 | Needed for engine play & matches |
| OPEN-04 | Book learning & tournament-book settings (variety, optimize) | FR | P4 | OPEN-03 | |
| OPEN-05 | **Repertoire DB**: mark lines as mine (per color); highlight in tree/notation | CB | P2 | OPEN-01 | CB18 "My Moves" (cloud) |
| OPEN-06 | Repertoire scanner: scan new games against repertoire, file relevant ones by line | CB | P3 | OPEN-05, SRCH-04 | |
| OPEN-07 | Repertoire report / print / gap detection ("positions with no prepared answer") | CB | P3 | OPEN-05 | Gap detection not in CB. Big value |
| OPEN-08 | Variation trainer / repertoire drills (spaced repetition) | CB | P2 | OPEN-05 | Chessable-style. CB18 has a basic version |
| OPEN-09 | Opening report for a position: main lines, stats, key players, plans, notable games, novelties | CB | P3 | OPEN-01, OPEN-10 | |
| OPEN-10 | Novelty detection vs reference DB (mark N, show predecessor games) | CB | P2 | SRCH-04, DB-13 | |
| OPEN-11 | ECO classification & opening names (auto-assign on import) | CB+FR | P1 | CORE-04 | Open data: lichess-org/chess-openings (CC0) |
| OPEN-12 | Engine evals shown in tree (cloud/Let's Check) | CB | P3 | OPEN-01, NET-08 | |
| OPEN-13 | Tree statistics inline in notation (game counts next to moves) | CB | P3 | OPEN-01 | |
| OPEN-14 | Reference tab: moves with "hot" and best players, main variations, top games by rating, mini board | CB | P2 | OPEN-01, DB-13, UI-19 | Done (2026-10-01): the third panel tab, reading the reference database (or the open one, with a note). Moves with Hot (↑/↓) and Best players, the main line and up to 12 lines (a job from ~50,000 games, cached), the top 100 games by average Elo, a view-only mini board. Resizable sections, stacked when narrow. Spec: [workspace-ui.md](workspace-ui.md). Overlaps OPEN-09, which keeps plans and novelties |
| OPEN-15 | Reference tab sub-tabs: Popularity, Endgames | CB | P3 | OPEN-14 | Ticket T-2 in [workspace-ui.md](workspace-ui.md); ask the user what each shows |
| OPEN-16 | Plan explorer: where each side's pieces go in the games reaching the position, whenever they get there | CB | P2 | OPEN-14, SRCH-04 | Done (2026-12-25): the fourth panel tab, reading what the Reference tab reads. A tree of piece routes (up to 5 moves) with games and score beside the whole routes, a look-ahead of 1–40 moves of each side (10 by default), a threshold in percent of the most played plan (10 by default), either side's plans or the side to move's. Choosing a plan draws it on the board and lists its 100 strongest games beside a mini board. Counted from the games (a job from ~50,000, cached). How it compares with ChessBase's: [workspace-ui.md](workspace-ui.md) |
| OPEN-17 | Ready-made repertoires to start from | CB | P4 | OPEN-05 | ChessBase's Standard Repertoires come from its server. Needs content we may share |

### ENG — Engines & tablebases

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| ENG-01 | UCI engine host: install/detect engines, options (Hash, Threads, MultiPV, SyzygyPath), per-engine profiles | CB+FR | P1 | INF-01 | Older ChessBase engine protocol not needed |
| ENG-02 | Infinite analysis pane: MultiPV, depth/seldepth, nps, eval, PVs; click PV to play it | CB+FR | P1 | ENG-01 | |
| ENG-03 | Eval bar + win/draw/loss probability (WDL) | CB+FR | P1 | ENG-02 | |
| ENG-04 | Multiple simultaneous engines (kibitzers) | CB+FR | P2 | ENG-01 | |
| ENG-05 | Paste engine line into notation as variation (with eval comment) | CB+FR | P1 | ENG-02, GAME-04 | |
| ENG-06 | Hover preview of PV positions (mini board) | CB | P2 | ENG-02 | |
| ENG-07 | Threat display (null-move "what does opponent threaten") | CB+FR | P2 | ENG-01 | Done: "Show threat" in the engine pane (remembered): the opponent's best line after a pass, with its eval, and a dashed arrow on the board; a note instead in check, after mate, or when the opponent would have no move. A threat engine that fails or can't start says so in the pane until "Show threat" is turned off and on. A second engine process, capped (see stack.md) |
| ENG-08 | Tablebases: local Syzygy probing, online lookup, tablebase panel with DTZ/WDL per move | CB+FR | P2 | CORE-01, NET-07 | |
| ENG-09 | Bundled engine (Stockfish), auto-download/update | FR | P1 | ENG-01 | Fritz ships its own engine. We ship Stockfish (GPL, run as separate process) |
| ENG-10 | Assisted analysis: color target squares by eval while dragging a piece | CB | P3 | ENG-02 | First stage done: "Assisted analysis" on the ribbon's Analysis page (on at first, remembered; without an engine it does nothing). The squares of the piece in hand have a rounded outline, as in ChessBase, coloured by what the move loses in winning chances against the best one (-1 to 1, the blunder check's scale): light green under 0.04, yellow-green under 0.1, amber under 0.2, orange under 0.3, red from there; the position's best move is strong green with a thicker line, a mating one black. A short scan scores every move, with or without the engine running; while it runs, its lines count at whatever depth they are, and no other move is put above the last of them. Not in a replay training, nor in the Play zone. Still to do: a deeper search of the piece in hand, the opponent's best reply on the right button, book moves in blue |
| ENG-11 | Neural engines (Lc0): backend/GPU config, WDL display | CB+FR | P3 | ENG-01 | Mostly falls out of UCI |
| ENG-12 | Engine vs engine matches & tournaments: pairings, time controls, openings from book/EPD, crosstable, Elo estimate | FR | P3 | ENG-01, IO-07, OPEN-03 | Fritz feature, cutechess-like |
| ENG-13 | Remote engines (engine over network/SSH; CB "Engine Cloud") | CB | P3 | ENG-01 | |
| ENG-14 | Explain all moves (eval of every legal move) | FR | P2 | ENG-01 | Cheap with MultiPV=all |
| ENG-15 | Monte-Carlo / shootout analysis (play position out many times) | FR | P4 | ENG-01 | |
| ENG-16 | Hardware benchmark ("Fritzmark") | FR | P5 | ENG-01 | |
| ENG-17 | Process a test set: an engine solves a database of positions, with the time for each | FR | P4 | ENG-01, IO-07 | |
| ENG-18 | Mate search: mate in n, selfmate, helpmate | FR | P4 | ENG-01 | UCI's `go mate` covers mate in n; the other two need a problem solver |
| ENG-19 | Optimise strength: hash, threads and book set for the strongest play in one step | FR | P4 | PLAY-01, OPEN-04 | |

### ANL — Automated analysis & reports

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| ANL-01 | **Blunder check**: per-move eval pass, mark inaccuracy/mistake/blunder with better line | CB+FR | P1 | ENG-01, GAME-06/12 | Users now expect this (Lichess sets the bar) |
| ANL-02 | Full / tactical analysis: annotate with variations, auto text commentary, eval profile | CB+FR | P2 | ANL-01 | |
| ANL-03 | Batch analysis of a DB or filter (queued, resumable) | CB+FR | P2 | ANL-01, INF-01 | Done: "Analyse games…" (ribbon and list menu) for the selected games, the list's filter or all: an evaluation stored after every main-line move (`[%eval]`, for ANL-06), optionally with ANL-01's marks and better lines on moves without a mark. Time per move or depth, 1 thread by default. Resumed by running it again, skipping games with evaluations; one batch at a time, no queue. It waits while the engine pane analyses (see stack.md) |
| ANL-04 | Clickable evaluation graph (+ time graph from GAME-08) | CB+FR | P1 | GAME-12 | Lichess-style; at the bottom of the Notation panel tab since UI-19 (2026-09-30). No time graph yet |
| ANL-05 | Deep position analysis: engine builds an annotated tree of best lines | CB | P3 | ANL-01 | |
| ANL-06 | Accuracy / avg centipawn loss / move-classification counts per player | — | P2 | ANL-01 | Lichess-style, expected now |
| ANL-07 | Error report (CB18 "Blunder report"): error types, game phase, "calculation Elo" | CB | P3 | ANL-03, GAME-09 | |
| ANL-08 | Style report (CB18): style profile vs GM averages (risk, sacrifices, endgame skill…) with sample games | CB | P4 | ANL-03, AI-04 | |
| ANL-09 | Compare engines on same position/game | CB+FR | P3 | ENG-04 | |
| ANL-10 | Position analysis jobs: a queue of positions for one or more engines, with settings for each, results kept in a database | CB | P3 | ENG-04, INF-01 | ANL-03 does this for games |
| ANL-11 | Instant analysis: a quick evaluation graph as soon as a game opens | CB | P2 | ANL-01, ANL-04 | Can be switched off |

### REF — Players, tournaments & preparation

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| REF-01 | Player dossier: results, openings per color (tree), score by year, top opponents, best games | CB | P2 | DB-04, SRCH-04 | Built (2026-12-25): a dialog opened from a player's name in the game header, the game list's menu and the Players list. Overview: results with each colour with average opponent and FIDE performance (as in DB-16: forfeits and opponents without an Elo left out), score by year, the 100 opponents met most, each opening their own dossier. Openings: the player's tree with either colour, by any move order, with the strongest games and a mini board; the score is the player's whoever is to move. Best games: the 100 wins against the strongest opponents. Goes by the name as the database spells it: other spellings are other players until merged (DB-09). `chess-db` `dossier.rs` |
| REF-02 | **Opponent preparation**: collect games (local + online), per-color repertoire tree, weak lines, recent changes | CB | P2 | REF-01, NET-01 | Main reason club players buy CB |
| REF-03 | Rating-list import (FIDE) & Elo history graphs | CB | P3 | DB-04 | |
| REF-04 | Player encyclopedia: photos, bios, titles, FIDE IDs | CB | P5 | REF-03 | Content/licensing problem, not code |
| REF-05 | Online-account identification: match Lichess/Chess.com accounts to a real player by repertoire similarity | CB | P4 | REF-02, NET-01 | New in CB18 |
| REF-06 | Same players: other games by a game's two players, the most like it first | CB | P3 | DB-04, SRCH-08 | |

### PLAY — Playing vs the computer (Fritz)

These go in a separate window, the **Play zone** (name not final), not in
the database window. The user approved its [mockup](https://claude.ai/artifact/EskhVvdE5n46JPnQcyK8VS)
on 2026-12-30. Its **First version** (what its scope switch shows without a
catalog ID) is built, in both styles; `play/commands.ts` lists the ribbon's
commands. Differences from the mockup, on purpose or for now:

- **Not there:** Tactics (see TRN-01); Print and Share in the File menu and Import games… in the
  Openings book menu. The database app doesn't have them either (a Polyglot
  book is made in one go, from one database).
- **Added:** Opponent and time… under Classic's New game (the mockup only
  sets the opponent's rating in Modern), every board theme and background
  in the galleries, Legal moves, Last move and Light or dark.
- **A game that's opened** (pasted, from a PGN file, the next or previous
  one played) has the engine off until Play on or Infinite analysis.
- **A saved game that's open in the database app** isn't changed from the
  Play zone any more; a game still going on is then saved as another.

What the mockup settles:

- **Two styles** over the same game and commands, switched in View › Style:
  Modern (like Chess.com and Lichess, the default) and Classic (Fritz's
  ribbon and docked panes, with the clocks in their own pane or at the board).
- **Opponents** (PLAY-05) are playing styles shown as emoji faces:
  Allrounder, Attacker, Swindler, Positional, Hypermodern, Timid, Endgame
  and plain Stockfish. No ChessBase characters or artwork.
- **Move now** works for both sides: on the engine's turn it moves at once,
  on yours it plays your move and you take the other side. Moving one of
  the engine's pieces takes over its side. Both are off in rated games,
  friend mode and training. The game records who had which side at each
  move, so that taking back a move restores it.

**The opponents' styles** (PLAY-05, `chess_engine::style`) are ours, on top
of whichever engine plays: it shows several lines, and the style picks the
move that suits it among those scoring nearly the same as the engine's own
choice. No second engine to ship, and the rating stays the engine's
(`UCI_Elo`). Measured with `examples/style_match.rs` against plain Stockfish
at the same rating: 22 to 34.5 points of 60 at 1500, where plain scored 30;
the Attacker gave 1.7 times as many checks, the Timid half as many. Held to
a rating the engine shows 4 lines, not 10: Stockfish chooses its weaker move
among the lines it shows, and with 10 it lost some 300 points. Hypermodern
also has openings of its own. At full strength a style costs much more: 0 to
3.5 points of 20 against the plain engine (a small sample). The mockup names
[HumanFish](https://github.com/Shiva-Marshall/Chess_Fischer_Project)
(a Stockfish fork, GPL-3.0) as the engine; it isn't used: it would be a
second 100 MB engine to compile for every system, and its opening books have
no licence. Nothing plays below 1320 yet.

**Any UCI engine can play** (ENG-01): chosen under the opponents, or added
there (Leela Chess Zero, whose `lc0` on PATH is found by itself, or another
program). The default engine still advises, analyses and scores. An engine
without `UCI_Elo` plays at full strength. Its clock stands while it loads
(Leela's network takes seconds). Rated games are without styles, see
[PLAY-06 rated games](#play-06-rated-games).

Fritz 20's engine is one too: `Fritz 20 AVX512.exe`, in
`C:\Program Files (x86)\Common Files\ChessBase\Engines.UCI\Fritz 20\`. It has
MultiPV, so the styles work on it, but no `UCI_Elo`. It's a Windows program:
checked from Linux on 2026-12-31 with its UCI text passed from the Windows
VM, as itself, the Attacker and the Hypermodern. ChessBase's older `.engine`
files (Deep Fritz 14) are DLLs with an interface of their own, not UCI, and
can't be added.

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| PLAY-01 | Play vs engine with clocks: increment, delay, multi-stage classical, hourglass | FR | P2 | ENG-01, UI-01 | Increment, stages, fixed time and fixed depth are built; delay and hourglass aren't |
| PLAY-02 | Strength limiting by Elo; human-like weakening | FR | P2 | PLAY-01 | The engine's own UCI_LimitStrength is built (Stockfish 19: 1320 to 3190); nothing plays weaker than that yet. Human-like play is undecided (Maia-style nets, HumanFish) |
| PLAY-03 | Handicap modes: sparring (engine leaves tactics for you), friend mode (auto-adjusts), material odds | FR | P3 | PLAY-02 | |
| PLAY-04 | Coach: hints, threat warnings, "coach is watching" blunder alerts, takeback | FR | P2 | PLAY-01, ENG-07 | In the panel in Modern, in windows of its own in Classic |
| PLAY-05 | Personalities/styles (Fritz 20: Tal, Fischer, Karpov, Hypermodern, Romantic; configurable via style sliders) | FR | P4 | PLAY-02, ANL-08 | Eight opponents built (2026-12-31), see above. Not yet: sliders to make one's own |
| PLAY-06 | Personal rating per time control, history | FR | P3 | PLAY-01 | Started, see [PLAY-06 rated games](#play-06-rated-games). Not there: a graph of the rating |
| PLAY-07 | Chess960 games | FR | P3 | CORE-05, PLAY-01 | |
| PLAY-08 | Bullet training mode (Fritz 20) | FR | P4 | PLAY-01 | |
| PLAY-09 | Play from any position / take over from a DB game / play out from opening | FR | P2 | PLAY-01 |  On a new game's board both sides' pieces move and nobody answers; the opening tree (the app's named openings, the reference database or the opening book, also searched by name) and the piece editor lead there too. Play starts the game. Theme blitz starts every new game from the position chosen |
| PLAY-10 | Blindfold / hidden-pieces modes | FR | P4 | PLAY-01 | |
| PLAY-11 | Auto-save played games to a "My games" DB | FR | P2 | PLAY-01, DB-06 | "Played games" in the app's data folder, so it isn't mixed up with the user's own; unfinished games are kept from four moves on |
| PLAY-12 | Human-like engine time management | FR | P4 | PLAY-01 | |
| PLAY-13 | The Play zone: a window of its own for playing and training, in a Modern (default) or a Classic style | FR | P2 | UI-01 | See the mockup above. Modern has the clocks at the board; Classic has them there or in their own pane |
| PLAY-14 | Move now for either side, and taking over either side at any moment | FR | P2 | PLAY-01 | Rules above. Off in rated games, friend mode and training |
| PLAY-15 | Clock faces: digital, double digital (with the time for this move), analog; the difference between the clocks | FR | P4 | PLAY-01 | All but analog are built |
| PLAY-16 | Dynamic hints: arrows for what attacks and defends the square under the mouse | FR | P3 | UI-01 | Attacks and defences in different colours; needs no engine |
| PLAY-17 | Chatter: the opponent comments on the game in writing | FR | P4 | PLAY-01 | Our own lines, not Fritz's |
| PLAY-18 | Touch-move in rated games, with J'adoube to adjust a piece | FR | P4 | PLAY-06 | |
| PLAY-19 | Giveaway chess | FR | P5 | PLAY-01 | Other rules, and an engine that plays them |

#### PLAY-06 rated games

Chosen in Modern's setup (Game: Rated) or with Training › Rated game, which
opens a dialog in Classic.

- **What can be rated:** a game from the usual position, with clocks, against
  an engine held to a rating (`UCI_Elo`). Full strength has no rating, so the
  opponent's goes up to the engine's highest.
- **Against the engine itself, without a playing style** (PLAY-05): a style
  plays at a strength of its own (22 to 34.5 points of 60 against the plain
  engine), so its rating wouldn't be true. Any engine with `UCI_Elo` can be
  chosen. This is a cautious default, not a decision of the user's yet: Rust
  refuses a style (`start_rated`), and the setup shows no styles while Rated
  is on and keeps the one chosen for casual games.
- **An engine that loads:** its clock stands meanwhile (PLAY-05); the player's
  doesn't change. One that can't load has failed, see Leaving.
- **No help:** hints, threats, the coach, takebacks, pauses, Move now, taking
  the engine's side, analysis, calculation (TRN-08) and the opening book pane
  are off. The engine's scores and thoughts are shown after the game. The
  ribbon is one short page meanwhile, as in the mockup. Rust enforces this
  (`Current::check_casual` in `play.rs`).
- **Leaving:** Cancel leaves it without a result until both sides have moved,
  or when the engine fails. After that, closing the window loses the game,
  and asks first. (The mockup's Cancel worked at any time, which would spare
  the rating every loss.) A clock that runs out before both sides have moved
  leaves no result either, nor does a crash.
- **Draws:** offered on the player's turn only, when the engine has seen their
  last move, and after a refusal from move 30 on not again for ten moves.
- **The rating:** one each for bullet, blitz, rapid and classical, by the time
  for 40 moves with Lichess's limits. Elo's formula from 1500, with a factor of
  800 / (games + 4), at least 20; provisional (1500?) for ten games. In
  `chess_engine::rating`.
- **The opponent plays fast:** it takes a third of its usual time.
- **Where:** the rated games are in `Play ratings.json` in the app's data
  folder, and the ratings are worked out from them. The saved game has both
  ratings in its headers.

### TRN — Training

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| TRN-01 | Tactics trainer: rated puzzles by theme | CB+FR | P2 | UI-01 | Lichess puzzle DB (CC0, ~5M). Only the back end is there: 537 of its puzzles (`app/src-tauri/data/puzzles.csv`), the `play_puzzle` command and the check of an answer (`tryPuzzle` in `play.ts`). The user took its first UI out of the Play zone (2026-12-31) to design it differently |
| TRN-02 | Puzzles from your own mistakes (auto-extracted) | — | P3 | ANL-03 | Strong differentiator |
| TRN-03 | Guess-the-move / replay training vs master games, scored | CB+FR | P3 | GAME-01 | The Replay training tab, see [TRN-03 replay training](#trn-03-replay-training) |
| TRN-04 | Training-annotation quiz mode (plays GAME-10 content) | CB | P3 | GAME-10 | |
| TRN-05 | Endgame trainer: play out positions vs tablebase | FR | P3 | ENG-08 | |
| TRN-06 | Opening drills (= OPEN-08) | CB | P2 | OPEN-08 | |
| TRN-07 | Video courses synced to board (ChessBase media format) | CB+FR | P5 | GAME-13 | Content ecosystem. A course's texts, games, databases and positions are read (`docs/courses.md`); its videos and exercises are left to ChessBase |
| TRN-08 | Calculation/visualization drills | FR | P4 | UI-01 | Assisted calculation in the Play zone, see [TRN-08 assisted calculation](#trn-08-assisted-calculation) |
| TRN-09 | Unified spaced-repetition scheduler for all training types | — | P3 | TRN-01, OPEN-08 | |

#### TRN-08 assisted calculation

In the Play zone (Calculate in Modern's panel, and the ribbon's Training page),
at any position of a game, during it too. Drills with set positions aren't built.

- **The pieces stand still.** Moves of both sides are entered by their two
  squares, clicked or dragged over; clicking an earlier move and entering
  another branches off. The last one is an arrow on the board. Until it's
  scored a move is written as its squares (e2e4), as notation would tell which
  piece stands there. The game goes on: the clocks run.
- **Look:** holding the right mouse button (or the Look button) shows the
  position the line leads to. How often is counted.
- **Illegal moves are taken without a word** and marked when it's scored;
  what follows one in its line isn't judged.
- **Kept** with the game, and saved in it as variations with ?!, ? and !
  marks, the points and the illegal moves in comments.
- **Points** as in Fritz 21's Rated Calculation, by what a move loses: the
  best move 3 (0.10 of tolerance), up to 0.40 → 2, 0.80 → 1, 1.50 → −1, more
  → −2; a point more for the best answer to a blunder. The good first moves
  that weren't looked at are listed. In a game against the engine it's
  scored when the game is over, or on Score now, as it shows the best moves.
  Starting another game or closing the window while it's being scored keeps
  the lines but not the score.
- **Hint:** a good move that isn't entered yet, first the piece.
- **Minimize** puts a calculation away unscored, to go on with later. It's
  scored only when the player asks.
- **Options**, folded behind a button in the panel, both on at first: whether
  the position can be looked at (right button and Look), and whether Score now
  is offered before the game is over.
- **Not there:** judging the final position, and the best move of a piece
  under the mouse wheel.

#### TRN-03 replay training

The Replay training tab, after ChessBase's: guess the moves of the game on
the main board, for White, Black or both. The rules are in
`crates/chess-engine/src/training.rs`.

- **It starts by itself:** showing the tab with a game on the board is
  training; there's no button. A game whose moves are being entered with
  the tab showing is left alone.
- **No evaluation bar** while the tab shows. A guess's evaluations are
  shown once it's made.
- **Points:** 10 a move. ChessBase doesn't publish its formula, so this one
  is ours, on winning chances (the scale of the blunder check): the game's
  move, or one that loses hardly more than it, gets 10; a worse one 1–9; a
  mistake or blunder 0, with the refutation and another try. The first try
  decides, and a move that was shown gets none. Until it's found or shown,
  the right move isn't said anywhere in the tab.
- **Tactical moves** are positions where one move is far better than any
  other. **Losing mistakes** turn a playable position into a lost one.
- **Hints** cost nothing and get clearer: the idea, whether it's forcing,
  the piece, the square. With Hints on they come by themselves, except in
  the opening and at a tactical moment (which it says).
- **Radar board:** the position three moves later, shown by itself in the
  opening.
- **Analyse** tries moves on the board; **Calculate** does with the pieces
  standing still (part of TRN-08). **Read** steps through the comments.
- **Repertoire** counts the game's variations as right too. Any other move
  is taken back for another try, without the answer. It goes through every
  line (a start on OPEN-08; nothing is remembered between sessions).
- **Saving** adds other guesses and lines as variations, marked "Guessed
  in training" and "Analysed in training": by that a repertoire opened again
  leaves them out. A line that goes on where the game ends becomes a comment,
  so it isn't one more move to guess. Unlike ChessBase it keeps the game's
  own comments, and Undo takes it out.
- **Not built:** Talk (spoken comments; the user doesn't want it).
  Assisted analysis (ENG-10) is off while a game is trained: it would give
  the move away.
  A training lasts until its game is closed; it isn't saved.

### UI — Board & windows

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| UI-01 | 2D board: themes, piece sets, coordinates, flip, last-move/check highlight, legal-move hints | CB+FR | P1 | CORE-01 | Board colours in Settings and Board appearance: five of our own, Lichess's and chess.com's (flat; the patterned Lichess boards as their average colours). Board background: plain, seven colours, wood and metal |
| UI-02 | Move input: drag, click-click, keyboard SAN typing, promotion picker | CB+FR | P1 | UI-01 | |
| UI-03 | Notation pane: nested/indented variations, collapse, inline comments, click-to-jump | CB+FR | P1 | GAME-01 | The hardest UI component. Prototype early |
| UI-04 | Dockable/resizable panels; saved layouts | CB+FR | P2 | — | First pass done (2026-10-01): every panel tab (Notation, Opening tree, Reference, Engine analysis, Game list) docks to the left, right, top or bottom side, as a group of its own or into another group, by dragging or from the tab's menu; dividers resize the sides and groups (keys too); View ▸ Reset layout; the whole layout is saved in the `layout` pref (version 2). Spec: [workspace-ui.md](workspace-ui.md). Free docking, floating panels and named layouts later (T-1) |
| UI-05 | Tabs for multiple games/DBs | CB | P1 | — | |
| UI-06 | Game-list board preview on hover/selection | CB | P2 | DB-03 | |
| UI-07 | Position setup editor (castling, e.p., side to move, clear/start, from FEN) | CB+FR | P1 | CORE-03 | |
| UI-08 | 3D animated boards | CB+FR | P5 | UI-01 | |
| UI-09 | Light/dark themes, font scaling, HiDPI | CB+FR | P1 | — | App colours in Settings, each for light and dark: our own (Tournament) and six after T3 Code's themes |
| UI-10 | Customizable shortcuts; command palette | CB | P2 | — | Palette not in CB. A modern upgrade |
| UI-11 | Localization (UI + piece letters) | CB+FR | P3 | CORE-02 | |
| UI-12 | Sounds, move animation speed | FR | P2 | UI-01 | |
| UI-13 | Table notation view (variations in parallel columns) | CB | P4 | UI-03 | |
| UI-14 | Multiple boards/windows, multi-monitor | CB | P3 | UI-04 | |
| UI-15 | Status bar with background-task progress | CB | P2 | INF-01 | |
| UI-16 | Context menus everywhere | CB+FR | P1 | — | |
| UI-17 | Touch-friendly mode | CB | P4 | UI-01 | |
| UI-18 | Ribbon toolbar: labelled groups (Clipboard, Game, Reference, Analysis, Database, View) that collapse on narrow windows | CB | P2 | — | Done (2026-09-30): one row at any width; labels drop, then groups collapse into dropdowns from the right. View shows the Notation, Opening tree and Reference tabs (UI-19, OPEN-14) and has Reset layout (UI-04). On pages since UI-20. Spec: [workspace-ui.md](workspace-ui.md) |
| UI-19 | Panel tabs beside the board (Notation, Opening tree, Reference) | CB | P2 | UI-03 | Done: Notation and Opening tree (2026-09-30), Reference (2026-10-01, OPEN-14). A tab queries only while it shows; the active tab is saved in the `layout` pref. Since UI-04 every panel, Engine analysis and Game list included, is a tab that can be docked anywhere. Spec: [workspace-ui.md](workspace-ui.md) |
| UI-20 | Ribbon pages: Home, Insert, Board, Report, Analysis, Training, Database and View, instead of one page | CB | P2 | UI-18 | Done (2026-12-29): page tabs over the groups, with Save, Undo and Redo on every page; folds to the tabs (Ctrl+F1). Commands that were only in the notation, the board settings or the status bar are in it too. The user chose it from a [mockup](https://claude.ai/artifact/YM47Czy1Fixtv8BegWdzLP), which also places the commands still to build. Spec: [workspace-ui.md](workspace-ui.md) › 2b |
| UI-21 | Full-screen window | CB | P2 | — | |
| UI-22 | Always promote to a queen | CB | P2 | UI-02 | A board option; needs a key or menu for the other pieces |
| UI-23 | Move slider: drag through a game | CB | P4 | UI-03 | |
| UI-24 | Automatic replay: plays through a game by itself, at a chosen speed | FR | P4 | UI-03 | |
| UI-25 | Extra panes: an analysis board, a second opening book, a 2D control board | FR | P4 | UI-04 | The control board is for playing on a 3D board (UI-08) |

### QOL — Quality of life

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| QOL-01 | Session restore (reopen DBs, games, positions, layout) | CB | P2 | INF-02 | |
| QOL-02 | Unsaved-change prompts; replace-game vs save-as-new; recovery after crash | CB+FR | P1 | INF-03 | |
| QOL-03 | Next/previous game in current list/filter without leaving board | CB | P1 | SRCH-14 | |
| QOL-04 | Drag games between DBs / onto board | CB | P2 | DB-06 | Done 2026-09-29 (pointer drags; Shift moves) |
| QOL-05 | Cancellable long operations with ETA | CB | P1 | INF-01 | |
| QOL-06 | Copy board as image (PNG/SVG) | CB+FR | P2 | UI-01 | **Done** (2026-09-29): "Board image ▾" in the ribbon copies PNG or SVG, or saves either; theme colours, coordinates, last move, check and drawings; three sizes |
| QOL-07 | Remember column widths/sort/filters per DB | CB | P2 | INF-02 | |
| QOL-08 | Onboarding: sample DB, bundled engine, first-run import wizard | FR | P2 | ENG-09 | Done: welcome guide on first run, 12 classic sample games, engine check, PGN → new database wizard |
| QOL-09 | Share game via link / QR code (CB18) | CB | P4 | NET-03 | |
| QOL-10 | Global "go to position": paste FEN anywhere to jump & tree-search it | — | P2 | SRCH-03 | Done: Ctrl+V outside a text box or "Go to position…"; FEN, FEN tag or Lichess link |
| QOL-11 | Game history: back and forward through the games looked at, and a list of them by day | CB | P2 | QOL-01 | ChessBase also keeps a copy of every game opened or entered |
| QOL-12 | Input mode: enter many games quickly, the event's details kept from one to the next | CB | P3 | GAME-03 | |

### NET — Online & cloud

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| NET-01 | Download games by username from Lichess / Chess.com APIs, incremental sync | CB | P2 | IO-01 | CB18 has a built-in Chess.com API. Done (2026-10-23): Download games… in the ribbon's Database page and in the empty game list. A player's games, oldest first with clock times (and Lichess's evals), into a new database named after them or into the open one, by time control (Chess.com has no classical), rated only, all of them, from a date, or new ones only (from where the last download of the same games into it got to, all of them the first time). Games the database has already, told by their page, are skipped, so downloading again adds only the new ones and finishes one that stopped. Variants are left out. A job (`chess_net::download_into`), one at a time, Cancel at once. Deleted games count as there until the database is compacted. With the Lichess login (NET-11), one's own Lichess games come 3× as fast. Databases kept up to date (2026-11-12): see NET-14. Not yet: updating on a schedule while the app runs; with new ones only, a Lichess correspondence game still being played at the last download comes only with "All of them" |
| NET-02 | Search huge online DBs (Lichess explorer; CB online DB of ~10M games) | CB | P3 | NET-01 | |
| NET-03 | Cloud DBs / sync across devices (CB "My Games", "My Moves") | CB | P4 | DB-01 | Phase 1 done (2026-11-10): a self-hosted server, `chess-server` (`server/`, [server.md](server.md)), for several users' databases, in a container behind Caddy. Accounts with an admin role: the first admin from a setup token or the CLI, Argon2id passwords, browser sessions (cookie, CSRF token, Origin check) and API tokens, throttled logins, disabled users stopped at once. Each database is private (its owner only, not the admin either), shared (named users, read or read/write) or server-wide (every user reads; only an admin makes one); the admin sees metadata, sets quotas and deletes, never reads games or changes who can. A JSON API to list databases, page the game list sorted and filtered by header search, read a game (PGN and move tree), and the position tree with top games and lines, shaped like the app's DTOs. Imports as jobs, the position index built after: PGN uploads (size-limited), and for the admin PGN or ChessBase `.cbh` from the server's import folder, private by default (a Mega Database is sold per user; server-wide is for free data such as TWIC). A Svelte admin UI embedded in the binary: users, databases, imports, jobs, disk. Gaps filled (2026-11-11): the games reaching a position (SRCH-03) and a streamed PGN export with the list's criteria; a search across databases (SRCH-13); deleting and restoring games, duplicates (DB-08) and compaction (game ids change: an `idEpoch` per database); deleting users with their databases, ownership transfers offered and accepted, invites, open sign-up (off by default), reset links and "Forgot password" by e-mail, an Account page for users; jobs kept in SQLite, imports going on after a crash or restart; online backups (never downloadable), idle databases closed, rate limits, an audit log without content, Prometheus metrics; TWIC updates (NET-06). Files on the server's disk aren't encrypted. Phase 2 in part (2026-11-16): games edited and added through the API by permanent id (an edit refused when the game changed since the client's copy of it), a journal of changed games in the store (schema version 3), and routes for copies (parts with permanent ids, changes since, finding games after a compaction); the app's offline copy (NET-14) follows edits and deletions both ways and goes on through compactions. Encrypted backups (2026-11-16): with a key file, every file of a backup is sealed (XChaCha20-Poly1305), and `chess-server backup decrypt` makes a plain one to restore from; the live data directory relies on disk encryption. Next: opening a server database in the app without a copy, shared DTOs, a player web UI (NET-09), a sealed (encrypted) mode for the live databases, concurrency for many users (one mutex per database now) |
| NET-04 | Live broadcasts viewer (Lichess broadcast API; CB Playchess/live DB) | CB+FR | P4 | NET-01 | |
| NET-05 | Playing server (Playchess) | CB+FR | P5 | — | Out of scope. Link to Lichess |
| NET-06 | Auto-updater for TWIC weekly issues into a reference DB | — | P3 | IO-01, DB-08 | Replaces Mega DB weekly updates. Server side done (2026-11-11): `chess_net::twic` finds the newest issue and fetches issue N's PGN; the server imports each new issue into a database the admin owns, weekly or when asked, none twice. No app UI yet |
| NET-07 | Online tablebase lookup (lichess tablebase API) | CB+FR | P2 | — | |
| NET-08 | Cloud eval lookup (Lichess cloud-eval; CB "Let's Check") | CB+FR | P3 | — | |
| NET-09 | Web/mobile companion app | CB | P5 | NET-03 | |
| NET-10 | Shared/collaborative DBs | CB | P5 | NET-03 | |
| NET-11 | Lichess login: OAuth (PKCE) or a pasted token, kept in the OS's credential store | — | P2 | NET-01 | Done (2026-11-10): in the study dialogs (IO-10, NET-12). Log in to Lichess… opens the browser on Lichess's page, which sends it back to the app on 127.0.0.1 (scopes `study:read study:write`), with Cancel; or Use a token instead, for a personal token that can read and write studies. The token goes to the system keyring (Secret Service on Linux, Credential Manager on Windows, keychain on macOS), or lasts until the app closes where there is none, as the dialog says; the settings keep only the username. Log out revokes the token. A token Lichess no longer takes is forgotten. NET-01 downloads of the user's own games use it (3× as fast). Not yet: other scopes, more than one account |
| NET-12 | Send games to a Lichess study | — | P2 | NET-11 | Done (2026-11-10): Send to study… in the ribbon's Database page (the list's games: its filter, or all of them) and in the game list's menu (the selected ones). Each game a chapter of a new study (private by default; 64 chapters a study, so more games make "Name (1/3)", "(2/3)"…) or of one of the user's that has room, sent from the app's own PGN writer, as a job. Lichess makes 30 new studies a day per account: at its refusal the export stops and says which games went to which study and that the rest can be sent tomorrow; over 1,920 games is refused before asking. The games in the database don't change. What Lichess keeps of the games sent, checked on lichess.org (2026-11-12): [NET-13 round-trip check](#net-13-round-trip-check) › On lichess.org (moves, variations, comments, arrows, highlights, clocks to the second, start positions and orientation stay; evals, `%emt`, comments before a variation's first move, `$142` and `EventDate` go). Not yet: writing the chapters' URLs back (NET-13) |
| NET-14 | A database kept up to date from online sources: a player's games on Lichess or Chess.com, a Lichess study, a database on the self-hosted server | — | P2 | NET-01, IO-10, NET-11, NET-03 | Done (2026-11-12): **New from Lichess, Chess.com or server…** in the library makes a database from sources and opens it, where its first update starts; **Keep up to date…** in the ribbon's Database page sets the open database's sources (several, mixed) and whether it updates when opened; **Update** brings only the new games in, as one job (one download at a time with NET-01's). Each source notes how far it got after each step, so a Cancel or a failure keeps what came and the next update goes on from there: a player's games from the newest one's time (`Period::Since`, the keys skip repeats), a study with `If-Modified-Since` (a 304 when unchanged), a server database by game number in parts of 2,000 (`sync/games?idFrom=&idTo=&idEpoch=`, `chess_net::server`), each game keeping its permanent id there as its origin. Server copies kept in step both ways (2026-11-16, NET-03 phase 2): each update first sends back the games saved, deleted or restored in the copy (refused by the server when the game changed there since, or with read-only access: the edit is then kept as a new game in the copy, which takes the server's version), then takes the games edited, deleted or restored on the server since (its journal of changed games), finds its place again after a compaction there, and skips games it has when a part comes again. The server sign-in takes a password once and keeps an API token for this computer in the OS's credential store (revoked on Sign out). A source that fails doesn't stop the others; the ribbon's tooltip says when and how the last update went. Settings: `syncedDatabases` (by folder, apart from the list views). A player's games can be limited to one color and to a range of days (Lichess is asked with `color`, `until`; both sites are filtered on this side too). An account can also take **only its latest N games**: its first update asks for them newest first (Lichess `sort=dateDesc`, Chess.com's months backwards) and stops at N, later updates bring every game since; with a Keep only the latest limit a first update needs no more than the limit. A database of players' games can have a **limit** on its live games (every game it has, hand-added ones too) over all its accounts together: **Keep only the latest** (the oldest by date over it are marked as deleted after each update, and stay until Compact) or **Stop updating when the limit is hit** (each download is cut at the room left). Not yet: for players' games and studies, games changed, deleted or undeleted on the source since they came over (they only add); for a server copy, sending back games added in it, edits other than saving a game or deleting and restoring (renaming a player everywhere, Find duplicates, moving games out), and edits of a copy with several server sources; updating on a schedule while the app is open, an app UI for TWIC (NET-06), a list of kept-up-to-date databases in the library |
| NET-13 | Linked two-way study sync: games in a database kept in step with a Lichess study's chapters | — | P3 | NET-12, permanent game ids | Done (2026-11-16): **Sync** in the ribbon's Database page ([`net-13-sync.md`](net-13-sync.md) › The sync). Not linked, it's Link to a study…: a new study for the database's games (private by default) or one of the user's (a static copy's own study offered, its games matched by ChapterURL), both ways (the default) or follow only. Linked, the dialog shows at once what a sync would do ("3 new games here to send, 2 changed here, 1 changed on Lichess"), and one confirm does it as a job: new games here become chapters (`import-pgn`), games changed here go to their chapters (`…/moves`, `…/tags`; only what Lichess holds, the movetext on one line), chapters changed on Lichess come here (evals and all that only the database holds kept), games changed on both sides merge three ways on the move tree when that's clean and small, new chapters come as new games, a chapter removed on Lichess marks its game as deleted here; anything else waits for the user (Sync (n)), never overwritten, with Keep this database's, Keep Lichess's and Keep both (a marked copy). Send to study… can link too (2026-12-23): "Keep this database in sync with the study", ticked by default when the whole database goes, makes, fills and links a new study in one job, or opens the Sync preview for one of the user's; not for some of the games or over 64. Games open in a tab are left; a 429 is waited out; safe to run again. Run on lichess.org on a private study (2026-11-16). Not yet: cloud/server databases, more than one study per database, keeping a collaborator's comment spacing on a push, the chapters of games deleted here removed by default. Its first part was: permanent game ids, which survive compaction (database format version 3, `docs/file-format.md` › Permanent game ids; a copy into another database records the original's). Next the chapter URLs written back (a table keyed by permanent id, like `games.origins`), and Lichess's chapter API (`/api/study/{id}/{chapter}/moves`, `…/tags`, `DELETE …/{chapter}`) with `Last-Modified` to see what changed on each side. Prerequisite built (2026-11-12): the study round-trip check and `replace_chapter_moves` (the moves endpoint), see [NET-13 round-trip check](#net-13-round-trip-check) below. Run on lichess.org (2026-11-12): the moves endpoint takes a whole PGN and replaces a chapter's tree in place, its id and URL kept; Lichess drops evals, `%emt`, comments before a variation's first move and `$142`, rounds clocks to the second, adds a result comment to a game's last move when that move has no comment, and puts its own ECO, Opening and Annotator (results there) |
| NET-15 | ChessBase cloud databases: copies kept up to date, and sent back | CB | P3 | IO-03, NET-14 | Done for reading (2026-12-23), as [`chessbase-cloud.md`](chessbase-cloud.md) describes; the protocol is ChessBase's own and undocumented. **New database › From ChessBase cloud** logs in (the password is sent once; the token goes to the system keyring), lists the account's databases and downloads the picked ones, a database here for each or all in one, as one job a Cancel or a failure can go on from. **Update** (NET-14's, and on opening) loads only the games whose number or change stamp is new: a game changed there replaces the one here; one edited on both sides stays, and ChessBase's version comes in next to it; one deleted there stays here. Moves, variations, comments, symbols, arrows and highlights, set-up positions. **Keep up to date… › Send to ChessBase** (2026-12-24) sends the games new and edited here, only when asked, never over a version the last update hasn't seen, and deletes nothing there; a database with no sources can be put in the cloud as a new one. Checked on the real server with databases made for it. Not yet: comparing two versions side by side, a column in the game list, the source and annotator, null moves (the line stops there), other annotations (training, medals, media). Checked against the user's own account: 347 games, 13 of the 14 also in ChessBase 16's cache move for move, the 14th edited since |
| NET-16 | Update, Pull and Push buttons for everything a database is connected to | — | P2 | NET-13, NET-14, NET-15 | Done (2026-12-24): the ribbon's **Update** brings in what's new and sends what changed here, for a copy of a server database, a copy of a ChessBase cloud database and a database linked to a Lichess study; **Pull** and **Push** beside it do one of the two, and Push counts what it would send ("Push (3)", by the last sync). Players' games and static studies only come in. Over 200 games are sent only after asking. Opening a database never sends new games: it pulls, and sends only a server copy's edits, as before. Conflicts are left or kept twice as each of the three already did, and a study's chapters are only deleted from the Sync dialog. New with it: games made in a copy of a server database go to the server ([server.md](server.md) › The desktop app's copy). ChessBase has no push without a pull: its changes come in first |

#### NET-13 study links

Built (2026-11-12), not used by the app yet: a game's **link to a study
chapter**, kept in the database (`games.links`, keyed by permanent id like
`games.origins`; `docs/file-format.md` › `games.links`). Per linked game:
the study and chapter ids, the mode (follow only or two-way; a static copy
has no link), the study's `Last-Modified`, the **base snapshot** (Lichess's
own export of the chapter, fetched again after a push; deflated) and the
**local-only layer** (what only we hold of the game, made by `chess-net`).
`chess_db::Database`: `set_link`, `set_links`, `link`, `remove_link(s)`,
`link_by_chapter`, `remove_chapter_link`, `links_of_study`, `links`; a
chapter pulled in comes with its link in one commit
(`PreparedGame::with_link`). One game per chapter. Links stay through
edits, deletion, undeletion and compaction; a copy into another database
isn't linked. **No format version bump**: an older app ignores the file and
can't make a link point at another game; what it leaves is the links of
games its compaction removes, which nothing finds and the next compaction
here drops. Next: what's held on each side (the local-only layer), then
follow only with change detection, the tree merge, push, the conflict
dialog (all built since, below).

**What each side holds** (built 2026-11-12, `chess_net::study::layer`;
[`docs/net-13-sync.md`](net-13-sync.md)): `lichess_projection` (the game cut
down to what lichess.org kept in the round-trip check: no evals, `%emt`,
comments before a variation's first move or NAGs off its list; clocks to the
second; no ECO, Opening, Annotator, EventDate or study tags),
`local_only_layer` (the rest, by move path), `apply_layer` (it put back on a
pulled game; what has no move left comes back as orphaned), and
`normalize_for_compare` and `is_lichess_addition` for the merge. Exact:
projection plus layer is the game, also through an emulation of
lichess.org.

**The sync** (built 2026-11-16, `chess_net::study::merge` and
`chess_net::study::sync`, the Sync button; the rules, what lichess.org did
and the open questions are in [`net-13-sync.md`](net-13-sync.md) › The
sync): a plan (the preview) and its apply, three-way merge with
proptests, pending merges kept in the link's layer bytes (no format
change), resolve. From the command line: `cargo run -p chess-net --example
study_sync -- plan|apply DB STUDY_LINK` (or `new "Name"`, `--follow`),
`status DB`, `resolve DB UID mine|theirs|both` (`LICHESS_TOKEN`). Tested
against the stand-in Lichess (`tests/sync.rs`, `scripts/smoke/study-sync.js`)
and run on lichess.org.

#### NET-13 round-trip check

What Lichess keeps, changes or drops of annotated games, so that a sync
doesn't take its normalisation for edits (phantom conflicts). It sends the
games to **one new private study** with the app's own PGN writer, through
the same code as Send to study… (`export_to_studies`), fetches the study back
through the same code as Import study… (`fetch_study`), then **replaces the
first chapter's moves in place** with an edited version of its game
(`chess_net::study::replace_chapter_moves`, `POST
/api/study/{id}/{chapter}/moves`) and fetches that chapter again. Every side
is read with chess-core's PGN reader and the **move trees are compared, never
the text** (`chess_net::study::roundtrip`).

```sh
# Against lichess.org: a token with study:read and study:write, from LICHESS_TOKEN only
LICHESS_TOKEN=lio_… cargo run -p chess-net --example study_roundtrip
# Another PGN file (64 games at most), and the report and each step's PGN kept in a folder
LICHESS_TOKEN=lio_… cargo run -p chess-net --example study_roundtrip -- games.pgn --out target/roundtrip
# Against the stand-in Lichess, which keeps everything
cargo run -p chess-net --example lichess_standin -- 18431 &
CHESSDB_LICHESS_URL=http://127.0.0.1:18431 LICHESS_TOKEN=lio_standin_roundtrip cargo run -p chess-net --example study_roundtrip
```

- **The games:** `testdata/pgn/study-roundtrip.pgn`, six games with comments
  (also before a variation's first move and before the first move), nested
  variations, several variations at one move, NAGs of every kind, arrows and
  highlights in the four colours, clocks, evals, an `%emt`, two custom start
  positions, Orientation tags (white, black, none), promotions, en passant,
  castling, and non-ASCII names, tags and comments.
- **The report**, for the round trip (all games together, then a line per
  game) and for the replaced chapter: per feature, how many stayed the
  **same**, **changed**, were **dropped** or **added**, with where (game,
  move). Features: moves, variations, variation order, comments (one moved
  or merged into another counts as changed), NAGs, arrows, highlights,
  clocks, evals (a value only written another way, `0.30,20` → `0.3`, is
  said so), other `[%…]` commands, start position, orientation, tags. The
  `StudyName`, `ChapterName` and `ChapterURL` tags a study adds aren't
  counted. Moves are matched by what they play, so a variation put elsewhere
  among its siblings is the same variation in another order, and the
  annotations of a line that went or came count with the line. The
  replaced chapter is sent with eight edits (a comment changed and one
  added, an arrow, a highlight and an eval added, a NAG added and one
  changed, a clock changed, the variations of a move reordered, one
  removed and one added), under the chapter's tags as Lichess has them; the
  report says whether the chapter kept its id. Then notes: what Lichess
  said, what our reader warned about. A game Lichess didn't take (or one
  too long to send) has no chapter: when the study has fewer chapters than
  games, each game is compared with the chapter that has its main line or
  its event, site, date, round and players, never just the one at its
  place, and an empty first chapter Lichess kept is left out.
- **Limits:** one study per run (of the 30 Lichess makes a day per account),
  64 chapters at most (more is refused before asking), the token's scopes
  checked before anything is made, one request at a time and each sent once
  (a 429 ends the check, never waited on and asked again); the study stays
  on the account. It exits non-zero only on errors,
  not on differences; once the study is made, an error (the games not
  taken, the study not fetched back, a failed push) still prints and saves
  the report so far, with the study's link.
- **Tested** against the stand-in (`crates/chess-net/tests/study_roundtrip.rs`):
  a server that keeps everything (only the Orientation it adds differs), one
  that drops clocks and evals, a failed push, a check that stops after
  making its study, a game it doesn't take (with and without the empty
  first chapter kept), a first game whose moves it drops, a 429 that ends
  the check; `--out`'s files (no token in them, nothing left of an earlier
  run).

##### On lichess.org, 2026-11-12

Run once with the fixture, on the user's account: one private study
(named with the UTC date, "Round-trip check 2026-11-13"), 6 games sent and
6 chapters back. Lichess took every game, and `initial=true` replaced the
empty first chapter. The report and each step's PGN stayed in
`target/roundtrip` (not committed).

**The games sent and fetched back** (`import-pgn`, then the study's export):

| Feature | Same | Changed | Dropped | Added | What Lichess did |
|---|---|---|---|---|---|
| Moves | 165 | 0 | 0 | 0 | Kept, with promotions to every piece, en passant and both castlings |
| Variations | 16 | 0 | 0 | 0 | Kept, nested ones too |
| Variation order | 12 | 0 | 0 | 0 | Kept |
| Comments | 20 | 0 | 1 | 2 | **A comment before a variation's first move is dropped** (`({The Hungarian, quiet:} 3... Be7 …)`); the one before the game's first move stays. **Added: `{ 1-0 White wins. }` and `{ 1/2-1/2 The game is a draw. }`** on the main line's last move, in the two games with a result whose last move had no comment (not where it had one, not in `*` games). Text as sent, non-ASCII and emoji too |
| NAGs | 38 | 0 | 1 | 0 | `$142` dropped (not one of Lichess's glyphs). Kept: `$1 $2 $4 $5 $6 $7 $13 $14 $18 $22 $36 $40 $44 $132 $140 $146` (the move ones written `!`, `?!`…) |
| Arrows (`%cal`) | 8 | 0 | 0 | 0 | Kept, in the four colours |
| Highlights (`%csl`) | 12 | 0 | 0 | 0 | Kept, in the four colours, before the first move too |
| Clocks (`%clk`) | 37 | 1 | 0 | 1 | **Rounded to the second** (`0:04:57.5` → `0:04:58`). **Added** where a move had only `[%emt 0:00:04]`: `[%clk 0:04:54]`, the player's last clock (0:04:55) less the 4 s plus the 3 s increment of `TimeControl "300+3"` |
| Evals (`%eval`) | 0 | 0 | 33 | 0 | **All dropped**: pawns, mates (`#7`), with a depth (`0.25,22`) |
| Other `[%…]` | 0 | 0 | 1 | 0 | `%emt` dropped (made a clock, above) |
| Start position | 2 | 0 | 0 | 0 | Kept as sent (below) |
| Orientation | 3 | 0 | 0 | 3 | `white` and `black` kept; `white` added to the games without one |
| Tags | 52 | 3 | 1 | 8 | Below |

- **Tags:** kept as sent: Event, Site, Date, Round, White, Black, Result,
  WhiteElo, BlackElo, WhiteTitle, BlackTitle, TimeControl, Termination,
  Annotator, SetUp, FEN, non-ASCII values too. **ECO and Opening are
  Lichess's own**: it names the opening from its book and overwrites ours
  (ECO `C58` → `C59` and `B03` → `B02`; `B12` stayed, as it agreed; Opening
  "Caro-Kann Defense: Advance Variation" → "…, Short Variation"), adds them
  where there were none, and gives games from a position `?` for both.
  Added: `Annotator "https://lichess.org/@/{owner}"` to each game without
  an Annotator, `Variant "Standard"` (our reader doesn't keep it), and the
  StudyName, ChapterName and ChapterURL a study gives (not counted).
  Dropped: `EventDate`. They come back in Lichess's order.
- **Start positions:** both kept exactly: the FEN (side to move, halfmove
  clock, the move numbers 41 and 50), `SetUp`, `Orientation "black"`, the
  comment and highlights before the first move, a variation at the first
  move, and the promotions. Lichess gave them `ECO "?"` and `Opening "?"`.
- **In the text** (which the check doesn't compare): Lichess writes a
  move's comment and its `[%…]` commands as two comments (`{ text } {
  [%csl …] [%clk …] }`), and keeps as part of the comment the line breaks
  our PGN writer puts in a long one (it wraps at 80 columns): "The\nItalian."
  came back with the break, and the same comment sent again wrapped elsewhere
  came back without it. Our reader makes any run of whitespace one space and
  joins a move's comments with a space, so neither shows in the tree.

**A chapter's moves replaced** (`POST /api/study/{id}/{chapter}/moves`, game
1 with the eight edits, under the chapter's tags as exported): Lichess
**took the whole PGN, tags and all** (StudyName, ChapterName, ChapterURL,
ECO, Opening…), and the chapter **kept its id and URL** (its export by id
has the same ChapterURL) and its tags (sent unchanged: whether the moves
endpoint ignores other tags wasn't tried). **Every edit came back but the
eval**: a comment changed and one added, an arrow and a highlight added, a
NAG added and one changed, a clock changed, a move's variations reordered,
one removed and one added with its comment. What went is what goes on
import: the evals, `%emt` (made a clock again), the comment before a
variation's first move, `$142`, and the clock rounded.

| Feature | Same | Changed | Dropped | Added |
|---|---|---|---|---|
| Moves | 52 | 0 | 0 | 0 |
| Variations | 8 | 0 | 0 | 0 |
| Variation order | 6 | 0 | 0 | 0 |
| Comments | 12 | 0 | 1 | 0 |
| NAGs | 21 | 0 | 1 | 0 |
| Arrows | 7 | 0 | 0 | 0 |
| Highlights | 7 | 0 | 0 | 0 |
| Clocks | 6 | 1 | 0 | 1 |
| Evals | 0 | 0 | 6 | 0 |
| Other `[%…]` | 0 | 0 | 1 | 0 |
| Orientation | 1 | 0 | 0 | 0 |
| Tags | 11 | 0 | 0 | 0 |

Not tried (nothing of it in the fixture or the run): two move NAGs, or two
position NAGs, on one move; `$3`; the result comment after a push (game 1's
result is `*`); other tags in the moves endpoint's PGN, and `…/tags`;
several comments on one move, or line breaks typed on Lichess; a game
Lichess refuses; variants.

### PUB — Printing, publishing & export

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| PUB-01 | Print games with diagrams, layout options | CB+FR | P3 | UI-01, IO-02 | PDF generation |
| PUB-02 | Export diagram PNG/SVG; animated GIF of game | CB | P2 | UI-01 | |
| PUB-03 | Export HTML (static web replayer) | CB | P3 | IO-02 | |
| PUB-04 | Export DOCX/RTF/LaTeX (xskak) | CB | P4 | IO-02 | |
| PUB-05 | Print crosstables, repertoire, reports | CB | P4 | DB-16, OPEN-07 | |
| PUB-06 | QR codes for games/positions | CB | P4 | QOL-09 | |
| PUB-07 | Scoresheet printing | CB | P4 | — | |

### HW — Hardware & accessibility

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| HW-01 | DGT / electronic board support | CB+FR | P4 | UI-02 | |
| HW-02 | Voice move input (CB18) | CB | P4 | CORE-02 | |
| HW-03 | Move speech output / screen-reader accessibility | FR | P4 | CORE-02 | |

### AI — AI features

| ID | Feature | Src | Tier | Depends on | Notes |
|---|---|---|---|---|---|
| AI-01 | LLM chat about the position, grounded on engine output (Fritz 20 AI chat) | FR | P4 | ENG-02 | Ground it on engine output to avoid hallucinated lines |
| AI-02 | Natural-language game commentary (Fritz 20: ~170 themes, voice output) | FR | P4 | AI-04, ANL-02 | |
| AI-03 | LLM opening tips / player bios (CB18 ChatGPT integration) | CB | P5 | — | |
| AI-04 | Theme/pattern classifier (pins, forks, outposts, IQP, space, king attack…) | CB+FR | P3 | CORE-01, ENG-01 | Shared base for SRCH-11, ANL-08, AI-02, TRN-01 themes |

---

## 4. Suggested build phases (derived from tiers + dependencies)

> **Status (2026-09-26, late):** every P0 item, and of P1: UI-01/02/03/05/07/09/16,
> GAME-03…07/16/17, DB-02…06 (DB-04 and DB-07 in part), DB-13, SRCH-01…04/14, OPEN-01/11,
> ENG-01/02/03/05/09, ANL-01/04, IO-08/11/12, INF-02/03/04, QOL-01/02/03/05.
> Open P1 work: more piece sets (UI-01). Status: the [Feature Status doc](https://claude.ai/artifact/SfWucTSjakLh9oNSWSNQrV#93fdfc30-cba2).
>
> **Phase 3 (P2), started 2026-09-29:** QOL-04 (drag games onto another database, the
> board or the tab strip, which also completes DB-06's copy/move between databases),
> QOL-06 (board as a PNG/SVG image), QOL-07 (list sort, column widths and filter per
> database), QOL-08 (welcome guide, sample games, import wizard), QOL-10 (go to a pasted
> position), UI-19 (panel tabs: Notation, with the eval graph, and Opening tree beside the
> board; 2026-09-30), UI-18 (the ribbon, with IO-08's paste game and the reference
> dropdown; 2026-09-30), OPEN-14 (the Reference tab, the third panel tab; 2026-10-01),
> UI-04 (first pass: panel tabs dock to the four sides of the window; 2026-10-01).


| Phase | Goal | Contents |
|---|---|---|
| **0 — Foundation** | Headless engine you can test | CORE-01..04, GAME-01/02, IO-01/02, DB-01/02, INF-01..04. Benchmarks: import Lichess monthly PGN, round-trip PGN |
| **1 — Database MVP** | Replace a PGN viewer + SCID for browsing | UI-01/02/03/05/07/09/16, DB-03..07, DB-13, SRCH-01/02/14, GAME-03..07/16/17, IO-08/11/12, QOL-02/03/05 |
| **2 — Analysis** | Replace Lichess analysis board, offline | ENG-01/02/03/05/09, ANL-01/04, SRCH-03/04, OPEN-01/11 |
| **3 — Preparation** | The "ChessBase" value | OPEN-02/03/05/08/10, REF-01/02, NET-01/07, SRCH-05/06/08/12, DB-08/09/11/16/17, ENG-04/06/07/08/14, ANL-02/03/06, GAME-08/11/12, IO-06/09/10, PUB-02, QOL-01/04/06/07/08/10, UI-04/06/10/12/15 |
| **4 — Fritz side** | Play & train | PLAY-01/02/04/09/11/13/14, TRN-01/06, then PLAY-03/06/07, TRN-02/03/05/09, ENG-12 |
| **5 — Power** | Differentiators | IO-03 (CBH import), SRCH-07/09/10/13, OPEN-06/07/09/12/13, ANL-05/07/09, DB-10, AI-04, ENG-10/11/13, NET-02/06/08, PUB-01/03 |
| **6 — Later** | Everything P4 | Style report, personalities, AI commentary, DGT, voice, cloud sync… |

---

## 5. ChessBase ecosystem features → open replacements

| ChessBase / Fritz service | What it gives | Open replacement |
|---|---|---|
| Mega Database / Big Database (~10M games, weekly updates) | Reference DB | TWIC (weekly PGN), Lichess Elite DB, Lichess masters explorer |
| Online Database / Live Book | Huge online tree | Lichess opening explorer API (masters + all Lichess games) |
| Let's Check | Shared deep evals | Lichess cloud-eval API + local eval cache |
| Engine Cloud | Rented remote engines | SSH/remote UCI to own machine |
| Fritz engine / Fritz neural net | Strong engine | Stockfish (GPL, separate process), Lc0 |
| Fritz Powerbook / CTG books | Opening book | Polyglot books generated from our own DBs |
| Playchess | Play online | Link out to Lichess (and read its broadcasts) |
| Player Encyclopedia | Photos, bios | FIDE rating list download (IDs, titles, ratings) |
| Tactics training DB | Puzzles | Lichess puzzle DB (CC0) |
| ECO/opening keys | Classification | lichess-org/chess-openings (CC0) |
| Mobile app / cloud DB | Sync | Deferred (needs a server) |

---

## 6. Open questions for the build spec

1. ~~**Platform/stack**~~ **Decided: Rust + Tauri 2.** See [stack.md](stack.md).
2. **CBH import priority**: how important is migrating existing ChessBase users? That decides whether IO-03 is P2 or P5.
3. **Target scale**: 10M games (Mega-scale) sets the SRCH-04 index design. 1M games allows a much simpler design.
4. **Fritz side in v1?** One app with both sides (recommended: shared core) or DB-first and play later?
5. ~~**License**~~ **Decided: GPL-3.0-or-later.** See [stack.md](stack.md).
6. **Opening tree vs Reference tab** (OPEN-01 vs OPEN-14): both are tabs for now; the user will say whether they merge or the tree gets another job (T-4 in [workspace-ui.md](workspace-ui.md)).

---

## Sources

- [A quick and complete review and overview of ChessBase 18](https://en.chessbase.com/post/a-quick-and-complete-review-and-overview-of-chessbase-18)
- [ChessBase 18: New dimensions in study and preparation](https://en.chessbase.com/post/chessbase-18-new-dimensions-in-study-and-preparation)
- [Review: Fritz 20 – A revolutionary leap forward in chess software](https://en.chessbase.com/post/review-fritz-20-a-revolutionary-leap-forward-in-chess-software)
- [Brand new release: Fritz 20](https://en.chessbase.com/post/brand-new-release-fritz-20)
- [Fritz 20 (ChessBase shop)](https://shop.chessbase.com/en/products/fritz_20)
- [Fritz (chess) — Wikipedia](https://en.wikipedia.org/wiki/Fritz_(chess))
- Long-standing features (keys, medals, search masks, repertoire, Search Booster, Fritz play modes) come from ChessBase/Fritz documentation across versions 9–19. Version attribution for older features is approximate.
