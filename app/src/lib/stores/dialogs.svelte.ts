/**
 * Dialogs that more than one place opens: the ribbon (UI-20), and the game's
 * header or the status bar. The first two are the status bar's, the next two
 * GameDialogs.svelte's; the header opens its own picker for `tagging`.
 */
class Dialogs {
  settings = $state(false);
  compact = $state(false);
  /** The open game's headers (GAME-02). */
  details = $state(false);
  /** The cross-table (DB-16) of this game's event. */
  crossTable = $state<{ handle: number; game: number } | null>(null);
  /** Asks the game's header for its medals (GAME-11) or marks (DB-11) picker. */
  tagging = $state<"medals" | "marks" | null>(null);
}

export const dialogs = new Dialogs();
