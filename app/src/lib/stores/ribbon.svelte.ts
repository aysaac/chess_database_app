import { prefs } from "./prefs.svelte";

/** The ribbon's pages (UI-20), in the order of their tabs. */
export const RIBBON_PAGES = [
  { id: "home", label: "Home" },
  { id: "insert", label: "Insert" },
  { id: "board", label: "Board" },
  { id: "report", label: "Report" },
  { id: "analysis", label: "Analysis" },
  { id: "training", label: "Training" },
  { id: "database", label: "Database" },
  { id: "view", label: "View" },
] as const;

export type RibbonPageId = (typeof RIBBON_PAGES)[number]["id"];

/** Which page the ribbon shows, and whether it's folded to its page tabs. Both are remembered. */
class RibbonStore {
  /** Each window has its own (prefs.svelte.ts). */
  get page(): RibbonPageId {
    const saved = prefs.get<string>("ribbonPage", "home");
    return RIBBON_PAGES.find((p) => p.id === saved)?.id ?? "home";
  }

  set page(id: RibbonPageId) {
    prefs.set("ribbonPage", id);
  }

  get open(): boolean {
    return prefs.get("ribbonOpen", true);
  }

  set open(on: boolean) {
    prefs.set("ribbonOpen", on);
  }
}

export const ribbon = new RibbonStore();
