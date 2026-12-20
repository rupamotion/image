import type { ConvertOptions, Effort, Format } from "@rupamotion/image";
import type { ModeId, Output } from "../data/tools.ts";

/**
 * PNG and WebP are lossy only in lossy mode. JPEG to JPEG can keep its pixels
 * in lossless mode; any other image becomes a JPEG at the chosen quality.
 */
export function encodeOptions(
  output: Output,
  mode: ModeId | undefined,
  source: Format | undefined,
  quality: number,
  effort: Effort,
): ConvertOptions {
  const keepsJpeg = output === "jpeg" && mode === "lossless" && source === "jpeg";
  const lossy =
    output === "jpeg" ? !keepsJpeg : (output === "png" || output === "webp") && mode === "lossy";
  return { from: source, effort, ...(lossy ? { mode: "lossy" as const, quality } : {}) };
}

/**
 * Whether to give back the original file instead of the encoded one: when the
 * format stays the same and the encoded file is not smaller. This keeps the
 * promise that a file is never larger when the format stays the same, for
 * every format. Netpbm is one format here: PBM, PGM, PPM and PAM all detect
 * as "pnm".
 */
export function keepsOriginal(
  source: Format | undefined,
  target: Output,
  encodedLength: number,
  originalLength: number,
): boolean {
  return source === target && encodedLength >= originalLength;
}
