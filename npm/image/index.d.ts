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
  /** Whether files in this format can be made smaller without changing pixels. */
  optimize: boolean;
}

/** How hard to search for a small file. */
export type Effort = "fast" | "default" | "max";

export interface ConvertOptions {
  /**
   * Source format, when it cannot be detected from the bytes. TGA has no
   * signature, so it always needs this.
   */
  from?: Format;
  /** How hard to search for a small file (PNG, JPEG, WebP). Defaults to `"default"`. */
  effort?: Effort;
  /**
   * `"lossless"` (the default) or `"lossy"`, for PNG and WebP output; JPEG is
   * always lossy. See {@link Mode}.
   */
  mode?: Mode;
  /**
   * Lossy quality from 0 to 100; implies `mode: "lossy"`. Defaults to 80.
   * For JPEG output, the usual JPEG quality; for WebP, the quality cwebp
   * would give at that number.
   */
  quality?: number;
}

export interface OptimizeOptions {
  /** How hard to search for a small file. Defaults to `"default"`. */
  effort?: Effort;
  /** Keep text, time and Exif metadata. Color profiles are always kept. */
  keepMetadata?: boolean;
  /** `"lossless"` (the default) or `"lossy"`. See {@link Mode}. */
  mode?: Mode;
  /**
   * Lossy quality from 0 to 100; implies `mode: "lossy"`. Defaults to 80.
   * JPEG and WebP are encoded again at this quality.
   */
  quality?: number;
}

/**
 * How to compress. `"lossless"` keeps every pixel. `"lossy"` reduces a PNG to
 * at most 256 colors with dithering when the result stays at `quality`
 * (80 matches what most people cannot tell apart; 100 keeps photographs
 * lossless), often three times smaller, and encodes a JPEG or a WebP again
 * at `quality`; a WebP written lossy stays lossy.
 */
export type Mode = "lossless" | "lossy";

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
 * Makes a file smaller: PNG, JPEG and lossless WebP without changing a single
 * pixel by default (a lossy WebP keeps its image data and loses metadata), or
 * much smaller with `mode: "lossy"`. Resolves to the input unchanged when it
 * cannot be made smaller. Color profiles, gamma and resolution are kept; text, time and
 * Exif metadata only with `keepMetadata`.
 */
export function optimize(
  bytes: ImageInput,
  options?: OptimizeOptions,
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
