// Typed wrappers around the Tauri commands in app/src-tauri/src/commands.
import type { AppUpdateDto } from "./bindings/AppUpdateDto";
import type { AppUpdateProgressDto } from "./bindings/AppUpdateProgressDto";
import type { DbSyncDto } from "./bindings/DbSyncDto";
import type { LimitPolicyDto } from "./bindings/LimitPolicyDto";
import type { ChessBaseAccountDto } from "./bindings/ChessBaseAccountDto";
import type { ChessBaseUnsentDto } from "./bindings/ChessBaseUnsentDto";
import type { CloudDbDto } from "./bindings/CloudDbDto";
import type { CloudPickDto } from "./bindings/CloudPickDto";
import type { MaterialQueryDto } from "./bindings/MaterialQueryDto";
import type { ServerAccountDto } from "./bindings/ServerAccountDto";
import type { ServerDbDto } from "./bindings/ServerDbDto";
import type { SyncSourceDto } from "./bindings/SyncSourceDto";
import type { StudySyncStatusDto } from "./bindings/StudySyncStatusDto";
import type { SyncChoiceDto } from "./bindings/SyncChoiceDto";
import type { SyncConflictDto } from "./bindings/SyncConflictDto";
import type { SyncModeDto } from "./bindings/SyncModeDto";
import type { SyncPreviewDto } from "./bindings/SyncPreviewDto";
import type { SyncReportDto } from "./bindings/SyncReportDto";
import type { SyncTargetDto } from "./bindings/SyncTargetDto";
import type { SyncWayDto } from "./bindings/SyncWayDto";
import type { OutgoingDto } from "./bindings/OutgoingDto";
import type { PlayAnswerDto } from "./bindings/PlayAnswerDto";
import type { PlayDto } from "./bindings/PlayDto";
import type { PlayModeDto } from "./bindings/PlayModeDto";
import type { PlayDetailsDto } from "./bindings/PlayDetailsDto";
import type { PlayNoteDto } from "./bindings/PlayNoteDto";
import type { PlaySourceDto } from "./bindings/PlaySourceDto";
import type { PuzzleDto } from "./bindings/PuzzleDto";
import type { EditorTaskDto } from "./bindings/EditorTaskDto";
import type { EditorGameDto } from "./bindings/EditorGameDto";
import type { PlayHintDto } from "./bindings/PlayHintDto";
import type { PlayRatingsDto } from "./bindings/PlayRatingsDto";
import type { PlaySetupDto } from "./bindings/PlaySetupDto";
import type { PlayLineDto } from "./bindings/PlayLineDto";
import type { PlayOpeningDto } from "./bindings/PlayOpeningDto";
import type { PlayTreeDto } from "./bindings/PlayTreeDto";
import type { PlayTreeSourceDto } from "./bindings/PlayTreeSourceDto";
import type { PlayStartDto } from "./bindings/PlayStartDto";
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { AnalysisDto } from "./bindings/AnalysisDto";
import type { AnalysisStatusDto } from "./bindings/AnalysisStatusDto";
import type { BatchGamesDto } from "./bindings/BatchGamesDto";
import type { BatchOptionsDto } from "./bindings/BatchOptionsDto";
import type { AppError } from "./bindings/AppError";
import type { BoardImageDto } from "./bindings/BoardImageDto";
import type { BookDto } from "./bindings/BookDto";
import type { TablebaseDto } from "./bindings/TablebaseDto";
import type { BookInfoDto } from "./bindings/BookInfoDto";
import type { BookOptionsDto } from "./bindings/BookOptionsDto";
import type { CheckResultDto } from "./bindings/CheckResultDto";
import type { CommentSlotDto } from "./bindings/CommentSlotDto";
import type { CopyModeDto } from "./bindings/CopyModeDto";
import type { CrossTableDto } from "./bindings/CrossTableDto";
import type { AddedCourseDto } from "./bindings/AddedCourseDto";
import type { CourseDto } from "./bindings/CourseDto";
import type { CourseInfoDto } from "./bindings/CourseInfoDto";
import type { DbInfoDto } from "./bindings/DbInfoDto";
import type { DbViewDto } from "./bindings/DbViewDto";
import type { DossierGameDto } from "./bindings/DossierGameDto";
import type { DossierReplyDto } from "./bindings/DossierReplyDto";
import type { DossierTreeDto } from "./bindings/DossierTreeDto";
import type { DownloadRequestDto } from "./bindings/DownloadRequestDto";
import type { DroppedFileDto } from "./bindings/DroppedFileDto";
import type { DuplicatesDto } from "./bindings/DuplicatesDto";
import type { EngineDto } from "./bindings/EngineDto";
import type { ExplorerAnswerDto } from "./bindings/ExplorerAnswerDto";
import type { ExplorerQueryDto } from "./bindings/ExplorerQueryDto";
import type { ExplorerSourceDto } from "./bindings/ExplorerSourceDto";
import type { FenCheckDto } from "./bindings/FenCheckDto";
import type { GameLineDto } from "./bindings/GameLineDto";
import type { GamePage } from "./bindings/GamePage";
import type { GotoPositionDto } from "./bindings/GotoPositionDto";
import type { GameViewDto } from "./bindings/GameViewDto";
import type { HeaderQueryDto } from "./bindings/HeaderQueryDto";
import type { HeadersDto } from "./bindings/HeadersDto";
import type { ImageFormatDto } from "./bindings/ImageFormatDto";
import type { ImportReportDto } from "./bindings/ImportReportDto";
import type { JobDto } from "./bindings/JobDto";
import type { LegalMoveDto } from "./bindings/LegalMoveDto";
import type { LichessAccountDto } from "./bindings/LichessAccountDto";
import type { LogoutDto } from "./bindings/LogoutDto";
import type { StudyExportReportDto } from "./bindings/StudyExportReportDto";
import type { StudyInfoDto } from "./bindings/StudyInfoDto";
import type { StudyPreviewDto } from "./bindings/StudyPreviewDto";
import type { StudyTargetDto } from "./bindings/StudyTargetDto";
import type { StudyVisibilityDto } from "./bindings/StudyVisibilityDto";
import type { ListSelectionDto } from "./bindings/ListSelectionDto";
import type { MarkDto } from "./bindings/MarkDto";
import type { MedalDto } from "./bindings/MedalDto";
import type { NameKindDto } from "./bindings/NameKindDto";
import type { NameListDto } from "./bindings/NameListDto";
import type { ClipDto } from "./bindings/ClipDto";
import type { OnboardingDto } from "./bindings/OnboardingDto";
import type { OnlinePlayerDto } from "./bindings/OnlinePlayerDto";
import type { OnlineSiteDto } from "./bindings/OnlineSiteDto";
import type { OpenDbDto } from "./bindings/OpenDbDto";
import type { PastedGameDto } from "./bindings/PastedGameDto";
import type { PlayResultDto } from "./bindings/PlayResultDto";
import type { RecentDbDto } from "./bindings/RecentDbDto";
import type { PlanExplorerDto } from "./bindings/PlanExplorerDto";
import type { ReferenceDbDto } from "./bindings/ReferenceDbDto";
import type { ReferenceDto } from "./bindings/ReferenceDto";
import type { ReferenceLinesDto } from "./bindings/ReferenceLinesDto";
import type { SaveModeDto } from "./bindings/SaveModeDto";
import type { SearchInfoDto } from "./bindings/SearchInfoDto";
import type { SearchPageDto } from "./bindings/SearchPageDto";
import type { SearchStartDto } from "./bindings/SearchStartDto";
import type { ShapeDto } from "./bindings/ShapeDto";
import type { SortSpecDto } from "./bindings/SortSpecDto";
import type { StepDto } from "./bindings/StepDto";
import type { MoveScoresDto } from "./bindings/MoveScoresDto";
import type { ThreatDto } from "./bindings/ThreatDto";
import type { TopGameDto } from "./bindings/TopGameDto";
import type { TreeDto } from "./bindings/TreeDto";
import type { UiPrefChangeDto } from "./bindings/UiPrefChangeDto";
import type { TrainingDto } from "./bindings/TrainingDto";
import type { TrainingModeDto } from "./bindings/TrainingModeDto";
import type { TrainingMoveDto } from "./bindings/TrainingMoveDto";
import type { TrainingOptionsDto } from "./bindings/TrainingOptionsDto";
import type { TrainingStepDto } from "./bindings/TrainingStepDto";
import type { UiPrefsDto } from "./bindings/UiPrefsDto";
import type { VariationPolicyDto } from "./bindings/VariationPolicyDto";

// The number of the page this window shows (R6-1), asked once (again after
// a failed ask). The commands that open a tab send it: Rust adds no tab for
// a page that's gone by the time the command gets to it, as when the window
// reloaded or closed while an open_game waited for its database.
let page: Promise<number> | null = null;
function pageNumber(): Promise<number> {
  page ??= invoke<number>("page_number").catch((e: unknown) => {
    page = null;
    throw e;
  });
  return page;
}

export const api = {
  createDb: (path: string) => invoke<DbInfoDto>("create_db", { path }),
  openDb: (path: string) => invoke<DbInfoDto>("open_db", { path }),
  peekDatabase: (path: string, limit: number) => invoke<GamePage>("peek_database", { path, limit }),
  peekGameLine: (path: string, game: number) => invoke<GameLineDto>("peek_game_line", { path, game }),
  /** Opens an editor window for `path`, which imports the files `imports` into it (IO-09). */
  openEditorWindow: (path: string | null, imports: string[] = []) =>
    invoke<void>("open_editor_window", { path, imports }),
  takeEditorTarget: (label: string) => invoke<string | null>("take_editor_target", { label }),
  takeEditorImports: (label: string) => invoke<string[]>("take_editor_imports", { label }),
  /** What files dropped on the window are (IO-09). */
  inspectFiles: (paths: string[]) => invoke<DroppedFileDto[]>("inspect_files", { paths }),
  /** Looks for a newer version of the app (INF-05). */
  appUpdateCheck: () => invoke<AppUpdateDto>("app_update_check"),
  /** Downloads the version found; progress comes through `onAppUpdateProgress`. */
  appUpdateDownload: () => invoke<void>("app_update_download"),
  /** Asks every window but the library's to close; refused while a job holds the update up. */
  appUpdateCloseWindows: () => invoke<void>("app_update_close_windows"),
  /** Installs the version downloaded. On Windows the app ends here and the installer starts the new one. */
  appUpdateInstall: () => invoke<void>("app_update_install"),
  /** Starts the app again as the version installed; only returns when it's refused. */
  appUpdateRestart: () => invoke<void>("app_update_restart"),
  /** Opens the release's page in the browser. */
  appUpdateOpenPage: () => invoke<void>("app_update_open_page"),
  listWindows: () => invoke<string[]>("list_windows"),
  closeDb: (handle: number) => invoke<void>("close_db", { handle }),
  referenceDb: () => invoke<ReferenceDbDto | null>("reference_db"),
  setReferenceDb: (path: string | null) => invoke<ReferenceDbDto | null>("set_reference_db", { path }),
  dbInfo: (handle: number) => invoke<DbInfoDto>("db_info", { handle }),
  listGames: (handle: number, sort: SortSpecDto, offset: number, limit: number) =>
    invoke<GamePage>("list_games", { handle, sort, offset, limit }),
  /** `fresh`: also when the order is there but marks changed since (DB-11). */
  sortGames: (handle: number, sort: SortSpecDto, fresh: boolean) =>
    invoke<number | null>("sort_games", { handle, sort, fresh }),
  importPgn: (handle: number, path: string) => invoke<number>("import_pgn", { handle, path }),
  /** Imports a ChessBase database (IO-03), given its `.cbh` file. */
  importCb: (handle: number, path: string) => invoke<number>("import_cb", { handle, path }),
  importReport: (handle: number) => invoke<ImportReportDto | null>("import_report", { handle }),
  exportPgn: (handle: number, path: string, ids: number[] | null = null) =>
    invoke<number>("export_pgn", { handle, path, ids }),
  setDeleted: (handle: number, ids: number[], deleted: boolean) =>
    invoke<void>("set_deleted", { handle, ids, deleted }),
  setDeletedRows: (handle: number, selection: ListSelectionDto, deleted: boolean) =>
    invoke<number>("set_deleted_rows", { handle, selection, deleted }),
  // Marks on games (DB-11), as medals below.
  gameMarks: (session: number) => invoke<MarkDto[]>("game_marks", { session }),
  setMarks: (session: number, marks: MarkDto[], on: boolean) =>
    invoke<void>("set_marks", { session, marks, on }),
  setMarksRows: (handle: number, selection: ListSelectionDto, marks: MarkDto[], on: boolean) =>
    invoke<number>("set_marks_rows", { handle, selection, marks, on }),
  // Medals on games (GAME-11).
  gameMedals: (session: number) => invoke<MedalDto[]>("game_medals", { session }),
  /** Gives a game `medals`, or takes them. */
  setMedals: (session: number, medals: MedalDto[], on: boolean) =>
    invoke<void>("set_medals", { session, medals, on }),
  /** The same for the selected rows; resolves with how many games changed. */
  setMedalsRows: (handle: number, selection: ListSelectionDto, medals: MedalDto[], on: boolean) =>
    invoke<number>("set_medals_rows", { handle, selection, medals, on }),
  copyGames: (handle: number, selection: ListSelectionDto, target: string, create: boolean, mode: CopyModeDto) =>
    invoke<number>("copy_games", { handle, selection, target, create, mode }),
  /** The clip database (DB-14): where it is and how many games it holds. */
  clipInfo: () => invoke<ClipDto>("clip_info"),
  /** Adds the selected rows to the clip, as a job. */
  clipAddRows: (handle: number, selection: ListSelectionDto) => invoke<number>("clip_add_rows", { handle, selection }),
  /** Adds the game of a session to the clip, as a job. */
  clipAddGame: (session: number) => invoke<number>("clip_add_game", { session }),
  /** Empties the clip, as a job. */
  clipEmpty: (expected: number) => invoke<number>("clip_empty", { expected }),
  /** Saves the clip's games as a new database at `target`, as a job. */
  clipSaveAs: (target: string) => invoke<number>("clip_save_as", { target }),
  /** `material` (SRCH-06) limits it to the games with that material. */
  searchGames: (
    handle: number,
    query: Partial<HeaderQueryDto>,
    within: boolean,
    quick: boolean,
    material: MaterialQueryDto | null = null,
  ) => invoke<number | null>("search_games", { handle, query, within, quick, material }),
  // Searching several databases at once (SRCH-13).
  /** The databases open in any window, and the reference database: what a search can read. */
  openDatabases: () => invoke<OpenDbDto[]>("open_databases"),
  /** Searches several open databases as a job; `session` limits it to its board's position. */
  searchDatabases: (
    handles: number[],
    query: Partial<HeaderQueryDto>,
    session: number | null,
    material: MaterialQueryDto | null = null,
  ) => invoke<SearchStartDto>("search_databases", { handles, query, session, material }),
  searchInfo: (search: number) => invoke<SearchInfoDto>("cross_info", { search }),
  /** Puts the results in a sort order, as a job (null when they're in it already). */
  searchSort: (search: number, sort: SortSpecDto) => invoke<number | null>("cross_sort", { search, sort }),
  /** A page of the results; fails with `notSorted` until `searchSort` made the order. */
  searchPage: (search: number, sort: SortSpecDto, offset: number, limit: number) =>
    invoke<SearchPageDto>("cross_page", { search, sort, offset, limit }),
  closeSearch: (search: number) => invoke<void>("close_search", { search }),
  clearFilter: (handle: number) => invoke<DbInfoDto>("clear_filter", { handle }),
  compactDb: (handle: number) => invoke<number>("compact_db", { handle }),
  /**
   * Starts checking the database in a folder (DB-12), open or not, or
   * repairing it, as a job; `checkResult` then has the outcome, once.
   */
  checkDatabase: (path: string, repair: boolean) =>
    invoke<number>("check_database", { path, repair }),
  checkResult: (job: number) => invoke<CheckResultDto | null>("check_result", { job }),
  /** Starts looking for duplicate games (DB-08); the result is in `duplicatesReport`. */
  findDuplicates: (handle: number, fuzzy: boolean) =>
    invoke<number>("find_duplicates", { handle, fuzzy }),
  duplicatesReport: (handle: number) =>
    invoke<DuplicatesDto | null>("duplicates_report", { handle }),
  /** Starts marking the copies of report `scan` as deleted, as a job. */
  deleteDuplicates: (handle: number, scan: number) =>
    invoke<number>("delete_duplicates", { handle, scan }),
  /** Starts restoring the copies deleted from the database's reports, as a job. */
  restoreDuplicates: (handle: number, scan: number) =>
    invoke<number>("restore_duplicates", { handle, scan }),
  showDuplicates: (handle: number, scan: number) =>
    invoke<DbInfoDto>("show_duplicates", { handle, scan }),
  dbView: (handle: number) => invoke<DbViewDto>("db_view", { handle }),
  saveDbLayout: (handle: number, sort: SortSpecDto, columns: Record<string, number>) =>
    invoke<void>("save_db_layout", { handle, sort, columns }),
  restoreFilter: (handle: number) => invoke<number | null>("restore_filter", { handle }),
  listNames: (handle: number, kind: NameKindDto, text: string, byGames: boolean, limit: number) =>
    invoke<NameListDto>("list_names", { handle, kind, text, byGames, limit }),
  showNameGames: (handle: number, kind: NameKindDto, id: number) =>
    invoke<DbInfoDto>("show_name_games", { handle, kind, id }),
  renameName: (handle: number, kind: NameKindDto, id: number, name: string) =>
    invoke<string>("rename_name", { handle, kind, id, name }),
  /** A tournament cross-table (DB-16): of event `event`, or of `game`'s event. */
  crossTable: (handle: number, event: number | null, game: number | null, edition: number | null = null) =>
    invoke<CrossTableDto>("cross_table", { handle, event, game, edition }),
  /** Limits the list to one edition of an event (DB-16's Show games). */
  showEditionGames: (handle: number, event: number, edition: number) =>
    invoke<DbInfoDto>("show_edition_games", { handle, event, edition }),
  /** A player's dossier (REF-01), or the job making it; `fresh` off takes what that job made. */
  playerDossier: (handle: number, name: string, fresh: boolean) =>
    invoke<DossierReplyDto>("player_dossier", { handle, name, fresh }),
  /**
   * What a player plays with one colour after `moves` (UCI) from the usual
   * start. This and the next two take the dossier's `compactions`, and fail
   * with "changed" if its games were renumbered since.
   */
  dossierTree: (handle: number, name: string, compactions: number, white: boolean, moves: string[]) =>
    invoke<DossierTreeDto>("dossier_tree", { handle, name, compactions, white, moves }),
  dossierGameLine: (handle: number, game: number, compactions: number, moves: string[]) =>
    invoke<GameLineDto>("dossier_game_line", { handle, game, compactions, moves }),
  dossierOpenGame: async (handle: number, game: number, compactions: number, ply: number, newTab: boolean) =>
    invoke<DossierGameDto>("dossier_open_game", { page: await pageNumber(), handle, game, compactions, ply, newTab }),
  showPlayerGames: (handle: number, name: string) => invoke<DbInfoDto>("show_player_games", { handle, name }),
  updateIndex: (handle: number) => invoke<number | null>("update_index", { handle }),
  /** Checks that a file is a Polyglot opening book (IO-06). */
  openBook: (path: string) => invoke<BookInfoDto>("open_book", { path }),
  bookMoves: (path: string, session: number) => invoke<BookDto>("book_moves", { path, session }),
  /** Builds a Polyglot book from a database's games, as a job. */
  buildBook: (handle: number, path: string, options: BookOptionsDto) =>
    invoke<number>("build_book", { handle, path, options }),
  /** What the online tablebase says of the position on screen (NET-07). */
  tablebaseLookup: (session: number) => invoke<TablebaseDto>("tablebase_lookup", { session }),
  openingTree: (handle: number, session: number) => invoke<TreeDto>("opening_tree", { handle, session }),
  searchPosition: (handle: number, session: number) =>
    invoke<DbInfoDto>("search_position", { handle, session }),
  scanPositionGames: (handle: number, session: number) =>
    invoke<number>("scan_position_games", { handle, session }),
  referenceView: (handle: number, session: number) =>
    invoke<ReferenceDto>("reference_view", { handle, session }),
  referenceLines: (handle: number, session: number) =>
    invoke<ReferenceLinesDto>("reference_lines", { handle, session }),
  /** The plans from the position on screen (OPEN-16), looking `moves` moves of each side ahead. */
  planExplorer: (handle: number, session: number, moves: number) =>
    invoke<PlanExplorerDto>("plan_explorer", { handle, session, moves }),
  /** The strongest games with a plan (a `PlanDto`'s key). */
  planGames: (handle: number, session: number, moves: number, plan: number) =>
    invoke<TopGameDto[]>("plan_games", { handle, session, moves, plan }),
  gameLine: (handle: number, game: number, session: number) =>
    invoke<GameLineDto>("game_line", { handle, game, session }),
  /** What an online database has at the board's position (OPEN-02); gives up this window's lookup before. */
  explorerTree: (session: number, query: ExplorerQueryDto) =>
    invoke<ExplorerAnswerDto>("explorer_tree", { session, query }),
  explorerStop: (treeOnly = false) => invoke<void>("explorer_stop", { treeOnly }),
  /** Null when this window asked for another game meanwhile (so is the next one). */
  explorerGamePgn: (source: ExplorerSourceDto, id: string) =>
    invoke<string | null>("explorer_game_pgn", { source, id }),
  explorerGameLine: (session: number, source: ExplorerSourceDto, id: string) =>
    invoke<GameLineDto | null>("explorer_game_line", { session, source, id }),

  openGame: async (handle: number, game: number, ply: number | null = null) =>
    invoke<GameViewDto>("open_game", { page: await pageNumber(), handle, game, ply }),
  newGame: async (fen: string | null = null) =>
    invoke<GameViewDto>("new_game", { page: await pageNumber(), fen }),
  closeSession: (session: number) => invoke<void>("close_session", { session }),
  checkFen: (fen: string) => invoke<FenCheckDto>("check_fen", { fen }),
  gotoPosition: (session: number | null, text: string) =>
    invoke<GotoPositionDto>("goto_position", { session, text }),
  activateSession: (session: number) => invoke<GameViewDto>("activate_session", { session }),
  gameView: (session: number) => invoke<GameViewDto>("game_view_cmd", { session }),
  gotoNode: (session: number, node: number) => invoke<GameViewDto>("goto_node", { session, node }),
  step: (session: number, dir: StepDto) => invoke<GameViewDto>("step", { session, dir }),
  playMove: (
    session: number,
    orig: string,
    dest: string,
    promotion: string | null = null,
    policy: VariationPolicyDto | null = null,
  ) => invoke<PlayResultDto>("play_move", { session, orig, dest, promotion, policy }),
  /** `training`: where a replay training's analysis is, when the board shows it. */
  legalMoves: (session: number, training = false) =>
    invoke<LegalMoveDto[]>("legal_moves", { session, training }),
  promoteVariation: (session: number, node: number) =>
    invoke<GameViewDto>("promote_variation", { session, node }),
  deleteVariation: (session: number, node: number) =>
    invoke<GameViewDto>("delete_variation", { session, node }),
  deleteRemaining: (session: number, node: number) =>
    invoke<GameViewDto>("delete_remaining", { session, node }),
  setComment: (session: number, node: number, slot: CommentSlotDto, text: string) =>
    invoke<GameViewDto>("set_comment", { session, node, slot, text }),
  toggleNag: (session: number, node: number, nag: number) =>
    invoke<GameViewDto>("toggle_nag", { session, node, nag }),
  setShapes: (session: number, shapes: ShapeDto[]) =>
    invoke<GameViewDto>("set_shapes", { session, shapes }),
  setHeaders: (session: number, headers: HeadersDto) =>
    invoke<GameViewDto>("set_headers", { session, headers }),
  undo: (session: number) => invoke<GameViewDto>("undo", { session }),
  redo: (session: number) => invoke<GameViewDto>("redo", { session }),
  saveGame: (session: number, mode: SaveModeDto, handle: number | null = null) =>
    invoke<GameViewDto>("save_game", { session, mode, handle }),
  gamePgn: (session: number) => invoke<string>("game_pgn", { session }),
  pasteGame: async (session: number | null, text: string) =>
    invoke<PastedGameDto>("paste_game", { page: await pageNumber(), session, text }),
  clipboardText: () => invoke<string | null>("clipboard_text"),
  copyText: (text: string) => invoke<void>("copy_text", { text }),
  copyBoardImage: (session: number, image: BoardImageDto, format: ImageFormatDto) =>
    invoke<void>("copy_board_image", { session, image, format }),
  saveBoardImage: (session: number, image: BoardImageDto, path: string) =>
    invoke<void>("save_board_image", { session, image, path }),

  cancelJob: (id: number) => invoke<boolean>("cancel_job", { id }),
  /** Gives up waiting for a counting job; it's cancelled when no window waits for it. */
  leaveJob: (id: number) => invoke<void>("leave_job", { id }),
  listJobs: () => invoke<JobDto[]>("list_jobs"),

  listEngines: () => invoke<EngineDto[]>("list_engines"),
  detectEngines: () => invoke<EngineDto[]>("detect_engines"),
  addEngine: (path: string) => invoke<EngineDto[]>("add_engine", { path }),
  removeEngine: (id: string) => invoke<EngineDto[]>("remove_engine", { id }),
  setDefaultEngine: (id: string) => invoke<EngineDto[]>("set_default_engine", { id }),
  setEngineOptions: (id: string, options: [string, string][]) =>
    invoke<EngineDto[]>("set_engine_options", { id, options }),
  startAnalysis: (session: number, engine: string | null, multipv: number, threat = false) =>
    invoke<AnalysisStatusDto>("start_analysis", { session, engine, multipv, threat }),
  stopAnalysis: () => invoke<AnalysisStatusDto>("stop_analysis"),
  analysisStatus: () => invoke<AnalysisStatusDto>("analysis_status"),
  setAnalysisLines: (multipv: number) => invoke<AnalysisStatusDto>("set_analysis_lines", { multipv }),
  /** Turns the threat search (ENG-07) of the running analysis on or off. */
  setAnalysisThreat: (on: boolean) => invoke<AnalysisStatusDto>("set_analysis_threat", { on }),
  /** Scores every move on the session's board (ENG-10); they come to `onMoveScores`. */
  scanMoves: (session: number) => invoke<void>("scan_moves", { session }),
  stopMoveScan: () => invoke<void>("stop_move_scan"),
  addEngineLine: (session: number, moves: string[], comment: string | null, goto: boolean) =>
    invoke<GameViewDto>("add_engine_line", { session, moves, comment, goto }),
  blunderCheck: (session: number, engine: string | null, movetimeMs: number) =>
    invoke<number>("blunder_check", { session, engine, movetimeMs }),
  /** Analyses many games as a job (ANL-03); the evaluations are stored in them. Stops the running analysis. */
  analyseGames: (handle: number, games: BatchGamesDto, options: BatchOptionsDto) =>
    invoke<number>("analyse_games", { handle, games, options }),

  // Replay training (TRN-03).
  trainingStart: (session: number, options: TrainingOptionsDto | null) =>
    invoke<TrainingStepDto>("training_start", { session, options }),
  trainingState: (session: number) => invoke<TrainingDto | null>("training_state", { session }),
  /** Gets the training the default engine again, if that changed or stopped. */
  trainingEngine: (session: number) => invoke<TrainingDto | null>("training_engine", { session }),
  trainingOptions: (session: number, options: TrainingOptionsDto) =>
    invoke<TrainingStepDto>("training_options", { session, options }),
  /** Answers when the engine has looked at the position (seconds). */
  trainingThink: (session: number) => invoke<TrainingDto | null>("training_think", { session }),
  trainingMove: (session: number, orig: string, dest: string, promotion: string | null = null) =>
    invoke<TrainingMoveDto>("training_move", { session, orig, dest, promotion }),
  trainingReply: (session: number, node: number) => invoke<TrainingStepDto>("training_reply", { session, node }),
  trainingShow: (session: number) => invoke<TrainingStepDto>("training_show", { session }),
  trainingHint: (session: number) => invoke<TrainingStepDto>("training_hint", { session }),
  trainingMode: (session: number, mode: TrainingModeDto) =>
    invoke<TrainingStepDto>("training_mode", { session, mode }),
  trainingGotoLine: (session: number, node: number) =>
    invoke<TrainingStepDto>("training_goto_line", { session, node }),
  trainingStepLine: (session: number, dir: StepDto) =>
    invoke<TrainingStepDto>("training_step_line", { session, dir }),
  trainingDeleteLine: (session: number) => invoke<TrainingStepDto>("training_delete_line", { session }),
  trainingSave: (session: number) => invoke<TrainingStepDto>("training_save", { session }),
  trainingRestart: (session: number) => invoke<TrainingStepDto>("training_restart", { session }),

  recentDatabases: () => invoke<RecentDbDto[]>("recent_databases"),
  forgetRecentDatabase: (path: string) => invoke<void>("forget_recent_database", { path }),
  uiPrefs: () => invoke<UiPrefsDto>("ui_prefs"),
  /** Saves one preference (null removes it); resolves to the revision it's saved at. */
  setUiPref: (key: string, value: unknown) => invoke<number>("set_ui_pref", { key, value }),

  onboardingStatus: () => invoke<OnboardingDto>("onboarding_status"),
  finishWelcome: () => invoke<void>("finish_welcome"),
  openSampleDb: () => invoke<DbInfoDto>("open_sample_db"),
  suggestDbPath: (name: string) => invoke<string>("suggest_db_path", { name }),

  /** Looks a player up on Lichess or Chess.com (NET-01). */
  onlinePlayer: (site: OnlineSiteDto, username: string) =>
    invoke<OnlinePlayerDto>("online_player", { site, username }),
  /** Downloads a player's games into the database as a job; games it has are left out. */
  downloadGames: (handle: number, request: DownloadRequestDto) =>
    invoke<number>("download_games", { handle, request }),

  // Lichess: the login (NET-11), a study into a database (IO-10), games to studies (NET-12).
  /** Who is logged in to Lichess (doesn't read the OS's credential store). */
  lichessAccount: () => invoke<LichessAccountDto>("lichess_account"),
  /** Logs in through the browser; resolves once the user let the app in on Lichess. */
  lichessLogin: () => invoke<LichessAccountDto>("lichess_login"),
  /** Stops a login waiting for the browser (it then rejects). */
  lichessLoginCancel: () => invoke<void>("lichess_login_cancel"),
  /** Logs in with a personal access token pasted in. */
  lichessUseToken: (token: string) => invoke<LichessAccountDto>("lichess_use_token", { token }),
  /** Forgets the token and revokes it on Lichess. */
  lichessLogout: () => invoke<LogoutDto>("lichess_logout"),
  /** Opens a Lichess page in the system browser: `url`, or "" for where to make a token. */
  lichessOpen: (url: string) => invoke<void>("lichess_open", { url }),
  /** A user's studies, newest first (with their own login, private and unlisted ones too). */
  lichessStudies: (username: string) => invoke<StudyInfoDto[]>("lichess_studies", { username }),
  /** Downloads a study (or chapter) to show what's in it, and keeps it for the import. */
  lichessStudyLookup: (link: string) => invoke<StudyPreviewDto>("lichess_study_lookup", { link }),
  /** Imports a study's chapters the database doesn't have, as a job. */
  importStudy: (handle: number, link: string) => invoke<number>("import_study", { handle, link }),
  /** Sends the selected games (null: the list's, in its order `sort`) to Lichess studies, as a job. */
  sendToStudy: (
    handle: number,
    selection: ListSelectionDto | null,
    sort: SortSpecDto,
    target: StudyTargetDto,
  ) => invoke<number>("send_to_study", { handle, selection, sort, target }),
  /** What the last export to studies did. */
  studyExportReport: () => invoke<StudyExportReportDto | null>("study_export_report"),

  // The Sync button (NET-13): a database kept in step with a Lichess study.
  /** The open database's links to studies (and the study a static copy came from). */
  studySyncStatus: (handle: number) => invoke<StudySyncStatusDto>("study_sync_status", { handle }),
  /** Works out what a sync would do, as a job; `studySyncPreview` returns it. Changes nothing. */
  studySyncPlan: (handle: number, target: SyncTargetDto) =>
    invoke<number>("study_sync_plan", { handle, target }),
  /** The last plan's preview, once its job ended (null if it failed). */
  studySyncPreview: (handle: number) => invoke<SyncPreviewDto | null>("study_sync_preview", { handle }),
  /** Does what the preview showed, as a job; `studySyncReport` says what it did. */
  studySyncApply: (handle: number, deleteChapters: boolean) =>
    invoke<number>("study_sync_apply", { handle, deleteChapters }),
  /** Sends the database's games to a new study and links them both ways, as one job; `studySyncReport` says what it did. */
  studySyncSendNew: (handle: number, name: string, visibility: StudyVisibilityDto) =>
    invoke<number>("study_sync_send_new", { handle, name, visibility }),
  /** Update, Pull or Push for a linked database, as one job without a preview. */
  studySyncUpdate: (handle: number, way: SyncWayDto) => invoke<number>("study_sync_update", { handle, way }),
  /** What the last sync of the database did. */
  studySyncReport: (handle: number) => invoke<SyncReportDto | null>("study_sync_report", { handle }),
  /** How the database follows a study from now on. */
  studySyncSetMode: (handle: number, study: string, mode: SyncModeDto) =>
    invoke<StudySyncStatusDto>("study_sync_set_mode", { handle, study, mode }),
  /** Unlinks the database from a study: its games stay, a static copy. */
  studySyncUnlink: (handle: number, study: string) =>
    invoke<StudySyncStatusDto>("study_sync_unlink", { handle, study }),
  /** A game waiting for the user: what's in conflict. */
  studySyncConflict: (handle: number, uid: string) =>
    invoke<SyncConflictDto | null>("study_sync_conflict", { handle, uid }),
  /** Settles a game waiting for the user, as a job. */
  studySyncResolve: (handle: number, uid: string, choice: SyncChoiceDto) =>
    invoke<number>("study_sync_resolve", { handle, uid, choice }),

  // ChessBase's cloud (NET-15).
  /** Who is logged in to ChessBase (doesn't read the credential store). */
  chessbaseAccount: () => invoke<ChessBaseAccountDto>("chessbase_account"),
  /** Logs in with a name and password, used once: the app keeps ChessBase's token. */
  chessbaseLogIn: (name: string, password: string) =>
    invoke<ChessBaseAccountDto>("chessbase_log_in", { name, password }),
  chessbaseLogOut: () => invoke<ChessBaseAccountDto>("chessbase_log_out"),
  /** The databases the account can see in the cloud. */
  chessbaseDatabases: () => invoke<CloudDbDto[]>("chessbase_databases"),
  /** Copies cloud databases into new ones in `folder` (all into one named `together`), as a job. */
  chessbaseDownload: (picks: CloudPickDto[], folder: string, together: string | null, auto: boolean) =>
    invoke<number>("chessbase_download", { picks, folder, together, auto }),
  /** How many games of a cloud copy aren't in ChessBase as they are here (asks nobody: by the last update). */
  chessbaseUnsent: (handle: number) => invoke<ChessBaseUnsentDto>("chessbase_unsent", { handle }),
  /** Makes a new cloud database of an open one, which is its copy from then on, as a job. */
  chessbaseUpload: (handle: number, name: string, auto: boolean) =>
    invoke<number>("chessbase_upload", { handle, name, auto }),
  // Databases kept up to date, and the sign-in to the self-hosted server (NET-01, IO-10, NET-03).
  /** Who is signed in to the server, or the address to offer (doesn't read the credential store). */
  serverAccount: () => invoke<ServerAccountDto>("server_account"),
  /** Signs in with a username and password, used once: the app keeps the token the server makes. */
  serverSignIn: (url: string, username: string, password: string) =>
    invoke<ServerAccountDto>("server_sign_in", { url, username, password }),
  /** Forgets the token and has the server revoke it. */
  serverSignOut: () => invoke<ServerAccountDto>("server_sign_out"),
  /** The databases the account may read on the server. */
  serverDatabases: () => invoke<ServerDbDto[]>("server_databases"),
  /** Where the database gets its games and whether it updates on its own; null if it doesn't. */
  dbSync: (handle: number) => invoke<DbSyncDto | null>("db_sync", { handle }),
  /** Sets the sources (none: no longer kept up to date); sources it had keep how far they got. */
  setDbSync: (
    handle: number,
    sources: SyncSourceDto[],
    auto: boolean,
    limit: number | null,
    limitPolicy: LimitPolicyDto,
  ) => invoke<DbSyncDto | null>("set_db_sync", { handle, sources, auto, limit, limitPolicy }),
  /** Updates the database from its sources, sends them what changed here, or both, as a job; its message says what came and went. */
  syncDatabase: (handle: number, way: SyncWayDto) => invoke<number>("sync_database", { handle, way }),
  /** What a push would send (asks nobody: by the last sync). */
  syncOutgoing: (handle: number) => invoke<OutgoingDto>("sync_outgoing", { handle }),

  // Courses (TRN-07): their texts and games.
  /** Adds the course in ChessBase's folder `path`, as a job; one added before is only found again. */
  addCourse: (path: string) => invoke<AddedCourseDto>("add_course", { path }),
  /** The courses added, by title. */
  listCourses: () => invoke<CourseInfoDto[]>("list_courses"),
  readCourse: (path: string) => invoke<CourseDto>("read_course", { path }),
  /** The id, in the course's open database, of a game the course links to. */
  courseGame: (handle: number, uid: string) => invoke<number>("course_game", { handle, uid }),
  /** Opens a web page a course links to in the browser. */
  openCoursePage: (url: string) => invoke<void>("open_course_page", { url }),

  // The Play zone (PLAY-*): one window, one game.
  /** Opens the Play zone or brings it to the front; with a session, to play on from its board. */
  openPlayWindow: (session: number | null = null) => invoke<void>("open_play_window", { session }),
  /** The position it was opened with, once. */
  takePlayStart: () => invoke<PlayStartDto | null>("take_play_start"),
  /** The position in pasted text; null if there's no FEN in it. */
  playStartOf: (text: string) => invoke<PlayStartDto | null>("play_start_of", { text }),
  /** The start after `moves` from `fen` (null: the usual position), for the new game's board. */
  playLine: (fen: string | null, moves: string[]) => invoke<PlayLineDto>("play_line", { fen, moves }),
  /** An opening tree's moves at a position, the most played first. */
  playTree: (fen: string, source: PlayTreeSourceDto) => invoke<PlayTreeDto>("play_tree", { fen, source }),
  /** The openings with these words in their name or ECO code. */
  playOpenings: (text: string) => invoke<PlayOpeningDto[]>("play_openings", { text }),
  playState: () => invoke<PlayDto | null>("play_state"),
  playNew: (setup: PlaySetupDto) => invoke<PlayDto>("play_new", { setup }),
  playZoneMove: (orig: string, dest: string, promotion: string | null) =>
    invoke<PlayAnswerDto>("play_zone_move", { orig, dest, promotion }),
  /** Answers the coach: play the move all the same, or not. */
  playAnswer: (keep: boolean) => invoke<PlayDto>("play_answer", { keep }),
  playTakeBack: () => invoke<PlayDto>("play_take_back"),
  playReplay: () => invoke<PlayDto>("play_replay"),
  playMoveNow: () => invoke<PlayDto>("play_move_now"),
  playResign: () => invoke<PlayDto>("play_resign"),
  /** Leaves a rated game that doesn't count yet, without a result. */
  playCancel: () => invoke<void>("play_cancel"),
  /** The player's ratings and last rated games (PLAY-06). */
  playRatings: () => invoke<PlayRatingsDto>("play_ratings"),
  /** Whether the engine agreed, and the game after that. */
  playOfferDraw: () => invoke<[boolean, PlayDto]>("play_offer_draw"),
  playStopClocks: (stop: boolean) => invoke<PlayDto>("play_stop_clocks", { stop }),
  playCoach: (on: boolean) => invoke<PlayDto>("play_coach", { on }),
  // Assisted calculation (TRN-08): lines entered while the pieces stand still.
  /** At the position after `ply` moves; null: the last. */
  playCalculate: (ply: number | null) => invoke<PlayDto>("play_calculate", { ply }),
  /** Any move is taken, legal or not: the score tells. */
  playCalcMove: (orig: string, dest: string, promotion: string | null) =>
    invoke<PlayAnswerDto>("play_calc_move", { orig, dest, promotion }),
  playCalcGoto: (step: number) => invoke<PlayDto>("play_calc_goto", { step }),
  playCalcUndo: () => invoke<PlayDto>("play_calc_undo"),
  playCalcPeek: () => invoke<PlayDto>("play_calc_peek"),
  /** Keeps it with the game; scored once that gives nothing away, or put away unscored to go on with later. */
  playCalcDone: (minimize: boolean) => invoke<PlayDto>("play_calc_done", { minimize }),
  playCalcScore: (id: number) => invoke<PlayDto>("play_calc_score", { id }),
  playCalcDelete: (id: number) => invoke<PlayDto>("play_calc_delete", { id }),
  /** A good move that isn't entered there yet; null: all are. */
  playCalcHint: () => invoke<PlayHintDto | null>("play_calc_hint"),
  playHint: () => invoke<PlayHintDto>("play_hint"),
  playThreat: () => invoke<PlayHintDto | null>("play_threat"),
  /** Saves an unfinished game and stops the engines, before the window closes. Throws if a game couldn't be saved. */
  playClose: () => invoke<void>("play_close"),
  playMode: (mode: PlayModeDto) => invoke<PlayDto>("play_mode", { mode }),
  /** Has the infinite analysis look at the position after `ply` moves (`onPlayLines`). */
  playAnalyse: (ply: number | null) => invoke<void>("play_analyse", { ply }),
  playDetails: (details: PlayDetailsDto) => invoke<PlayDto>("play_details", { details }),
  /** Writes about the move at `ply`; 0: before the first. */
  playNote: (ply: number, note: PlayNoteDto) => invoke<PlayDto>("play_note", { ply, note }),
  playMedals: (medals: MedalDto[]) => invoke<PlayDto>("play_medals", { medals }),
  playPgn: () => invoke<string>("play_pgn"),
  /** Puts a game on the board to look at, with the engine off. */
  playLoad: (source: PlaySourceDto, setup: PlaySetupDto) => invoke<PlayDto>("play_load", { source, setup }),
  /** Saves the game as it stands; the database's name. */
  playSave: () => invoke<string>("play_save"),
  playExport: (path: string) => invoke<void>("play_export", { path }),
  /** The opening book the engine plays from, up to move `until`; null: none. */
  playBook: (path: string | null, until: number) => invoke<void>("play_book", { path, until }),
  bookMovesAt: (path: string, fen: string) => invoke<BookDto>("book_moves_at", { path, fen }),
  /** Tactics puzzle `index`, counted round (TRN-01). */
  playPuzzle: (index: number) => invoke<PuzzleDto>("play_puzzle", { index }),
  /** Opens the game in an editor window after `ply` moves, saving it first if need be. */
  playOpenGame: (ply: number | null, task: EditorTaskDto | null) => invoke<void>("play_open_game", { ply, task }),
  /** The game this editor window is to open from its database, once. */
  takeEditorGame: (label: string, handle: number) => invoke<EditorGameDto | null>("take_editor_game", { label, handle }),
};

/** The game in the Play zone changed by itself: the engine moved, or a clock ran out. */
export function onPlay(cb: (state: PlayDto) => void): Promise<UnlistenFn> {
  return listen<PlayDto>("play", (e) => cb(e.payload));
}

/** What the engine thinks: the opponent's of its move, or an infinite analysis. */
export function onPlayLines(cb: (lines: AnalysisDto) => void): Promise<UnlistenFn> {
  return listen<AnalysisDto>("play-lines", (e) => cb(e.payload));
}

/** A game was added to the database at `path`, from outside its windows (PLAY-11). */
export function onDatabaseChanged(cb: (path: string) => void): Promise<UnlistenFn> {
  return listen<string>("database-changed", (e) => cb(e.payload));
}

/** There's a position to play from (`takePlayStart`). */
export function onPlayStart(cb: () => void): Promise<UnlistenFn> {
  return listen("play-start", () => cb());
}

export function onAnalysis(cb: (update: AnalysisDto) => void): Promise<UnlistenFn> {
  return listen<AnalysisDto>("analysis", (e) => cb(e.payload));
}

/** The opponent's threat in the analysed position (ENG-07). */
export function onThreat(cb: (threat: ThreatDto) => void): Promise<UnlistenFn> {
  return listen<ThreatDto>("threat", (e) => cb(e.payload));
}

/** The scores of a position's moves (ENG-10). */
export function onMoveScores(cb: (scores: MoveScoresDto) => void): Promise<UnlistenFn> {
  return listen<MoveScoresDto>("move-scores", (e) => cb(e.payload));
}

export function onAppUpdateProgress(cb: (progress: AppUpdateProgressDto) => void): Promise<UnlistenFn> {
  return listen<AppUpdateProgressDto>("app-update", (e) => cb(e.payload));
}

export function onJob(cb: (job: JobDto) => void): Promise<UnlistenFn> {
  return listen<JobDto>("job", (e) => cb(e.payload));
}

/** A preference saved by any window, this one included (DB-07). */
export function onUiPref(cb: (change: UiPrefChangeDto) => void): Promise<UnlistenFn> {
  return listen<UiPrefChangeDto>("ui-pref", (e) => cb(e.payload));
}

export function isAppError(e: unknown): e is AppError {
  return typeof e === "object" && e !== null && "code" in e && "message" in e;
}

export function errorMessage(e: unknown): string {
  return isAppError(e) ? e.message : String(e);
}
