/** Identifier of a known image format. */
export type Format =
  | "png"
  | "jpeg"
  | "webp"
  | "gif"
  | "bmp"
  | "qoi"
  | "pnm"
  | "ico"
  | "tga"
  | "tiff"
  | "avif"
  | "heif"
  | "jxl";

/** Encoded image bytes. */
export type ImageInput = Uint8Array | ArrayBuffer | ArrayBufferView;

/**
 * Detects the format of an encoded image from its first bytes.
 * Resolves to `null` when the bytes match no known format.
 * Runs locally; the bytes never leave the device.
 */
export function detectFormat(bytes: ImageInput): Promise<Format | null>;

/** Version of the Rust core inside the WebAssembly module. */
export function version(): Promise<string>;
