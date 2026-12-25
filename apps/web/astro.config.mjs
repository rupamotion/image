import { copyFileSync, rmSync } from "node:fs";
import sitemap from "@astrojs/sitemap";
import svelte from "@astrojs/svelte";
import { defineConfig } from "astro/config";
import { BASE } from "./src/lib/base.ts";

// The public origin, for canonical links and the sitemap. Set it when building
// for production, without the base path, for example SITE=https://example.com.
const site = process.env.SITE || undefined;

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
  site,
  base: BASE,
  outDir: `./dist${BASE}`,
  integrations: [svelte(), cloudflare, ...(site ? [sitemap()] : [])],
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
    // Workers do not get this policy: cloudflare/_headers has theirs.
    // Astro adds hashes for the scripts and styles it inlines.
    csp: {
      directives: [
        "default-src 'self'",
        "img-src 'self' blob: data:",
        "connect-src 'self'",
        "worker-src 'self'",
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
