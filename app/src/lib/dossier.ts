// How a player's dossier (REF-01) words and lays out what Rust computed.
// Kept free of Svelte and Tauri so it runs under `node --test`
// (dossier.test.ts).
import type { DossierDto } from "./bindings/DossierDto";
import type { DossierEloDto } from "./bindings/DossierEloDto";
import type { DossierScoreDto } from "./bindings/DossierScoreDto";

const count = (n: number) => n.toLocaleString("en-US");
const games = (n: number) => `${count(n)} ${n === 1 ? "game" : "games"}`;

/** A name a dossier can be made for: not empty, "?" or a bye. */
export function hasDossier(name: string): boolean {
  const letters = name.toLowerCase().replace(/[^\p{L}\p{N}]/gu, "");
  return letters !== "" && letters !== "bye";
}

/** 62%, or nothing when no game had a result. */
export function percent(score: number | null): string {
  return score === null ? "" : `${Math.round(score * 100)}%`;
}

/** The widths (in percent) of the won, drawn and lost parts of a score's bar. */
export function barWidths(s: DossierScoreDto): [number, number, number] {
  const decided = s.wins + s.draws + s.losses;
  const pct = (n: number) => (decided ? (n / decided) * 100 : 0);
  return [pct(s.wins), pct(s.draws), pct(s.losses)];
}

/** The bar's tooltip: "Won 10, drew 4, lost 3; 1 without a result". */
export function barTitle(s: DossierScoreDto): string {
  const rest = s.unfinished ? `; ${count(s.unfinished)} without a result` : "";
  return `Won ${count(s.wins)}, drew ${count(s.draws)}, lost ${count(s.losses)}${rest}`;
}

const elo = (e: DossierEloDto) => `${e.elo}${e.year ? ` (${e.year})` : ""}`;

/** The line under the player's name: games, years, Elo and peak. */
export function dossierSummary(d: DossierDto): string {
  const parts = [games(d.all.games)];
  const years = d.years.flatMap((y) => y.year ?? []);
  if (years.length) {
    const [first, last] = [Math.min(...years), Math.max(...years)];
    parts.push(first === last ? String(first) : `${first}–${last}`);
  }
  if (d.elo) parts.push(`Elo ${elo(d.elo)}`);
  if (d.peakElo && d.peakElo.elo !== d.elo?.elo) parts.push(`highest ${elo(d.peakElo)}`);
  return parts.join(" · ");
}

/** "Best games", or how many of the wins are listed. */
export function bestGamesTitle(d: DossierDto): string {
  const shown = d.bestGames.length;
  return shown < d.winCount
    ? `Best wins, strongest opponents first (${count(shown)} of ${count(d.winCount)})`
    : "Best wins, strongest opponents first";
}

/** "Opponents", or how many of them are listed. */
export function opponentsTitle(d: DossierDto): string {
  const shown = d.opponents.length;
  return shown < d.opponentCount ? `Opponents met most (${count(shown)} of ${count(d.opponentCount)})` : "Opponents";
}
