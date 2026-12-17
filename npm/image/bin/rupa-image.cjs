#!/usr/bin/env node
// Runs the prebuilt native `rupa-image` binary for this platform. npm installs
// exactly one platform package through optionalDependencies.
"use strict";

const { spawnSync } = require("node:child_process");

// Keep in sync with TARGETS in xtask/src/main.rs (`cargo xtask version` checks it).
const PLATFORMS = {
  "win32 x64": "win32-x64-msvc",
  "win32 arm64": "win32-arm64-msvc",
  "darwin x64": "darwin-x64",
  "darwin arm64": "darwin-arm64",
  "linux x64 glibc": "linux-x64-gnu",
  "linux x64 musl": "linux-x64-musl",
  "linux arm64 glibc": "linux-arm64-gnu",
  "linux arm64 musl": "linux-arm64-musl",
};

function fail(message) {
  console.error(`rupa-image: ${message}`);
  process.exit(1);
}

function isMusl() {
  try {
    if (process.report) process.report.excludeNetwork = true;
    return !process.report?.getReport()?.header?.glibcVersionRuntime;
  } catch {
    return false;
  }
}

function platformKey() {
  const key = `${process.platform} ${process.arch}`;
  if (process.platform !== "linux") return key;
  return `${key} ${isMusl() ? "musl" : "glibc"}`;
}

function findBinary() {
  // For development and for platforms without a prebuilt binary.
  if (process.env.RUPA_IMAGE_BINARY) return process.env.RUPA_IMAGE_BINARY;

  const key = platformKey();
  const suffix = PLATFORMS[key];
  if (!suffix) {
    fail(
      `no prebuilt binary for ${key}. Install from source instead: cargo install rupamotion-image-cli`,
    );
  }
  const pkg = `@rupamotion/image-${suffix}`;
  const exe = process.platform === "win32" ? "rupa-image.exe" : "rupa-image";
  try {
    return require.resolve(`${pkg}/bin/${exe}`);
  } catch {
    fail(
      `${pkg} is not installed. It is an optional dependency of @rupamotion/image; ` +
        "reinstall without --no-optional or --omit=optional.",
    );
  }
}

const result = spawnSync(findBinary(), process.argv.slice(2), {
  stdio: "inherit",
  windowsHide: true,
});
if (result.error) fail(result.error.message);
if (result.signal) {
  process.kill(process.pid, result.signal);
} else {
  process.exitCode = result.status ?? 1;
}
