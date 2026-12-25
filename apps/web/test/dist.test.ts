// Checks the built site. Run `pnpm --filter web build` first; without dist/
// these tests are skipped. A stale build fails, since the pages are compared
// with the Markdown copy.
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { tools } from "../src/data/tools.ts";
import { BASE, ORIGIN, PRIVACY, SOURCE, href } from "../src/lib/base.ts";
import { headersFor } from "./cloudflare.ts";

const dist = new URL("../dist/", import.meta.url);
const root = new URL(`.${BASE}/`, dist);
const skip = !existsSync(dist) && "dist/ does not exist; run the build first";

function page(path: string): string {
  return readFileSync(new URL(`.${path}index.html`, root), "utf8");
}

function decode(text: string): string {
  return text.replace(/&(#x[0-9a-f]+|#\d+|amp|lt|gt|quot|apos);/gi, (_, code: string) => {
    const named: Record<string, string> = { amp: "&", lt: "<", gt: ">", quot: '"', apos: "'" };
    if (code[0] !== "#") return named[code.toLowerCase()]!;
    const hex = code[1] === "x" || code[1] === "X";
    return String.fromCodePoint(Number.parseInt(code.slice(hex ? 2 : 1), hex ? 16 : 10));
  });
}

/** The front matter title and FAQ count of a page's Markdown file. */
function front(slug: string): { title: string; questions: number } {
  const md = readFileSync(new URL(`../src/content/tools/${slug}.md`, import.meta.url), "utf8");
  const lines = md.replace(/\r\n/g, "\n").split("\n");
  const raw = lines
    .find((l) => l.startsWith("title: "))!
    .slice(7)
    .trim();
  const title = raw.startsWith('"') ? (JSON.parse(raw) as string) : raw;
  return { title, questions: lines.filter((l) => l.startsWith("  - q:")).length };
}

type Node = { "@type": string; [key: string]: unknown };

function graph(html: string): Node[] {
  const scripts = [...html.matchAll(/<script type="application\/ld\+json">([\s\S]*?)<\/script>/g)];
  assert.equal(scripts.length, 1, "one JSON-LD script");
  const data = JSON.parse(scripts[0]![1]!) as { "@graph": Node[] };
  return data["@graph"];
}

for (const t of tools) {
  test(`built page ${t.path}`, { skip }, () => {
    const html = page(t.path);
    const { title, questions } = front(t.slug);

    assert.equal(html.match(/<h1[\s>]/g)?.length, 1, "exactly one <h1>");
    const titles = [...html.matchAll(/<title>([^<]*)<\/title>/g)];
    assert.equal(titles.length, 1, "one <title>");
    assert.equal(decode(titles[0]![1]!), title);
    assert.ok(!html.includes(' style="'), "no style attribute");

    for (const [, url] of html.matchAll(/(?:src|href)="(http[^"]*)"/g)) {
      const allowed = url === SOURCE || url === PRIVACY || url!.startsWith(`${ORIGIN}${BASE}/`);
      assert.ok(allowed, `link to another origin: ${url}`);
    }

    const nodes = graph(html);
    const faq = nodes.find((n) => n["@type"] === "FAQPage");
    assert.ok(faq, "FAQPage");
    assert.equal((faq["mainEntity"] as unknown[]).length, questions, "FAQ questions");
    assert.ok(
      nodes.some((n) => n["@type"] === "WebApplication"),
      "WebApplication",
    );

    const canonical = /<link rel="canonical" href="([^"]*)"/.exec(html);
    const ogImage = /<meta property="og:image" content="([^"]*)"/.exec(html);
    const crumbs = nodes.find((n) => n["@type"] === "BreadcrumbList");
    const card = /<meta name="twitter:card" content="([^"]*)"/.exec(html)?.[1];
    assert.equal(card, "summary_large_image", "twitter:card");
    assert.equal(canonical?.[1], ORIGIN + href(t.path), "canonical");
    assert.equal(ogImage?.[1], `${ORIGIN}${BASE}/og/${t.family}.png`, "og:image");
    if (t.slug !== "index") {
      assert.ok(crumbs, "BreadcrumbList");
      const items = crumbs["itemListElement"] as { item: string }[];
      assert.deepEqual(
        items.map((i) => i.item),
        [ORIGIN + href("/"), ORIGIN + href(t.path)],
      );
    }
  });
}

const docs = readdirSync(new URL("../src/content/docs/", import.meta.url))
  .filter((f) => f.endsWith(".md"))
  .map((f) => f.slice(0, -3));

for (const id of docs) {
  test(`built docs page ${id}`, { skip }, () => {
    const path = id === "index" ? "/docs/" : `/docs/${id}/`;
    const html = page(path);
    assert.equal(html.match(/<h1[\s>]/g)?.length, 1, "exactly one <h1>");
    // The CSP blocks inline styles, which a syntax highlighter could add.
    assert.ok(!html.includes(' style="'), "no style attribute");
    assert.ok(graph(html).some((n) => n["@type"] === "TechArticle"));
    const canonical = /<link rel="canonical" href="([^"]*)"/.exec(html)?.[1];
    assert.equal(canonical, ORIGIN + href(path), "canonical");
  });
}

/** The Markdown outside the site that sends readers to it. */
const guides = [
  "README.md",
  "npm/image/README.md",
  "npm/image/package.json",
  "Cargo.toml",
  "CONTRIBUTING.md",
  "docs/README.md",
  "docs/architecture.md",
  "docs/deploying.md",
  "docs/releasing.md",
];

test("links from the repository to the site lead somewhere", { skip }, () => {
  let links = 0;
  for (const file of guides) {
    const text = readFileSync(new URL(`../../../${file}`, import.meta.url), "utf8");
    for (const [link] of text.matchAll(/https:\/\/rupamotion\.com\/image[^\s)"`<>]*/g)) {
      if (link.endsWith("*")) continue; // a route pattern
      const { pathname, hash } = new URL(link);
      const target = new URL(`.${pathname}${pathname.endsWith("/") ? "index.html" : ""}`, dist);
      assert.ok(existsSync(target), `${file}: ${link} does not exist`);
      if (hash) {
        const html = readFileSync(target, "utf8");
        assert.ok(html.includes(`id="${hash.slice(1)}"`), `${file}: ${link}`);
      }
      links += 1;
    }
  }
  assert.ok(links > 10, "found the links");
});

test("every page links to the source and the documentation", { skip }, () => {
  for (const path of [...tools.map((t) => t.path), "/docs/"]) {
    const header = /<header[\s\S]*?<\/header>/.exec(page(path))![0];
    assert.ok(header.includes(`href="${SOURCE}"`), `${path}: GitHub`);
    assert.ok(header.includes(`href="${href("/docs/")}"`), `${path}: Docs`);
  }
});

test("every internal link and anchor leads somewhere", { skip }, () => {
  const files = ["404.html", ...tools.map((t) => `.${t.path}index.html`)];
  for (const id of docs) files.push(id === "index" ? "docs/index.html" : `docs/${id}/index.html`);
  for (const file of files) {
    const from = new URL(file, root);
    const html = readFileSync(from, "utf8");
    for (const [, link] of html.matchAll(/(?:src|href)="([/#][^"]*)"/g)) {
      const [path, anchor] = decode(link!).split("#");
      assert.ok(!path || path.startsWith(`${BASE}/`), `${file}: ${link} is outside ${BASE}`);
      const target = path
        ? new URL(`.${path}${path.endsWith("/") ? "index.html" : ""}`, dist)
        : from;
      assert.ok(existsSync(target), `${file}: ${link} does not exist`);
      if (anchor) {
        assert.ok(readFileSync(target, "utf8").includes(`id="${anchor}"`), `${file}: ${link}`);
      }
    }
  }
});

test("the 404 page is not indexed", { skip }, () => {
  const html = readFileSync(new URL("404.html", root), "utf8");
  assert.ok(html.includes('<meta name="robots" content="noindex">'));
  assert.equal(html.match(/<h1[\s>]/g)?.length, 1, "exactly one <h1>");
  assert.ok(!html.includes(' style="'), "no style attribute");
});

test("the old converter address redirects home", { skip }, () => {
  const redirects = readFileSync(new URL("_redirects", dist), "utf8");
  assert.ok(redirects.includes(`${BASE}/convert/ ${BASE}/ 301`));
});

test("an Open Graph image per family, 1200 by 630", { skip }, () => {
  for (const family of new Set(tools.map((t) => t.family))) {
    const png = readFileSync(new URL(`og/${family}.png`, root));
    assert.equal(png.toString("latin1", 12, 16), "IHDR", `${family}.png is a PNG`);
    assert.deepEqual([png.readUInt32BE(16), png.readUInt32BE(20)], [1200, 630], family);
  }
});

const built = (name: RegExp) =>
  readdirSync(new URL("_astro/", root)).filter((file) => name.test(file));

test("the workers may load only this site's code and WebAssembly", { skip }, () => {
  const rules = readFileSync(new URL("_headers", dist), "utf8");
  const workers = built(/^(convert|zip)-worker.*\.js$/);
  assert.equal(workers.length, 2, "one file per worker");
  for (const worker of workers) {
    const headers = headersFor(rules, `${BASE}/_astro/${worker}`);
    // A comma separates policies, and the browser enforces each of them.
    const policies = headers.get("content-security-policy")!.split(/,\s*/);
    const strict = policies.find((policy) => policy.startsWith("default-src"));
    assert.deepEqual(strict?.split(/;\s*/), [
      "default-src 'none'",
      "script-src 'self' 'wasm-unsafe-eval'",
      `connect-src ${ORIGIN}${BASE}/`,
    ]);
    assert.ok(headers.get("cache-control")?.includes("immutable"));
  }
  const onPage = headersFor(rules, `${BASE}/compress-png/`);
  assert.equal(onPage.get("content-security-policy"), "frame-ancestors 'none'");
});

test("pages can reach only this site's own path, and no frames", { skip }, () => {
  for (const path of [...tools.map((t) => t.path), "/docs/"]) {
    const policy = /http-equiv="content-security-policy" content="([^"]*)"/i.exec(page(path));
    const rules = decode(policy![1]!).split(/;\s*/);
    assert.ok(rules.includes(`connect-src ${ORIGIN}${BASE}/`), `${path}: connect-src`);
    assert.ok(rules.includes("frame-src 'none'"), `${path}: frame-src`);
  }
});

test("each WebAssembly module is built once", { skip }, () => {
  const names = built(/\.wasm$/).map((file) => file.split("_bg")[0]);
  assert.deepEqual(names.toSorted(), ["basic", "jpeg", "png", "webp"]);
});
