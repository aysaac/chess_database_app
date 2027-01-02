# AGENTS.md

Guidance for AI agents (and humans) working in this repo. Read this first.

**Where the project stands** (what's built, partly built or planned, and
the known gaps) is tracked in the
[Feature Status doc](https://claude.ai/artifact/SfWucTSjakLh9oNSWSNQrV#93fdfc30-cba2).
Read it before picking up work, and update it when a feature's status
changes. It's a Claude Doc: open it with the Claude Docs tools (`read` the
link), not a web fetch. Without those tools, ask the user.

**The project:** a desktop chess database and analysis app, an open
alternative to ChessBase and Fritz. Rust core, Tauri 2 shell, Svelte 5 +
TypeScript UI. GPL-3.0-or-later. Linux first; the code is kept portable to
Windows and macOS.

This file holds what applies everywhere. The rest lives next to what it's
about; read it when your task gets there:

| Before you… | Read |
|---|---|
| Change anything under `app/` (Svelte UI, Tauri shell) | [`app/AGENTS.md`](app/AGENTS.md): its conventions and gotchas |
| Change `crates/chess-db`: the file format, import/export, `.cbh`, benchmarks | [`crates/chess-db/AGENTS.md`](crates/chess-db/AGENTS.md), then [`docs/file-format.md`](docs/file-format.md) or [`docs/io-03-cbh.md`](docs/io-03-cbh.md) |
| Change anything under `server/` (the self-hosted server, its API, admin UI or container) | [`server/AGENTS.md`](server/AGENTS.md), then [`docs/server.md`](docs/server.md) |
| Run or write a smoke test, or open any window | [`scripts/smoke/README.md`](scripts/smoke/README.md) |
| Work on the ribbon, panel tabs, docking or the Reference tab | [`docs/workspace-ui.md`](docs/workspace-ui.md): the spec for UI-18/19/20, UI-04 and OPEN-14, with the build order |
| Add a command to the ribbon, or build one that's planned | The approved [ribbon mockup](https://claude.ai/artifact/YM47Czy1Fixtv8BegWdzLP): which page and group each command goes on, planned ones included (underlined with dots). It's a claude.ai artifact: open it with the artifact tools (`read_artifact`; the commands are in its `data.js`), not a web fetch. Without those tools, ask the user |
| Work on playing or training against the engine (PLAY-*, and the TRN-* that need an opponent) | The approved [Play zone mockup](https://claude.ai/artifact/EskhVvdE5n46JPnQcyK8VS): a separate window with two styles, Modern (like Chess.com and Lichess, the default) and Classic (like Fritz), over the same game and commands. The decisions behind it are in [`docs/feature-catalog.md`](docs/feature-catalog.md) under PLAY. Open it with the artifact tools (`list_files`, then `read_file`; the commands are in its `zone-data.js`, the opponents in `pals.js`), not a web fetch. Without those tools, ask the user |
| Work on the Windows PC | [`docs/windows-testing.md`](docs/windows-testing.md): code fixes and checks, with how to verify each |
| Pick or scope a feature | [`docs/feature-catalog.md`](docs/feature-catalog.md): every ChessBase/Fritz feature with IDs (`DB-01`, `ENG-02`…), tiers P0–P5 and dependencies. **Features are referred to by these IDs**. Their status is in the Feature Status doc (above) |
| Add a dependency or make a stack decision | [`docs/stack.md`](docs/stack.md) |
| Cut a release, or change the installers or the release workflow | [`docs/releasing.md`](docs/releasing.md) |

## Where things are

| Path | What |
|---|---|
| `crates/chess-core` | Chess domain: rules glue over `shakmaty`, notation, game tree (`game/mod.rs`), editing session with undo (`game/editor.rs`), PGN reader and writer (`pgn/`), Polyglot opening books (`polyglot.rs`, IO-06) |
| `crates/chess-jobs` | Background jobs: threads, throttled progress, cooperative cancellation |
| `crates/chess-db` | Native database: file format, crash-safe commits, import/export, sorted views, header search, position index (`positions.rs`), the Reference tab's queries (`reference.rs`), the Plan explorer's (`plans.rs`, OPEN-16), a player's dossier (`dossier.rs`, REF-01), building opening books (`book.rs`, IO-06), compaction, ChessBase `.cbh` import (`cb/`, IO-03), permanent game ids (`uid.rs`), ChessBase courses without their videos (`course.rs`, TRN-07, `docs/courses.md`) and links to Lichess study chapters (`links.rs`, NET-13) |
| `crates/chess-engine` | UCI engine host, analysis driver thread, blunder check (`review.rs`), a score for every move of a position (`scan.rs`, ENG-10), the opponents' playing styles (`style.rs`, PLAY-05), the player's own rating (`rating.rs`, PLAY-06), the rules of replay training (`training.rs`, TRN-03): judging and scoring a guess, hints, the radar board; a game against the engine (`play.rs`, PLAY-01): clocks, stages, take back, sides; calculated lines and their points (`calculation.rs`, TRN-08); `src/bin/fake_uci.rs` is a toy engine for tests |
| `crates/chess-diagram` | Board images (QOL-06): a position as SVG or PNG, drawn like the app's board (resvg); vendored pieces and font in `data/` (licences in `data/COPYING`) |
| `crates/chess-net` | Online games (NET-01): a player's games from Lichess and Chess.com into a database (`download_into`), skipping the ones it has (`keys.rs`); blocking HTTPS (ureq). `tests/download.rs` runs it against a local stand-in server. The Lichess login (NET-11, `oauth.rs`) and studies in and out (IO-10, NET-12, `study.rs`), tested against a stand-in Lichess (`tests/standin/`) that `examples/lichess_standin.rs` also serves to smoke runs. The study round-trip check NET-13 needs first (`study/roundtrip.rs`, `examples/study_roundtrip.rs`) compares what goes to a study and comes back as move trees; `study/layer.rs` splits a linked game into what Lichess holds and what only the database does, `study/merge.rs` merges a game changed on both sides and `study/sync.rs` is the Sync button's work (`docs/net-13-sync.md`). The app keeps the token in the OS's credential store (`app/src-tauri/src/lichess.rs`). ChessBase's cloud (NET-15, `chessbase.rs`; `chessbase/sync.rs` updates a copy, `chessbase/send.rs` sends its changes; `docs/chessbase-cloud.md`), tested against `tests/standin_chessbase/`. Lichess's online tablebase (NET-07, `tablebase.rs`): `TbPosition` is source-independent (results from the mover's side, distances in plies) so ENG-08's local Syzygy can fill it; tested against `tests/standin/tablebase.rs`, which `examples/tablebase_standin.rs` serves to smoke runs (`CHESSDB_TABLEBASE_URL`, debug builds) |
| `app/src-tauri` | Tauri shell: commands (`src/commands/`), DTOs (`src/dto.rs`), view building (`src/view.rs`), state (`src/state.rs`), engines and analysis (`src/engines.rs`), a game's replay training and its engine (`src/training.rs`, TRN-03), the Play zone's game with its opponent, coach, analysis and saved games (`src/play.rs`, PLAY-*), its tactics puzzles (`src/puzzles.rs`, TRN-01; the data in `data/puzzles.csv`), settings (`src/settings.rs`) |
| `app/src` | Svelte UI: `lib/api.ts` (typed commands), `lib/stores/` (state), `lib/components/` (the ribbon is `Ribbon.svelte`, the docked panels around the board `Dock.svelte`, the Play zone's window `play/PlayZone.svelte` and its ribbon's commands `play/commands.ts`), `lib/bindings/` (generated types), `lib/icons/` (vendored Lucide icons; licence in `COPYING`) |
| `testdata/pgn/` | Small edge-case PGN fixtures (committed) |
| `testdata/large/` | Big real-world PGNs (git-ignored; see `scripts/fetch-testdata.sh`) |
| `server/` | The self-hosted server (NET-03, `chess-server`): several users' databases over a JSON API (axum on tokio, outside `crates/`), SQLite for users and permissions, imports as jobs; `admin/` is its admin web UI (Svelte), embedded in the binary; `Dockerfile` and `deploy/` for the container. See `docs/server.md` |
| `scripts/smoke/` | End-to-end smoke test harness for the running app |

## Commands

Run from the repo root unless noted. Benchmarks, the lossless round trip
and ChessBase imports are in [`crates/chess-db/AGENTS.md`](crates/chess-db/AGENTS.md).

```sh
# Run the app (hot reload for the UI; Rust changes trigger a rebuild)
cd app && npm install && npm run tauri dev

# The self-hosted server (NET-03) on 127.0.0.1:8080 (docs/server.md)
cargo run -p chess-server -- serve --data target/server-data

# All checks: run these before saying you're done
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace            # also regenerates app/src/lib/bindings/
cd app && npm run check           # svelte-check (TypeScript + Svelte)
cd app && npm run build           # production frontend build
cd app && npm test                # frontend unit tests (node --test; Node 22.18+)
cd server/admin && npm run check && npm run build && npm test   # the server's admin UI

# Regenerate the TypeScript types after changing a DTO in app/src-tauri/src/dto.rs
cd app && npm run bindings

# Stockfish 19 for this machine → app/src-tauri/binaries/ (git-ignored, ~100 MB)
scripts/fetch-stockfish.sh

# Real-world data: TWIC issue + first 1M Lichess games → testdata/large/ (~2.2 GB)
scripts/fetch-testdata.sh

# End-to-end smoke test of the real app, on a private headless display (needs sway)
scripts/smoke/run.sh [scripts/smoke/DRIVER.js]

# App updates (INF-05) end to end: an AppImage updates itself from a stand-in release (several minutes)
scripts/smoke/app-update.sh

# Any other window you need to open: run it off-screen, never on the user's desktop
scripts/offscreen.sh COMMAND [ARGS...]

# A FEN as a board image (QOL-06), with a sample arrow, to check diagrams without the app
cargo run -p chess-diagram --example render -- out.png [FEN] [SIZE] [black]   # or out.svg

# A player's online games into a database (NET-01), as the app does: real servers
cargo run -p chess-net --example download -- lichess|chess.com USERNAME out.chessdb [YYYY-MM-DD]

# A Lichess study into a database (IO-10), or a PGN file's games to a new private study (NET-12; LICHESS_TOKEN)
cargo run -p chess-net --example study -- import STUDY_LINK out.chessdb   # or: send games.pgn "Name", list USERNAME

# NET-13's study round-trip check: what Lichess keeps of annotated games (LICHESS_TOKEN; makes one private study)
cargo run -p chess-net --example study_roundtrip -- [games.pgn] [--out DIR]   # docs/feature-catalog.md › NET-13 round-trip check

# NET-13's sync as the Sync button does it (LICHESS_TOKEN): what it would do, then doing it
cargo run -p chess-net --example study_sync -- plan|apply games.chessdb STUDY_LINK   # or: new "Name", --follow; status DB; resolve DB UID mine|theirs|both
```

## The user's machine

The user works on this machine while you test.

- **Open every window on a private headless display:** a window that pops
  up, takes focus or grabs a tile makes the computer unusable. The app goes
  through `scripts/smoke/run.sh`, anything else through
  `scripts/offscreen.sh`. `SMOKE_VISIBLE=1` puts the app on the user's
  desktop; only use it when they ask to watch.
- **Their own database is `app/src-tauri/test_/My games.chessdb`**
  (git-ignored user data): never delete or move it.
- **They may be running `npm run tauri dev` themselves** (port 1420; the
  smoke harness uses 1430). Don't kill processes you didn't start.
- **Never change the user's Hyprland session to test something:** no
  `hyprctl output create`, `hyprctl keyword` or `hyprctl dispatch`.
  Read-only queries (`hyprctl -j clients`, `monitors`, `cursorpos`) are
  fine for checking. If the cursor is ever gone,
  `hyprctl keyword monitor ",preferred,auto,1.25"` restores it.

Why, how the display is kept apart and how to check it worked:
[`scripts/smoke/README.md`](scripts/smoke/README.md#the-private-display).

## Conventions

### General
- Refer to features by their catalog IDs (for example "SRCH-04 position
  index") in commits, comments and docs.
- Keep `docs/` current: new decisions go in `docs/stack.md`, format changes
  in `docs/file-format.md`, and progress in the Feature Status doc.
- Only add GPL-3-compatible dependencies. Check the license first, and also
  check whether the package is deprecated (the old `chessground` npm package
  was; use `@lichess-org/chessground`).
- **Git:** one commit per finished feature or fix, with its catalog ID in
  the subject.
  - **On a branch other than `main`:** commit and push to `origin` as you
    go (`git push -u origin <branch>`), without asking. When the work is
    done and the checks pass, open a PR against `main` with
    `gh pr create`: what changed, the checks you ran and what wasn't
    verified. The user merges it.
  - **On `main`:** commit or push only when the user asks.
  - Never force-push without asking.
- Area guidance goes in the area's file (`app/AGENTS.md`,
  `crates/chess-db/AGENTS.md`, `scripts/smoke/README.md`), and a trap in a
  single file goes in a comment there. Only what applies everywhere goes
  here.

### Rust
- Edition 2024, MSRV 1.89. `rustfmt.toml` sets `max_width = 110` and
  `use_small_heuristics = "Max"`. Clippy must pass with `-D warnings`.
- **Crates in `crates/` must never depend on Tauri** or any UI code. This
  keeps the core headless-testable and leaves room for a future CLI or API
  (see "Deferred" in `docs/stack.md`).
- Errors: one `thiserror` enum per crate (`chess_core::Error`,
  `chess_db::DbError`, `chess_jobs::JobError`), converted to `AppError` at
  the Tauri boundary. No `unwrap()` outside tests; use `expect("why")` only
  for real invariants (lock poisoning, "non-root node has a move").
- Tests live next to the code (`#[cfg(test)]`) plus integration tests in
  `crates/*/tests/`. Round trips (PGN, blob codec) get `proptest`
  properties. New PGN edge cases become fixtures in `testdata/pgn/`.
- Long work (import, export, sort, later engine analysis) runs as a
  `chess-jobs` job and takes a `&dyn chess_db::Progress`, so it can
  report progress and be cancelled.
- Hot paths are optimized even in dev builds (`[profile.dev.package.*]` in
  the root `Cargo.toml`). Keep it that way, or `tauri dev` imports get ~5×
  slower.
- shakmaty 0.30 moved `zobrist_hash` onto the `Position` trait. `pgn-reader`
  0.29 uses a `Visitor` with `Tags`/`Movetext`/`Output` associated types
  and `ControlFlow`.

### Cross-platform rules (from `docs/stack.md`)
- Use `Path`/`PathBuf`, never paths built from strings. No hardcoded
  `/tmp` or `~`.
- Write whole files as temp file + rename. Close files before renaming or
  deleting them (Windows).
- Positional I/O goes through `crates/chess-db/src/io.rs`. Locking uses
  `File::try_lock`.
- Formats are explicitly little-endian. PGN in accepts CRLF; PGN out writes
  `\n`.
- Text files are LF everywhere: `.gitattributes` overrides Git for Windows'
  `core.autocrlf=true`, so WSL and Windows git see the same files and diffs
  don't turn every line over. Fixtures in `testdata/` are kept byte for byte.

## Gotchas that cross areas

The ones for one area are in its file (see the table at the top).

- **Game ids change on compaction.** Anything that stores `(handle, game)`
  must be remapped (`AppState::remap_sources`) or dropped (filters, sorts,
  the position index), or store the game's permanent id (`chess_db::GameUid`,
  see `crates/chess-db/AGENTS.md`), which never changes.
- **`tauri dev` reloads on edits.** Editing files under `app/src`
  hot-reloads the UI, and **any write under `app/src-tauri/` or `crates/*`
  rebuilds and restarts the app**, which looks like a crash. A smoke run in
  progress then re-runs its driver. It happened when a database lived in
  `src-tauri/`, which is `tauri dev`'s working directory and where file
  dialogs used to start (they start in Documents now).
  `app/src-tauri/.taurignore` ignores `*.chessdb/`. The watcher filters
  events only through `.taurignore`, not `.gitignore`. It also only watches
  folders that existed when `tauri dev` started, and nothing under the
  git-ignored `target/`, so reproduce with a database created *before*
  launching and outside `target/`.
