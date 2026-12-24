import { open, save } from "@tauri-apps/plugin-dialog";
import { api, errorMessage } from "../api";
import type { BookDto } from "../bindings/BookDto";
import type { BookOptionsDto } from "../bindings/BookOptionsDto";
import { db, inDocuments } from "./db.svelte";
import { game } from "./game.svelte";
import { jobs } from "./jobs.svelte";
import { notices } from "./notify.svelte";
import { panels } from "./panels.svelte";
import { prefs } from "./prefs.svelte";

const BOOK_FILTER = [{ name: "Polyglot opening books", extensions: ["bin"] }];

/**
 * The opening book (IO-06) and its moves for the position on the board, in
 * the Book panel tab (UI-19). Which book is open is a preference, so it's
 * the same in every window and the next time the app starts.
 */
class BookStore {
  /** The last moves loaded, which may be for another position or book (see `current`). */
  #data = $state.raw<BookDto | null>(null);
  /** The book and version `#data` was read from. */
  #dataOf = $state<string | null>(null);
  /** Why the book couldn't be read. */
  error = $state<string | null>(null);
  /** Bumped when the open book's file was written again. */
  #version = $state(0);
  #seq = 0;

  /** The open book's file, or null. */
  get path(): string | null {
    return prefs.get("openingBook", "") || null;
  }

  get name(): string | null {
    return this.path?.split(/[\\/]/).pop() ?? null;
  }

  /** Changes whenever the open book does. */
  get source(): string | null {
    return this.path && `${this.#version} ${this.path}`;
  }

  /** The book's moves for the position on the board, once they're loaded. */
  get current(): BookDto | null {
    return this.#data && this.#data.fen === game.view?.fen && this.#dataOf === this.source ? this.#data : null;
  }

  /** Looks the position on the board up, while the tab is showing. */
  async refresh() {
    if (!panels.isShowing("book")) return;
    const seq = ++this.#seq;
    const { path, source } = this;
    const session = game.view?.session;
    if (!path || session === undefined) {
      this.error = null;
      return;
    }
    try {
      const data = await api.bookMoves(path, session);
      if (seq !== this.#seq) return;
      this.#data = data;
      this.#dataOf = source;
      this.error = null;
    } catch (e) {
      // In the panel, not a notice: it would come back at every move.
      if (seq === this.#seq) this.error = errorMessage(e);
    }
  }

  async openDialog() {
    const path = await open({
      multiple: false,
      filters: BOOK_FILTER,
      title: "Open an opening book",
      defaultPath: await inDocuments(),
    });
    if (typeof path === "string") await this.openAt(path);
  }

  /** Opens the book at `path`, keeping the one before if it can't be read. */
  async openAt(path: string): Promise<boolean> {
    try {
      await api.openBook(path);
    } catch (e) {
      notices.error(e);
      return false;
    }
    prefs.set("openingBook", path);
    this.#version++;
    return true;
  }

  close() {
    prefs.set("openingBook", null);
  }

  /** Asks where to save the book, then builds it; false when no file was chosen. */
  async buildDialog(options: BookOptionsDto): Promise<boolean> {
    if (!db.info) return false;
    const { handle, name } = db.info;
    const path = await save({
      title: "Save the opening book",
      filters: BOOK_FILTER,
      defaultPath: await inDocuments(`${name}.bin`),
    });
    if (!path) return false;
    void this.build(handle, path, options);
    return true;
  }

  /** Builds a book from the database `handle` and opens it; resolves when done, with whether it was. */
  async build(handle: number, path: string, options: BookOptionsDto): Promise<boolean> {
    try {
      const done = await jobs.waitFor(await api.buildBook(handle, path, options));
      return done.state === "done" && (await this.openAt(path));
    } catch (e) {
      notices.error(e);
      return false;
    }
  }

  /** Plays a book move on the board (the usual variation choice applies). */
  play(uci: string) {
    return game.playUci(uci);
  }
}

export const book = new BookStore();
