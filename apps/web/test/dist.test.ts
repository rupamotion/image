// Checks the built site. Run `pnpm --filter web build` first; without dist/
// these tests are skipped. Set SITE to the value the build used, and leave it
// unset for a build made without SITE. A stale build fails, since the pages
// are compared with the Markdown copy.
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { test } from "node:test";
import { tools } from "../src/data/tools.ts";

const dist = new URL("../dist/", import.meta.url);
const skip = !existsSync(dist) && "dist/ does not exist; run the build first";
const site = process.env.SITE ? new URL(process.env.SITE).href.replace(/\/$/, "") : undefined;
const SOURCE = "https://github.com/rupamotion/image";

function page(path: string): string {
  return readFileSync(new URL(`.${path}index.html`, dist), "utf8");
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
      const allowed = url === SOURCE || (site !== undefined && url!.startsWith(`${site}/`));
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
    assert.equal(card, ogImage ? "summary_large_image" : "summary", "twitter:card");
    if (site) {
      assert.equal(canonical?.[1], `${site}${t.path}`, "canonical");
      assert.equal(ogImage?.[1], `${site}/og/${t.family}.png`, "og:image");
      if (t.slug !== "index") {
        assert.ok(crumbs, "BreadcrumbList");
        const items = crumbs["itemListElement"] as { item: string }[];
        assert.deepEqual(
          items.map((i) => i.item),
          [`${site}/`, `${site}${t.path}`],
        );
      }
    } else {
      assert.equal(canonical, null, "no canonical without SITE");
      assert.equal(ogImage, null, "no og:image without SITE");
      assert.equal(crumbs, undefined, "no breadcrumbs without SITE");
    }
  });
}

test("the 404 page is not indexed", { skip }, () => {
  const html = readFileSync(new URL("404.html", dist), "utf8");
  assert.ok(html.includes('<meta name="robots" content="noindex">'));
  assert.equal(html.match(/<h1[\s>]/g)?.length, 1, "exactly one <h1>");
  assert.ok(!html.includes(' style="'), "no style attribute");
});

test("the old converter address redirects home", { skip }, () => {
  const redirects = readFileSync(new URL("_redirects", dist), "utf8");
  assert.ok(redirects.includes("/convert/ / 301"));
});

test("an Open Graph image per family, 1200 by 630", { skip }, () => {
  for (const family of new Set(tools.map((t) => t.family))) {
    const png = readFileSync(new URL(`og/${family}.png`, dist));
    assert.equal(png.toString("latin1", 12, 16), "IHDR", `${family}.png is a PNG`);
    assert.deepEqual([png.readUInt32BE(16), png.readUInt32BE(20)], [1200, 630], family);
  }
});
