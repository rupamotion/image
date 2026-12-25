import { copyFileSync, rmSync } from "node:fs";
import sitemap from "@astrojs/sitemap";
import svelte from "@astrojs/svelte";
import { defineConfig } from "astro/config";
import { BASE, ORIGIN } from "./src/lib/base.ts";

/**
 * Cloudflare serves files by their full path, so the site is built into
 * `dist/image` and `dist` is uploaded, with Cloudflare's own files at its root.
 */
const cloudflare = {
  name: "cloudflare-layout",
  hooks: {
    "astro:build:start": () => rmSync("dist", { recursive: true, force: true }),
    "astro:build:done": () => {
      for (const file of ["_headers", "_redirects"]) {
        copyFileSync(`cloudflare/${file}`, `dist/${file}`);
      }
    },
  },
};

export default defineConfig({
  site: ORIGIN,
  base: BASE,
  outDir: `./dist${BASE}`,
  integrations: [svelte(), cloudflare, sitemap()],
  // Every page is plain HTML, served as static files (Cloudflare Workers
  // static assets; see wrangler.jsonc).
  output: "static",
  // Prism marks code with classes (colors in styles/code.css). Shiki's inline
  // styles would break the CSP.
  markdown: { syntaxHighlight: "prism" },
  security: {
    // A strict Content-Security-Policy on every page. The page may load only
    // its own files and cannot send data to any other origin, so "your images
    // never leave your device" is enforced by the browser, not just promised.
    // Accounts of the Rupamotion Studio live on the same domain, so requests
    // are limited to this site's own path, and frames are off: code on these
    // pages could otherwise act for a signed-in visitor. A build therefore
    // only works at its public address, or through test/serve.ts.
    // Workers do not get this policy: cloudflare/_headers has theirs.
    // Astro adds hashes for the scripts and styles it inlines.
    csp: {
      directives: [
        "default-src 'self'",
        "img-src 'self' blob: data:",
        `connect-src ${ORIGIN}${BASE}/`,
        "worker-src 'self'",
        "frame-src 'none'",
        "object-src 'none'",
        "base-uri 'none'",
        "form-action 'none'",
      ],
      scriptDirective: { resources: ["'self'", "'wasm-unsafe-eval'"] },
      styleDirective: { resources: ["'self'"] },
    },
  },
  vite: {
    // Pre-bundling would move the package away from its .wasm file.
    optimizeDeps: { exclude: ["@rupamotion/image"] },
    build: { target: "es2022" },
    // The converter worker loads each codec module on demand, which needs ES modules.
    worker: { format: "es" },
  },
});
