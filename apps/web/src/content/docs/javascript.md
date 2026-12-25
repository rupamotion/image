---
name: JavaScript
title: JavaScript API guide | Rupamotion Image
description: Compress and convert images in browsers and Node with @rupamotion/image. API reference and tested examples.
h1: JavaScript
lead: Compress and convert images in browsers, Node, Deno and Bun, through WebAssembly.
order: 3
---

## Install

```sh
npm install @rupamotion/image
```

It works in browsers, bundlers such as Vite, webpack and Rollup, and Node 20 or newer.

## First example

This Node script writes a smaller copy of a PNG and a WebP version of it:

```js
import { readFile, writeFile } from "node:fs/promises";
import { convert, optimize } from "@rupamotion/image";

const input = await readFile("photo.png");

const smaller = await optimize(input); // same pixels, fewer bytes
await writeFile("photo.min.png", smaller);

const webp = await convert(input, "webp", { quality: 80 }); // lossy WebP
await writeFile("photo.webp", webp);
```

Images go in as a `Uint8Array`, an `ArrayBuffer` or another typed array, and every result is a promise.

## In the browser

Read the file a visitor picks, compress it, and offer the result as a download. Nothing is uploaded.

```html
<input type="file" id="file" accept="image/png,image/jpeg,image/webp" />
<a id="download" hidden>Download</a>
<script type="module" src="./main.js"></script>
```

```js
// main.js
import { optimize } from "@rupamotion/image";

const picker = document.querySelector("#file");
const link = document.querySelector("#download");

picker.addEventListener("change", async () => {
  const file = picker.files[0];
  if (!file) return;

  const bytes = await optimize(await file.arrayBuffer(), { quality: 80 });

  URL.revokeObjectURL(link.href); // frees the previous result
  link.href = URL.createObjectURL(new Blob([bytes], { type: file.type }));
  link.download = file.name;
  link.hidden = false;
});
```

Each format is a separate WebAssembly module, downloaded the first time it is needed. A page that only handles PNG never loads the others.

### With Vite

Vite moves dependencies during development, away from their `.wasm` files. Exclude this one:

```js
// vite.config.js
export default {
  optimizeDeps: { exclude: ["@rupamotion/image"] },
  worker: { format: "es" }, // only if you use it in a worker
};
```

### Keep the page responsive

Compressing a large image takes time and blocks the thread it runs on. In a page, run it in a worker:

```js
// worker.js
import { optimize } from "@rupamotion/image";

self.addEventListener("message", async ({ data }) => {
  try {
    const bytes = await optimize(data, { quality: 80 });
    self.postMessage({ bytes }, [bytes.buffer]);
  } catch (error) {
    self.postMessage({ error: error.message });
  }
});
```

```js
// main.js
const worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });

worker.addEventListener("message", ({ data }) => {
  if (data.error) console.error(data.error);
  else console.log(`${data.bytes.length} bytes`);
});

const buffer = await file.arrayBuffer();
worker.postMessage(buffer, [buffer]);
```

## API

### optimize(bytes, options?)

Makes a PNG, JPEG or WebP smaller and keeps its format. Without `quality` or `mode: "lossy"`, no pixel changes. Resolves to the input when it cannot be made smaller.

| Option         | Default      | Meaning                                                    |
| -------------- | ------------ | ---------------------------------------------------------- |
| `quality`      | none         | Whole number from 0 to 100. Setting it turns on lossy mode |
| `mode`         | `"lossless"` | `"lossless"` or `"lossy"`. Lossy without `quality` uses 80 |
| `effort`       | `"default"`  | `"fast"`, `"default"` or `"max"`                           |
| `maxPixels`    | 70 million   | Refuse images with more pixels (width × height)            |
| `keepMetadata` | `false`      | Keep [metadata](/image/docs/formats/#metadata)             |

### convert(bytes, format, options?)

Converts an image to `"png"`, `"jpeg"`, `"webp"`, `"bmp"`, `"qoi"`, `"pnm"` or `"tga"`. File extensions such as `"jpg"` work too. It takes `quality`, `mode`, `effort` and `maxPixels` as above, and:

| Option | Default  | Meaning                                                 |
| ------ | -------- | ------------------------------------------------------- |
| `from` | detected | Source format. TGA cannot be detected, so it needs this |

```js
const jpeg = await convert(pngBytes, "jpeg", { quality: 85 });
const bmp = await convert(tgaBytes, "bmp", { from: "tga" });
```

`quality` and lossy mode work for PNG, JPEG and WebP output. Converting another format to JPEG is always lossy, at quality 80 unless you set one.

The color profile is kept between PNG, JPEG and WebP. The other formats cannot store one.

### detectFormat(bytes)

Resolves to the format, such as `"png"`, or to `null` when it is not known.

### formats()

Resolves to the list of known formats and what this version can do with each:

```js
const writable = (await formats()).filter((f) => f.encode).map((f) => f.id);
```

### version()

Resolves to the version of the library.

### dispose()

Frees the memory the library holds. It returns nothing and needs no `await`.

## Memory

WebAssembly memory grows with the largest image and does not shrink by itself. Call `dispose()` after a large batch, or when a page is done with images:

```js
import { dispose, optimize } from "@rupamotion/image";

const results = [];
for (const bytes of images) results.push(await optimize(bytes));
dispose();
```

Calls in progress finish normally, and the next call loads the modules again. In a worker, ending the worker frees everything as well.

WebAssembly can use at most 4 GiB, and encoding needs many times the memory of the file itself. That is why `maxPixels` is 70 million here, lower than on the command line. A higher value is allowed, but very large images can still fail. For images from strangers, set it lower.

## Errors

The promise rejects with an `Error` when an image is damaged, or when a format or option is not supported. The message says what went wrong. An option of the wrong kind gives a `TypeError`, and a number out of range a `RangeError`.

```js
try {
  await optimize(bytes);
} catch (error) {
  console.error(`Could not optimize the image: ${error.message}`);
}
```

TypeScript types are included.
