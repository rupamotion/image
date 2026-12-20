import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { tools } from "../src/data/tools.ts";

const dir = new URL("../src/content/tools/", import.meta.url);

interface Page {
  slug: string;
  front: Map<string, string>;
  qs: number;
  body: string;
  text: string;
}

/** Reads a scalar front matter value, unquoting it if it is in double quotes. */
function scalar(raw: string): string {
  const v = raw.trim();
  return v.startsWith('"') && v.endsWith('"') ? (JSON.parse(v) as string) : v;
}

function read(file: string): Page {
  const text = readFileSync(new URL(file, dir), "utf8").replace(/\r\n/g, "\n");
  const match = /^---\n([\s\S]*?)\n---\n([\s\S]*)$/.exec(text);
  assert.ok(match, `${file}: front matter`);
  const front = new Map<string, string>();
  let qs = 0;
  for (const line of match[1]!.split("\n")) {
    if (line.startsWith("  - q:")) qs++;
    const top = /^([a-z0-9]+):(?: (.*))?$/.exec(line);
    if (top && top[2] !== undefined) front.set(top[1]!, scalar(top[2]));
  }
  return { slug: file.replace(/\.md$/, ""), front, qs, body: match[2]!, text };
}

function pages(): Page[] {
  assert.ok(existsSync(dir), "src/content/tools exists");
  return readdirSync(dir)
    .filter((f) => f.endsWith(".md"))
    .map(read);
}

test("one Markdown file per tool slug", () => {
  const files = pages()
    .map((p) => p.slug)
    .toSorted();
  assert.deepEqual(files, tools.map((t) => t.slug).toSorted());
});

test("titles and descriptions are unique and short", () => {
  const all = pages();
  const titles = all.map((p) => p.front.get("title"));
  const descriptions = all.map((p) => p.front.get("description"));
  assert.equal(new Set(titles).size, all.length, "unique titles");
  assert.equal(new Set(descriptions).size, all.length, "unique descriptions");
  for (const p of all) {
    const title = p.front.get("title");
    const description = p.front.get("description");
    assert.ok(title && title.length < 60, `${p.slug}: title under 60 (${title?.length})`);
    assert.ok(
      description && description.length < 160,
      `${p.slug}: description under 160 (${description?.length})`,
    );
    assert.ok(p.front.get("h1"), `${p.slug}: h1`);
    assert.ok(p.front.get("lead"), `${p.slug}: lead`);
  }
});

test("each page has at least three questions", () => {
  for (const p of pages()) assert.ok(p.qs >= 3, `${p.slug}: ${p.qs} questions`);
});

test("each body has at least 200 words and a How it works section", () => {
  for (const p of pages()) {
    const words = p.body.split(/\s+/).filter((w) => /\w/.test(w)).length;
    assert.ok(words >= 200, `${p.slug}: ${words} words`);
    assert.ok(p.body.includes("## How it works"), `${p.slug}: How it works`);
  }
});

test("WebP, GIF and AVIF appear only where they are said to be not supported", () => {
  for (const p of pages()) {
    for (const sentence of p.text.split(/[.!?\n]+/)) {
      if (/\b(WebP|GIF|AVIF)\b/i.test(sentence)) {
        assert.match(sentence, /\bnot\b/i, `${p.slug}: "${sentence.trim()}"`);
      }
    }
  }
});
