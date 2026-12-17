# @rupamotion/image

Tiny, fast, private image compression and conversion. Runs in the browser, in Node and in your terminal. Your images never leave your device.

> **Status: early development.** Format detection works; compression and conversion are coming. The API will change before 1.0.

## Command line

```sh
npx @rupamotion/image info photo.jpg
npx @rupamotion/image formats
```

Or install it globally and use `rupa-image`:

```sh
npm install --global @rupamotion/image
rupa-image --help
```

npm downloads one prebuilt native binary for your platform (Windows, macOS and Linux, x64 and arm64).

## JavaScript

```js
import { detectFormat } from "@rupamotion/image";

const bytes = new Uint8Array(await file.arrayBuffer());
console.log(await detectFormat(bytes)); // "png", "jpeg", ... or null
```

Works in browsers, bundlers (Vite, webpack, Rollup), Node 20+, Deno and Bun. It runs on WebAssembly and makes no network requests.

## License

MIT
