// What the Replay training tab (TRN-03) says about a guess.
import type { GuessDto } from "./bindings/GuessDto";
import type { HeadersDto } from "./bindings/HeadersDto";
import type { JudgedMoveDto } from "./bindings/JudgedMoveDto";
import type { PvMoveDto } from "./bindings/PvMoveDto";
import type { TrainingScoreDto } from "./bindings/TrainingScoreDto";
import { figurine } from "./format.ts";

/** How the guess's colour reads: from good to bad, or neither. */
export type Tone = "good" | "fair" | "bad" | "none";

type Numbered = { moveNumber: number; white: boolean };

/** `13.♘bd2` or `13…♘b6`. */
export function numbered(at: Numbered, san: string): string {
  return `${at.moveNumber}${at.white ? "." : "…"}${figurine(san)}`;
}

/** A line with move numbers where a reader needs them: `13…♘xb4 14.♕b3 ♘c6`. */
export function lineText(moves: PvMoveDto[]): string {
  return moves.map((m, i) => (m.white || i === 0 ? numbered(m, m.san) : figurine(m.san))).join(" ");
}

export function tone(g: GuessDto): Tone {
  switch (g.verdict) {
    case "game":
    case "good":
      return "good";
    case "inaccurate":
    case "offRepertoire":
      return "fair";
    case "mistake":
    case "blunder":
      return "bad";
    default:
      return "none";
  }
}

/** The sentence about a guess. `repertoire`: its moves are the repertoire's, not a game's. */
export function guessText(g: GuessDto, repertoire = false): string {
  const say = (m: JudgedMoveDto | null) => (m ? numbered(g, m.san) : "");
  const yours = say(g.yours);
  const played = repertoire ? "Your repertoire has" : "The game went";
  switch (g.verdict) {
    case "game": {
      const other = g.best && g.best.uci !== g.yours?.uci ? ` The engine likes ${say(g.best)} too.` : "";
      return repertoire ? `${yours} is in your repertoire.` : `${yours} is the game's move.${other}`;
    }
    case "good":
      return `${yours} is a good move. ${played} ${say(g.game)}.`;
    case "inaccurate":
      return `${yours} is playable, but not best. ${played} ${say(g.game)}.`;
    case "offRepertoire":
      return `${yours} isn't in your repertoire, which has ${say(g.game)}.`;
    case "unjudged":
      return `${played} ${say(g.game)}. There's no engine to judge ${yours}.`;
    case "mistake":
    case "blunder": {
      const what = `${yours} is a ${g.verdict}`;
      return g.refutation.length ? `${what}: ${lineText(g.refutation)}` : `${what}.`;
    }
    case "shown":
      return `${played} ${say(g.game)}.`;
  }
}

/** Points as a share of the most there could be; null before any. */
export function percent(s: TrainingScoreDto): number | null {
  return s.max > 0 ? Math.round((100 * s.points) / s.max) : null;
}

/** The side to guess for by default: the winner's, else White's. */
export function defaultSides(headers: Pick<HeadersDto, "result">): { white: boolean; black: boolean } {
  const black = headers.result === "0-1";
  return { white: !black, black };
}
