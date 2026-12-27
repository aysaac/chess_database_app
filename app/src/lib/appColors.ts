import type { Swatch } from "./boardThemes";

export const DEFAULT_APP_COLORS = "tournament";

/** The interface's colours (UI-09), each for light and dark; they are in app-colors.css. */
export const APP_COLORS: Swatch[] = [
  { id: "tournament", label: "Tournament" },
  { id: "t3-code", label: "T3 Code" },
  { id: "t3-chat", label: "T3 Chat" },
  { id: "grove", label: "Grove" },
  { id: "ocean", label: "Ocean" },
  { id: "ember", label: "Ember" },
  { id: "iris", label: "Iris" },
];

/** `id` if there are such colours, or else the default. */
export function knownAppColors(id: string): string {
  return APP_COLORS.some((c) => c.id === id) ? id : DEFAULT_APP_COLORS;
}
