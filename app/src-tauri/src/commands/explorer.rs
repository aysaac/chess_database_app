//! Online trees (OPEN-02): Lichess's opening explorer for the position on
//! screen, as sources of the Reference tab, and its games for the mini
//! board. Nothing is asked unless the user picked an online source: the
//! position goes to Lichess.

use std::collections::HashSet;

use chess_core::game::{Game, NodeId};
use chess_core::notation::{san, uci};
use chess_core::openings;
use chess_core::pgn::read_pgn_str;
use chess_core::position;
use chess_core::shakmaty::{Chess, Move, Position};
use chess_net::explorer::{Answer, Opening, Query, Source, Tree};
use chess_net::{NetError, Token, oauth};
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
    // The page keys its rows by move and by game, so each comes once.
    let (mut seen, mut seen_games) = (HashSet::new(), HashSet::new());
    let moves = tree.moves.iter().filter_map(|m| {
        let mv = position::parse_uci(pos, &m.uci).filter(|&mv| seen.insert(uci(mv)))?;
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
    let top_games = tree.top_games.iter().filter(|g| seen_games.insert(&g.id)).map(|g| ExplorerGameDto {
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

/// Asks the explorer for something with `ask`, which answers `None` when it
/// takes a login. Where `anonymous` (the masters, which need none as of
/// 2026-12) it's asked without one first, so the token goes only where it's
/// needed.
///
/// The credential store (which may ask the user to unlock it) is read only
/// then, and not for something given up meanwhile. The explorer refusing a
/// login doesn't say it's gone (it's a server of its own), so Lichess is
/// asked, and only then is it forgotten.
fn with_login<T>(
    state: &AppState,
    anonymous: bool,
    stop: &dyn Fn() -> bool,
    ask: impl Fn(Option<&Token>) -> Result<Option<T>, NetError>,
) -> AppResult<Option<T>> {
    let mut login = if anonymous { None } else { lichess::known_login(state) };
    if login.is_none() {
        if let Some(answer) = ask(None)? {
            return Ok(Some(answer));
        }
        login = lichess::login_unless(state, stop).ok_or(NetError::Cancelled)??;
    }
    let Some(login) = login else { return Ok(None) };
    match ask(Some(&login.token)) {
        Err(NetError::TokenRejected) => {}
        answer => return Ok(answer?),
    }
    match oauth::token_scopes(&state.lichess.client().for_lookup(), &login.token) {
        Err(NetError::TokenRejected) => {
            lichess::forget_rejected(state, &login.token);
            Ok(None)
        }
        Err(e) => Err(e.into()),
        Ok(_) => Err(AppError::new(
            ErrorCode::Network,
            "Lichess's opening explorer didn't take the login, though Lichess does. Try again later",
        )),
    }
}

fn look_up(state: &AppState, query: &Query, stop: &dyn Fn() -> bool) -> AppResult<Answer> {
    let explorer = state.online_trees.explorer(state.lichess.client());
    let answer = with_login(state, query.source == Source::Masters, stop, |token| {
        explorer.lookup(query, token, stop).map(|a| (a != Answer::NeedsLogin).then_some(a))
    })?;
    Ok(answer.unwrap_or(Answer::NeedsLogin))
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

/// The window no longer shows an online tree: its lookups are given up (not
/// a game on its way to being opened). `tree_only`: just the position's, as
/// the board is back where the tree on screen is for.
#[tauri::command]
pub async fn explorer_stop(webview: Webview, state: State<'_, AppState>, tree_only: bool) -> AppResult<()> {
    state.online_trees.start(webview.label(), Wanted::Tree);
    if !tree_only {
        state.online_trees.start(webview.label(), Wanted::Line);
    }
    Ok(())
}

/// The PGN of one of an online database's games, for `what`.
async fn pgn_of(
    app: AppHandle,
    window: String,
    what: Wanted,
    source: ExplorerSourceDto,
    id: String,
) -> AppResult<Option<String>> {
    let run = app.state::<AppState>().online_trees.start(&window, what);
    blocking(move || {
        let state = app.state::<AppState>();
        let stop = || state.online_trees.superseded(&window, what, run);
        let explorer = state.online_trees.explorer(state.lichess.client());
        // The players' games are public: they never take a login.
        let pgn =
            with_login(&state, true, &stop, |token| explorer.game_pgn(source_of(source), &id, token, &stop));
        if stop() {
            return Ok(None);
        }
        let needs_login = "Lichess shows this game only to users who are logged in. Log in to Lichess first";
        pgn?.ok_or_else(|| AppError::new(ErrorCode::Login, needs_login)).map(Some)
    })
    .await
}

/// One of an online database's games as PGN, to open it; `None` when the
/// window asked to open another meanwhile.
#[tauri::command]
pub async fn explorer_game_pgn(
    app: AppHandle,
    webview: Webview,
    source: ExplorerSourceDto,
    id: String,
) -> AppResult<Option<String>> {
    pgn_of(app, webview.label().to_owned(), Wanted::Open, source, id).await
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
    let Some(pgn) = pgn_of(app, webview.label().to_owned(), Wanted::Line, source, id).await? else {
        return Ok(None);
    };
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
    use chess_net::Login;
    use chess_net::explorer::ExplorerMove;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};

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
            moves: vec![mv("e8h8", 1, 2, 5), mv("e8g8", 1, 1, 1), mv("e2e4", 1, 0, 0), mv("e8d8", 0, 0, 0)],
            top_games: Vec::new(),
            opening: Some(Opening { eco: "A00".into(), name: "Theirs".into() }),
        };
        let dto = tree_dto(&pos, &tree);
        let moves: Vec<_> = dto.moves.iter().map(|m| (m.san.as_deref().unwrap(), m.score)).collect();
        assert_eq!(
            moves,
            [("O-O", 0.75), ("Kd8", 0.5)],
            "for Black, without the illegal move or castling twice"
        );
        let castles = position::parse_uci(&pos, "e8h8").unwrap();
        assert_eq!(dto.moves[0].uci.as_deref(), Some(uci(castles).as_str()));
        assert_eq!(dto.total.games, 9_000_000_000);
        assert_eq!(dto.opening.unwrap().name, "Theirs");
    }

    fn mock_lichess(url: &str) -> lichess::Lichess {
        let store = keyring_core::mock::Store::new().unwrap();
        lichess::Lichess::with_store(store).with_server(url)
    }

    /// A state with "Bob" logged in, and Lichess at `url`.
    fn logged_in(url: &str) -> AppState {
        let mut state = AppState::default();
        state.lichess = mock_lichess(url);
        let login = Login { token: Token::new("lio_1"), username: "Bob".into(), expires: None };
        lichess::keep(&state, state.lichess.start_login(), login).unwrap();
        state
    }

    fn masters() -> Query {
        let fen = position::to_fen(&Chess::default());
        Query { source: Source::Masters, fen, speeds: Vec::new(), ratings: Vec::new() }
    }

    /// Answers every request with the status `with` when it has a token and
    /// `without` when it hasn't, and notes which had.
    fn serve(with: u16, without: u16) -> (String, Arc<Mutex<Vec<bool>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let seen = Arc::new(Mutex::new(Vec::new()));
        let log = seen.clone();
        std::thread::spawn(move || {
            for mut stream in listener.incoming().flatten() {
                let lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
                let token = lines
                    .take_while(|l| !l.is_empty())
                    .fold(false, |t, l| t | l.to_ascii_lowercase().starts_with("authorization:"));
                log.lock().unwrap().push(token);
                let status = if token { with } else { without };
                let body = r#"{"white":1,"draws":0,"black":0,"moves":[],"topGames":[],"opening":null}"#;
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        (url, seen)
    }

    /// A board passing through positions doesn't open the keyring, and a
    /// lookup given up logs nobody out.
    #[test]
    fn a_lookup_given_up_doesnt_read_the_login() {
        let mut state = AppState::default();
        // Nobody's there: it's never asked.
        state.lichess = mock_lichess("http://127.0.0.1:9");
        // The settings name a user whose token the store hasn't: reading it logs out.
        let bob = crate::settings::LichessUser { username: "Bob".into(), expires: None };
        state.update_settings(|s| s.lichess = Some(bob));
        let query = Query { source: Source::Lichess, ..masters() };
        assert!(look_up(&state, &query, &|| true).is_err());
        assert!(state.settings.lock().unwrap().lichess.is_some(), "the store wasn't read");
        assert_eq!(look_up(&state, &query, &|| false).unwrap(), Answer::NeedsLogin);
        assert!(state.settings.lock().unwrap().lichess.is_none(), "read for one that's wanted");
    }

    #[test]
    fn the_masters_get_the_token_only_when_they_want_one() {
        let (url, seen) = serve(200, 200);
        let state = logged_in(&url);
        assert!(matches!(look_up(&state, &masters(), &|| false), Ok(Answer::Found(_))));
        assert_eq!(*seen.lock().unwrap(), [false]);

        let (url, seen) = serve(200, 401);
        let state = logged_in(&url);
        assert!(matches!(look_up(&state, &masters(), &|| false), Ok(Answer::Found(_))));
        assert_eq!(*seen.lock().unwrap(), [false, true]);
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
