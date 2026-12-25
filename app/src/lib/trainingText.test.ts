import assert from "node:assert/strict";
import { test } from "node:test";
import type { GuessDto } from "./bindings/GuessDto.ts";
import { defaultSides, guessText, lineText, percent, tone } from "./trainingText.ts";

const move = (san: string, uci: string) => ({ san, uci, eval: null });
const guess = (over: Partial<GuessDto>): GuessDto => ({
  node: 1,
  moveNumber: 13,
  white: true,
  verdict: "good",
  points: 10,
  yours: move("b4", "b2b4"),
  game: move("Nbd2", "b1d2"),
  best: move("Nbd2", "b1d2"),
  refutation: [],
  ...over,
});

test("a guess that isn't the game's names both moves", () => {
  assert.equal(guessText(guess({})), "13.b4 is a good move. The game went 13.♘bd2.");
  assert.equal(guessText(guess({ white: false, verdict: "inaccurate" })).startsWith("13…b4 is playable"), true);
  assert.equal(
    guessText(guess({ verdict: "offRepertoire", game: null, best: null }), true),
    "13.b4 isn't in your repertoire.",
  );
});

test("a mistake shows the answer to it, never the game's move", () => {
  const refutation = [
    { uci: "c6b4", san: "Nxb4", moveNumber: 13, white: false },
    { uci: "d1b3", san: "Qb3", moveNumber: 14, white: true },
    { uci: "b4c6", san: "Nc6", moveNumber: 14, white: false },
  ];
  const g = guess({ verdict: "mistake", refutation, game: null, best: null });
  assert.equal(guessText(g), "13.b4 is a mistake: 13…♘xb4 14.♕b3 ♘c6");
  assert.equal(tone(g), "bad");
  assert.equal(lineText([]), "");
});

test("the game's move, with the engine's when it differs", () => {
  const yours = move("Nbd2", "b1d2");
  assert.equal(guessText(guess({ verdict: "game", yours })), "13.♘bd2 is the game's move.");
  const g = guess({ verdict: "game", yours, best: move("Rc1", "a1c1") });
  assert.equal(guessText(g), "13.♘bd2 is the game's move. The engine likes 13.♖c1 too.");
});

test("score and sides", () => {
  const score = { points: 25, max: 40, moves: 4, found: 2, tacticalFound: 0, tactical: 0, losing: 0 };
  assert.equal(percent(score), 63);
  assert.equal(percent({ ...score, max: 0 }), null);
  assert.deepEqual(defaultSides({ result: "0-1" }), { white: false, black: true });
  assert.deepEqual(defaultSides({ result: "1/2-1/2" }), { white: true, black: false });
});
