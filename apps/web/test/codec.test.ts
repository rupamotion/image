// Drives each page's settings through the real codec: for every page with a
// fixed output, its formats and modes go through encodeOptions() and the
// Node build of @rupamotion/image, and the file that comes back must be in
// the page's output format.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { convert, detectFormat } from "@rupamotion/image";
import { type Output, READ_ORDER, tools } from "../src/data/tools.ts";
import { encodeOptions, keepsOriginal } from "../src/lib/options.ts";

/** A small fixture in each format the pages read. */
const FIXTURES: Record<Output, string> = {
  png: "png-rgb24.png",
  jpeg: "jpeg-420.jpg",
  webp: "webp-lossy.webp",
  bmp: "bmp-pal8.bmp",
  qoi: "qoi-rgb.qoi",
  tga: "tga-bgr24-rle.tga",
  pnm: "pnm-rgb.ppm",
};

function fixture(name: string): Uint8Array {
  return new Uint8Array(readFileSync(new URL(`../../../tests/fixtures/${name}`, import.meta.url)));
}

/** TGA has no signature: check its header, then that the codec reads it back as TGA. */
async function assertTga(bytes: Uint8Array, label: string) {
  assert.equal(await detectFormat(bytes), null, `${label}: TGA has no signature`);
  assert.ok([2, 3, 10, 11].includes(bytes[2]!), `${label}: TGA image type ${bytes[2]}`);
  const png = await convert(bytes, "png", { from: "tga", effort: "fast" });
  assert.equal(await detectFormat(png), "png", `${label}: reads back as TGA`);
}

for (const tool of tools) {
  const output = tool.tool.output;
  if (output === "choose") continue;
  test(`${tool.path} writes ${output}`, async () => {
    const sources = tool.tool.accept.length > 0 ? tool.tool.accept : READ_ORDER;
    const modes = tool.tool.modes.length > 0 ? tool.tool.modes : [undefined];
    const cases = sources.flatMap((source) => modes.map((mode) => ({ source, mode })));
    await Promise.all(
      cases.map(async ({ source, mode }) => {
        const label = `${source} in ${mode ?? "no"} mode`;
        const options = encodeOptions(output, mode, source, 80, "fast");
        const result = await convert(fixture(FIXTURES[source]), output, options);
        if (output === "tga") await assertTga(result, label);
        else assert.equal(await detectFormat(result), output, label);
      }),
    );
  });
}

test("a PBM written again as Netpbm grows, so the original is kept", async () => {
  const pbm = fixture("pnm-mono.pbm");
  assert.equal(await detectFormat(pbm), "pnm");
  const result = await convert(pbm, "pnm", encodeOptions("pnm", undefined, "pnm", 80, "fast"));
  assert.ok(result.length > pbm.length, "PBM becomes a larger PGM");
  assert.equal(keepsOriginal("pnm", "pnm", result.length, pbm.length), true);
});

test("a 1-bit BMP written again grows, so the original is kept", async () => {
  const bmp = fixture("bmp-mono.bmp");
  const result = await convert(bmp, "bmp", encodeOptions("bmp", undefined, "bmp", 80, "fast"));
  assert.ok(result.length > bmp.length, "a 1-bit BMP becomes a larger 8-bit one");
  assert.equal(keepsOriginal("bmp", "bmp", result.length, bmp.length), true);
});
