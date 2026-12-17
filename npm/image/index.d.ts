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

/** A known format and what this build can do with it. */
export interface FormatInfo {
  id: Format;
  /** Human-readable name, such as "JPEG XL". */
  name: string;
  mime: string;
  /** File extensions without the dot; the first is preferred. */
  extensions: string[];
  /** Whether images in this format can be read. */
  decode: boolean;
  /** Whether images can be written in this format. */
  encode: boolean;
}

export interface ConvertOptions {
  /**
   * Source format, when it cannot be detected from the bytes. TGA has no
   * signature, so it always needs this.
   */
  from?: Format;
}

/**
 * Converts an encoded image to another format and resolves to the new file's bytes.
 * Rejects with an Error when a format is unsupported or the image is damaged.
 * Runs locally; the bytes never leave the device.
 */
export function convert(
  bytes: ImageInput,
  to: Format,
  options?: ConvertOptions,
): Promise<Uint8Array<ArrayBuffer>>;

/**
 * Detects the format of an encoded image from its first bytes.
 * Resolves to `null` when the bytes match no known format.
 */
export function detectFormat(bytes: ImageInput): Promise<Format | null>;

/** Every known format, with what this build can read and write. */
export function formats(): Promise<FormatInfo[]>;

/** Version of the Rust core inside the WebAssembly module. */
export function version(): Promise<string>;
