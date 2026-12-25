//! Online trees (OPEN-02): Lichess's opening explorer for the position on
//! screen, as sources of the Reference tab, and its games for the mini
//! board. Nothing is asked unless the user picked an online source: the
//! position goes to Lichess.

use chess_core::game::{Game, NodeId};
use chess_core::notation::{san, uci};
use chess_core::openings;
use chess_core::pgn::read_pgn_str;
use chess_core::position;
use chess_core::shakmaty::{Chess, Move, Position};
use chess_net::explorer::{Answer, Opening, Query, Source, Tree};
use chess_net::{NetError, oauth};
use tauri::{AppHandle, Manager, State, Webview};

use crate::commands::reference::{positions, reaches, year_of};
use crate::commands::tree::position_of;
use crate::dto::explorer::{
    ExplorerAnswerDto, ExplorerDto, ExplorerGameDto, ExplorerQueryDto, ExplorerRowDto, ExplorerSourceDto,
};
use crate::dto::{GameLineDto, OpeningDto, speeds_of};
use crate::error::{AppError, AppResult, ErrorCode};
use crate::explorer::Wanted;
use crate::lichess;
use crate::state::AppState;

fn source_of(source: ExplorerSourceDto) -> Source {
    match source {
        ExplorerSourceDto::Masters => Source::Masters,
        ExplorerSourceDto::Lichess => Source::Lichess,
    }
}

fn opening_of(o: Opening) -> OpeningDto {
    OpeningDto { eco: o.eco, name: o.name }
}

fn row(
    (white_wins, draws, black_wins): (u64, u64, u64),
    white_to_move: bool,
    mv: Option<(String, String)>,
) -> ExplorerRowDto {
    let games = white_wins + draws + black_wins;
    let wins = if white_to_move { white_wins } else { black_wins };
    let (uci, san) = mv.unzip();
    ExplorerRowDto {
        uci,
        san,
        games,
        white_wins,
        draws,
        black_wins,
        score: if games == 0 { 0.5 } else { (wins as f64 + 0.5 * draws as f64) / games as f64 },
        avg_elo: None,
        opening: None,
    }
}

fn tree_dto(pos: &Chess, tree: &Tree) -> ExplorerDto {
    let white = pos.turn().is_white();
    // Written as the app writes them (the explorer's castling is e1h1).
    let moves = tree.moves.iter().filter_map(|m| {
        let mv = position::parse_uci(pos, &m.uci)?;
        Some(ExplorerRowDto {
            avg_elo: m.average_rating.filter(|&r| r > 0),
            opening: m.opening.clone().map(opening_of),
            ..row((m.white, m.draws, m.black), white, Some((uci(mv), san(pos, mv))))
        })
    });
    let result = |winner: Option<&str>| match winner {
        Some("white") => "1-0",
        Some("black") => "0-1",
        _ => "1/2-1/2",
    };
    let top_games = tree.top_games.iter().map(|g| ExplorerGameDto {
        id: g.id.clone(),
        white: g.white.name.clone(),
        white_elo: g.white.rating.filter(|&r| r > 0),
        black: g.black.name.clone(),
        black_elo: g.black.rating.filter(|&r| r > 0),
        result: result(g.winner.as_deref()).to_owned(),
        year: g.year,
        speed: g.speed.clone(),
    });
    ExplorerDto {
        fen: position::to_fen(pos),
        opening: openings::at_position(pos)
            .map(OpeningDto::from)
            .or_else(|| tree.opening.clone().map(opening_of)),
        total: row((tree.white, tree.draws, tree.black), white, None),
        moves: moves.collect(),
        top_games: top_games.collect(),
    }
}

/// Looks `query` up, with the login the app has. The credential store (which
/// may ask the user to unlock it) is read only once the explorer wants a
/// login. The explorer refusing one doesn't say it's gone (it's a server of
/// its own), so Lichess is asked, and only then is it forgotten.
fn look_up(state: &AppState, query: &Query, stop: &dyn Fn() -> bool) -> AppResult<Answer> {
    let client = state.lichess.client();
    let explorer = state.online_trees.explorer(client);
    let mut login = lichess::known_login(state);
    let mut answer = explorer.lookup(query, login.as_ref().map(|l| &l.token), stop);
    if login.is_none() && matches!(answer, Ok(Answer::NeedsLogin)) {
        login = lichess::login(state)?;
        if let Some(login) = &login {
            answer = explorer.lookup(query, Some(&login.token), stop);
        }
    }
    let (Some(login), Err(NetError::TokenRejected)) = (&login, &answer) else { return Ok(answer?) };
    match oauth::token_scopes(&client.for_lookup(), &login.token) {
        Err(NetError::TokenRejected) => {
            lichess::forget_rejected(state, &login.token);
            Ok(explorer.lookup(query, None, stop)?)
        }
        Err(e) => Err(e.into()),
        Ok(_) => Err(AppError::new(
            ErrorCode::Network,
            "Lichess's opening explorer didn't take the login, though Lichess does. Try again later",
        )),
    }
}

fn answer_dto(pos: &Chess, answer: Answer) -> ExplorerAnswerDto {
    match answer {
        Answer::Found(tree) => ExplorerAnswerDto::Found { tree: Box::new(tree_dto(pos, &tree)) },
        Answer::NeedsLogin => ExplorerAnswerDto::NeedsLogin,
        // Rounded up, so asking again then finds the wait over.
        Answer::Wait(d) => ExplorerAnswerDto::Wait { seconds: d.as_secs() as u32 + 1 },
    }
}

async fn blocking<T: Send + 'static>(work: impl FnOnce() -> AppResult<T> + Send + 'static) -> AppResult<T> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|e| AppError::new(ErrorCode::Internal, e.to_string()))?
}

/// What an online database has at the position on screen in `session`. The
/// window's lookup before this one is given up.
#[tauri::command]
pub async fn explorer_tree(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    session: u32,
    query: ExplorerQueryDto,
) -> AppResult<ExplorerAnswerDto> {
    let window = webview.label().to_owned();
    let run = state.online_trees.start(&window, Wanted::Tree);
    let pos = position_of(&state, session)?;
    let query = Query {
        source: source_of(query.source),
        fen: position::to_fen(&pos),
        speeds: speeds_of(&query.speeds),
        ratings: query.ratings,
    };
    blocking(move || {
        let state = app.state::<AppState>();
        let stop = || state.online_trees.superseded(&window, Wanted::Tree, run);
        let answer = look_up(&state, &query, &stop);
        if stop() {
            return Ok(ExplorerAnswerDto::Superseded);
        }
        Ok(answer_dto(&pos, answer?))
    })
    .await
}

/// The window no longer shows an online tree: its lookups are given up.
#[tauri::command]
pub async fn explorer_stop(webview: Webview, state: State<'_, AppState>) -> AppResult<()> {
    state.online_trees.start(webview.label(), Wanted::Tree);
    state.online_trees.start(webview.label(), Wanted::Game);
    Ok(())
}

/// The PGN of one of an online database's games.
async fn pgn_of(
    app: AppHandle,
    window: String,
    source: ExplorerSourceDto,
    id: String,
) -> AppResult<Option<String>> {
    let run = app.state::<AppState>().online_trees.start(&window, Wanted::Game);
    blocking(move || {
        let state = app.state::<AppState>();
        let stop = || state.online_trees.superseded(&window, Wanted::Game, run);
        let client = state.lichess.client();
        let login = lichess::known_login(&state);
        let token = login.as_ref().map(|l| &l.token);
        let explorer = state.online_trees.explorer(client);
        match explorer.game_pgn(source_of(source), &id, token, &stop) {
            Err(NetError::Cancelled) => Ok(None),
            pgn => Ok(Some(pgn?)),
        }
    })
    .await
}

/// One of an online database's games as PGN, to open it; `None` when the
/// window asked for another meanwhile.
#[tauri::command]
pub async fn explorer_game_pgn(
    app: AppHandle,
    webview: Webview,
    source: ExplorerSourceDto,
    id: String,
) -> AppResult<Option<String>> {
    pgn_of(app, webview.label().to_owned(), source, id).await
}

/// The same game's main line for the mini board, with where it reaches the
/// position on screen in `session` (as `game_line` does for a database's).
#[tauri::command]
pub async fn explorer_game_line(
    app: AppHandle,
    webview: Webview,
    state: State<'_, AppState>,
    session: u32,
    source: ExplorerSourceDto,
    id: String,
) -> AppResult<Option<GameLineDto>> {
    let target = position::hash(&position_of(&state, session)?);
    let Some(pgn) = pgn_of(app, webview.label().to_owned(), source, id).await? else { return Ok(None) };
    line_of_pgn(&pgn, target).map(Some)
}

fn mainline(game: &Game) -> Vec<Move> {
    let mut moves = Vec::new();
    let mut at = NodeId::ROOT;
    while let Some(&next) = game.node(at).children.first() {
        moves.extend(game.node(next).mv);
        at = next;
    }
    moves
}

fn line_of_pgn(pgn: &str, target: u64) -> AppResult<GameLineDto> {
    let games = read_pgn_str(pgn);
    let game = games.first().ok_or_else(|| {
        AppError::new(ErrorCode::Network, "Lichess sent a game that can't be read. Try another one")
    })?;
    let (start, moves) = (game.start_position(), mainline(game));
    let h = &game.headers;
    Ok(GameLineDto {
        // Not a database's game.
        id: 0,
        white: h.white.clone(),
        white_elo: h.white_elo,
        black: h.black.clone(),
        black_elo: h.black_elo,
        result: h.result.as_str().to_owned(),
        year: year_of(&h.date),
        event: h.event.clone(),
        positions: positions(&start, &moves),
        start: reaches(&start, &moves, target).unwrap_or(0),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chess_net::explorer::ExplorerMove;

    fn mv(uci: &str, white: u64, draws: u64, black: u64) -> ExplorerMove {
        ExplorerMove { uci: uci.into(), average_rating: Some(2400), white, draws, black, opening: None }
    }

    #[test]
    fn moves_are_written_as_the_apps_are() {
        // Black to move, able to castle either way.
        let pos = position::from_fen("r3k2r/8/8/8/8/8/8/4K3 b kq - 0 1").unwrap();
        let tree = Tree {
            white: 3_000_000_000,
            draws: 0,
            black: 6_000_000_000,
            moves: vec![mv("e8h8", 1, 2, 5), mv("e2e4", 1, 0, 0), mv("e8d8", 0, 0, 0)],
            top_games: Vec::new(),
            opening: Some(Opening { eco: "A00".into(), name: "Theirs".into() }),
        };
        let dto = tree_dto(&pos, &tree);
        let moves: Vec<_> = dto.moves.iter().map(|m| (m.san.as_deref().unwrap(), m.score)).collect();
        assert_eq!(moves, [("O-O", 0.75), ("Kd8", 0.5)], "for Black, and the illegal move left out");
        let castles = position::parse_uci(&pos, "e8h8").unwrap();
        assert_eq!(dto.moves[0].uci.as_deref(), Some(uci(castles).as_str()));
        assert_eq!(dto.total.games, 9_000_000_000);
        assert_eq!(dto.opening.unwrap().name, "Theirs");
    }

    #[test]
    fn a_games_line_starts_at_the_board() {
        let mut pos = Chess::default();
        for m in ["e2e4", "c7c5"] {
            pos.play_unchecked(position::parse_uci(&pos, m).unwrap());
        }
        let pgn = "[White \"Wall, G.\"]\n[Black \"B\"]\n[Date \"2017.10.22\"]\n[WhiteElo \"2328\"]\n\n1. e4 c5 (1... e5) 2. Nf3 1-0";
        let line = line_of_pgn(pgn, position::hash(&pos)).unwrap();
        assert_eq!(
            (line.start, line.positions.len(), line.year, line.white_elo),
            (2, 4, Some(2017), Some(2328))
        );
        assert_eq!(line.positions[3].san.as_deref(), Some("Nf3"));
        assert!(line_of_pgn("", 0).is_err());
    }
}
