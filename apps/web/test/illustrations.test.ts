import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { FORMAT_NAMES, SOURCE_LABELS, tools } from "../src/data/tools.ts";
import type { Family } from "../src/data/tools.ts";

const dir = new URL("../src/illustrations/", import.meta.url);

/** The `<g id>` layers each family's drawing must have, besides `panel`. */
const LAYERS: Record<Family, string[]> = {
  compress: ["file-heavy", "trail", "file-light", "sparkle"],
  convert: ["file-heavy", "trail", "file-light", "badge-to"],
  pair: ["file-heavy", "trail", "file-light", "badge-to", "badge-from"],
  all: ["file-heavy", "trail", "file-light", "file-light-2", "file-light-3", "sparkle"],
};

function read(slug: string): string {
  return readFileSync(new URL(`${slug}.svg`, dir), "utf8");
}

function ids(svg: string): string[] {
  return [...svg.matchAll(/\sid="([^"]*)"/g)].map((m) => m[1]!);
}

test("one illustration per tool slug, and no others", () => {
  assert.ok(existsSync(dir), "src/illustrations exists");
  const files = readdirSync(dir)
    .filter((f) => f.endsWith(".svg"))
    .map((f) => f.replace(/\.svg$/, ""))
    .toSorted();
  assert.deepEqual(files, tools.map((t) => t.slug).toSorted());
  assert.deepEqual(
    readdirSync(dir).filter((f) => !f.endsWith(".svg")),
    [],
    "only .svg files",
  );
});

test("illustrations share the frame and stay static and self-contained", () => {
  for (const { slug } of tools) {
    const svg = read(slug);
    assert.ok(svg.includes('viewBox="0 0 700 200"'), `${slug}: viewBox`);
    assert.ok(svg.includes('aria-hidden="true"'), `${slug}: aria-hidden`);
    for (const banned of ["style", "var(", "<script", 'href="http']) {
      assert.ok(!svg.includes(banned), `${slug}: contains ${banned}`);
    }
  }
});

test("illustrations have their family's layers, with unique ids", () => {
  for (const { slug, family } of tools) {
    const found = ids(read(slug));
    assert.ok(/<rect id="panel"[^>]*fill="#F2F6FA"/.test(read(slug)), `${slug}: panel`);
    for (const layer of LAYERS[family]) {
      assert.ok(
        new RegExp(`<g id="${layer}"`).test(read(slug)),
        `${slug}: missing <g id="${layer}">`,
      );
    }
    assert.equal(new Set(found).size, found.length, `${slug}: repeated id in ${found.join(", ")}`);
  }
});

/** The text inside `<g id="…">`, up to the group's end (groups do not nest). */
function group(svg: string, id: string): string {
  const match = new RegExp(`<g id="${id}"[\\s\\S]*?</g>`).exec(svg);
  assert.ok(match, `group ${id}`);
  return match[0];
}

test("badges name their formats as text", () => {
  for (const t of tools) {
    if (t.family !== "convert" && t.family !== "pair") continue;
    const svg = read(t.slug);
    const output = t.tool.output;
    assert.notEqual(output, "choose");
    if (output === "choose") continue;
    const to = t.family === "pair" ? SOURCE_LABELS[output] : FORMAT_NAMES[output];
    assert.match(group(svg, "badge-to"), new RegExp(`>${to}</text>`), `${t.slug}: badge-to`);
    if (t.family === "pair") {
      const from = SOURCE_LABELS[t.tool.accept[0]!];
      assert.match(group(svg, "badge-from"), new RegExp(`>${from}</text>`), `${t.slug}: from`);
    }
  }
});

test("text in the drawings names the page font as an attribute", () => {
  for (const { slug } of tools) {
    for (const [tag] of read(slug).matchAll(/<text\b[^>]*>/g)) {
      assert.ok(
        tag.includes('font-family="Schibsted Grotesk Variable, sans-serif"'),
        `${slug}: ${tag}`,
      );
    }
  }
});
