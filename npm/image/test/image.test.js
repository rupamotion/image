import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

// Self-reference through package.json "exports", like a real consumer.
import { detectFormat, version } from "@rupamotion/image";

const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a]);

test("detects formats from bytes", async () => {
  assert.equal(await detectFormat(PNG), "png");
  assert.equal(await detectFormat(PNG.buffer), "png");
  assert.equal(await detectFormat(new Uint8Array([1, 2, 3])), null);
});

test("rejects non-byte input", async () => {
  await assert.rejects(detectFormat("not bytes"), TypeError);
});

test("reports the core version", async () => {
  assert.match(await version(), /^\d+\.\d+\.\d+/);
});

const exe = process.platform === "win32" ? "rupa-image.exe" : "rupa-image";
const binary = fileURLToPath(new URL(`../../../target/debug/${exe}`, import.meta.url));
const shim = fileURLToPath(new URL("../bin/rupa-image.cjs", import.meta.url));

/** Runs the launcher against the locally built CLI. */
const runShim = (...args) =>
  spawnSync(process.execPath, [shim, ...args], {
    env: { ...process.env, RUPA_IMAGE_BINARY: binary },
    encoding: "utf8",
  });

test(
  "shim forwards arguments and exit code",
  { skip: !existsSync(binary) && "build the CLI first" },
  () => {
    const ok = runShim("--version");
    assert.equal(ok.status, 0, ok.stderr);
    assert.match(ok.stdout, /^rupa-image \d+\.\d+\.\d+/);

    const usage = runShim("explode");
    assert.equal(usage.status, 2);
  },
);
