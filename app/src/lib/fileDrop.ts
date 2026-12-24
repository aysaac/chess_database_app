// Files dropped on a window (IO-09): what to do with them and what to say.
// No Tauri or Svelte here, so `npm test` covers it (fileDrop.test.ts).
import type { DroppedFileDto } from "./bindings/DroppedFileDto";

export interface DropPlan {
  /** Database folders to open. */
  databases: DroppedFileDto[];
  /** Files with games to import, in the order dropped. */
  imports: DroppedFileDto[];
  /** What the app can't open. */
  problems: DroppedFileDto[];
}

export function planDrop(files: DroppedFileDto[]): DropPlan {
  return {
    databases: files.filter((f) => f.kind === "database"),
    imports: files.filter((f) => f.kind === "pgn" || f.kind === "cbh"),
    problems: files.filter((f) => f.kind === "unsupported"),
  };
}

/**
 * The files of a drag. A link or an image dragged within the page can come
 * as a URL on Linux, and other drags on Windows come with no paths: not
 * files, so nothing is left of them. (`C:\` has one letter before the colon.)
 */
export function filePaths(paths: string[]): string[] {
  return paths.filter((p) => p !== "" && !/^[a-z][a-z0-9+.-]+:/i.test(p));
}

/** "a.pgn", or "3 files". */
export function fileCount(files: { name: string }[]): string {
  return files.length === 1 ? files[0].name : `${files.length} files`;
}

/** What the overlay says while files are over the window. */
export function dropLabel({ databases, imports, problems }: DropPlan): { title: string; detail: string } {
  if (imports.length) return { title: "Drop to import", detail: fileCount([...imports, ...databases, ...problems]) };
  if (databases.length) return { title: "Drop to open", detail: fileCount([...databases, ...problems]) };
  return { title: problems.length === 1 ? "Can't open this file" : "Can't open these files", detail: fileCount(problems) };
}

/** What a new database for these files is called: the first one's name. */
export function newDbName(files: { name: string }[]): string {
  return files[0].name.replace(/(?!^)\.[^.]*$/, "");
}

export interface ImportOutcome {
  total: number;
  /** Files imported whole. */
  done: number;
  games: number;
  warnings: number;
  failed: { name: string; error: string }[];
  /** Cancelled, or the database was closed: the files after that weren't started. */
  stopped: boolean;
}

/** The notice after importing several files. */
export function importSummary(o: ImportOutcome): { text: string; error: boolean } {
  const n = (count: number, one: string) => `${count.toLocaleString("en-US")} ${one}${count === 1 ? "" : "s"}`;
  let text = `Imported ${n(o.games, "game")} from ${o.done === o.total ? n(o.total, "file") : `${o.done} of ${n(o.total, "file")}`}`;
  if (o.warnings) text += ` (${n(o.warnings, "warning")})`;
  if (o.failed.length) text += `. Couldn't import ${o.failed.map((f) => `${f.name}: ${f.error}`).join("; ")}`;
  if (o.stopped) text += ". Stopped before the end";
  return { text, error: o.failed.length > 0 };
}
