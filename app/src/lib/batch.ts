// What the "Analyse games" dialog (ANL-03) says about the time it takes.

/** Positions searched in a game of ordinary length (40 moves each). */
const POSITIONS = 80;

/**
 * Roughly how long `games` take at `movetimeMs` a position, or null with a
 * depth, whose time depends on the position and the computer.
 */
export function batchEstimate(games: number, movetimeMs: number | null): string | null {
  if (movetimeMs === null || games === 0) return null;
  const minutes = (games * POSITIONS * movetimeMs) / 60_000;
  const rounded = (n: number, one: string, many: string) => {
    const r = Math.round(n);
    return `about ${r.toLocaleString("en-US")} ${r === 1 ? one : many}`;
  };
  if (minutes < 1) return "less than a minute";
  if (minutes < 90) return rounded(minutes, "minute", "minutes");
  if (minutes < 48 * 60) return rounded(minutes / 60, "hour", "hours");
  return rounded(minutes / 60 / 24, "day", "days");
}
