import type { Format } from "@rupamotion/image";
import type { Output } from "../data/tools.ts";
import { href } from "./base.ts";

export interface Hint {
  text: string;
  href: string;
  label: string;
}

/** A pointer to the better format when a conversion made the file bigger. */
export function hint(
  source: Format | undefined,
  output: Output,
  before: number,
  after: number,
): Hint | null {
  if (after <= before) return null;
  if (source === "jpeg" && output === "png") {
    return {
      text: "Photos stay smaller as JPEG.",
      href: href("/compress-jpeg/"),
      label: "JPEG Compressor",
    };
  }
  if (source === "webp" && (output === "png" || output === "jpeg")) {
    return {
      text: "This image stays smaller as WebP.",
      href: href("/compress-webp/"),
      label: "WebP Compressor",
    };
  }
  if (source === "png" && output === "jpeg") {
    return {
      text: "Graphics stay smaller as PNG.",
      href: href("/compress-png/"),
      label: "PNG Compressor",
    };
  }
  return null;
}
