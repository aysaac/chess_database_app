import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { BOARD_THEME_GROUPS, DEFAULT_BOARD_THEME, knownBoardTheme } from "./boardThemes.ts";

const css = readFileSync(new URL("../board-theme.css", import.meta.url), "utf8");
const ids = BOARD_THEME_GROUPS.flatMap((g) => g.themes.map((t) => t.id));

test("every theme has its colours, as the board image renderer reads them, and every colour its theme", () => {
  const blocks = [...css.matchAll(/^\[data-board-theme="([^"]+)"\] \{([^}]*)\}/gm)];
  assert.deepEqual(blocks.map((b) => b[1]).sort(), [...ids].sort());
  for (const [, id, body] of blocks) {
    assert.match(body, /--board-light-base: #[0-9a-f]{6};/, id);
    assert.match(body, /--board-dark-base: #[0-9a-f]{6};/, id);
  }
});

test("labels are unique within their group", () => {
  for (const g of BOARD_THEME_GROUPS) assert.equal(new Set(g.themes.map((t) => t.label)).size, g.themes.length);
});

test("an unknown theme falls back to the default", () => {
  assert.equal(knownBoardTheme("lichess-brown"), "lichess-brown");
  assert.equal(knownBoardTheme("gone"), DEFAULT_BOARD_THEME);
});
