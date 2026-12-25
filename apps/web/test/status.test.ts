import assert from "node:assert/strict";
import { test } from "node:test";
import { announcement, type Progress, summary } from "../src/lib/status.ts";

const working: Progress = { file: { name: "w.png", size: 10 }, status: "working" };
const done: Progress = {
  file: { name: "d.png", size: 2048 },
  status: "done",
  output: { size: 1024 },
};
const failed = (name: string): Progress => ({
  file: { name, size: 10 },
  status: "error",
  error: "Damaged",
});

test("nothing is announced without files", () => {
  assert.equal(announcement([]), "");
});

test("the text stays the same while a batch runs", () => {
  assert.equal(announcement([working, working]), "Converting 2 images…");
  assert.equal(announcement([done, working]), "Converting 2 images…");
  assert.equal(announcement([working]), "Converting 1 image…");
});

test("the end of a batch gives the savings and names what failed", () => {
  assert.equal(announcement([done]), "Done: 1 image · saved 1.0 KiB.");
  assert.equal(
    announcement([done, failed("a.png")]),
    "Done: 1 image · saved 1.0 KiB. 1 image failed. a.png: Damaged.",
  );
  assert.equal(announcement([failed("a.png")]), "1 image failed. a.png: Damaged.");
});

test("a long list of failures is cut short", () => {
  const text = announcement(["a", "b", "c", "d"].map(failed));
  assert.equal(text, "4 images failed. a: Damaged; b: Damaged; c: Damaged; and more.");
});

test("the summary counts finished files only", () => {
  assert.equal(summary([done, working, failed("a")]), "1 image · saved 1.0 KiB");
});
