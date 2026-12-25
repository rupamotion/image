export type Output = "png" | "jpeg" | "webp" | "bmp" | "qoi" | "pnm" | "tga";
export type ModeId = "lossless" | "lossy";
export type Family = "all" | "compress" | "convert" | "pair";

export interface ToolConfig {
  /** "choose" only on the index. */
  output: Output | "choose";
  /** First is the default; [] means no mode control. Ignored when output is "choose". */
  modes: ModeId[];
  /** Show the effort control (PNG and WebP output). */
  effort: boolean;
  /** Formats named first in the drop zone; [] means the default order. */
  accept: Output[];
}

export interface ToolEntry {
  /** "index" for "/", else the URL segment. */
  slug: string;
  /** "/" or "/<slug>/", without the site's base path: link to `href(path)`. */
  path: string;
  name: string;
  /** One line for grids and menus. */
  blurb: string;
  family: Family;
  tool: ToolConfig;
}

export const FORMAT_NAMES: Record<Output, string> = {
  png: "PNG",
  jpeg: "JPEG",
  webp: "WebP",
  bmp: "BMP",
  qoi: "QOI",
  pnm: "Netpbm",
  tga: "TGA",
};

export const SOURCE_LABELS: Record<Output, string> = { ...FORMAT_NAMES, jpeg: "JPG" };

export const READ_ORDER: Output[] = ["png", "jpeg", "webp", "bmp", "qoi", "tga", "pnm"];

function make(
  slug: string,
  name: string,
  blurb: string,
  family: Family,
  tool: ToolConfig,
): ToolEntry {
  return { slug, path: slug === "index" ? "/" : `/${slug}/`, name, blurb, family, tool };
}

export const tools: ToolEntry[] = [
  make("index", "All tools", "Compress or convert an image, right in your browser.", "all", {
    output: "choose",
    modes: [],
    effort: true,
    accept: [],
  }),
  make(
    "compress-png",
    "PNG Compressor",
    "Make PNG files smaller, with or without loss.",
    "compress",
    {
      output: "png",
      modes: ["lossless", "lossy"],
      effort: true,
      accept: [],
    },
  ),
  make("lossy-png", "Lossy PNG", "Shrink PNG files much further by reducing colors.", "compress", {
    output: "png",
    modes: ["lossy"],
    effort: true,
    accept: [],
  }),
  make(
    "compress-jpeg",
    "JPEG Compressor",
    "Make JPEG files smaller at the same quality.",
    "compress",
    {
      output: "jpeg",
      modes: ["lossy", "lossless"],
      effort: false,
      accept: ["jpeg"],
    },
  ),
  make(
    "compress-webp",
    "WebP Compressor",
    "Make WebP images smaller, with or without loss.",
    "compress",
    {
      output: "webp",
      modes: ["lossy", "lossless"],
      effort: true,
      accept: ["webp"],
    },
  ),
  make(
    "convert-to-webp",
    "Convert to WebP",
    "Turn any supported image into a smaller WebP file.",
    "convert",
    {
      output: "webp",
      modes: ["lossy", "lossless"],
      effort: true,
      accept: [],
    },
  ),
  make("convert-to-bmp", "Convert to BMP", "Turn any supported image into a BMP file.", "convert", {
    output: "bmp",
    modes: [],
    effort: false,
    accept: [],
  }),
  make("convert-to-qoi", "Convert to QOI", "Turn any supported image into a QOI file.", "convert", {
    output: "qoi",
    modes: [],
    effort: false,
    accept: [],
  }),
  make("convert-to-tga", "Convert to TGA", "Turn any supported image into a TGA file.", "convert", {
    output: "tga",
    modes: [],
    effort: false,
    accept: [],
  }),
  make(
    "convert-to-netpbm",
    "Convert to Netpbm",
    "Turn any supported image into a Netpbm file.",
    "convert",
    {
      output: "pnm",
      modes: [],
      effort: false,
      accept: [],
    },
  ),
  pair("jpeg", "png", ["lossless"], true),
  pair("bmp", "png", ["lossless"], true),
  pair("tga", "png", ["lossless"], true),
  pair("qoi", "png", ["lossless"], true),
  pair("png", "jpeg", ["lossy"], false),
  pair("bmp", "jpeg", ["lossy"], false),
  pair("png", "bmp", [], false),
  pair("png", "qoi", [], false),
  pair("png", "webp", ["lossless", "lossy"], true),
  pair("jpeg", "webp", ["lossy", "lossless"], true),
  pair("webp", "png", ["lossless"], true),
  pair("webp", "jpeg", ["lossy"], false),
];

function pair(source: Output, output: Output, modes: ModeId[], effort: boolean): ToolEntry {
  const from = SOURCE_LABELS[source];
  const to = SOURCE_LABELS[output];
  return make(
    `${from.toLowerCase()}-to-${to.toLowerCase()}`,
    `${from} to ${to}`,
    `Turn a ${from} image into a ${to} file.`,
    "pair",
    { output, modes, effort, accept: [source] },
  );
}

export function modesFor(output: Output): ModeId[] {
  if (output === "png") return ["lossless", "lossy"];
  if (output === "jpeg") return ["lossy", "lossless"];
  if (output === "webp") return ["lossy", "lossless"];
  return [];
}

export function toolBySlug(slug: string): ToolEntry {
  const found = tools.find((t) => t.slug === slug);
  if (!found) throw new Error(`unknown tool ${slug}`);
  return found;
}

export function related(self: ToolEntry, count = 6): ToolEntry[] {
  const others = tools.filter((t) => t.slug !== self.slug && t.slug !== "index");
  if (self.slug === "index") return others;
  const out = self.tool.output;
  const key = self.tool.accept[0];
  const first = others.filter((t) => t.tool.output === out);
  const rest = others.filter((t) => !first.includes(t));
  const second = rest.filter((t) => {
    const a = t.tool.accept[0];
    return a !== undefined && (a === key || (out !== "choose" && a === out));
  });
  const third = rest.filter((t) => !second.includes(t));
  return [...first, ...second, ...third].slice(0, count);
}
