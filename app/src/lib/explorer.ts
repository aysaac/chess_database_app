// The online trees (OPEN-02): Lichess's opening explorer as a source of the
// Reference tab. What can be picked, and how it's saved. Pure, so
// `npm test` covers it.
import type { ExplorerSourceDto } from "./bindings/ExplorerSourceDto";
import type { SpeedDto } from "./bindings/SpeedDto";

/** Where the Reference tab looks: a database (OPEN-14), or an online tree. */
export type ReferenceSource = "database" | ExplorerSourceDto;

export function parseSource(saved: unknown): ReferenceSource {
  return saved === "masters" || saved === "lichess" ? saved : "database";
}

export const SPEEDS: SpeedDto[] = ["bullet", "blitz", "rapid", "classical", "correspondence"];

/** The explorer's rating groups, by their lowest rating (chess_net::explorer::RATINGS). */
export const RATINGS = [0, 1000, 1200, 1400, 1600, 1800, 2000, 2200, 2500];

/** Which games of the players' database count. Never none. */
export type ExplorerFilters = { speeds: SpeedDto[]; ratings: number[] };

export const DEFAULT_FILTERS: ExplorerFilters = {
  speeds: ["blitz", "rapid", "classical"],
  ratings: [1600, 1800, 2000, 2200, 2500],
};

/** The filters as saved in the preferences; the default for what isn't there or is empty. */
export function parseFilters(saved: unknown): ExplorerFilters {
  const raw = (saved ?? {}) as Partial<Record<keyof ExplorerFilters, unknown>>;
  const known = <T>(all: T[], some: unknown, otherwise: T[]) => {
    const kept = Array.isArray(some) ? all.filter((x) => some.includes(x)) : [];
    return kept.length ? kept : otherwise;
  };
  return {
    speeds: known(SPEEDS, raw.speeds, DEFAULT_FILTERS.speeds),
    ratings: known(RATINGS, raw.ratings, DEFAULT_FILTERS.ratings),
  };
}

/** `chosen` with `x` in or out, in the order of `all`; the last one stays. */
export function toggled<T>(all: T[], chosen: T[], x: T): T[] {
  const next = all.filter((y) => chosen.includes(y) !== (y === x));
  return next.length ? next : chosen;
}

/** "1600": a rating group, "under 1000" the first and "2500+" the last. */
export function ratingLabel(rating: number): string {
  if (rating === 0) return `under ${RATINGS[1]}`;
  return rating === RATINGS[RATINGS.length - 1] ? `${rating}+` : `${rating}`;
}

/** "Blitz, Rapid · ratings 1600+": the filters in a line. */
export function filtersLabel(f: ExplorerFilters): string {
  const speeds =
    f.speeds.length === SPEEDS.length
      ? "All time controls"
      : f.speeds.map((s) => s[0].toUpperCase() + s.slice(1)).join(", ");
  // A run up to the top is "1600+".
  const from = RATINGS.indexOf(f.ratings[0]);
  const upToTop = f.ratings.length === RATINGS.length - from;
  const ratings = !upToTop
    ? `ratings ${f.ratings.map(ratingLabel).join(", ")}`
    : from === 0
      ? "all ratings"
      : `ratings ${f.ratings[0]}+`;
  return `${speeds} · ${ratings}`;
}
