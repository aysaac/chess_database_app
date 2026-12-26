use chess_core::game::{
    CommentSlot, Game, GameEditor, GameResult, Headers, Nag, NodeId, PlayResult, Shape, VariationPolicy,
};
use chess_core::notation;
use chess_core::pgn::{PgnReader, PgnWarning, write_game};
use chess_core::position;
use chess_core::shakmaty::{Position, Role, Square};
use chess_db::{Database, DbError, GameId, PreparedGame};
use tauri::{State, Webview};

use crate::dto::{
    CommentSlotDto, FenCheckDto, GameViewDto, GotoPositionDto, HeadersDto, ImportWarningDto, LegalMoveDto,
    PastedGameDto, PlayResultDto, SaveModeDto, ShapeDto, StepDto, VariationPolicyDto,
};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::state::{AppState, GameHome, Page, Session};
use crate::view::game_view;

/// Opens a game in a new session (a tab of the calling window's page
/// `page`, from `page_number`), at the start or, with `ply`, that many moves
/// into its main line (the Reference tab opens games where they reach the
/// position, OPEN-14).
#[tauri::command]
pub async fn open_game(
    webview: Webview,
    state: State<'_, AppState>,
    page: u64,
    handle: u32,
    game: u32,
    ply: Option<u32>,
) -> AppResult<GameViewDto> {
    open(&state, Some(Page::new(webview.label(), page)), handle, game, ply)
}

/// [`open_game`] for `page`.
pub(crate) fn open(
    state: &AppState,
    page: Option<Page>,
    handle: u32,
    game: u32,
    ply: Option<u32>,
) -> AppResult<GameViewDto> {
    let db = state.db(handle)?;
    let id = open_in(state, page, handle, &db.lock().expect("db lock"), game, ply)?;
    state.with_session(id, |s| Ok(game_view(id, s, true)))
}

/// Runs `f` on the game `session` has open, in its database. Found by its
/// permanent id, as its number is another after a compaction. Fails if it
/// isn't in an open database, or was removed from it.
pub(crate) fn with_source<T>(
    state: &AppState,
    session: u32,
    f: impl FnOnce(&mut Database, GameId) -> Result<T, DbError>,
) -> AppResult<T> {
    let (source, home) = state.with_session(session, |s| Ok((s.source, s.home.clone())))?;
    let source = source.ok_or_else(gone)?;
    in_source(state, source, home.as_ref(), |db, id| Ok(f(db, id)?))
}

fn gone() -> AppError {
    AppError::invalid("this game isn't in its database any more; use Save as new to keep it")
}

/// [`with_source`] for a session's `source` and `home`, read before. `f` runs
/// under the database's lock.
fn in_source<T>(
    state: &AppState,
    (handle, mut id): (u32, GameId),
    home: Option<&GameHome>,
    f: impl FnOnce(&mut Database, GameId) -> AppResult<T>,
) -> AppResult<T> {
    let home = home.ok_or_else(gone)?;
    let db = state.db(handle)?;
    let mut db = db.lock().expect("db lock");
    // Looked up only if it moved: the first look-up reads every game's id.
    if db.uid(id).ok() != Some(home.uid) {
        id = db.game_by_uid(home.uid)?.ok_or_else(gone)?;
    }
    f(&mut db, id)
}

/// Adds the session of a game of `db`, which is `handle`, and returns its id.
///
/// The session is added before the database's lock is let go: a delete of
/// duplicates (DB-08) leaves the groups whose kept game is open in a tab,
/// looked up under that lock, so a kept game is either open by then (and
/// left as it is) or read after it was filled in. Read before and opened
/// after, saving the tab would write over what it took from its deleted
/// copies (R5-1).
pub(crate) fn open_in(
    state: &AppState,
    page: Option<Page>,
    handle: u32,
    db: &Database,
    game: u32,
    ply: Option<u32>,
) -> AppResult<u32> {
    let mut editor = GameEditor::new(db.read_game(game)?);
    for _ in 0..ply.unwrap_or(0) {
        if !editor.forward() {
            break;
        }
    }
    let home = state.game_home(handle, db, game);
    state.add_session(Session { home, ..Session::new(editor, Some((handle, game))).in_page(page) })
}

/// Starts a new game, from `fen` if given, in a new session: a tab of the
/// calling window's page `page` (from `page_number`).
#[tauri::command]
pub async fn new_game(
    webview: Webview,
    state: State<'_, AppState>,
    page: u64,
    fen: Option<String>,
) -> AppResult<GameViewDto> {
    let setup = match fen.as_deref().map(str::trim).filter(|f| !f.is_empty()) {
        Some(f) => {
            let pos = position::from_fen(f)?;
            (pos != Default::default()).then_some(pos)
        }
        None => None,
    };
    let game = Game::new(Default::default(), setup);
    let page = Page::new(webview.label(), page);
    let id = state.add_session(Session::new(GameEditor::new(game), None).in_page(Some(page)))?;
    state.with_session(id, |s| Ok(game_view(id, s, true)))
}

/// Checks a FEN for the position editor: the normalized FEN, or what is
/// wrong with it.
#[tauri::command]
pub async fn check_fen(fen: String) -> AppResult<FenCheckDto> {
    Ok(match position::from_fen(&fen) {
        Ok(pos) => FenCheckDto { fen: position::to_fen(&pos), error: None },
        Err(e) => FenCheckDto { fen, error: Some(e.to_string()) },
    })
}

/// Goes to the position of a FEN pasted as `text` (QOL-10): a bare FEN, a
/// PGN FEN tag or a Lichess analysis link. When the game in `session`
/// reaches the position (main line first), its cursor moves there;
/// otherwise the frontend starts a new game from it.
#[tauri::command]
pub async fn goto_position(
    state: State<'_, AppState>,
    session: Option<u32>,
    text: String,
) -> AppResult<GotoPositionDto> {
    let Some(fen) = position::find_fen(&text) else { return Ok(GotoPositionDto::NoFen) };
    let pos = match position::from_fen(&fen) {
        Ok(pos) => pos,
        Err(chess_core::Error::InvalidFen(error)) => return Ok(GotoPositionDto::Invalid { fen, error }),
    };
    if let Some(id) = session {
        let view = state.with_session(id, |s| {
            Ok(s.editor.game().find_position(&pos).map(|node| {
                s.editor.goto(node);
                game_view(id, s, false)
            }))
        })?;
        if let Some(view) = view {
            return Ok(GotoPositionDto::InGame { view: Box::new(view) });
        }
    }
    Ok(GotoPositionDto::NewGame { fen: position::to_fen(&pos) })
}

/// What pasted text holds (IO-08 "paste game").
struct Pasted {
    /// The first game, its zero-based index in the text and its warnings.
    first: Option<(usize, Game, Vec<PgnWarning>)>,
    /// Games in the text that can be opened.
    games: u32,
    /// Why the first game that couldn't be read was skipped, if one was.
    skipped: Option<String>,
}

/// A game has a move, or a tag with a known value. A result alone doesn't
/// count: stray text such as a lone `1-0` is no game.
fn is_game(game: &Game) -> bool {
    !game.root().children.is_empty()
        || Headers { result: GameResult::Unknown, ..game.headers.clone() } != Headers::default()
}

/// Reads the games in `text` with the PGN reader imports use.
fn read_pasted(text: &str) -> AppResult<Pasted> {
    let mut pasted = Pasted { first: None, games: 0, skipped: None };
    for parsed in PgnReader::new(text.as_bytes()) {
        let parsed =
            parsed.map_err(|e| AppError::invalid(format!("the pasted text can't be read as PGN ({e})")))?;
        match parsed.game {
            Some(game) if is_game(&game) => {
                pasted.games += 1;
                if pasted.first.is_none() {
                    pasted.first = Some((parsed.index, game, parsed.warnings));
                }
            }
            Some(_) => {}
            None => {
                if pasted.skipped.is_none() {
                    pasted.skipped = parsed.warnings.into_iter().next().map(|w| w.message);
                }
            }
        }
    }
    Ok(pasted)
}

/// Shows `game` as a new unsaved game in `session`, unless that has unsaved
/// changes (or is gone): then in a new session, a tab of `page`. That's the
/// rule opening a game from the list and QOL-10 follow.
fn open_unsaved(
    state: &AppState,
    page: Option<Page>,
    session: Option<u32>,
    game: Game,
) -> AppResult<GameViewDto> {
    let mut editor = Some(GameEditor::new(game));
    if let Some(id) = session {
        let replaced = state.with_session(id, |s| {
            if s.editor.is_dirty() {
                return Ok(None);
            }
            let editor = editor.take().expect("the editor is only taken here");
            // Still the same tab. Its page is the caller's: a page that's
            // gone has no sessions left (`drop_window_sessions`).
            let page = s.page.take();
            *s = Session { page, ..Session::new(editor, None) };
            Ok(Some(game_view(id, s, true)))
        });
        match replaced {
            Ok(Some(view)) => return Ok(view),
            Ok(None) => {}
            Err(e) if e.code == ErrorCode::NotFound => {}
            Err(e) => return Err(e),
        }
    }
    let editor = editor.expect("the session kept its game, so the editor is unused");
    let id = state.add_session(Session::new(editor, None).in_page(page))?;
    state.with_session(id, |s| Ok(game_view(id, s, true)))
}

fn paste(state: &AppState, page: Option<Page>, session: Option<u32>, text: &str) -> AppResult<PastedGameDto> {
    let pasted = read_pasted(text)?;
    let Some((index, game, warnings)) = pasted.first else {
        return Ok(PastedGameDto::NoGame { reason: pasted.skipped });
    };
    let label = chess_db::game_label(&game.headers);
    let warnings = warnings
        .into_iter()
        .map(|w| ImportWarningDto {
            number: index as u32 + 1,
            game: None,
            label: label.clone(),
            message: w.message,
        })
        .collect();
    let view = open_unsaved(state, page, session, game)?;
    Ok(PastedGameDto::Game { view: Box::new(view), games: pasted.games, warnings })
}

/// Opens the first PGN game in pasted `text` (IO-08 "paste game") as a new
/// unsaved game: in `session` unless it has unsaved changes, else in a new
/// session (a tab of the calling window's page `page`). Says how many games
/// the text has and lists the opened game's problems, as an import would.
#[tauri::command]
pub async fn paste_game(
    webview: Webview,
    state: State<'_, AppState>,
    page: u64,
    session: Option<u32>,
    text: String,
) -> AppResult<PastedGameDto> {
    paste(&state, Some(Page::new(webview.label(), page)), session, &text)
}

#[tauri::command]
pub async fn close_session(state: State<'_, AppState>, session: u32) -> AppResult<()> {
    state.remove_session(session);
    Ok(())
}

/// Makes `session` the game on screen (tab switch, UI-05): a running
/// analysis follows it.
#[tauri::command]
pub async fn activate_session(state: State<'_, AppState>, session: u32) -> AppResult<GameViewDto> {
    if let Some(a) = state.analysis.lock().expect("analysis lock").as_mut() {
        a.attach(session);
    }
    state.with_session(session, |s| Ok(game_view(session, s, false)))
}

#[tauri::command]
pub async fn game_view_cmd(state: State<'_, AppState>, session: u32) -> AppResult<GameViewDto> {
    state.with_session(session, |s| Ok(game_view(session, s, true)))
}

#[tauri::command]
pub async fn goto_node(state: State<'_, AppState>, session: u32, node: u32) -> AppResult<GameViewDto> {
    state.with_session(session, |s| {
        if !s.editor.goto(NodeId(node)) {
            return Err(AppError::not_found(format!("move {node}")));
        }
        Ok(game_view(session, s, false))
    })
}

#[tauri::command]
pub async fn step(state: State<'_, AppState>, session: u32, dir: StepDto) -> AppResult<GameViewDto> {
    state.with_session(session, |s| {
        match dir {
            StepDto::Forward => {
                s.editor.forward();
            }
            StepDto::Back => {
                s.editor.back();
            }
            StepDto::Start => s.editor.to_start(),
            StepDto::End => s.editor.to_end(),
        }
        Ok(game_view(session, s, false))
    })
}

pub(crate) fn parse_square(s: &str) -> AppResult<Square> {
    s.parse().map_err(|_| AppError::invalid(format!("bad square {s:?}")))
}

pub(crate) fn parse_promotion(promotion: Option<&str>) -> AppResult<Option<Role>> {
    let role = |p: &str| {
        let role = p.chars().next().and_then(Role::from_char);
        role.ok_or_else(|| AppError::invalid(format!("bad promotion {p:?}")))
    };
    promotion.map(role).transpose()
}

/// Plays `orig`→`dest` at the cursor. `promotion` is a piece letter
/// (`q`, `r`, `b`, `n`); without it a promotion move returns
/// `needsPromotion`. Without `policy`, playing where another continuation
/// exists returns `needsChoice`.
#[tauri::command]
pub async fn play_move(
    state: State<'_, AppState>,
    session: u32,
    orig: String,
    dest: String,
    promotion: Option<String>,
    policy: Option<VariationPolicyDto>,
) -> AppResult<PlayResultDto> {
    let from = parse_square(&orig)?;
    let to = parse_square(&dest)?;
    let promotion = parse_promotion(promotion.as_deref())?;
    state.with_session(session, |s| {
        let pos = s.editor.game().position_at(s.editor.cursor());
        if promotion.is_none() && position::is_promotion(&pos, from, to) {
            return Ok(PlayResultDto::NeedsPromotion);
        }
        let Some(mv) = position::find_move(&pos, from, to, promotion) else {
            return Ok(PlayResultDto::Illegal);
        };
        let policy = policy.map(|p| match p {
            VariationPolicyDto::NewVariation => VariationPolicy::NewVariation,
            VariationPolicyDto::NewMainLine => VariationPolicy::NewMainLine,
            VariationPolicyDto::Overwrite => VariationPolicy::Overwrite,
            VariationPolicyDto::Insert => VariationPolicy::Insert,
        });
        Ok(match s.editor.play(mv, policy) {
            PlayResult::NeedsChoice => PlayResultDto::NeedsChoice,
            PlayResult::Moved { dropped, .. } => {
                PlayResultDto::Moved { view: Box::new(game_view(session, s, false)), dropped: dropped as u32 }
            }
        })
    })
}

/// The legal moves on the board, for typing a move (UI-02): at the cursor,
/// or with `training`, where a training's analysis is (TRN-03). The board
/// shows that only while its tab does, so the page says which.
#[tauri::command]
pub async fn legal_moves(
    state: State<'_, AppState>,
    session: u32,
    training: bool,
) -> AppResult<Vec<LegalMoveDto>> {
    state.with_session(session, |s| {
        let analysed = s.training.as_ref().filter(|_| training).and_then(|t| t.scratch_position());
        let pos = analysed.unwrap_or_else(|| s.editor.game().position_at(s.editor.cursor()));
        Ok(pos
            .legal_moves()
            .iter()
            .map(|&m| LegalMoveDto { san: notation::san(&pos, m), uci: notation::uci(m) })
            .collect())
    })
}

fn edit(
    state: &AppState,
    session: u32,
    f: impl FnOnce(&mut GameEditor) -> AppResult<()>,
) -> AppResult<GameViewDto> {
    state.with_session(session, |s| {
        f(&mut s.editor)?;
        Ok(game_view(session, s, false))
    })
}

#[tauri::command]
pub async fn promote_variation(
    state: State<'_, AppState>,
    session: u32,
    node: u32,
) -> AppResult<GameViewDto> {
    edit(&state, session, |e| {
        e.promote_variation(NodeId(node));
        Ok(())
    })
}

#[tauri::command]
pub async fn delete_variation(state: State<'_, AppState>, session: u32, node: u32) -> AppResult<GameViewDto> {
    edit(&state, session, |e| {
        e.delete_variation(NodeId(node));
        Ok(())
    })
}

#[tauri::command]
pub async fn delete_remaining(state: State<'_, AppState>, session: u32, node: u32) -> AppResult<GameViewDto> {
    edit(&state, session, |e| {
        e.delete_remaining(NodeId(node));
        Ok(())
    })
}

fn check_node(e: &GameEditor, node: u32) -> AppResult<NodeId> {
    let id = NodeId(node);
    if e.game().is_attached(id) { Ok(id) } else { Err(AppError::not_found(format!("move {node}"))) }
}

#[tauri::command]
pub async fn set_comment(
    state: State<'_, AppState>,
    session: u32,
    node: u32,
    slot: CommentSlotDto,
    text: String,
) -> AppResult<GameViewDto> {
    edit(&state, session, |e| {
        let id = check_node(e, node)?;
        let slot = match slot {
            CommentSlotDto::Before => CommentSlot::Before,
            CommentSlotDto::After => CommentSlot::After,
        };
        e.set_comment(id, slot, &text);
        Ok(())
    })
}

#[tauri::command]
pub async fn toggle_nag(
    state: State<'_, AppState>,
    session: u32,
    node: u32,
    nag: u8,
) -> AppResult<GameViewDto> {
    edit(&state, session, |e| {
        let id = check_node(e, node)?;
        e.toggle_nag(id, Nag(nag));
        Ok(())
    })
}

/// Replaces the drawings at the cursor position.
#[tauri::command]
pub async fn set_shapes(
    state: State<'_, AppState>,
    session: u32,
    shapes: Vec<ShapeDto>,
) -> AppResult<GameViewDto> {
    let mut parsed = shapes.into_iter().map(Shape::try_from).collect::<AppResult<Vec<_>>>()?;
    parsed.dedup();
    edit(&state, session, |e| {
        let cursor = e.cursor();
        e.set_shapes(cursor, parsed);
        Ok(())
    })
}

#[tauri::command]
pub async fn set_headers(
    state: State<'_, AppState>,
    session: u32,
    headers: HeadersDto,
) -> AppResult<GameViewDto> {
    edit(&state, session, |e| {
        e.set_headers(headers.into());
        Ok(())
    })
}

#[tauri::command]
pub async fn undo(state: State<'_, AppState>, session: u32) -> AppResult<GameViewDto> {
    edit(&state, session, |e| {
        e.undo();
        Ok(())
    })
}

#[tauri::command]
pub async fn redo(state: State<'_, AppState>, session: u32) -> AppResult<GameViewDto> {
    edit(&state, session, |e| {
        e.redo();
        Ok(())
    })
}

/// Saves the session's game: `replace` overwrites the game it was loaded
/// from (a deleted one stays deleted); `new` appends it to `handle`
/// (default: the source database).
#[tauri::command]
pub async fn save_game(
    state: State<'_, AppState>,
    session: u32,
    mode: SaveModeDto,
    handle: Option<u32>,
) -> AppResult<GameViewDto> {
    save(&state, session, mode, handle)
}

pub(crate) fn save(
    state: &AppState,
    session: u32,
    mode: SaveModeDto,
    handle: Option<u32>,
) -> AppResult<GameViewDto> {
    let (game, revision, source, home) = state.with_session(session, |s| {
        Ok((s.editor.game().clone(), s.editor.revision(), s.source, s.home.clone()))
    })?;
    // Called under the lock the game was written in: a compaction after that
    // finds the tab with its game's number, and maps it.
    let saved = |source: (u32, GameId), home: Option<GameHome>| {
        state.with_session(session, |s| {
            // Not what was edited while this waited for the database.
            s.editor.mark_saved_at(revision);
            s.source = Some(source);
            s.home = home;
            Ok(game_view(session, s, true))
        })
    };
    match (mode, source) {
        // Its database isn't open any more: still saved there, never as
        // another game in the one that is.
        (SaveModeDto::Replace, Some((db_handle, id))) if state.db(db_handle).is_err() => {
            let home = home.ok_or_else(|| AppError::not_found("the database this game came from"))?;
            let (db, _) = state.db_at(&home.path, false)?;
            let mut db = db.lock().expect("db lock");
            let now = db.game_by_uid(home.uid)?.ok_or_else(gone)?;
            crate::commands::sync::note_local_edits_in(state, &home.path, &mut db, &[now]);
            db.replace(now, &game)?;
            // Opened again meanwhile, it has a new handle.
            let source = state.find_db(&home.path).map_or((db_handle, id), |h| (h, now));
            saved(source, Some(home))
        }
        (SaveModeDto::Replace, Some(source)) => {
            let path = state.list_path(source.0);
            // Found under the lock it's written in: this may have waited for
            // a compaction, which gives the old number to another game.
            in_source(state, source, home.as_ref(), |db, id| {
                if let Some(path) = path {
                    crate::commands::sync::note_local_edits_in(state, &path, db, &[id]);
                }
                db.replace(id, &game)?;
                saved((source.0, id), home.clone())
            })
        }
        (SaveModeDto::Replace, None) => {
            Err(AppError::invalid("this game has not been saved to a database yet"))
        }
        (SaveModeDto::New, _) => {
            let db_handle = handle
                .or(source.map(|(h, _)| h))
                .ok_or_else(|| AppError::invalid("choose a database to save into"))?;
            let mut prepared = PreparedGame::new(&game);
            // The new game is a copy of the one it was opened from: it gets
            // the medals (GAME-11) and marks (DB-11) that one has now. Read
            // before the target is locked: it may be the same database.
            if let Some(source) = source
                && let Ok((medals, marks)) =
                    in_source(state, source, home.as_ref(), |db, id| Ok((db.medals(id)?, db.marks(id)?)))
            {
                prepared = prepared.with_medals(medals).with_marks(marks);
            }
            let db = state.db(db_handle)?;
            let mut db = db.lock().expect("db lock");
            let id = db.append_prepared(&[prepared])?.start;
            saved((db_handle, id), state.game_home(db_handle, &db, id))
        }
    }
}

#[tauri::command]
pub async fn game_pgn(state: State<'_, AppState>, session: u32) -> AppResult<String> {
    state.with_session(session, |s| Ok(write_game(s.editor.game())))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TWO_GAMES: &str = "[Event \"First\"]\n[White \"Anand\"]\n[Black \"Carlsen\"]\n\n1. e4 e5 2. Nf3 *\n\n\
                             [Event \"Second\"]\n\n1. d4 d5 *\n";

    fn pasted(r: PastedGameDto) -> (GameViewDto, u32, Vec<ImportWarningDto>) {
        match r {
            PastedGameDto::Game { view, games, warnings } => (*view, games, warnings),
            PastedGameDto::NoGame { reason } => panic!("expected a game, got none ({reason:?})"),
        }
    }

    /// DB-11: marks go to the open game, whatever number it has by now, and
    /// to none once a compaction removed it.
    #[test]
    fn the_open_game_is_found_after_a_compaction() {
        use chess_db::{Mark, Marks, NoProgress};
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        let handle =
            state.add_db(Database::create(&dir.path().join("Open")).unwrap(), crate::state::DbUse::List);
        let db = state.db(handle).unwrap();
        let file = dir.path().join("games.pgn");
        std::fs::write(&file, "[White \"A\"]\n\n1. e4 *\n\n".repeat(3)).unwrap();
        chess_db::import_pgn(&db, &file, &NoProgress).unwrap();
        let sessions = [0, 1, 2].map(|g| open(&state, None, handle, g, None).unwrap().session);
        let give =
            |s: u32, m: Mark| with_source(&state, s, |db, id| db.change_marks(&[id], m.into(), Marks::NONE));
        let marks = || {
            let db = db.lock().unwrap();
            (0..db.count()).map(|id| db.marks(id).unwrap()).collect::<Vec<_>>()
        };
        give(sessions[2], Mark::Red).unwrap();
        db.lock().unwrap().set_deleted(0, true).unwrap();
        let compacted = db.lock().unwrap().compact(&NoProgress).unwrap();
        // Before the sessions follow, and after.
        for mark in [Mark::Blue, Mark::Green] {
            assert!(give(sessions[0], mark).is_err(), "removed");
            give(sessions[1], mark).unwrap();
            assert_eq!(marks(), [mark.into(), Mark::Red.into()]);
            state.remap_sources(handle, &compacted.mapping);
        }
    }

    /// Saving waits while the database is compacted, which gives the game's
    /// number to another one: it's saved over itself all the same, and a copy
    /// gets its own marks.
    #[test]
    fn a_save_during_a_compaction_is_the_games_own() {
        use chess_db::{Mark, Marks, Progress};
        use std::sync::mpsc::{Sender, channel};
        /// Says when the compaction runs, and gives the save time to wait.
        struct Tell(Sender<()>);
        impl Progress for Tell {
            fn report(&self, _done: u64, _total: u64) {
                if self.0.send(()).is_ok() {
                    std::thread::sleep(std::time::Duration::from_millis(200));
                }
            }
            fn is_cancelled(&self) -> bool {
                false
            }
        }
        for mode in [SaveModeDto::Replace, SaveModeDto::New] {
            let dir = tempfile::tempdir().unwrap();
            let state = AppState::default();
            let handle =
                state.add_db(Database::create(&dir.path().join("Busy")).unwrap(), crate::state::DbUse::List);
            let db = state.db(handle).unwrap();
            for white in ["A", "B", "C"] {
                let headers = Headers { white: white.into(), ..Headers::default() };
                db.lock().unwrap().append(&Game::new(headers, None)).unwrap();
            }
            let tab = open(&state, None, handle, 1, None).unwrap().session;
            {
                let mut db = db.lock().unwrap();
                db.change_marks(&[1], Mark::Blue.into(), Marks::NONE).unwrap();
                db.change_marks(&[2], Mark::Red.into(), Marks::NONE).unwrap();
                db.set_deleted(0, true).unwrap();
            }
            let (tell, told) = channel();
            let view = std::thread::scope(|threads| {
                threads.spawn(|| crate::commands::db::compact(&state, handle, &db, &Tell(tell)).unwrap());
                told.recv().unwrap();
                save(&state, tab, mode, None).unwrap()
            });
            let db = db.lock().unwrap();
            let games: Vec<(String, Marks)> = (0..db.count())
                .map(|id| (db.read_game(id).unwrap().headers.white, db.marks(id).unwrap()))
                .collect();
            let (b, c) = (("B".to_owned(), Mark::Blue.into()), ("C".to_owned(), Mark::Red.into()));
            let source = view.source.map(|s| s.game);
            match mode {
                SaveModeDto::Replace => assert_eq!((games, source), (vec![b, c], Some(0))),
                SaveModeDto::New => assert_eq!((games, source), (vec![b.clone(), c, b], Some(2))),
            }
            assert_eq!(state.with_session(tab, |s| Ok(s.source)).unwrap().map(|s| s.1), source);
        }
    }

    /// What's edited while a save waits for the database isn't in it, so the
    /// tab still has unsaved changes.
    #[test]
    fn an_edit_while_a_save_waits_stays_unsaved() {
        for mode in [SaveModeDto::Replace, SaveModeDto::New] {
            let dir = tempfile::tempdir().unwrap();
            let state = AppState::default();
            let handle =
                state.add_db(Database::create(&dir.path().join("Busy")).unwrap(), crate::state::DbUse::List);
            let db = state.db(handle).unwrap();
            db.lock().unwrap().append(&Game::default()).unwrap();
            let tab = open(&state, None, handle, 0, None).unwrap().session;
            let edit = |event: &str| {
                let headers = Headers { event: event.into(), ..Headers::default() };
                state
                    .with_session(tab, |s| {
                        s.editor.set_headers(headers);
                        Ok(())
                    })
                    .unwrap();
            };
            edit("first");
            let view = std::thread::scope(|threads| {
                let busy = db.lock().unwrap();
                let saving = threads.spawn(|| save(&state, tab, mode, None).unwrap());
                std::thread::sleep(std::time::Duration::from_millis(200));
                edit("second");
                drop(busy);
                saving.join().unwrap()
            });
            let db = db.lock().unwrap();
            let stored = db.read_game(db.count() - 1).unwrap().headers.event;
            assert_eq!((stored.as_str(), view.headers.event.as_str(), view.dirty), ("first", "second", true));
        }
    }

    /// The SAN of the session's main line.
    fn main_line(state: &AppState, id: u32) -> Vec<String> {
        state
            .with_session(id, |s| {
                let game = s.editor.game();
                let mut sans = Vec::new();
                let mut pos = game.start_position();
                let mut node = game.root();
                while let Some(&child) = node.children.first() {
                    node = game.node(child);
                    let mv = node.mv.expect("non-root node has a move");
                    sans.push(notation::san(&pos, mv));
                    pos.play_unchecked(mv);
                }
                Ok(sans)
            })
            .unwrap()
    }

    #[test]
    fn pastes_the_first_of_several_games_into_a_clean_session() {
        let state = AppState::default();
        let id = state.add_session(Session::new(GameEditor::new(Game::default()), Some((1, 7)))).unwrap();
        let (view, games, warnings) = pasted(paste(&state, None, Some(id), TWO_GAMES).unwrap());
        assert_eq!((view.session, games), (id, 2), "the clean session shows the first game");
        assert!(warnings.is_empty());
        assert_eq!(view.headers.white, "Anand");
        assert!(view.source.is_none() && !view.dirty, "a new unsaved game");
        assert!(view.notation.is_some(), "the notation is sent");
        assert_eq!(main_line(&state, id), ["e4", "e5", "Nf3"]);
    }

    /// Save as new makes a copy with the medals (GAME-11) and marks (DB-11)
    /// the original has, in another database too; Save leaves them as they are.
    #[test]
    fn a_game_saved_as_new_keeps_its_medals_and_marks() {
        use chess_db::{Database, Mark, Marks, Medal, Medals};
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        let add =
            |name| state.add_db(Database::create(&dir.path().join(name)).unwrap(), crate::state::DbUse::List);
        let (here, there) = (add("Here"), add("There"));
        let medals = |handle, id| state.db(handle).unwrap().lock().unwrap().medals(id).unwrap();
        let text = "[White \"Tal\"]\n[Medals \"Sacrifice\"]\n\n1. e4 *";
        let id = pasted(paste(&state, None, None, text).unwrap()).0.session;
        save(&state, id, SaveModeDto::New, Some(here)).unwrap();
        assert_eq!(medals(here, 0), Medal::Sacrifice.into());
        let novelty = Medals::from(Medal::Novelty);
        state.db(here).unwrap().lock().unwrap().change_medals(&[0], novelty, Medals::EVERY).unwrap();
        let blue = Marks::from(Mark::Blue);
        state.db(here).unwrap().lock().unwrap().change_marks(&[0], blue, Marks::NONE).unwrap();
        save(&state, id, SaveModeDto::Replace, None).unwrap();
        assert_eq!(medals(here, 0), novelty);
        save(&state, id, SaveModeDto::New, Some(there)).unwrap();
        assert_eq!((medals(there, 0), medals(here, 0)), (novelty, novelty));
        let marks = |handle| state.db(handle).unwrap().lock().unwrap().marks(0).unwrap();
        assert_eq!((marks(there), marks(here)), (blue, blue));
    }

    /// Following a course's links (TRN-07) leaves an edited game's database:
    /// it's still saved there, and is that database's game when it's back.
    #[test]
    fn a_game_is_saved_where_it_came_from() {
        use crate::commands::db::open_in_window;
        let dir = tempfile::tempdir().unwrap();
        let state = AppState::default();
        let path = dir.path().join("A.chessdb");
        let mut db = chess_db::Database::create(&path).unwrap();
        db.append(&Game::default()).unwrap();
        db.append(&Game::default()).unwrap();
        drop(db);
        let event = |handle, id: u32| {
            state.db(handle).unwrap().lock().unwrap().read_game(id).unwrap().headers.event.clone()
        };
        let edit = |id, event: &str| {
            state
                .with_session(id, |s| {
                    s.editor.set_headers(Headers { event: event.into(), ..Headers::default() });
                    Ok(())
                })
                .unwrap()
        };

        let first = open_in_window(&state, &path, "editor-1").unwrap();
        let tab = open(&state, None, first, 1, None).unwrap().session;
        edit(tab, "Edited");
        state.close_in_window(first, "editor-1");
        assert!(state.db(first).is_err());

        // Closed: saved there all the same.
        save(&state, tab, SaveModeDto::Replace, None).unwrap();
        let again = open_in_window(&state, &path, "editor-1").unwrap();
        assert_ne!(again, first);
        assert_eq!((event(again, 0).as_str(), event(again, 1).as_str()), ("", "Edited"));
        assert_eq!(state.db(again).unwrap().lock().unwrap().count(), 2, "no copy");

        // Open again: the tab is its game, not a stranger's.
        let source = state.with_session(tab, |s| Ok(s.source)).unwrap();
        assert_eq!(source, Some((again, 1)));
        edit(tab, "Again");
        save(&state, tab, SaveModeDto::Replace, None).unwrap();
        assert_eq!(event(again, 1), "Again");
    }

    #[test]
    fn a_session_with_unsaved_changes_keeps_its_game() {
        let state = AppState::default();
        let mut editor = GameEditor::new(Game::default());
        editor.set_headers(Headers { event: "Edited".into(), ..Headers::default() });
        let id = state.add_session(Session::new(editor, None)).unwrap();
        let (view, _, _) = pasted(paste(&state, None, Some(id), "1. c4 e5 *").unwrap());
        assert_ne!(view.session, id, "a new session");
        assert_eq!(main_line(&state, view.session), ["c4", "e5"]);
        let event = state.with_session(id, |s| Ok(s.editor.game().headers.event.clone())).unwrap();
        assert_eq!(event, "Edited");
        // No session, or one that's gone: a new session too.
        let (other, _, _) = pasted(paste(&state, None, None, "1. c4 *").unwrap());
        assert!(other.session != id && other.session != view.session);
        let (gone, _, _) = pasted(paste(&state, None, Some(999), "1. c4 *").unwrap());
        assert_ne!(gone.session, 999);
    }

    /// A window's sessions are its tabs: they go when it closes or loads
    /// its page again, also one a paste filled in place (R5-1). A paste
    /// (or a new game) for a page that's gone gets no tab (R6-1).
    #[test]
    fn a_windows_sessions_go_with_it() {
        let state = AppState::default();
        let page = |window| Some(Page::new(window, state.page_number(window)));
        let window = |id| state.with_session(id, |s| Ok(s.page.clone())).ok().flatten().map(|p| p.window);
        let one = pasted(paste(&state, page("editor-1"), None, "1. e4 *").unwrap()).0.session;
        let two = pasted(paste(&state, page("editor-2"), None, "1. d4 *").unwrap()).0.session;
        let again = pasted(paste(&state, page("editor-1"), Some(one), "1. c4 *").unwrap()).0.session;
        assert_eq!(again, one, "filled in place");
        assert_eq!((window(one).as_deref(), window(two).as_deref()), (Some("editor-1"), Some("editor-2")));
        let gone = page("editor-1");
        state.drop_window_sessions("editor-1");
        assert!(state.with_session(one, |_| Ok(())).is_err(), "gone with its window");
        assert_eq!(window(two).as_deref(), Some("editor-2"));

        // Its old page pastes into the tab it had, or a new one: refused.
        for session in [Some(one), None] {
            let err = paste(&state, gone.clone(), session, "1. f4 *").unwrap_err();
            assert_eq!(err.code, ErrorCode::NotFound, "{}", err.message);
        }
        assert_eq!(state.window_sessions("editor-1"), 0);
        // Its new page gets tabs.
        let three = pasted(paste(&state, page("editor-1"), None, "1. f4 *").unwrap()).0.session;
        assert_eq!(window(three).as_deref(), Some("editor-1"));
        assert_eq!((state.window_sessions("editor-1"), state.window_sessions("editor-2")), (1, 1));
    }

    #[test]
    fn lists_the_problems_of_the_pasted_game() {
        let state = AppState::default();
        let text = "[White \"Tal\"]\n[Black \"Botvinnik\"]\n\n1. e4 e5 2. Ke3 Nc6 *";
        let (view, games, warnings) = pasted(paste(&state, None, None, text).unwrap());
        assert_eq!(games, 1);
        assert_eq!(main_line(&state, view.session), ["e4", "e5"], "the line stops at the illegal move");
        assert_eq!(warnings.len(), 1);
        assert_eq!((warnings[0].number, warnings[0].label.as_str()), (1, "Tal – Botvinnik"));
        assert!(warnings[0].message.contains("2.Ke3"), "{}", warnings[0].message);
    }

    #[test]
    fn text_without_a_game_opens_nothing() {
        let state = AppState::default();
        let fen = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
        let tag = format!("[FEN \"{fen}\"]");
        for text in ["", "   \n", "hello world", fen, "1-0", "[Event \"?\"]\n\n*", &tag] {
            match paste(&state, None, None, text).unwrap() {
                PastedGameDto::NoGame { reason: None } => {}
                other => panic!("{text:?}: expected no game, got {other:?}"),
            }
        }
        // A game that can't be read says why.
        match paste(&state, None, None, "[Variant \"Crazyhouse\"]\n\n1. e4 *").unwrap() {
            PastedGameDto::NoGame { reason: Some(r) } => assert!(r.contains("Crazyhouse"), "{r}"),
            other => panic!("expected the reason, got {other:?}"),
        }
    }

    #[test]
    fn tags_alone_or_a_set_up_position_make_a_game() {
        let state = AppState::default();
        let text = "[White \"Polgar\"]\n[FEN \"8/8/4k3/8/8/4K3/8/8 w - - 0 1\"]\n\n*";
        let (view, games, _) = pasted(paste(&state, None, None, text).unwrap());
        assert_eq!(games, 1);
        assert_eq!(view.headers.white, "Polgar");
        assert_eq!(view.fen, "8/8/4k3/8/8/4K3/8/8 w - - 0 1");
        // A game that can't be read before one that can: that one opens.
        let text = format!("[Variant \"Atomic\"]\n\n1. e4 *\n\n{TWO_GAMES}");
        let (view, games, _) = pasted(paste(&state, None, None, &text).unwrap());
        assert_eq!((games, view.headers.white.as_str()), (2, "Anand"));
    }
}
