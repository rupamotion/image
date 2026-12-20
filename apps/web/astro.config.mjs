import sitemap from "@astrojs/sitemap";
import svelte from "@astrojs/svelte";
import { defineConfig } from "astro/config";

// The public address, for canonical links and the sitemap. Set it when
// building for production, for example SITE=https://image.example.com.
const site = process.env.SITE || undefined;

export default defineConfig({
  site,
  integrations: [svelte(), ...(site ? [sitemap()] : [])],
  // Every page is plain HTML, served as static files (Cloudflare Workers
  // static assets; see wrangler.jsonc).
  output: "static",
  // No code blocks to highlight; Shiki's inline styles would also break the CSP.
  markdown: { syntaxHighlight: false },
  security: {
    // A strict Content-Security-Policy on every page. The page may load only
    // its own files and cannot send data to any other origin, so "your images
    // never leave your device" is enforced by the browser, not just promised.
    // Astro adds hashes for the scripts and styles it inlines.
    csp: {
      directives: [
        "default-src 'self'",
        "img-src 'self' blob: data:",
        "connect-src 'self'",
        "worker-src 'self' blob:",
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
