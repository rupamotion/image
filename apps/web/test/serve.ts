// Serves dist/ with the headers Cloudflare adds, which `astro preview` does not
// do: `node test/serve.ts [port]`, then http://localhost:<port>/image/.
import { existsSync, readFileSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { extname } from "node:path";
import { headersFor } from "./cloudflare.ts";

const dist = new URL("../dist/", import.meta.url);
const port = Number(process.argv[2] ?? 4330);
const TYPES: Record<string, string> = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript",
  ".css": "text/css",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".wasm": "application/wasm",
  ".woff2": "font/woff2",
};

createServer((request, response) => {
  const { pathname } = new URL(request.url ?? "/", "http://localhost");
  let file = new URL(`.${pathname}`, dist);
  if (existsSync(file) && statSync(file).isDirectory()) file = new URL("index.html", `${file}/`);
  const found = file.href.startsWith(dist.href) && existsSync(file);
  for (const [name, value] of headersFor(readFileSync(new URL("_headers", dist), "utf8"), pathname))
    response.setHeader(name, value);
  response.setHeader("content-type", TYPES[extname(file.pathname)] ?? "application/octet-stream");
  response.writeHead(found ? 200 : 404);
  response.end(found ? readFileSync(file) : "not found");
}).listen(port, "localhost", () => console.log(`http://localhost:${port}/image/`));
