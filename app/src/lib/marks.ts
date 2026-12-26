// The marks a game can have (DB-11): one colour, and any of the flags.
import type { MarkDto } from "./bindings/MarkDto";
import type { IconName } from "./icons/lucide";

export type MarkInfo = {
  id: MarkDto;
  /** As `Mark::name` has it in `crates/chess-db/src/marks.rs`. */
  name: string;
  /** Drawn in `--mark-<id>` (app.css), which the row takes on too. */
  color?: boolean;
  /** What stands for a flag. */
  icon?: IconName;
};

export const MARKS: MarkInfo[] = [
  { id: "red", name: "Red", color: true },
  { id: "orange", name: "Orange", color: true },
  { id: "yellow", name: "Yellow", color: true },
  { id: "green", name: "Green", color: true },
  { id: "blue", name: "Blue", color: true },
  { id: "purple", name: "Purple", color: true },
  { id: "favourite", name: "Favourite", icon: "star" },
  { id: "toDo", name: "To do", icon: "clock" },
  { id: "checked", name: "Checked", icon: "check" },
];

/** What is shown of `marks`, in the usual order. */
export function markInfos(marks: MarkDto[]): MarkInfo[] {
  return MARKS.filter((m) => marks.includes(m.id));
}

/** The colour among `marks`, if there's one. */
export function markColor(marks: MarkDto[]): MarkDto | undefined {
  return markInfos(marks).find((m) => m.color)?.id;
}

/** `marks` once `change` is given (a colour in place of the one there) or taken: as the database does it. */
export function changeMarks(marks: MarkDto[], change: MarkDto[], on: boolean): MarkDto[] {
  if (!on) return marks.filter((m) => !change.includes(m));
  const color = markColor(change);
  const kept = color ? marks.filter((m) => m !== markColor(marks)) : marks;
  const given = [...kept, ...change.filter((m) => m === color || !markColor([m]))];
  return markInfos(given).map((m) => m.id);
}
