import assert from "node:assert/strict";
import { test } from "node:test";
import { tools } from "../src/data/tools.ts";
import { href } from "../src/lib/base.ts";
import { change, formatSize, stem, total } from "../src/lib/format.ts";
import { hint } from "../src/lib/hint.ts";
import { encodeOptions, keepsOriginal } from "../src/lib/options.ts";

test("encodeOptions keeps a JPEG source lossless", () => {
  assert.deepEqual(encodeOptions("jpeg", "lossless", "jpeg", 80, "default"), {
    from: "jpeg",
    effort: "default",
  });
});

test("encodeOptions makes other sources lossy JPEG", () => {
  const options = encodeOptions("jpeg", "lossless", "png", 70, "default");
  assert.equal(options.mode, "lossy");
  assert.equal(options.quality, 70);
});

test("encodeOptions passes lossy PNG options", () => {
  assert.deepEqual(encodeOptions("png", "lossy", "bmp", 60, "max"), {
    from: "bmp",
    effort: "max",
    mode: "lossy",
    quality: 60,
  });
});

test("encodeOptions adds no mode for other outputs", () => {
  assert.equal("mode" in encodeOptions("bmp", undefined, "png", 80, "default"), false);
  assert.equal("mode" in encodeOptions("png", "lossless", "png", 80, "default"), false);
});

test("hint suggests the smaller format", () => {
  assert.deepEqual(hint("jpeg", "png", 100, 316), {
    text: "Photos stay smaller as JPEG.",
    href: "/image/compress-jpeg/",
    label: "JPEG Compressor",
  });
  assert.equal(hint("png", "jpeg", 1, 9)?.href, "/image/compress-png/");
});

test("hint is null otherwise", () => {
  assert.equal(hint("jpeg", "png", 316, 100), null);
  assert.equal(hint("png", "bmp", 1, 9), null);
  assert.equal(hint("jpeg", "jpeg", 1, 9), null);
  assert.equal(hint(undefined, "png", 1, 9), null);
});

test("every hint links to a real tool page", () => {
  const paths = new Set(tools.map((tool) => href(tool.path)));
  for (const [source, output] of [
    ["jpeg", "png"],
    ["png", "jpeg"],
  ] as const) {
    const found = hint(source, output, 1, 2);
    assert.ok(found && paths.has(found.href));
  }
});

test("change", () => {
  assert.equal(change(100, 316), "+216%");
  assert.equal(change(100, 46), "-54%");
  assert.equal(change(0, 5), "");
  assert.equal(change(1000, 1001), "0%");
  assert.equal(change(1000, 999), "0%");
});

test("total", () => {
  assert.equal(total(3_000_000, 1_600_000), "saved 1.3 MiB");
  assert.equal(total(1, 2), "1 B larger");
  assert.equal(total(5, 5), "no change");
});

test("formatSize", () => {
  assert.equal(formatSize(1023), "1023 B");
  assert.equal(formatSize(1536), "1.5 KiB");
  assert.equal(formatSize(1024 * 1024), "1.0 MiB");
});

test("stem", () => {
  assert.equal(stem("a.b.png"), "a.b");
  assert.equal(stem(".env"), ".env");
  assert.equal(stem("plain"), "plain");
});

test("keepsOriginal keeps a same-format file that did not get smaller", () => {
  for (const format of ["png", "jpeg", "bmp", "qoi", "tga", "pnm"] as const) {
    assert.equal(keepsOriginal(format, format, 120, 100), true, `${format} larger`);
    assert.equal(keepsOriginal(format, format, 100, 100), true, `${format} equal`);
    assert.equal(keepsOriginal(format, format, 99, 100), false, `${format} smaller`);
  }
});

test("keepsOriginal never keeps a file in another format", () => {
  assert.equal(keepsOriginal("jpeg", "png", 500, 100), false);
  assert.equal(keepsOriginal("bmp", "pnm", 500, 100), false);
  assert.equal(keepsOriginal(undefined, "bmp", 500, 100), false);
});
