// ChessBase's cloud (NET-15): what the picker starts with and adds up.
// Pure, so `npm test` covers it.
import type { CloudDbDto } from "./bindings/CloudDbDto";

/** Picked at first: all but what is here already, and ChessBase's clipboard. */
export function startsPicked(d: CloudDbDto): boolean {
  return d.here === null && !/^(cloudclip|clipboard)$/i.test(d.name);
}

/** The games of the picked databases. */
export function cloudTotal(list: CloudDbDto[], picked: string[]): number {
  return list.filter((d) => picked.includes(d.id)).reduce((n, d) => n + d.games, 0);
}
