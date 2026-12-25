// Serves dist/ with the headers Cloudflare adds, which `astro preview` does not
// do: `node test/serve.ts [port]`, then http://localhost:<port>/image/. The
// security policies name the public address, so they get this one instead.
import { existsSync, readFileSync, statSync } from "node:fs";
import { createServer } from "node:http";
import { extname } from "node:path";
import { BASE, ORIGIN } from "../src/lib/base.ts";
import { headersFor } from "./cloudflare.ts";

const dist = new URL("../dist/", import.meta.url);
const port = Number(process.argv[2] ?? 4330);
const local = (text: string) =>
  text.replaceAll(`connect-src ${ORIGIN}${BASE}/`, `connect-src http://localhost:${port}${BASE}/`);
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
    response.setHeader(name, local(value));
  response.setHeader("content-type", TYPES[extname(file.pathname)] ?? "application/octet-stream");
  response.writeHead(found ? 200 : 404);
  if (!found) response.end("not found");
  else if (file.pathname.endsWith(".html")) response.end(local(readFileSync(file, "utf8")));
  else response.end(readFileSync(file));
}).listen(port, "localhost", () => console.log(`http://localhost:${port}/image/`));
