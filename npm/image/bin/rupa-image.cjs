#!/usr/bin/env node
// Runs the prebuilt native `rupa-image` binary for this platform. npm installs
// it as one of the platform packages in optionalDependencies.
"use strict";

const { spawn } = require("node:child_process");
const { constants } = require("node:os");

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

/**
 * Exit code when the binary is missing or cannot start, as shells use for a
 * command they cannot find. `rupa-image` itself exits with 0, 1 or 2.
 */
const EXIT_NO_BINARY = 127;

function fail(message) {
  console.error(`rupa-image: ${message}`);
  process.exit(EXIT_NO_BINARY);
}

function isMusl() {
  try {
    if (process.report) process.report.excludeNetwork = true;
    return !process.report?.getReport()?.header?.glibcVersionRuntime;
  } catch {
    return false;
  }
}

/** Keys into PLATFORMS, the likeliest first. */
function platformKeys() {
  const key = `${process.platform} ${process.arch}`;
  if (process.platform !== "linux") return [key];
  // Detection can be wrong, but npm installs the package that fits. So when
  // only the other one is there, that is the one to run.
  const libcs = isMusl() ? ["musl", "glibc"] : ["glibc", "musl"];
  return libcs.map((libc) => `${key} ${libc}`);
}

function findBinary() {
  // For development and for platforms without a prebuilt binary.
  if (process.env.RUPA_IMAGE_BINARY) return process.env.RUPA_IMAGE_BINARY;

  const keys = platformKeys();
  const packages = keys
    .filter((key) => Object.hasOwn(PLATFORMS, key))
    .map((key) => `@rupamotion/image-${PLATFORMS[key]}`);
  if (packages.length === 0) {
    fail(
      `no prebuilt binary for ${keys[0]}. Install from source instead: cargo install rupamotion-image-cli`,
    );
  }
  const exe = process.platform === "win32" ? "rupa-image.exe" : "rupa-image";
  for (const name of packages) {
    try {
      return require.resolve(`${name}/bin/${exe}`);
    } catch {
      // Not installed: try the next one.
    }
  }
  fail(
    `${packages[0]} is not installed. It is an optional dependency of @rupamotion/image; ` +
      "reinstall without --no-optional or --omit=optional.",
  );
}

const binary = findBinary();
const child = spawn(binary, process.argv.slice(2), { stdio: "inherit", windowsHide: true });

// Signals sent to this process are meant for the binary. Its exit then ends
// this process too, so nothing keeps running unseen. On Windows, Ctrl+C reaches
// the binary by itself, and `kill` would end it at once: only wait.
const SIGNALS = ["SIGINT", "SIGTERM", "SIGHUP"];
const forward = (signal) => {
  if (process.platform !== "win32") child.kill(signal);
};
for (const signal of SIGNALS) process.on(signal, forward);

child.on("error", (error) => fail(`cannot run ${binary}: ${error.message}`));
child.on("exit", (code, signal) => {
  for (const name of SIGNALS) process.off(name, forward);
  // Shells report a program that a signal ended as 128 plus the signal's
  // number. Ending the same way gives them the same result; the exit code is
  // for systems where that does not work.
  process.exitCode = signal ? 128 + (constants.signals[signal] ?? 0) : (code ?? EXIT_NO_BINARY);
  if (signal) process.kill(process.pid, signal);
});
