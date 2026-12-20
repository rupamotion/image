import assert from "node:assert/strict";
import { test } from "node:test";
import { formats } from "@rupamotion/image";
import {
  FORMAT_NAMES,
  READ_ORDER,
  modesFor,
  related,
  toolBySlug,
  tools,
} from "../src/data/tools.ts";

const slugs = (list: { slug: string }[]) => list.map((t) => t.slug);

test("slugs are unique and paths follow the slug", () => {
  assert.equal(new Set(slugs(tools)).size, tools.length);
  for (const t of tools) {
    assert.equal(t.path, t.slug === "index" ? "/" : `/${t.slug}/`);
  }
  assert.equal(toolBySlug("index").path, "/");
  assert.throws(() => toolBySlug("nope"), /unknown tool nope/);
});

test("tools keep the table order", () => {
  assert.deepEqual(slugs(tools), [
    "index",
    "compress-png",
    "lossy-png",
    "compress-jpeg",
    "compress-webp",
    "convert-to-webp",
    "convert-to-bmp",
    "convert-to-qoi",
    "convert-to-tga",
    "convert-to-netpbm",
    "jpg-to-png",
    "bmp-to-png",
    "tga-to-png",
    "qoi-to-png",
    "png-to-jpg",
    "bmp-to-jpg",
    "png-to-bmp",
    "png-to-qoi",
    "png-to-webp",
    "jpg-to-webp",
    "webp-to-png",
    "webp-to-jpg",
  ]);
});

test("outputs and accept values are known formats", () => {
  for (const t of tools) {
    if (t.tool.output !== "choose") assert.ok(t.tool.output in FORMAT_NAMES, t.slug);
    for (const a of t.tool.accept) assert.ok(a in FORMAT_NAMES, t.slug);
  }
});

test("format tables match what the codec reports", async () => {
  const both = (await formats())
    .filter((f) => f.decode && f.encode)
    .map((f) => f.id)
    .toSorted();
  assert.deepEqual(Object.keys(FORMAT_NAMES).toSorted(), both);
  assert.deepEqual([...READ_ORDER].toSorted(), both);
});

test("modes are allowed for the output; effort only for png, webp or choose", () => {
  for (const t of tools) {
    const { output, modes, effort } = t.tool;
    if (output !== "choose") {
      for (const m of modes) assert.ok(modesFor(output).includes(m), t.slug);
    }
    if (effort) assert.ok(output === "png" || output === "webp" || output === "choose", t.slug);
  }
});

test("related puts same-output tools first, then same source", () => {
  const list = related(toolBySlug("jpg-to-png"));
  assert.equal(list.length, 6);
  assert.deepEqual(slugs(list), [
    "compress-png",
    "lossy-png",
    "bmp-to-png",
    "tga-to-png",
    "qoi-to-png",
    "webp-to-png",
  ]);
  const toWebp = related(toolBySlug("png-to-webp"));
  assert.deepEqual(slugs(toWebp).slice(0, 3), ["compress-webp", "convert-to-webp", "jpg-to-webp"]);
  assert.ok(!slugs(list).includes("jpg-to-png"));
  assert.ok(!slugs(list).includes("index"));
});

test("related for the index lists every other tool", () => {
  assert.equal(related(toolBySlug("index")).length, tools.length - 1);
});
