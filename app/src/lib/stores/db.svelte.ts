import type { DbSyncDto } from "../bindings/DbSyncDto";
import { documentDir, join } from "@tauri-apps/api/path";
import { ask, open, save } from "@tauri-apps/plugin-dialog";
import { api, isAppError, onDatabaseChanged } from "../api";
import type { CopyModeDto } from "../bindings/CopyModeDto";
import type { DbInfoDto } from "../bindings/DbInfoDto";
import type { DbViewDto } from "../bindings/DbViewDto";
import type { DownloadRequestDto } from "../bindings/DownloadRequestDto";
import type { GameRowDto } from "../bindings/GameRowDto";
import type { HeaderQueryDto } from "../bindings/HeaderQueryDto";
import type { MaterialQueryDto } from "../bindings/MaterialQueryDto";
import type { ImportReportDto } from "../bindings/ImportReportDto";
import type { JobDto } from "../bindings/JobDto";
import type { OutgoingDto } from "../bindings/OutgoingDto";
import type { SyncWayDto } from "../bindings/SyncWayDto";
import type { ListSelectionDto } from "../bindings/ListSelectionDto";
import type { MarkDto } from "../bindings/MarkDto";
import type { MedalDto } from "../bindings/MedalDto";
import type { NameKindDto } from "../bindings/NameKindDto";
import type { RecentDbDto } from "../bindings/RecentDbDto";
import type { ReferenceDbDto } from "../bindings/ReferenceDbDto";
import type { SortKeyDto } from "../bindings/SortKeyDto";
import type { SortSpecDto } from "../bindings/SortSpecDto";
import { formatCount } from "../format";
import { count, type Ranges } from "../selection";
import { game } from "./game.svelte";
import { jobs } from "./jobs.svelte";
import { notices } from "./notify.svelte";
import { askBeforeSending, takesChanges } from "../sync";
import { studySync } from "./studySync.svelte";

export const PGN_FILTER = [{ name: "PGN games", extensions: ["pgn"] }];
/** What Import opens: a PGN file, or a ChessBase database by its `.cbh` file (IO-03). */
const IMPORT_FILTER = [
  { name: "PGN files and ChessBase databases", extensions: ["pgn", "cbh"] },
  ...PGN_FILTER,
  { name: "ChessBase databases", extensions: ["cbh"] },
];
/** List columns can be resized within these widths (CSS pixels). */
export const MIN_COLUMN_WIDTH = 24;
export const MAX_COLUMN_WIDTH = 1200;

/** A database games can be copied or moved to (DB-06, QOL-04). */
export type CopyTarget = { path: string; name: string; reference: boolean };

/**
 * Where file dialogs start: the Documents folder rather than the working
 * directory, which under `tauri dev` is src-tauri/ (writing there used to
 * restart the app).
 */
export async function inDocuments(name = ""): Promise<string | undefined> {
  try {
    const dir = await documentDir();
    return name ? await join(dir, name) : dir;
  } catch {
    return name || undefined;
  }
}

/** Rows of the list: as a menu, dialog or drag took them (`selectionOf`), or of the list as it is now. */
export type Rows = Ranges | ListSelectionDto;
export const rowCount = (rows: Rows) => count(Array.isArray(rows) ? rows : rows.ranges);

class DbStore {
  #info = $state<DbInfoDto | null>(null);
  sort = $state<SortSpecDto>({ key: "id", descending: false });
  /**
   * Which game is on which row of the list on screen (`GamePage.order`), sent
   * with the rows a command acts on. Another window can sort, filter or
   * compact the same database: the list then finds another one and lets go
   * of its selection. Null until the list's first rows are loaded.
   */
  order = $state<string | null>(null);
  /** Bumped whenever cached list rows may be stale. */
  listVersion = $state(0);
  sortingKey = $state<SortKeyDto | null>(null);
  /** Recently opened databases, most recent first (DB-07). */
  recent = $state<RecentDbDto[]>([]);
  /** Bumped when the filter changes (the list starts over at the top). */
  filterVersion = $state(0);
  /** Text of the quick filter box (SRCH-02). */
  quickText = $state("");
  /** The last header search, to start the search dialog from. */
  lastQuery = $state<Partial<HeaderQueryDto>>({});
  /** The material that search was for (SRCH-06), if any. */
  lastMaterial = $state<MaterialQueryDto | null>(null);
  searching = $state(false);
  /** The reference database (DB-13) the opening tree can use, if one is set. */
  reference = $state<ReferenceDbDto | null>(null);

  get info(): DbInfoDto | null {
    return this.#info;
  }

  set info(info: DbInfoDto | null) {
    this.#info = info;
    // The open database can be the reference too. What's known of that one
    // goes along, or once the list closes, it would be as before the changes
    // made here (a compaction gives the games other ids).
    const reference = this.reference?.info;
    if (info && reference?.handle === info.handle && info.generation >= reference.generation) {
      this.reference!.info = { ...info, filter: null };
    }
  }
  /** Warnings of the last import into the open database, until dismissed. */
  importReport = $state<ImportReportDto | null>(null);
  /**
   * Widths in CSS pixels of the list columns the user resized, by column
   * id; saved per database with the sort order (QOL-07).
   */
  columns = $state<Record<string, number>>({});
  /** Description of the saved filter being made again after opening (QOL-07). */
  restoring = $state<string | null>(null);
  /**
   * Bumped when Show games outside the list pane (a cross-table's, DB-16)
   * has limited the list: the pane brings its Games tab forward.
   */
  gamesShown = $state(0);

  /** Rows in the list: the filtered games when a filter is active. */
  get listTotal(): number {
    return this.info?.filter?.count ?? this.info?.games ?? 0;
  }

  /**
   * Where a game can be saved: the open database, the reference database and
   * the recently opened ones that still exist (the ones copying offers,
   * with the open one first).
   */
  get saveTargets(): CopyTarget[] {
    const here = this.info;
    const out: CopyTarget[] = here ? [{ path: here.path, name: here.name, reference: false }] : [];
    for (const t of this.copyTargets) if (!out.some((o) => o.path === t.path)) out.push(t);
    return out;
  }

  /**
   * Where games of the open database can be copied (QOL-04): the reference
   * database and the recently opened ones that still exist, not the open one.
   */
  get copyTargets(): CopyTarget[] {
    const here = this.info;
    const out: CopyTarget[] = [];
    const ref = this.reference;
    if (ref?.info && ref.info.handle !== here?.handle) out.push({ path: ref.path, name: ref.name, reference: true });
    for (const r of this.recent) {
      if (r.exists && r.path !== here?.path && !out.some((t) => t.path === r.path)) {
        out.push({ path: r.path, name: r.name, reference: false });
      }
    }
    return out.slice(0, 8);
  }
  #importJobs = new Set<number>();
  #refreshTimer: ReturnType<typeof setTimeout> | undefined;
  /** Layout saves, one after the other so the last one wins. */
  #saving: Promise<unknown> = Promise.resolve();
  /** Bumped by each `setSort`, so only the latest one is applied. */
  #sortSeq = 0;

  constructor() {
    // Let the list grow live while an import is running.
    jobs.onProgress((job) => {
      if (this.#importJobs.has(job.id)) this.#scheduleRefresh();
    });
    jobs.onDone((job) => {
      if (job.kind === "compact") void this.#renumbered();
    });
    void onDatabaseChanged((path) => {
      if (this.info?.path === path) this.#scheduleRefresh();
    });
  }

  /**
   * A database was compacted, maybe by another window: the games open here
   * and the rows shown may have other numbers, or be gone.
   */
  async #renumbered() {
    await game.refreshSources();
    const [info, filtered] = [this.info, !!this.info?.filter];
    if (!info) return;
    await this.refresh();
    if (this.info?.handle !== info.handle) return;
    if (filtered && !this.info.filter) this.quickText = "";
    if (!this.importReport) return;
    try {
      const report = await api.importReport(info.handle);
      if (this.info?.handle === info.handle) this.importReport = report;
    } catch (e) {
      this.failed(info.handle, e);
    }
  }

  #scheduleRefresh() {
    if (this.#refreshTimer) return;
    this.#refreshTimer = setTimeout(async () => {
      this.#refreshTimer = undefined;
      await this.refresh();
    }, 400);
  }

  async refresh() {
    const handle = this.info?.handle;
    if (handle === undefined) return;
    try {
      const info = await api.dbInfo(handle);
      if (this.info?.handle !== handle) return;
      this.info = info;
      this.listVersion++;
    } catch (e) {
      this.failed(handle, e);
    }
  }

  /**
   * Shows the error of a load from database `handle`, unless another one was
   * opened meanwhile: a course's links (TRN-07) switch quickly, and what the
   * closed one can't answer is no longer needed.
   */
  failed(handle: number, e: unknown) {
    if (this.info?.handle === handle) notices.error(e);
  }

  async loadRecent() {
    try {
      this.recent = await api.recentDatabases();
    } catch (e) {
      notices.error(e);
    }
  }

  /** Opens the database used last time, if it still exists (QOL-01). */
  async reopenLast() {
    await this.loadRecent();
    const last = this.recent[0];
    if (last?.exists && !this.info) await this.openAt(last.path);
  }

  async forgetRecent(path: string) {
    await api.forgetRecentDatabase(path).catch(notices.error.bind(notices));
    await this.loadRecent();
  }

  /** Databases whose position index is being brought up to date. */
  #indexing = new Set<number>();

  /**
   * Brings the position index of `handle` up to date in the background.
   * `after` runs after each round and says whether to go on (false once the
   * database is no longer used).
   */
  async #index(handle: number, after: () => Promise<boolean>) {
    if (this.#indexing.has(handle)) return;
    this.#indexing.add(handle);
    try {
      // Games imported while it ran need another round.
      for (;;) {
        const job = await api.updateIndex(handle);
        if (job === null) break;
        const done = await jobs.waitFor(job);
        if (!(await after()) || done.state !== "done") break;
      }
    } catch (e) {
      if (handle === this.reference?.info?.handle) notices.error(e);
      else this.failed(handle, e);
    } finally {
      this.#indexing.delete(handle);
    }
  }

  /**
   * Indexes the open database (after opening and importing), then refreshes
   * the list for the opening column.
   */
  async ensureIndex() {
    const handle = this.info?.handle;
    if (handle === undefined) return;
    await this.#index(handle, async () => {
      if (this.info?.handle !== handle) return false;
      await this.refresh();
      return true;
    });
  }

  /** Loads the reference database from the settings (opening it), and indexes it. */
  async loadReference() {
    try {
      this.#setReference(await api.referenceDb());
    } catch (e) {
      notices.error(e);
    }
  }

  #setReference(reference: ReferenceDbDto | null) {
    this.reference = reference;
    if (reference?.error) notices.show(`Reference database: ${reference.error}`, "error");
    const handle = reference?.info?.handle;
    if (handle === undefined) return;
    void this.#index(handle, async () => {
      if (this.reference?.info?.handle !== handle) return false;
      const info = await api.dbInfo(handle);
      const current = this.reference;
      if (current?.info?.handle !== handle) return false;
      current.info = info;
      return true;
    });
  }

  /** Makes `path` the reference database (DB-13), or stops using one (null). */
  async setReference(path: string | null) {
    try {
      this.#setReference(await api.setReferenceDb(path));
      if (this.reference?.info) notices.show(`${this.reference.name} is now the reference database`);
    } catch (e) {
      notices.error(e);
    }
  }

  async chooseReference() {
    const path = await open({
      directory: true,
      title: "Choose the reference database (.chessdb folder)",
      defaultPath: await inDocuments(),
    });
    if (typeof path === "string") await this.setReference(path);
  }

  /** Limits the list to the games of one player, event, site or annotator (DB-04). */
  async showNameGames(kind: NameKindDto, id: number) {
    const info = this.info;
    if (!info) return;
    this.quickText = "";
    try {
      this.#update(info.handle, await api.showNameGames(info.handle, kind, id));
    } catch (e) {
      this.failed(info.handle, e);
    }
  }

  /** Limits the list to a player's games (a dossier's Show games, REF-01), and has the list pane show them. */
  async showPlayerGames(name: string) {
    const info = this.info;
    if (!info) return;
    this.quickText = "";
    try {
      if (this.#update(info.handle, await api.showPlayerGames(info.handle, name))) this.gamesShown++;
    } catch (e) {
      this.failed(info.handle, e);
    }
  }

  /**
   * Limits the list to the games of one edition of event `event` (a
   * cross-table's Show games, DB-16), and has the list pane show them.
   */
  async showEditionGames(event: number, edition: number) {
    const info = this.info;
    if (!info) return;
    this.quickText = "";
    try {
      if (this.#update(info.handle, await api.showEditionGames(info.handle, event, edition))) this.gamesShown++;
    } catch (e) {
      this.failed(info.handle, e);
    }
  }

  /** Renames a name in every game (merging with an existing one). */
  async renameName(kind: NameKindDto, id: number, name: string): Promise<boolean> {
    const info = this.info;
    if (!info) return false;
    try {
      notices.show(await api.renameName(info.handle, kind, id, name));
      this.listVersion++;
      return true;
    } catch (e) {
      notices.error(e);
      return false;
    }
  }

  /** Limits the list to the games reaching the position on screen (SRCH-03). */
  async searchPosition(session: number, full = false) {
    const info = this.info;
    if (!info) return;
    this.quickText = "";
    this.searching = true;
    try {
      if (full) {
        const done = await jobs.waitFor(await api.scanPositionGames(info.handle, session));
        if (done.state !== "done") return;
        this.#update(info.handle, await api.dbInfo(info.handle));
      } else {
        this.#update(info.handle, await api.searchPosition(info.handle, session));
      }
    } catch (e) {
      this.failed(info.handle, e);
    } finally {
      this.searching = false;
    }
  }

  /** How the open database keeps up to date (NET-01, IO-10, NET-03); null if it doesn't. */
  syncInfo = $state<DbSyncDto | null>(null);

  async loadSync() {
    const handle = this.info?.handle;
    if (handle === undefined) {
      this.syncInfo = null;
      return;
    }
    try {
      const sync = await api.dbSync(handle);
      if (this.info?.handle === handle) this.syncInfo = sync;
    } catch (e) {
      this.failed(handle, e);
    }
  }

  /** What a push would send (NET-16); null until counted. */
  outgoing = $state<OutgoingDto | null>(null);
  #outgoingTimer: ReturnType<typeof setTimeout> | undefined;

  /** Counts it again, once the changes stop coming; at once for another database. */
  countOutgoing(handle: number | null, wait: number) {
    clearTimeout(this.#outgoingTimer);
    if (handle === null) {
      this.outgoing = null;
      return;
    }
    this.#outgoingTimer = setTimeout(async () => {
      try {
        const outgoing = await api.syncOutgoing(handle);
        if (this.info?.handle === handle) this.outgoing = outgoing;
      } catch (e) {
        // Only a number on a button: an update says what's wrong.
        console.error("couldn't count the changes to send", e);
        if (this.info?.handle === handle) this.outgoing = null;
      }
    }, wait);
  }

  /** An update, pull or push is running. */
  syncing = $state(false);

  /**
   * Update (`both`), Pull or Push (NET-16), as jobs: with the database's
   * sources, then with the study it's linked to (NET-13). Many games are
   * only sent once the user says so.
   */
  async sync(way: SyncWayDto = "both"): Promise<JobDto | null> {
    const handle = this.info?.handle;
    if (handle === undefined || this.syncing) return null;
    this.syncing = true;
    try {
      if (way === "both" || way === "push") {
        const outgoing = await api.syncOutgoing(handle);
        const question = askBeforeSending(outgoing);
        if (question) {
          const yes = await ask(question, { title: "Send the changes?", okLabel: "Send", cancelLabel: "Cancel" });
          if (!yes || this.info?.handle !== handle) return null;
        }
      }
      let done: JobDto | null = null;
      const sources = this.syncInfo?.sources ?? [];
      if (way === "push" ? sources.some(takesChanges) : sources.length) {
        done = await this.#addGames((h) => api.syncDatabase(h, way));
        // The job noted how it went when it ended.
        await this.loadSync();
      }
      const study = studySync.linked;
      if (this.info?.handle === handle && study && (way !== "push" || study.mode === "twoWay")) {
        done = (await this.#addGames((h) => api.studySyncUpdate(h, way))) ?? done;
        await studySync.reload();
      }
      return done;
    } catch (e) {
      notices.error(e);
      return null;
    } finally {
      this.syncing = false;
    }
  }

  /** Makes a new cloud database of this one, which is its copy from then on. */
  async uploadToChessBase(name: string, auto: boolean): Promise<JobDto | null> {
    const done = await this.#addGames((handle) => api.chessbaseUpload(handle, name, auto));
    await this.loadSync();
    return done;
  }

  /**
   * A database that keeps up to date on its own updates when it's opened,
   * and one made from a source that never was starts its first update now.
   */
  async #autoUpdate(handle: number) {
    await this.loadSync();
    const sync = this.syncInfo;
    if (this.info?.handle !== handle || !sync || sync.sources.length === 0) return;
    if (sync.auto || sync.lastUpdate === null) void this.sync("opened");
  }

  /** Opening, showing and closing databases, one after the other. */
  #turn: Promise<unknown> = Promise.resolve();
  /** The database whose saved view isn't back yet: its layout isn't saved over. */
  #unrestored: number | null = null;

  /**
   * Runs `f` once the switches before it are done: a database opened while
   * it's still being closed would be closed under the list.
   */
  #inTurn<T>(f: () => Promise<T>): Promise<T> {
    const run = this.#turn.then(f);
    this.#turn = run.catch(() => {});
    return run;
  }

  /**
   * Shows the database `get` opens in place of the one in the list, and
   * resolves with its handle once its view is restored.
   */
  async #switch(get: () => Promise<DbInfoDto>): Promise<number> {
    const { handle, restored } = await this.#inTurn(async () => {
      const info = await get();
      await this.#saving;
      const old = this.info;
      this.#show(info);
      // Not waited for here: closing the other one can take a while.
      const restored = this.#restoreView(info.handle);
      // Closed only once nothing shows it, or the list would still ask for its games.
      if (old && old.handle !== info.handle) await api.closeDb(old.handle).catch(() => {});
      // Games opened from it before are its games again.
      if (game.tabs.some((t) => t.view.source)) await game.refreshSources();
      return { handle: info.handle, restored };
    });
    void this.loadRecent();
    void this.ensureIndex();
    await restored;
    void this.#autoUpdate(handle);
    return handle;
  }

  #show(info: DbInfoDto) {
    this.info = info;
    this.#unrestored = info.handle;
    this.importReport = null;
    this.sort = { key: "id", descending: false };
    this.order = null;
    this.sortingKey = null;
    this.columns = {};
    this.restoring = null;
    this.quickText = "";
    this.filterVersion++;
    this.listVersion++;
    this.syncInfo = null;
    this.outgoing = null;
  }

  /** Shows what a command made of the list of `handle`, unless another database is shown by now. */
  #update(handle: number, info: DbInfoDto): boolean {
    if (this.info?.handle !== handle) return false;
    this.info = info;
    this.order = null;
    this.filterVersion++;
    this.listVersion++;
    return true;
  }

  /**
   * Puts back the sort order, column widths and filter the list of `handle`
   * had last time (QOL-07). Resolves once they're in place.
   */
  async #restoreView(handle: number) {
    let view: DbViewDto;
    try {
      view = await api.dbView(handle);
    } catch (e) {
      this.failed(handle, e);
      return;
    } finally {
      if (this.#unrestored === handle) this.#unrestored = null;
    }
    if (this.info?.handle !== handle) return;
    this.columns = view.columns;
    if (view.lastQuery || view.lastMaterial) {
      this.lastQuery = view.lastQuery ?? {};
      this.lastMaterial = view.lastMaterial;
    }
    await Promise.all([
      view.sort && this.setSort(view.sort, false, false),
      view.filter && this.#restoreFilter(handle, view.filter, view.quickText),
    ]);
  }

  async #restoreFilter(handle: number, description: string, quickText: string) {
    this.quickText = quickText;
    this.restoring = description;
    try {
      const job = await api.restoreFilter(handle);
      if (job !== null) await jobs.waitFor(job);
      if (this.info?.handle !== handle) return;
      if (!this.#update(handle, await api.dbInfo(handle))) return;
      // It couldn't be made again (the job said why): nothing to show in the box.
      if (!this.info.filter && this.quickText === quickText) this.quickText = "";
    } catch (e) {
      this.failed(handle, e);
    } finally {
      if (this.info?.handle === handle) this.restoring = null;
    }
  }

  /**
   * Saves the sort order and column widths of the open database's list
   * (QOL-07). Saves run in order, so the last one wins.
   */
  saveLayout() {
    const handle = this.info?.handle;
    if (handle === undefined || handle === this.#unrestored) return;
    const sort = { ...this.sort };
    const columns = { ...this.columns };
    this.#saving = this.#saving
      .then(() => api.saveDbLayout(handle, sort, columns))
      .catch((e) => console.error("couldn't save the list layout", e));
  }

  /**
   * Sets the width of a list column in CSS pixels, or with `null` goes back
   * to its default width. `save` = false while dragging (save at the end).
   */
  setColumnWidth(id: string, width: number | null, save = true) {
    const next = { ...this.columns };
    if (width === null) delete next[id];
    else next[id] = Math.round(Math.min(MAX_COLUMN_WIDTH, Math.max(MIN_COLUMN_WIDTH, width)));
    this.columns = next;
    if (save) this.saveLayout();
  }

  /** Every list column back to its default width. */
  resetColumns() {
    this.columns = {};
    this.saveLayout();
  }

  /**
   * Compacts the database (DB-06): removes deleted games for good.
   * Afterwards the list, open games and the position index are refreshed.
   */
  async compact() {
    const info = this.info;
    if (!info) return;
    // Another database may be opened during any of the waits.
    const gone = () => this.info?.handle !== info.handle;
    try {
      const done = await jobs.waitFor(await api.compactDb(info.handle));
      if (gone()) return;
      const after = await api.dbInfo(info.handle);
      if (gone()) return;
      this.quickText = "";
      this.info = after;
      this.order = null;
      this.filterVersion++;
      this.listVersion++;
      await game.refreshSources();
      // The warnings' game ids were renumbered too.
      if (!gone() && this.importReport) {
        const report = await api.importReport(info.handle);
        if (!gone()) this.importReport = report;
      }
      if (!gone() && done.state === "done") void this.ensureIndex();
    } catch (e) {
      notices.error(e);
    }
  }

  /**
   * After a job renumbered games (DB-14's emptying of the clip): the list of
   * `handle`, if it is the one shown, starts again, and the open games, in
   * any database, follow their new ids.
   */
  async renumbered(handle: number | null) {
    if (handle === null || this.info?.handle !== handle) {
      await game.refreshSources();
      return;
    }
    const after = await api.dbInfo(handle);
    if (this.info?.handle !== handle) return;
    this.quickText = "";
    this.info = after;
    this.order = null;
    this.filterVersion++;
    this.listVersion++;
    await game.refreshSources();
  }

  /** Closes the open database (the game on the board stays). */
  close(): Promise<void> {
    return this.#inTurn(() => this.#close());
  }

  async #close() {
    const info = this.info;
    if (!info) return;
    try {
      await this.#saving;
      await api.closeDb(info.handle);
    } catch (e) {
      notices.error(e);
    }
    this.info = null;
    this.importReport = null;
    this.restoring = null;
    this.quickText = "";
    this.filterVersion++;
    this.listVersion++;
  }

  async openDialog() {
    const path = await open({
      directory: true,
      title: "Open a database (.chessdb folder)",
      defaultPath: await inDocuments(),
    });
    if (typeof path === "string") await this.openAt(path);
  }

  /** Opens a database and shows it, and resolves with its handle; throws if it can't be opened. */
  open(path: string): Promise<number> {
    return this.#switch(() => api.openDb(path));
  }

  async openAt(path: string) {
    try {
      await this.open(path);
    } catch (e) {
      notices.error(e);
    }
  }

  /** Opens the sample games (QOL-08), creating the database the first time. */
  async openSample(): Promise<boolean> {
    try {
      await this.#switch(() => api.openSampleDb());
      return true;
    } catch (e) {
      notices.error(e);
      return false;
    }
  }

  async createDialog() {
    const path = await save({ title: "Create a database", defaultPath: await inDocuments("My games.chessdb") });
    if (path) await this.createAt(path);
  }

  /** Creates a database and shows it, and resolves with its handle; throws if it can't be created. */
  async create(path: string): Promise<number> {
    let name = "";
    const handle = await this.#switch(async () => {
      const made = await api.createDb(path);
      name = made.name;
      // Opened as well, which is what shows it in this window.
      return api.openDb(made.path);
    });
    notices.show(`Created ${name}`);
    return handle;
  }

  async createAt(path: string) {
    try {
      await this.create(path);
    } catch (e) {
      notices.error(e);
    }
  }

  async importDialog() {
    if (!this.info) return;
    const path = await open({
      multiple: false,
      filters: IMPORT_FILTER,
      title: "Import games",
      defaultPath: await inDocuments(),
    });
    if (typeof path === "string") await this.importFrom(path);
  }

  /**
   * Imports a PGN file, or a ChessBase database given its `.cbh` file, into
   * the open database; resolves when done, with whether everything was
   * imported (false if cancelled or failed).
   */
  async importFrom(path: string): Promise<boolean> {
    return (await this.importFile(path))?.state === "done";
  }

  /** `importFrom`, resolving with the job's final status (null if it couldn't start). */
  importFile(path: string): Promise<JobDto | null> {
    return this.#addGames((handle) =>
      /\.cbh$/i.test(path) ? api.importCb(handle, path) : api.importPgn(handle, path),
    );
  }

  /**
   * Downloads a player's games from Lichess or Chess.com (NET-01) into the
   * open database; resolves with the job's final status (null if it
   * couldn't start). `started` gets the job's id.
   */
  download(request: DownloadRequestDto, started?: (job: number) => void): Promise<JobDto | null> {
    return this.#addGames((handle) => api.downloadGames(handle, request), started);
  }

  /**
   * Imports a Lichess study's chapters (IO-10) into the open database,
   * leaving out those it has; resolves with the job's final status (null if
   * it couldn't start). `started` gets the job's id.
   */
  importStudy(link: string, started?: (job: number) => void): Promise<JobDto | null> {
    return this.#addGames((handle) => api.importStudy(handle, link), started);
  }

  /**
   * Rows of the list as it is on screen now, for a command. What holds on to
   * rows (a menu, a dialog, a drag) takes this when it starts, not when it
   * runs its command: their numbers can mean other games by then.
   */
  selectionOf(ranges: Ranges): ListSelectionDto {
    return { sort: { ...this.sort }, order: this.order, ranges: ranges.map(([a, b]) => [a, b]) };
  }

  /** Runs a job that adds games to the open database, the list growing as it goes. */
  async #addGames(
    start: (handle: number) => Promise<number>,
    started?: (job: number) => void,
  ): Promise<JobDto | null> {
    if (!this.info) return null;
    const handle = this.info.handle;
    try {
      this.importReport = null;
      const id = await start(handle);
      started?.(id);
      this.#importJobs.add(id);
      const done = await jobs.waitFor(id);
      this.#importJobs.delete(id);
      const report = await api.importReport(handle);
      if (this.info?.handle === handle) this.importReport = report;
      await this.refresh();
      if (this.sort.key !== "id") await this.setSort(this.sort, true);
      void this.ensureIndex();
      return done;
    } catch (e) {
      notices.error(e);
      return null;
    }
  }

  async exportDialog() {
    if (!this.info) return;
    const filtered = !!this.info.filter;
    const path = await save({
      title: filtered ? `Export the ${formatCount(this.info.filter!.count)} filtered games` : "Export all games",
      filters: PGN_FILTER,
      defaultPath: await inDocuments(`${this.info.name}${filtered ? " (filtered)" : ""}.pgn`),
    });
    if (!path) return;
    try {
      await api.exportPgn(this.info.handle, path);
    } catch (e) {
      notices.error(e);
    }
  }

  /**
   * Builds the sort order if needed, then switches the list to it and
   * (with `save`) remembers it for the database. Only the latest call wins.
   * `force` puts back the order the list is in, once it's gone: one by marks
   * (DB-11) then stays as it was made, so the rows someone is marking don't
   * move; asked for, it's made with the marks as they are. A view put back
   * (not `save`) takes the order another window has the database in.
   */
  async setSort(spec: SortSpecDto, force = false, save = true) {
    if (!this.info) return;
    const handle = this.info.handle;
    const same = spec.key === this.sort.key && spec.descending === this.sort.descending;
    if (same && !force) return;
    const seq = ++this.#sortSeq;
    try {
      this.sortingKey = spec.key;
      const job = await api.sortGames(handle, spec, !force && save);
      if (job !== null) {
        const done = await jobs.waitFor(job);
        if (done.state !== "done") return;
      }
      if (seq !== this.#sortSeq || this.info?.handle !== handle) return;
      this.sort = spec;
      // Put back, it may be the same order still: the list compares.
      if (!same) this.order = null;
      this.listVersion++;
      if (save) this.saveLayout();
    } catch (e) {
      this.failed(handle, e);
    } finally {
      if (seq === this.#sortSeq) this.sortingKey = null;
    }
  }

  toggleSort(key: SortKeyDto) {
    const descending = this.sort.key === key ? !this.sort.descending : false;
    return this.setSort({ key, descending });
  }

  /**
   * Runs a header search whose results become the list (SRCH-01/14);
   * `quick` is the filter box (SRCH-02). With `material`, only the games with
   * that material (SRCH-06). An empty query shows all games.
   */
  async search(
    query: Partial<HeaderQueryDto>,
    within = false,
    quick = false,
    material: MaterialQueryDto | null = null,
  ) {
    const info = this.info;
    if (!info) return;
    if (!quick) {
      this.lastQuery = query;
      this.lastMaterial = material;
    }
    this.searching = true;
    try {
      const job = await api.searchGames(info.handle, query, within, quick, material);
      if (job !== null) {
        const done = await jobs.waitFor(job);
        if (done.state !== "done") return;
      }
      if (this.info?.handle !== info.handle) return;
      this.#update(info.handle, await api.dbInfo(info.handle));
    } catch (e) {
      this.failed(info.handle, e);
    } finally {
      this.searching = false;
    }
  }

  quickFilter(text: string) {
    this.quickText = text;
    return this.search({ text }, false, true);
  }

  async clearFilter() {
    const info = this.info;
    if (!info) return;
    this.quickText = "";
    try {
      this.#update(info.handle, await api.clearFilter(info.handle));
    } catch (e) {
      this.failed(info.handle, e);
    }
  }

  /**
   * The row at `index` of the list as shown (sort and filter applied), or of
   * the `list` a selection was made in. Null, with the list loaded again, if
   * its rows are other games by now (said so for the list as shown; a
   * selection's rows are asked for together, and refused when it's used).
   */
  async rowAt(index: number, selection?: ListSelectionDto): Promise<GameRowDto | null> {
    if (!this.info || index < 0 || index >= this.listTotal) return null;
    const list = selection ?? this.selectionOf([]);
    try {
      const page = await this.onRows(list, (h, sel) => api.listGames(h, sel.sort, index, 1));
      if (list.order !== null && page.order !== list.order) {
        if (!selection) this.sayListChanged();
        await this.refresh();
        return null;
      }
      return page.rows[0] ?? null;
    } catch (e) {
      notices.error(e);
      return null;
    }
  }

  /** Why a click on a row did nothing: another window changed the list (`listChanged`). */
  sayListChanged() {
    notices.show("The list changed meanwhile, so nothing was done: select the games again", "error");
  }

  async setDeleted(ids: number[], deleted: boolean) {
    if (!this.info) return;
    try {
      await api.setDeleted(this.info.handle, ids, deleted);
      await this.refresh();
      const what = ids.length === 1 ? "game" : `${formatCount(ids.length)} games`;
      notices.show(deleted ? `Marked ${what} as deleted` : `Restored ${what}`);
    } catch (e) {
      notices.error(e);
    }
  }

  /**
   * Runs `f` on rows (`selectionOf`; plain ranges are of the list as it is).
   * If a saved game invalidated the list's sort order meanwhile, it's rebuilt
   * and `f` runs again; that's refused too if the rows came out as other
   * games. After a refusal the list loads again, and drops its selection.
   */
  async onRows<T>(rows: Rows, f: (handle: number, selection: ListSelectionDto) => Promise<T>): Promise<T> {
    const info = this.info;
    if (!info) throw new Error("No database is open");
    const selection = Array.isArray(rows) ? this.selectionOf(rows) : rows;
    // No row was on screen yet, so none was taken for another game.
    selection.order ??= (await api.listGames(info.handle, selection.sort, 0, 1)).order;
    try {
      try {
        return await f(info.handle, selection);
      } catch (e) {
        if (!isAppError(e) || e.code !== "notSorted") throw e;
        await this.setSort(selection.sort, true);
        return await f(info.handle, selection);
      }
    } catch (e) {
      if (isAppError(e) && e.code === "listChanged" && this.info?.handle === info.handle) await this.refresh();
      throw e;
    }
  }

  /** Marks the selected rows as deleted, or restores them. */
  async setDeletedRows(rows: Rows, deleted: boolean) {
    if (!this.info || !rowCount(rows)) return;
    try {
      const changed = await this.onRows(rows, (h, sel) => api.setDeletedRows(h, sel, deleted));
      await this.refresh();
      const n = rowCount(rows);
      const what = n === 1 ? "game" : `${formatCount(n)} games`;
      if (changed === 0) notices.show(deleted ? "Already marked as deleted" : "Not marked as deleted");
      else notices.show(deleted ? `Marked ${what} as deleted` : `Restored ${what}`);
    } catch (e) {
      notices.error(e);
    }
  }

  /**
   * Gives the games of the selected rows medals, or takes them (GAME-11).
   * Resolves with whether it worked.
   */
  async setMedalsRows(rows: Rows, medals: MedalDto[], on: boolean): Promise<boolean> {
    if (!this.info || !rowCount(rows)) return false;
    try {
      await this.onRows(rows, (h, sel) => api.setMedalsRows(h, sel, medals, on));
      await this.refresh();
      return true;
    } catch (e) {
      notices.error(e);
      return false;
    }
  }

  /** Gives one game (the open one) medals, or takes them (GAME-11). */
  async setMedals(handle: number, session: number, medals: MedalDto[], on: boolean): Promise<boolean> {
    try {
      await api.setMedals(session, medals, on);
      if (this.info?.handle === handle) await this.refresh();
      return true;
    } catch (e) {
      notices.error(e);
      return false;
    }
  }

  /**
   * Marks the games of the selected rows (DB-11), a colour replacing the one
   * they have, or takes marks. Resolves with whether it worked.
   */
  async setMarksRows(rows: Rows, marks: MarkDto[], on: boolean): Promise<boolean> {
    if (!this.info || !rowCount(rows)) return false;
    try {
      await this.onRows(rows, (h, sel) => api.setMarksRows(h, sel, marks, on));
      await this.refresh();
      return true;
    } catch (e) {
      notices.error(e);
      return false;
    }
  }

  /** Marks one game (the open one), or takes marks (DB-11). */
  async setMarks(handle: number, session: number, marks: MarkDto[], on: boolean): Promise<boolean> {
    try {
      await api.setMarks(session, marks, on);
      if (this.info?.handle === handle) await this.refresh();
      return true;
    } catch (e) {
      notices.error(e);
      return false;
    }
  }

  /**
   * Copies or moves the selected rows to the database at `target` (DB-06),
   * as dropping them on it does (QOL-04); `create` makes the database first
   * if it doesn't exist. Resolves with the finished job, or null on error.
   */
  async copyRows(rows: Rows, target: string, mode: CopyModeDto, create = false): Promise<JobDto | null> {
    const info = this.info;
    if (!info || !rowCount(rows)) return null;
    try {
      const job = await this.onRows(rows, (h, sel) => api.copyGames(h, sel, target, create, mode));
      const done = await jobs.waitFor(job);
      // Moved games are marked as deleted here now.
      if (mode === "move" && this.info?.handle === info.handle) await this.refresh();
      if (create) void this.loadRecent();
      if (this.reference?.path === target) void this.loadReference();
      return done;
    } catch (e) {
      notices.error(e);
      return null;
    }
  }

  /** Starts adding the selected rows to the clip database (DB-14); resolves with the job. */
  clipRows(rows: Rows): Promise<number> {
    return this.onRows(rows, (h, sel) => api.clipAddRows(h, sel));
  }

  /** Asks where to create a database, then copies or moves the selected rows into it. */
  async copyRowsToNewDialog(rows: ListSelectionDto, mode: CopyModeDto): Promise<JobDto | null> {
    const path = await save({
      title: mode === "move" ? "Move the games to a new database" : "Copy the games to a new database",
      defaultPath: await inDocuments("Clip.chessdb"),
    });
    return path ? this.copyRows(rows, path, mode, true) : null;
  }

  /** The rows at `indexes` of the list a selection was made in (null where there's none). */
  rowsAt(indexes: number[], list: ListSelectionDto): Promise<(GameRowDto | null)[]> {
    return Promise.all(indexes.map((i) => this.rowAt(i, list)));
  }
}

export const db = new DbStore();
