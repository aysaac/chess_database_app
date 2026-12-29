# app/: the Tauri shell and the Svelte UI

What's specific to `app/`; the root [AGENTS.md](../AGENTS.md) still
applies. Paths below are from the repo root. To try a change in the
running app, see [`scripts/smoke/README.md`](../scripts/smoke/README.md).

## Conventions

### Tauri boundary (`app/src-tauri`)
- Commands are `async fn … -> AppResult<T>`. Sync commands run on the
  main thread and freeze the UI.
- Rust owns all state; the frontend only renders views and sends intents.
  Large data never crosses IPC in bulk (the game list is paged).
- DTOs: `#[derive(Serialize, TS)] #[serde(rename_all = "camelCase")]
  #[ts(export)]`, with `#[ts(type = "number")]` on `u64`. Regenerate and
  commit `app/src/lib/bindings/` after changing them.
- Register every new command in `generate_handler!` in `src/lib.rs` and add
  a typed wrapper in `app/src/lib/api.ts`. Components never call `invoke`
  directly.
- Background job updates are emitted as the `job` event (`JobDto`).

### Frontend (`app/src`)
- Svelte 5 runes only (`$state`, `$derived`, `$effect`, `$props`). Shared
  state lives in classes in `lib/stores/*.svelte.ts`.
- Use the design tokens in `app.css` (`--paper`, `--ink`, `--felt`,
  `--brass`, `--board-*`, `--font-book`, `--font-ui`). Don't hardcode
  colors. Every color needs a dark-mode value.
- UI copy: sentence case, plain verbs that say what happens ("Save
  changes", "Import PGN"), no ALL-CAPS labels, errors that say what went
  wrong and what to do.
- Accessibility floor: visible `:focus-visible`, aria labels on icon
  buttons, keyboard paths for list and board navigation.
- Keyboard shortcuts use Ctrl **or** Cmd (`e.ctrlKey || e.metaKey`).
- `svelte-check` doesn't support TypeScript 7 yet. Stay on TS 6.

## Debugging

`window.__chessdb` in `npm run tauri dev` holds the stores, `api` and
`invoke` (`app/src/main.ts`); handy from the webview inspector (right-click
→ Inspect Element in dev builds).

## Gotchas (each one cost time)

### Board and layout
- **chessground puts `cg-wrap` and `orientation-*` on the element you pass
  it**, not on a child. The board theme lives in `app/src/board-theme.css`
  (shared by the main board and the setup editor) as
  `.chessboard.cg-wrap.orientation-white …`; give a new board the
  `chessboard` class.
- **Board colours come in pairs:** each theme in `board-theme.css` sets
  `--board-light-base`/`--board-dark-base` (light mode); the `-dimmed` ones
  (dark mode) are mixed from them unless it sets its own, and `--board-light`/`--board-dark` pick one. Board images
  (QOL-06) read the `-base` ones in any mode and parse them in Rust, so
  keep them `#rrggbb`. A new theme also goes in `lib/boardThemes.ts`
  (`boardThemes.test.ts` checks the two agree). The board's
  background works the same way, in `board-background.css`.
- **The interface's colours** (`--paper`, `--ink`, `--felt`…) are in
  `app-colors.css` (UI-09), a `-light` and a `-dark` one each, as `#rrggbb`;
  a new set also goes in `lib/appColors.ts`, and `appColors.test.ts` checks
  the two agree and the text is readable. Don't write a colour in a
  component: it won't follow the set.
- **An `auto` grid column can't measure a board sized by `height: %` +
  `aspect-ratio`.** The column only fit the nav bar, and the board spilled
  over the notation at full screen. `fitBoard()` in `App.svelte` sizes the
  board in pixels from the dock's middle (UI-04) less its padding, eval bar
  and the nav bar's measured height; keep its constants (and `middleMin`,
  the room dividers stop at) in step with the CSS of the board column and
  `BoardNav.svelte`.
- **`container-type` makes an element the containing block of its
  `position: fixed` children** (layout containment). The board column holds
  the board settings dialog, so the nav bar's compact form is chosen in
  `fitBoard()` from the middle's width, not by a container query.
- **Browsers cap element height** (~17–33M px). `GameList.svelte` scales the
  scrollbar above 8M px and handles wheel scrolling itself. Test big lists
  with the 1M-game database.

### Dock, panels and ribbon
- **Flex grow factors that add up to less than 1 leave the rest empty.**
  A dock side's groups grow by their shares, and the engine analysis takes
  only its content's height while the engine is off, so the other groups'
  shares no longer added up to 1 and a quarter of the side stayed blank.
  `Dock.svelte` (`grow`) divides each share by the shares of the groups
  that take one.
- **During a tab drag (UI-04) the edge bands overlap tab strips.** The
  strips are raised above the bands (`body.dragging-tab`), so a drop on a
  strip joins the group. A driver aiming at a left or right band near its
  top must stay below the strips there (`dock.js`'s `onBand`). The top band
  sits over the ribbon's lower edge and the bottom one over the status bar,
  so a side full of groups can still get a new one.
- **A hidden panel tab hides everything in it** (UI-19 hides inactive
  panels with `hidden`, so `display: none`), `position: fixed` popovers
  included. Popovers that must open while their panel is hidden live
  outside it, like the move popovers in `MovePopovers.svelte`. Panels stay
  mounted while hidden; anything that queries must check
  `panels.isShowing(id)`, as the opening tree does.
- **The ribbon has pages, and a hidden copy of itself.** `Ribbon.svelte`
  renders only the page showing (UI-20), and every group of it in each form (full, compact, collapsed) in an inert, invisible
  `.ribbon .measure` to measure them, so it never has to try forms on the
  live buttons. In drivers, find a ribbon button with
  `window.__chessdb.ribbonButton("Import games")` (its `aria-label`, which
  every ribbon button has): it changes the page when it must. A plain
  `querySelectorAll("button")` finds only the page showing, and the copies
  after the live ones.
- **Ribbon commands that open something in another panel** set state in
  `stores/dialogs.svelte.ts` and call `panels.reveal(id)` first: a dialog
  or popover mounted in a hidden panel tab doesn't show.
- **The Reference tab's lines job and the Plan explorer's are quiet.** Their
  kinds (`reference`, `plans`) get no notice when done or cancelled
  (`jobs.svelte.ts`), and each tab shows its own progress. Windows at the
  same position share a job, so a tab whose board moves on calls
  `jobs.leave(id)`, never `jobs.cancel`: Rust cancels it when the last one
  leaves (`CountCache`). Every answer that names a job counts as one waiting,
  also one that arrives too late to be used.
- **An effect that reads `db.info?.handle` runs whenever `db.info` is
  replaced** (a filter, a refresh), even with the same handle. Read it
  through a `$derived`; `tree.referenceStamp` changes only with the games or
  the index.

### Replay training (TRN-03)
- **While `training.active`, the board and the arrow keys aren't the
  game's.** `game.play`, `step` and `forward` go to `game.trainer` (the
  training store); use `game.stepGame` to move in the game itself.
- **A new panel that shows moves gives the guess away.** Add it to
  `training.covers`. The same goes for anything drawn on the board: it
  belongs in `Board.svelte`'s training branch, or not at all.
- **Answers can overtake each other** (the engine thinks for seconds):
  every `TrainingDto` has a `seq`, and the store drops an older one.

### Rows of the game list
- **A row number means a game only in one order of the list.** Another
  window can sort, filter or compact the same database, so a page says which
  order it's of (`GamePage.order`, `db.order`) and a command on selected rows
  sends it back; `selected_ids` answers `listChanged` if it's another by now.
  A menu, dialog or drag that acts later keeps what `db.selectionOf` gave it
  when it opened, never bare ranges, and calls through `db.onRows`.
- **A game id the page holds goes stale too**, when another window compacts
  the database. Every window reloads its list and open games then
  (`#renumbered` in `db.svelte.ts`), but a click can come first: act on the
  open game by its session (`with_source` in `commands/game.rs`), and on a
  row through `db.onRows` or `db.rowAt`. In Rust, ids kept while the database
  isn't locked go with its compaction count (`Listed`,
  `Database::check_numbering`).
- **A new sort key isn't saved in `DbView.sort`** (`settings.rs`): versions
  before DB-11 lose their whole settings file over one they don't know. Give
  it a field of its own, as `marks_sort`.

### Searching several databases (SRCH-13)
- **Its results are a list of their own**, `SearchResults.svelte` (the
  list pane's Search results tab), not `GameList`, whose selection, drags
  and menus act on one database's handle. Rows carry their `handle`; open a
  game with `game.open(row.handle, …)`.
- **A search holds its databases weakly** (`commands/cross.rs`): one closed,
  or compacted (its ids change), makes the next page ask to search again,
  rather than showing other games. Each database's results in a sort order
  are made by `cross_sort`, as `sort_games` makes the list's; `cross_page`
  answers `notSorted` until then.

### Dropping files (IO-09)
- **Don't use HTML5 drag and drop, or turn `dragDropEnabled` off.** File
  drops come as Tauri's drag-drop events (`fileDrop.svelte.ts`), which that
  setting (on by default, in `tauri.conf.json` and for the editor windows)
  sends; on Windows it also stops HTML5 drags in the page. Drags inside the
  app are pointer events (QOL-04, UI-04), which it doesn't touch.
- **Not every drag event is a file.** On Linux a link dragged within the
  page arrives as a "path" (`https://…`), and on Windows text dragged after
  a file drag arrives as a drop with no paths: `filePaths` drops both.
- **The library window shows no notices** (`notices` only shows in the
  editor's status bar), so what must be read there goes in a dialog.

### Svelte and CSS
- **Svelte keeps whitespace between template nodes.** `NotationLine.svelte`
  deliberately has no whitespace between nodes and uses explicit `{" "}`,
  so parentheses hug their moves. Keep it that way when editing.
- **Svelte 5 props are live getters.** A dialog shown by `{#if thing}` with
  `prop={thing.x}` throws once its `onClose` sets `thing = null` and it then
  reads `prop`. Copy props into locals before calling `onClose`
  (`CopyGamesDialog.svelte`).
- **Table cells from a child component miss the parent's scoped CSS.**
  The moves tables of the opening tree and the Reference tab share their
  cells (`StatsHead.svelte`, `StatsCells.svelte`), so their styles are
  global, under `.stats-table` in `app.css`; a table that changes them
  uses `:global(…)` (`ReferenceMoves.svelte`). For a column that takes
  the rest of a WebKit table, give it `width: 100%; max-width: 0`: a
  fixed width on another column doesn't stop that one taking it.

### App windows (DB-07)
- **A closing window's page sends nothing from `blur`, `pagehide`,
  `visibilitychange`, `beforeunload` or `unload`:** the window is gone
  before the call reaches Rust. Work that must finish before a window
  closes goes in `windowClose.ts` (one close handler per window, set up in
  `main.ts`; a shell adds its checks with `beforeClose`). Tauri waits for
  that handler, so keep what it awaits short and bounded.
- **A session (a tab's game) belongs to its window's page.** A command
  that adds one takes the `Webview` and the page's number, which `api.ts`
  asks for once (`page_number`) and sends along (`Session::in_page`).
  `lib.rs` drops a window's sessions and moves its page number on when it
  closes or loads its page again, since the page closes none as it goes,
  and `add_session` refuses a session for an older number. A command can
  outlive its page: an `open_game` waiting for a database another window
  compacts, or the copy Tauri sends again over postMessage when a reload
  cuts the first try short ("IPC custom protocol failed"). A session left
  over counts as a game open in a tab, and Delete in Find duplicates
  (DB-08) leaves that game's group. wry reports `PageLoadEvent::Started`
  once the new page commits, so a page only ever learns its own number.

### WebKit and the clipboard
- **WebKit only writes the clipboard during a user gesture**, and the
  gesture ends at the first `await`. It also **fires no `paste` event where
  nothing is editable**, and `navigator.clipboard.readText()` needs
  clipboard access Tauri doesn't enable. So Copy game and Copy position
  write through Rust (`copy_text`), the paste buttons read through it
  (`clipboard_text`), and only Ctrl+V uses the page's paste event: Ctrl+V
  with a FEN (QOL-10) first moves the focus to a hidden textarea
  (`FenPaste.svelte`); the paste lands there and the focus goes back.
  Drivers can't press Ctrl+V: `goto.js` sends the keydown, then a paste
  event with a stubbed `clipboardData`.
