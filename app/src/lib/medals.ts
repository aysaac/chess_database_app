// The medals a game can have (GAME-11): ChessBase's sixteen, in its order.
import type { MedalDto } from "./bindings/MedalDto";

export type MedalInfo = {
  id: MedalDto;
  /** As `Medal::name` has it in `crates/chess-db/src/medals.rs` (and the PGN tag). */
  name: string;
  /** What its mark in the game list says. */
  short: string;
  blunder?: boolean;
};

export const MEDALS: MedalInfo[] = [
  { id: "bestGame", name: "Best game", short: "Be" },
  { id: "decidedTournament", name: "Decided tournament", short: "To" },
  { id: "modelGame", name: "Model game", short: "Mo" },
  { id: "novelty", name: "Novelty", short: "No" },
  { id: "pawnStructure", name: "Pawn structure", short: "Pa" },
  { id: "strategy", name: "Strategy", short: "St" },
  { id: "tactics", name: "Tactics", short: "Ta" },
  { id: "withAttack", name: "With attack", short: "At" },
  { id: "defence", name: "Defence", short: "De" },
  { id: "sacrifice", name: "Sacrifice", short: "Sa" },
  { id: "material", name: "Material", short: "Ma" },
  { id: "piecePlay", name: "Piece play", short: "Pi" },
  { id: "endgame", name: "Endgame", short: "En" },
  { id: "tacticalBlunder", name: "Tactical blunder", short: "T?", blunder: true },
  { id: "strategicalBlunder", name: "Strategical blunder", short: "S?", blunder: true },
  { id: "userDefined", name: "User-defined", short: "Us" },
];

/** What is shown of `medals`, in the usual order. */
export function medalInfos(medals: MedalDto[]): MedalInfo[] {
  return MEDALS.filter((m) => medals.includes(m.id));
}

/**
 * The marks that fit in a list cell: up to `max`, the last of them a `+n`
 * for the ones left out.
 */
export function medalMarks(medals: MedalDto[], max = 3): { shown: MedalInfo[]; more: number } {
  const all = medalInfos(medals);
  if (all.length <= max) return { shown: all, more: 0 };
  return { shown: all.slice(0, max - 1), more: all.length - (max - 1) };
}
