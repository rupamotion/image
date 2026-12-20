import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const css = readFileSync(new URL("../src/styles/global.css", import.meta.url), "utf8");

function token(name: string): string {
  const match = new RegExp(`--${name}:\\s*(#[0-9A-Fa-f]{6})\\s*;`).exec(css);
  assert.ok(match, `--${name} must be a #RRGGBB token in global.css`);
  return match[1]!;
}

function luminance(hex: string): number {
  const channels = [1, 3, 5].map((i) => {
    const c = parseInt(hex.slice(i, i + 2), 16) / 255;
    return c <= 0.03928 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4;
  });
  return 0.2126 * channels[0]! + 0.7152 * channels[1]! + 0.0722 * channels[2]!;
}

function contrast(a: string, b: string): number {
  const [hi, lo] = [luminance(a), luminance(b)].toSorted((x, y) => y - x);
  return (hi! + 0.05) / (lo! + 0.05);
}

const pairs: [text: string, background: string][] = [
  ["ink", "surface"],
  ["ink", "bg"],
  ["ink", "soft"],
  ["muted", "surface"],
  ["muted", "bg"],
  ["muted", "soft"],
  ["gain", "surface"],
  ["gain", "soft"],
  ["ink", "brand"],
  ["surface", "ink"],
];

for (const [text, background] of pairs) {
  test(`${text} on ${background} is at least 4.5:1`, () => {
    const ratio = contrast(token(text), token(background));
    assert.ok(ratio >= 4.5, `${text} on ${background} is ${ratio.toFixed(2)}:1`);
  });
}

test("the palette is light only", () => {
  assert.ok(!css.includes("prefers-color-scheme"));
});
