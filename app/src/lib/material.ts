// The search dialog's Material fields (SRCH-06): what's filled in, and the
// query it makes.
import type { CountRangeDto } from "./bindings/CountRangeDto";
import type { MaterialQueryDto } from "./bindings/MaterialQueryDto";
import type { SideMaterialDto } from "./bindings/SideMaterialDto";

export type Piece = keyof SideMaterialDto;
export type Side = "white" | "black";

/** The rows of the fields; `most` is as many as a side can have. */
export const PIECES: { id: Piece; name: string; most: number }[] = [
  { id: "queens", name: "Queens", most: 9 },
  { id: "rooks", name: "Rooks", most: 10 },
  { id: "bishops", name: "Bishops", most: 10 },
  { id: "knights", name: "Knights", most: 10 },
  { id: "minors", name: "Bishops and knights together", most: 10 },
  { id: "pawns", name: "Pawns", most: 8 },
];

/** Both ends of a range are filled in, or neither. */
export type Cell = { min: number | null; max: number | null };

export type MaterialForm = {
  white: Record<Piece, Cell>;
  black: Record<Piece, Cell>;
  /** Pieces left blank mean none of them, rather than any number. */
  nothingElse: boolean;
  eitherColor: boolean;
  fromMove: number | null;
  minHalfMoves: number | null;
  atEnd: boolean;
};

function blankSide(): Record<Piece, Cell> {
  const cell = (): Cell => ({ min: null, max: null });
  return { queens: cell(), rooks: cell(), bishops: cell(), knights: cell(), minors: cell(), pawns: cell() };
}

export function blankMaterial(): MaterialForm {
  return {
    white: blankSide(),
    black: blankSide(),
    nothingElse: true,
    eitherColor: true,
    fromMove: null,
    minHalfMoves: null,
    atEnd: false,
  };
}

/** A typed number within `low..high`; null for a cleared field or no number. */
export function clamp(value: string, low: number, high: number): number | null {
  const n = Math.round(Number(value));
  if (!value.trim() || !Number.isFinite(n)) return null;
  return Math.min(high, Math.max(low, n));
}

/**
 * The cell after one end of it is set: the other end follows, so that one
 * number is an exact count and a range never runs backwards. Clearing
 * either end clears the cell.
 */
export function setEnd(cell: Cell, end: "min" | "max", value: number | null): Cell {
  if (value === null) return { min: null, max: null };
  if (end === "min") return { min: value, max: cell.max === null ? value : Math.max(cell.max, value) };
  return { min: cell.min === null ? value : Math.min(cell.min, value), max: value };
}

/** Whether any piece is filled in: without one there is no material search. */
export function hasMaterial(form: MaterialForm): boolean {
  return [form.white, form.black].some((side) => PIECES.some((p) => side[p.id].min !== null));
}

/** Whether it says when the material comes up, but not what it is. */
export function needsPieces(form: MaterialForm): boolean {
  return !hasMaterial(form) && (form.atEnd || form.fromMove !== null || form.minHalfMoves !== null);
}

function sideQuery(side: Record<Piece, Cell>, nothingElse: boolean): SideMaterialDto {
  const none: CountRangeDto = { min: 0, max: 0 };
  const range = (id: Piece, blank: CountRangeDto | null): CountRangeDto | null => {
    const { min, max } = side[id];
    return min === null || max === null ? blank : { min, max };
  };
  const rest = nothingElse ? none : null;
  // Bishops and knights counted together leave open which of them it is.
  const minor = side.minors.min === null ? rest : null;
  return {
    queens: range("queens", rest),
    rooks: range("rooks", rest),
    bishops: range("bishops", minor),
    knights: range("knights", minor),
    minors: range("minors", null),
    pawns: range("pawns", rest),
  };
}

/** What a piece left blank stands for, as its fields show. */
export function blankMeans(form: MaterialForm, side: Side, id: Piece): "0" | "any" {
  const range = sideQuery({ ...form[side], [id]: { min: null, max: null } }, form.nothingElse)[id];
  return range ? "0" : "any";
}

/** The search the fields ask for; null when no piece is filled in. */
export function materialQuery(form: MaterialForm): MaterialQueryDto | null {
  if (!hasMaterial(form)) return null;
  return {
    white: sideQuery(form.white, form.nothingElse),
    black: sideQuery(form.black, form.nothingElse),
    eitherColor: form.eitherColor,
    fromMove: form.fromMove,
    minHalfMoves: form.minHalfMoves,
    atEnd: form.atEnd,
  };
}

/** The fields filled in as `query` was asked. */
export function materialForm(query: MaterialQueryDto | null): MaterialForm {
  const form = blankMaterial();
  if (!query) return form;
  form.eitherColor = query.eitherColor;
  form.fromMove = query.fromMove;
  form.minHalfMoves = query.minHalfMoves;
  form.atEnd = query.atEnd;
  const fill = (skipNone: boolean) => {
    for (const side of ["white", "black"] as const) {
      for (const { id } of PIECES) {
        const range = query[side][id];
        const blank = !range || (skipNone && range.max === 0);
        form[side][id] = blank ? { min: null, max: null } : { min: range.min, max: range.max };
      }
    }
  };
  // "None" is left blank where that gives the same search back.
  fill(true);
  const again = materialQuery(form);
  const same = PIECES.every(({ id }) =>
    (["white", "black"] as const).every(
      (side) =>
        again?.[side][id]?.min === query[side][id]?.min && again?.[side][id]?.max === query[side][id]?.max,
    ),
  );
  if (!same) {
    form.nothingElse = false;
    fill(false);
  }
  return form;
}
