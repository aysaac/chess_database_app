# Smoke test harness

`scripts/smoke/run.sh [driver.js] [out-dir]` launches the app in dev mode
on a private headless display and runs a driver script inside the webview.
It exits 0 only if the driver logs `done`. It doesn't touch the user's
desktop, so it's safe to run while they work.

```sh
scripts/smoke/run.sh                            # basic.js
scripts/smoke/run.sh scripts/smoke/layout.js    # any other driver
# The same on Windows (the window opens on the desktop; PowerShell 5.1+)
powershell -ExecutionPolicy Bypass -File scripts\smoke\run.ps1 [scripts\smoke\layout.js]
```

## How it works

Debug builds only. `app/src-tauri/src/lib.rs` evaluates the file in
`CHESSDB_SMOKE` after page load. `app/src/main.ts` exposes
`window.__chessdb = { db, game, jobs, analysis, prefs, tree, panels, dock, reference, onboarding, notices, library, appearance, online, lichess, play, api, invoke }`
once the window's shell is mounted.
The driver calls the stores exactly as the UI does and reports through the
`dev_log` command as `[smoke] …` lines.

## Drivers

Each driver's header comment says what it covers in full.

| Driver | What it checks |
|---|---|
| `basic.js` (default) | In an editor window: imports the fixtures, sorts, opens a game, picks a branch in the next-move picker (with its arrows), changes the board appearance, adds a variation through the popover, types comments inline, promotes the variation, undoes, saves, reopens, folds variations, types moves, inserts a move, edits the intro comment, promotes a pawn and lists import warnings, asserting each step. With `testdata/large/lichess_1m.pgn` present it also imports 1M games and checks scrolling and sorting (`SMOKE_BIG=0` skips that). |
| `layout.js` | Resizes `#app` to several window sizes (tiled, full screen, narrow, short) in three panel layouts (UI-04: the default, the notation docked at the bottom, every panel on the left) and checks the board stays square, inside the dock's middle and clear of every side and divider, sides keep their minimums, with the promotion picker inside the board, nothing wider than the window (no sideways page scroll), every group's panel tabs fitting their strip, the game list's columns fitting it, and the ribbon (UI-18) on one row with every group inside it. **Run it after layout changes.** |
| `engine.js` | Analysis, lines, blunder check. Needs `scripts/fetch-stockfish.sh`. |
| `threat.js` | ENG-07 with Stockfish, in an editor window: "Show threat" after 3.Qh5 shows 4.Qxf7# (#1) in the engine pane and a dashed arrow h5-f7 while the main analysis keeps deepening, follows the board (3...g6: ...gxh5), the notes in check, after mate and with no reply, off and on, a double click and on/off/on/off while the threat engine starts (ending off with none left in the backend, also after a move), gone when the engine stops, and remembered after a reload (the start replying before the threat engine is up). Shots in dark and light. |
| `assist.js` | ENG-10 with Stockfish, in an editor window: on at first, and nothing coloured while it's off; with "Assisted analysis" on, a piece picked up with the mouse colours its squares (every legal move scored without the engine pane running), the queen's mate has its own colour, the squares are outlined and not filled, the running engine's lines decide their moves' grades, a dragged move is played and the colours go, a promotion and castling are coloured, none in a replay training, and off again. Shots in dark and light. |
| `pv-hover.js` | ENG-06 with Stockfish, in an editor window: the pointer (or keyboard focus) over a move of an engine line shows a small board of the position after it, inside the window, taking no pointer events, with the move marked, another position for another move, the main board untouched, the preview staying (a whole board) while the engine deepens, a move cut off at the edge of its line keeping its preview when focus scrolls it into view, gone on leave, a scroll of the real panel moving the focused move out of sight or away from the pointer (the preview never floats over other panels), the pointer leaving another move going back to the focused one, a resize, Escape (also with the pointer) and when the board moves, and shown in light mode. Shots in dark and light. |
| `batch.js` | ANL-03 with the toy engine, never Stockfish (run `cargo build -p chess-engine --bins` first), in an editor window on the 56 games of `reference.pgn`: the list menu's Analyse 3 games…, the evaluations shown in the tab that has one open (the fixture has no blunders: marks are in the Rust tests); the ribbon's Analyse games… stopping the engine pane's analysis, the pace in the status bar, a second batch and a compaction refused, the batch paused while the engine pane analyses and going on after, Cancel keeping the games done, the filter on offer, and the rest analysed with Skip games. Shots of the dialog in dark and light and of the status bar. |
| `search.js` | Filters, header search, tabs, name lists, compaction, recent databases. |
| `duplicates.js` | DB-08 on `testdata/pgn/duplicates.pgn` plus a file imported twice: Find duplicates… in the ribbon, exact then fuzzy copies with known counts, Show in game list (each kept game first) and that filter not saved for after a reload, a report refused once the database changed (the kept game deleted in the list) or another search replaced it (as from a second window), Find again keeping Restore, deleting the copies with a kept game open in a tab (its group left as it is) and then the rest, Escape, restoring them, the report going stale after a compaction, the dialog in light mode. With `__BIG__` it times a search over the 1M games, then imports them again and times finding, showing, deleting (a job: the list pages meanwhile) and restoring a million copies. |
| `check.js` | DB-12: the ribbon's Check database… on a sound database, on one with a temporary file left in it, and Repair deleting that; a closed database whose `games.blob` was overwritten (with a PGN export), which no longer opens: checked from the database manager, repaired, with every change listed, and opening again. |
| `tree.js` | Position index, opening tree, position search, opening names, reference database. |
| `setup.js` | Position editor. |
| `goto.js` | QOL-10: Ctrl+V with a FEN, the "Go to position" dialog. |
| `image.js` | Board images: the menu, copy as PNG and SVG, save, a failed save. |
| `onboarding.js` | Welcome guide, sample games, engine page, import wizard (QOL-08). |
| `app-update-bar.js` | INF-05's bar, with the download, installation and restart stood in for: Cancel during the download and while it waits for windows, the same download taken up again, no window closed while a job holds the update up, and a refused restart offering only Restart now. A real update: `app-update.sh`. |
| `view.js` | QOL-07: resizing columns, and the sort, widths and each kind of filter coming back after reopening. |
| `crosstable.js` | DB-16 on the fixture `testdata/pgn/crosstable.pgn` with known numbers: the Events list's Cross-table button, the round-robin grid (points, score, performance, Sonneborn-Berger, a forfeit, an unfinished game, tooltips), the rounds view, opening a game from a result, the game header's button with that game highlighted and its Show games bringing the Games tab forward, a Swiss with byes and a shared place, a knock-out with a third-place match, two editions (a double round robin) and Show games listing the one shown, light mode. With `testdata/large/twic1600.pgn`, real TWIC events (a round robin, a 597-player Swiss, a knock-out with level matches); with `__BIG__`, an event too big for a table, one shown as standings only and an online arena, timed. |
| `dossier.js` | REF-01 on the fixture `testdata/pgn/dossier.pgn`: Tal's dossier from the Players list (results, years, opponents, an opponent's and back), his openings with each colour played on the dossier's own board, a top game and a best game on its mini board, opening one at the move shown, the dossier again from the game header where it was left and from the list's menu, Show games, changes and a compaction this window isn't told about while it's open, Escape once the focused button is gone, an unknown name, light mode. `OFFSCREEN_SIZE=900x1000` shows the narrow layout. With `__BIG__`, a dossier open during the 1M import, the player with the most of the games, timed, and a dossier closed while its job runs. |
| `drag.js` | QOL-04/DB-06: selecting several games, dragging them onto another database, the board and the tab strip, Shift to move, Escape, the list menu's copy dialog, copying into a new and into the reference database. |
| `panels.js` | UI-19: the Notation, Opening tree, Reference, Replay training, Plan explorer and Book tabs, the eval graph in Notation, the tree querying only while its tab shows, the move popovers from the tree tab, the keyboard, and the active tab restored after a reload, also from the old `treeVisible` pref. |
| `ribbon.js` | (With `OFFSCREEN_SIZE=5120x1600`: the editor window shares the display with the library, and the full ribbon needs the whole width.) UI-18, UI-20 and IO-08: every page's groups and buttons, folding, tooltips, the Insert, Board, Report and View commands, Copy game then Paste game through the real clipboard, Paste position, the messages for a clipboard without a game, Ctrl+V with a PGN, the New game menu and Ctrl+N, the reference dropdown, and narrower widths: labels drop, then groups collapse into dropdowns. |
| `reference.js` | OPEN-14, on the fixture `testdata/pgn/reference.pgn` with known counts: the moves with Hot and Best players, the main line and lines, the top games' order, playing a move, the mini board stepping on its own and resetting when the board moves, opening a top game where it reaches the position, the dividers, the stacked narrow layout, the note without a reference database. |
| `explorer.js` | OPEN-02 against chess-net's stand-in Lichess, never the real one: start `cargo run -p chess-net --example lichess_standin -- 18452`, then run with `CHESSDB_LICHESS_URL=http://127.0.0.1:18452 CHESSDB_BROWSER=approve`. Nothing asked online until a source is picked in the Reference tab's header; the masters' moves and openings, a move played, a top game on the mini board (kept while a divider moves) and opened, a step back before the answer giving the lookup up, quick steps showing only the last position, a 429 waited out and an error tried again (the stand-in fails on cue), the players' database asking for the login, its filters, a hidden tab asking nothing, the source and filters after a reload. |
| `plans.js` | (With `OFFSCREEN_SIZE=5120x1600`, like `ribbon.js`.) OPEN-16, on the fixture `testdata/pgn/plans.pgn` with known counts: the Plan explorer's tree, routes and scores, opening plans by mouse and keys, a chosen plan's arrows, games and mini board, the look-ahead (3, 10, kept to 1–40, saved), the threshold asking for nothing, the side following the board, holding ↓ (one lookup of games at a time), the chosen plan kept when nothing changed and its games listed again after deleting and compacting, a position without games, narrow and light. |
| `book.js` | IO-06, on `testdata/pgn/book.pgn` with known weights, in an editor window: Build book… in the ribbon and its dialog's options, the book built and open, the Book tab looking nothing up while hidden, its moves and shares, playing one and castling, a position it doesn't have, built again while open, files that aren't books, the book remembered after a reload, one that's gone, Close book. |
| `save-to.js` | DB-01: saving from a bare board. The library's Open board button opens an editor window with no database, where: Save asks where (Cancel leaves the game unsaved), a reference database attached afterwards is what the Reference tab reads, Save in it as it is (the list stays empty) and Save again replacing in place, saving into a new database (opened, with the game), Save as new always asking (ribbon button and shortcut), listing the open database first, then the ChessBase-style details dialog (players, result buttons, Elo, ECO, date with Today and Reset; Cancel goes back, the details are saved with the game), then saving into the reference with the list left alone. |
| `dock.js` | (With `OFFSCREEN_SIZE=5120x1600`, like `ribbon.js`.) UI-04: every panel tab dragged to each side and into other groups with synthetic pointer events, next to the nearest group, reordering a strip, Escape and a release elsewhere cancelling, the tab menu from a right-click, Shift+F10 and the context-menu key, empty groups and sides going, the dividers by keys, pointer and double-click and their limits, View ▸ Reset layout, and the `layout` pref read back after reloads, also from a version 1 layout with `listShare`, an incomplete one and an unreadable one. |
| `library.js` | DB-07: the library window (cards with counts, the preview, its mini board, resizing it, the bottom layout), Open spawning an editor window, favourites and the preview layout and size surviving a reload, the theme and the board colours and background (UI-01, all 45 colours in Settings, dimmed only in dark mode) and the app's colours (UI-09, each set in light and dark) applying to the library itself, and preferences changed in one window reaching the other both ways (the orientation, a per-window one, staying put), and a change made just before a window closes being saved (the editor's, then the library's, checked from another window). Runs in every window, which take turns through a `smokeStep` pref. |
| `play.js` | PLAY-01/02/04/09/11/13/14 with Stockfish, in the Play zone's window opened from an editor's board: the position handed over, a game at 1320 with clocks, hint, take back and replay, Move now for either side and playing the engine's pieces, the coach's warning and Why?, stopped clocks, assisted calculation during the game (TRN-08: clicks, a drag, an illegal move, the right button, the score), infinite analysis and playing on, notes, marks and medals, a game saved, copied, pasted and loaded, a new game's board where both sides move and nobody answers, the opening tree and the piece editor from there, Theme blitz on an opening found by name, resigning, the Classic style with every page, pane, layout and dialog, light and dark, narrow sizes, and the saved game opening in an editor window. |
| `play-opponents.js` | PLAY-05 with Stockfish and the toy engine (run `cargo build -p chess-engine --bins` first): the eight opponents in Modern and in Classic's Select opponent, a game against each, the hypermodern openings, and another engine added and played while Stockfish advises. |
| `play-rated.js` | PLAY-06, with Stockfish: a rated game from Modern's setup and Classic's dialog, cancelled before it counts, played without help and resigned, the ratings after it, and the question before the window closes on one. |
| `play-openings.js` | PLAY-09: the tree a game starts from in the Play zone, from an opening book and a reference database made from `testdata/pgn/book.pgn`, with known counts and castling. |
| `training.js` | TRN-03 with Stockfish, on `testdata/pgn/training.pgn`, in an editor window: the Replay training tab starting by itself (not on a game being entered), no evaluation bar, the radar board in the opening, the game's move, another good move, a blunder with its refutation and another try, hints up to the marked squares, the covers over the notation and the engine's lines, the arrow keys, analysis on the board, calculation with the pieces standing still, the summary and score, guesses put into the notation and undone, reading in light mode, and a repertoire's three lines. |
| `training-edges.js` | (With `OFFSCREEN_SIZE=5120x1600`, like `ribbon.js`.) TRN-03 with Stockfish, when other things happen at the same time: entering two games in turns, the arrow keys on a checkbox, typing a move with an analysis left open, switching to another game or closing it while a guess is compared, an undo while a good guess still shows, clicks on Hint while the engine thinks, an open next-move picker, a game pasted over a trained one, an engine removed and added. |
| `collapse.js` | UI-04: minimizing the Game list group to the status bar and restoring it, after a reload too. Opens an editor window from the library and runs there. |
| `online.js` | NET-01 against the real Lichess and Chess.com (needs the internet; a few hundred games): the empty list's download button, no username and a player who doesn't exist (no database made), a player's Lichess games since a date into a new database with their clock times, the ribbon's Download games… for the open database with new games only (none twice), rated Chess.com games of two time controls (no Classical there), and Stop download partway, the games that came staying. |
| `app-update.js` | INF-05, started by `scripts/smoke/app-update.sh` (not `run.sh`), which builds two debug AppImages (several minutes; `SKIP_BUILD=1` uses them again) and serves the newer as a release: the offer, Settings' section, an install refused while an editor window is open, then the update, until the new version runs from the same file. |
| `tablebase.js` | NET-07 against the stand-in tablebase (`cargo run -p chess-net --example tablebase_standin -- PORT`, then run with `CHESSDB_TABLEBASE_URL=http://127.0.0.1:PORT`; start the stand-in with `--delay 800`): the Tablebase tab added from the ribbon (not in the default layout), nothing asked while it's hidden, a won position's result, DTZ/DTM and each move's result for the mover, a click playing a move, an unknown position's error (no Try again for it), a server error and a 429 with Try again, a draw, too many pieces (said without a request), stale answers dropped (including A→B→A), cached answers needing no round trip, a cursed win, a mate, a rounded DTZ, light mode. |
| `cross.js` | SRCH-13: two databases open (one in the list, one as the reference database), the search dialog's Search in choice, the Search results tab (a Database column, counts per database), sorting it by White (names merged across the databases) and by date, a click and the keys selecting a row, a row of the reference database opened from it by a double-click, a search limited to the board's position whose count matches the list's own position search, and closing the results. |
| `material.js` | SRCH-06 on the fixture `testdata/pgn/material.pgn` with known games: the search dialog's Material section filled in (R+P vs R; one number an exact count), either way round, at the end, for some half-moves, from a move, two minor pieces vs a rook, with a header search and within results, sorting and exporting the filtered list, the filter and the dialog after reopening, the message when no pieces are chosen, Clear fields, and two databases at once (SRCH-13). With `__BIG__`, a search over the 1M games timed and another cancelled. |
| `clip.js` | DB-14: the clip database: the ribbon's four buttons, rows added (the ones already there left out, with the notice saying so), the game on the board (a stored one already there, a new one added), Open clip and closing and opening it again, its own games refused, Save clip as (a new database; an existing name refused), Empty clip and games coming in again. The confirmation and save dialogs are native, so the commands behind them are called directly. |
| `studies.js` | NET-11, IO-10 and NET-12 against chess-net's stand-in Lichess, never the real one: start it with `cargo run -p chess-net --example lichess_standin -- 18431`, then run with `CHESSDB_LICHESS_URL=http://127.0.0.1:18431 CHESSDB_BROWSER=approve` (the login is let in without a browser; a smoke run never opens one). Import study… with a bad link, a public study looked up and imported into a new database (comments, arrows, ChapterURL), again into it (nothing new), a private study refused, Log in to Lichess… (a session login: the private display has no keyring), the private study and the user's studies then; Send to study… to a new private study, a second refused at the stand-in's daily limit of 1, then to the first one picked from the user's, whose listing fails once first (one request, the error and Try again, no loop; made in the page, as the app's CSP keeps it from the stand-in); the list's menu; Log out. |
| `study-sync.js` | NET-13 against the stand-in Lichess (started as for `studies.js`, with `CHESSDB_LICHESS_URL` and `CHESSDB_BROWSER=approve`): a database of the six round-trip games, the ribbon's Link to a study… (logging in, a new private study both ways by default), its preview and Link and sync; four games added here, Sync's preview at once and Sync now; a comment changed here and by the stand-in's collaborator (`SmokeEditFirst`: the driver asks the app for that user's studies, which the stand-in takes as the cue, as the page can't reach it): left for the user, nothing overwritten, the ribbon's Sync (1), the resolve panel with both comments, Keep both and its copy; a change on Lichess only (`SmokeEditSecond`) brought in; Follow only. |
| `send-sync.js` | NET-13 against a fresh stand-in Lichess (started as for `studies.js`): Send to study… with "Keep this database in sync": off with the reason for some of the games, on by default for all of them, one click making, filling and linking a new study; a linked database pointed to Sync and refused a second copy; a study there already going through the Sync preview. |
| `chessbase.js` | NET-15 against chess-net's stand-in ChessBase, never the real one: start `cargo run -p chess-net --example chessbase_standin`, export the two addresses it prints, and point `XDG_CONFIG_HOME` at a folder whose `user-dirs.dirs` sets `XDG_DOCUMENTS_DIR` inside the run's out-dir (the databases are made in Documents; the driver stops if that isn't set). From ChessBase cloud: a wrong password, the login, the picker, two databases downloaded, their cards; the editor window's update on opening (one game changed, one new), another with nothing new, Keep up to date…. |
| `marks.js` | DB-11: games marked from the list's menu (a colour replacing another, flags), the row's colour and the Marks column (there only while a game has a mark), sorting by it, rows staying in place while they're marked in that order and sorted anew when asked, the open game's Marks button, each following the other, the search dialog's Marks criterion and that filter back after reopening, the marks after an edit, a compaction and a copy, none in a PGN file, a narrow window, light mode. Two windows on one database: rows selected in one before the other sorts, filters or compacts it are refused, and the selection dropped; after a compaction there, the games open here are still marked by what they are, or not at all once removed; playing on or closing a tab while the page asks after its games, a row opened in a list that changed, and another database opened while a compaction ends. |
| `medals.js` | GAME-11: medals given to several games from the list's menu and taken again, the Medals column (there only while a game has one), the open game's marks and Medals button, each following a change made in the other, the search dialog's Medals criterion, and the medals after an edit, a compaction, a copy into a new database and a PGN export and import. |
| `file-drop.js` | IO-09: files dropped on a window, with the events Tauri sends for a drop (not a real drag from a file manager): the overlay, a drag that leaves or carries no files, files the app can't open, PGN files into a new database from the library (its window imports them), into the open one in order with one failing, a name that's taken, a dropped database folder opening in a window of its own or in a blank editor. Runs in every window, by the `smokeStep` pref. |
| `chessbase.js` | NET-15 against chess-net's stand-in ChessBase, never the real one: start `cargo run -p chess-net --example chessbase_standin`, export the two addresses it prints, and point `XDG_CONFIG_HOME` at a folder whose `user-dirs.dirs` sets `XDG_DOCUMENTS_DIR` inside the run's out-dir (the databases are made in Documents; the driver stops if that isn't set). From ChessBase cloud: a wrong password, the login, the picker, two databases downloaded, their cards; the editor window's update on opening (one game changed, one new), another with nothing new, Keep up to date…, a game edited and one made here sent with its Send button (none twice afterwards), and a database with no sources put in the cloud as a new one, in its own window. |
| `update.js` | NET-16, started with `scripts/smoke/update.sh`, which runs a `chess-server` of its own and the stand-in Lichess: two copies of one server database through the ribbon's Update, Pull and Push (Pull sends nothing, Push brings nothing in, Update does both; a game edited in both copies kept as two, everywhere, once; a game copied in from another database sent as new; the count on Push), then the same buttons on a database linked to a study. |
| `cbh.js` | IO-03: Import games in the ribbon, a `.cbh` whose files are missing, and, with the databases that ship with ChessBase linked into `testdata/large/cbh-samples/`, Openings' four-language comments shown in one language and Marathon's set-up positions. |
| `course.js` | TRN-07 on the made-up course in `testdata/course/sample-course`: adding it and finding it again, a folder that isn't one, the library's Courses list; then in its window the texts, links to two games of the same players and day opening the right ones, a database, a position on the board, closing it. With a real course linked at `testdata/large/courses/DemchenkoSilenceTheSicilian`, all its links too. Needs a new output folder each run (it checks that the course is added). |

`search.js`, `tree.js`, `view.js`, `reference.js` and `plans.js` time the 1M-game
database when `__BIG__`; `drag.js` times copying it.

## Writing a driver

- **A new flow is a new driver.** Copy `basic.js`; the placeholders
  `__ROOT__`, `__OUT__` and `__BIG__` are filled in by `run.sh`. Log
  `shot:<name>` to request a screenshot and `FAILED: …` to fail.
- **The main window is the library (DB-07), not an editor.** A driver
  that needs the board or the panels opens an editor window from it
  (`api.openEditorWindow`) and does its work there: the harness runs the
  driver in every window that loads a page (`collapse.js`, `library.js`).
  An editor window doesn't reopen its database after a reload. Drivers
  written before DB-07 still expect an editor in the main window.
- **Never open native dialogs from a driver:** nobody can click them on the
  private display, so the driver hangs until it times out. Every driver
  starts with `game.confirmDiscard = async () => true`.
- **Reloading:** the harness runs the driver again after every page load,
  so a driver can test what a restart restores with `location.reload()`.
  Keep the phase it's in in `sessionStorage`, and wait for debounced pref
  writes to reach `api.uiPrefs()` first (`panels.js` does both; it's
  `{ values, revision }`).
- **Picking up pieces:** chessground ignores events a script makes, and the
  private display has no pointer. In dev builds the main board's chessground
  is `window.__board`: set `__board.state.trustAllEvents = true`, then
  dispatch `mousedown`, `mousemove` and `mouseup` (`assist.js`).
- **Clipboard:** a driver logs `clip:<name>` to have the harness save the
  private display's clipboard (`wl-paste`) as `<out-dir>/clips/<name>.png`
  or `.txt`, and print the types on offer. Linux only; it never reads the
  user's clipboard (not with `SMOKE_VISIBLE`). Look at the images. Drivers
  put text on the clipboard with `api.copyText`, as Copy game does: WebKit
  refuses `navigator.clipboard.writeText` without a real user gesture.
- **First run:** every run starts with fresh settings, so the harness writes
  `{"welcomeDone": true}` first and the welcome guide stays closed. A driver
  that contains the text `smoke: first-run` (only `onboarding.js`) starts
  with no settings, as on a first run.
- **The app's DOM has traps for drivers:** the ribbon's pages and hidden
  copy of itself (use `window.__chessdb.ribbonButton(label)`), the dock's edge bands during a tab drag, and Ctrl+V. They're
  under Gotchas in [`app/AGENTS.md`](../../app/AGENTS.md).

## What it can't do

It can't drag pieces or press real keys (no input tools are installed), and
chessground ignores synthetic mouse events. It calls the same functions
those gestures call. The app's own pointer handling (list selection,
dragging games) does take synthetic `PointerEvent`s: `drag.js` dispatches
them at elements' real positions, with `buttons: 1` on moves (a move
without it ends the drag, as a release outside the window does).

## Settings, screenshots and output

- **Settings:** the harness sets `CHESSDB_CONFIG_DIR` to `<out-dir>/config`,
  so runs never touch the user's settings. The app keeps its data there
  too (the sample database), not in the user's data folder.
- **Screenshots:** taken with `grim` of the whole private display (the app
  window fills it), into `<out-dir>/shots/`. Look at them: a passing driver
  doesn't prove the layout is right. The display is 2560×1600 at scale 1.25
  like the user's screen (`OFFSCREEN_SIZE`, `OFFSCREEN_SCALE`), and the
  window has focus, so focus rings render. The webview follows the user's
  GTK theme, which is dark; `GTK_THEME=Adwaita scripts/smoke/run.sh …`
  shoots light mode.
- **Ports and output:** it uses dev port 1430 (`SMOKE_PORT`), so it can run
  next to a normal `tauri dev` on 1420. Output goes to
  `target/smoke/<timestamp>/`, including the display's log (`sway.log`).
- **Off-screen:** the app runs on the private display (next section) and
  never shows on, or changes, the user's desktop. Without sway the harness
  stops with exit code 2; it never falls back to the user's screen.
  `SMOKE_VISIBLE=1` opens the window on the user's desktop instead (it
  takes a tile and focus; no screenshots); only use it when the user asks
  to watch.

## Windows and macOS

- **Windows:** `scripts/smoke/run.ps1` takes the same drivers, placeholders
  and variables. Windows has no private display, so the window opens on the
  desktop; screenshots use `PrintWindow`, so covered windows still shoot.
  Paths reach the drivers with forward slashes (`C:/…`).
- **macOS:** there is no private display, so the window opens on the
  desktop and takes focus (only with the user's OK). Shots are
  `screencapture` of the app window and need Screen Recording permission
  for the terminal; without it the run goes on without shots. The script
  keeps to macOS's bash 3.2.

## The private display

The user works on the same machine while tests run, and a window that pops
up, takes focus or grabs a tile makes the computer unusable. So any window
you open for testing goes to a **private headless display**, through
`scripts/offscreen.sh`:

```sh
scripts/offscreen.sh COMMAND [ARGS...]
# e.g. an app plus a screenshot of it:
scripts/offscreen.sh sh -c 'some-app & sleep 5; grim shot.png; kill %1'
```

It starts a headless sway (`WLR_BACKENDS=headless`) with its own runtime
directory, runs the command on it and stops it afterwards. Inside the
command, `grim` screenshots the display and `swaymsg -t get_tree` gives
window geometry. Scripts can `source` it instead (`offscreen_start`,
`"${OFFSCREEN_RUN[@]}" cmd`, `offscreen_shot`, `offscreen_stop`), as
`run.sh` does. Needs `sway` (Arch: `pacman -S sway`); only its headless
mode is used, and it's never the user's session.

What keeps it isolated:
- **A separate compositor.** Sway on the headless backend opens no DRM
  device, no input devices and no logind session, so it can't take the
  screen, seat or keyboard from Hyprland. Its sockets live in a private
  directory under `$XDG_RUNTIME_DIR`, so no client finds it by accident.
- **No way back to the user's desktop.** The command runs with
  `WAYLAND_DISPLAY` set to the private socket (absolute path), `DISPLAY`
  and `HYPRLAND_INSTANCE_SIGNATURE` unset and `GDK_BACKEND=wayland`: GTK
  fails instead of falling back to the user's Xwayland, and `hyprctl`
  inside it can't reach Hyprland.
- **Its own D-Bus session**, which starts no services. On the user's bus,
  GTK single-instance apps (ghostty, for one) open their window through
  the user's running instance, and portals show dialogs on the user's
  screen. With service activation, the private bus would start a second
  xdg-desktop-portal, gvfs or keyring against the user's shared state
  (they try to mount `/run/user/<uid>/doc` and `/run/user/<uid>/gvfs`).

**Why the user's Hyprland is off limits:** the previous harness added a
headless output to it; that moved their auto-placed monitor to x=22048, and
Hyprland 0.54.3 left the cursor off screen when the output was removed.
Waybar and windows vanished too (`HYPRLAND-DISRUPTION-REPORT.md`). The rule
itself is in the root [`AGENTS.md`](../../AGENTS.md).

Check it worked: read-only snapshots of `hyprctl -j monitors all`,
`hyprctl cursorpos`, `hyprctl -j activewindow` and `hyprctl -j clients`
stay identical before, during and after the run.
