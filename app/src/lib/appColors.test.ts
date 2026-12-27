import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { APP_COLORS, DEFAULT_APP_COLORS, knownAppColors } from "./appColors.ts";

const css = readFileSync(new URL("../app-colors.css", import.meta.url), "utf8");
const sets = new Map(
  [...css.matchAll(/^\[data-app-colors="([^"]+)"\] \{([^}]*)\}/gm)].map(([, id, body]) => [
    id,
    new Map([...body.matchAll(/--([a-z-]+): (#[0-9a-f]{6});/g)].map((m) => [m[1], m[2]])),
  ]),
);

const NAMES = ["paper", "panel", "ink", "ink-soft", "rule", "felt", "felt-soft", "brass", "brass-soft", "danger"];

function luminance(hex: string): number {
  const [r, g, b] = [1, 3, 5].map((i) => {
    const v = parseInt(hex.slice(i, i + 2), 16) / 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrast(a: string, b: string): number {
  const [dark, light] = [luminance(a), luminance(b)].sort((x, y) => x - y);
  return (light + 0.05) / (dark + 0.05);
}

test("every choice has its colours, light and dark, and every set its choice", () => {
  assert.deepEqual([...sets.keys()].sort(), APP_COLORS.map((c) => c.id).sort());
  const expected = NAMES.flatMap((n) => [`${n}-light`, `${n}-dark`]).sort();
  for (const [id, colors] of sets) assert.deepEqual([...colors.keys()].sort(), expected, id);
});

test("text and accents are readable in every set, light and dark", () => {
  const least: [string, string, number][] = [
    ["ink", "paper", 7],
    ["ink", "panel", 7],
    ["ink", "felt-soft", 7],
    ["ink", "brass-soft", 7],
    ["ink-soft", "paper", 4.5],
    ["ink-soft", "panel", 4.5],
    ["felt", "paper", 4.5],
    ["felt", "panel", 4.5],
    ["danger", "paper", 4.5],
    ["brass", "paper", 4],
  ];
  for (const [id, colors] of sets) {
    for (const mode of ["light", "dark"]) {
      for (const [text, on, min] of least) {
        const ratio = contrast(colors.get(`${text}-${mode}`)!, colors.get(`${on}-${mode}`)!);
        assert.ok(ratio >= min, `${id} ${mode}: ${text} on ${on} is ${ratio.toFixed(2)}, under ${min}`);
      }
    }
  }
});

test("unknown colours fall back to the default", () => {
  assert.equal(knownAppColors("ocean"), "ocean");
  assert.equal(knownAppColors("gone"), DEFAULT_APP_COLORS);
});
