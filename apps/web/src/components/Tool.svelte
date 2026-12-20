<script lang="ts">
import {
  convert,
  detectFormat,
  type Effort,
  type Format,
  type FormatInfo,
  formats,
  type Mode,
} from "@rupamotion/image";
import { onMount, type Snippet } from "svelte";
import type { ToolConfig } from "../data/tools";
import Compare, { type Views } from "./Compare.svelte";

type Props = {
  /** The page's tool: output, modes, effort and the formats it names first. */
  config: ToolConfig;
  /** Shown inside the drop zone, above its text: the page's illustration. */
  children?: Snippet;
};

let { config, children }: Props = $props();

type Output = { url: string; name: string; size: number; format: FormatInfo; blob: Blob };

type Row = {
  id: number;
  file: File;
  source: FormatInfo | undefined;
  status: "working" | "done" | "error";
  output?: Output;
  error?: string;
  /** Browser-viewable versions for the preview, made when first needed. */
  views?: { before?: Promise<string>; after?: Promise<string> };
};

/** Formats browsers show without help; others are previewed as PNG. */
const VIEWABLE = new Set<Format>(["png", "bmp", "jpeg", "gif", "webp", "avif", "ico"]);

let formatList = $state<FormatInfo[]>([]);
// Pages pass a fixed config: only its first value is wanted.
// svelte-ignore state_referenced_locally
let target = $state<Format>(config.output === "choose" ? "png" : config.output);
let effort = $state<Effort>("default");
// svelte-ignore state_referenced_locally
let mode = $state<Mode>(config.modes[0] ?? "lossless");
let quality = $state(80);
let rows = $state<Row[]>([]);
let dragging = $state(false);
let loadError = $state<string | null>(null);
/** The row shown in the preview, while it is open. */
let previewed = $state<Row | null>(null);
let nextId = 0;

const writable = $derived(formatList.filter((f) => f.encode));
const readable = $derived(
  formatList
    .filter((f) => f.decode)
    .map((f) => f.name)
    .join(", "),
);

onMount(() => {
  formats().then(
    (list) => (formatList = list),
    (e) => (loadError = message(e)),
  );
  return clear;
});

function message(error: unknown): string {
  const text = error instanceof Error ? error.message : String(error);
  return text.charAt(0).toUpperCase() + text.slice(1);
}

function byId(id: Format | null | undefined): FormatInfo | undefined {
  return formatList.find((f) => f.id === id);
}

/** TGA has no signature, so fall back to the file extension. */
function byExtension(name: string): FormatInfo | undefined {
  const extension = name.split(".").pop()?.toLowerCase() ?? "";
  return formatList.find((f) => f.extensions.includes(extension));
}

function stem(name: string): string {
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(0, dot) : name;
}

/** A URL the browser can show for `blob` in `format`. */
async function viewable(blob: Blob, format: Format | undefined): Promise<string> {
  if (format && VIEWABLE.has(format)) return URL.createObjectURL(blob);
  const png = await convert(new Uint8Array(await blob.arrayBuffer()), "png", {
    from: format,
    effort: "fast",
  });
  return URL.createObjectURL(new Blob([png], { type: "image/png" }));
}

/** Frees a row's preview URLs, on one side or both. */
function dropViews(row: Row, side?: "before" | "after") {
  for (const which of side ? [side] : (["before", "after"] as const)) {
    void row.views?.[which]?.then(URL.revokeObjectURL, () => {});
    if (row.views) row.views[which] = undefined;
  }
}

async function run(row: Row) {
  if (row.output) URL.revokeObjectURL(row.output.url);
  dropViews(row, "after");
  row.output = undefined;
  row.error = undefined;
  row.status = "working";
  try {
    const bytes = new Uint8Array(await row.file.arrayBuffer());
    row.source = byId(await detectFormat(bytes)) ?? byExtension(row.file.name);
    const format = byId(target);
    if (!format) throw new Error(`unknown output format ${target}`);
    // PNG is lossy only in lossy mode. JPEG to JPEG can keep its pixels;
    // any other image becomes a JPEG at the chosen quality.
    const keepsJpeg = target === "jpeg" && mode === "lossless" && row.source?.id === "jpeg";
    const lossy = target === "jpeg" ? !keepsJpeg : target === "png" && mode === "lossy";
    const encoded = await convert(bytes, target, {
      from: row.source?.id,
      effort,
      ...(lossy ? { mode: "lossy", quality } : {}),
    });
    const blob = new Blob([encoded], { type: format.mime });
    const url = URL.createObjectURL(blob);
    const name = `${stem(row.file.name)}.${format.extensions[0]}`;
    row.output = { url, name, size: encoded.length, format, blob };
    row.status = "done";
  } catch (e) {
    row.error = message(e);
    row.status = "error";
  }
}

function add(files: FileList | null | undefined) {
  const list = [...(files ?? [])];
  for (const file of list) {
    rows.unshift({ id: nextId++, file, source: undefined, status: "working" });
    const row = rows[0];
    void run(row).then(() => {
      // A single file opens its preview as soon as it is ready.
      if (list.length === 1 && row.status === "done" && rows.includes(row)) previewed = row;
    });
  }
}

function retarget() {
  for (const row of rows) void run(row);
}

function clear() {
  previewed = null;
  for (const row of rows) {
    if (row.output) URL.revokeObjectURL(row.output.url);
    dropViews(row);
  }
  rows = [];
}

/** Both sides of a row's preview, converted for viewing where needed. */
function views(row: Row): Promise<Views> {
  const output = row.output;
  if (!output) return Promise.reject(new Error("the file is not ready"));
  row.views ??= {};
  row.views.before ??= viewable(row.file, row.source?.id);
  row.views.after ??= viewable(output.blob, output.format.id);
  return Promise.all([row.views.before, row.views.after]).then(([before, after]) => ({
    before,
    after,
  }));
}

function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KiB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

function change(before: number, after: number): string {
  if (before === 0) return "";
  const percent = Math.round(((after - before) / before) * 100);
  return percent > 0 ? `+${percent}%` : `${percent}%`;
}

function onDrop(event: DragEvent) {
  event.preventDefault();
  dragging = false;
  add(event.dataTransfer?.files);
}
</script>

<div class="tool">
  <div class="toolbar">
    <div class="controls">
      <label>
        Convert to
        <select bind:value={target} onchange={retarget} disabled={writable.length === 0}>
          {#each writable as format (format.id)}
            <option value={format.id}>{format.name}</option>
          {/each}
        </select>
      </label>
      {#if target === "png"}
        <label>
          Effort
          <select bind:value={effort} onchange={retarget}>
            <option value="fast">Fast</option>
            <option value="default">Default</option>
            <option value="max">Max</option>
          </select>
        </label>
      {/if}
      {#if target === "png" || target === "jpeg"}
        <label>
          Mode
          <select bind:value={mode} onchange={retarget}>
            <option value="lossless">Lossless</option>
            <option value="lossy">Lossy</option>
          </select>
        </label>
      {/if}
      <!-- Lossless JPEG output still needs a quality for sources that are not JPEG. -->
      {#if target === "jpeg" || (target === "png" && mode === "lossy")}
        <label>
          Quality
          <input
            type="range"
            min="0"
            max="100"
            step="1"
            bind:value={quality}
            onchange={retarget}
            aria-valuetext={`${quality}`}
          />
          <output>{quality}</output>
        </label>
      {/if}
    </div>
    {#if rows.length > 0}
      <button type="button" class="link" onclick={clear}>Clear</button>
    {/if}
  </div>

  <label
    class="drop"
    class:dragging
    ondragover={(event) => {
      event.preventDefault();
      dragging = true;
    }}
    ondragleave={() => (dragging = false)}
    ondrop={onDrop}
  >
    <input
      type="file"
      multiple
      onchange={(event) => {
        add(event.currentTarget.files);
        event.currentTarget.value = "";
      }}
    />
    {@render children?.()}
    <strong>Drop images here</strong>
    <span>or click to choose files</span>
  </label>

  {#if loadError}
    <p class="error" role="alert">Could not start the converter: {loadError}</p>
  {/if}

  {#if rows.length > 0}
    <ul class="results">
      {#each rows as row (row.id)}
        <li>
          <span class="name" title={row.file.name}>{row.file.name}</span>
          {#if row.status === "working"}
            <span class="detail">Converting…</span>
          {:else if row.status === "error"}
            <span class="detail error">{row.error}</span>
          {:else if row.output}
            <span class="detail">
              {row.source?.name ?? "?"}
              {formatSize(row.file.size)} → {row.output.format.name}
              {formatSize(row.output.size)}
              <span class="change">{change(row.file.size, row.output.size)}</span>
            </span>
            <span class="actions">
              <button type="button" class="link preview" onclick={() => (previewed = row)}>
                Preview
              </button>
              <a class="download" href={row.output.url} download={row.output.name}>Download</a>
            </span>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  <div class="notes">
    <p>PNG to PNG is optimized: a smaller file, exactly the same pixels.</p>
    <p>
      JPEG to JPEG in lossless mode keeps every pixel too, with new Huffman tables and progressive
      scans; lossy mode encodes it again at the chosen quality. Other images become JPEG at that
      quality. You never get a file larger than the original.
    </p>
    <p>
      Lossy mode reduces PNG to at most 256 colors where you cannot tell the difference (quality
      80), often a third of the size. Below the chosen quality, the file stays lossless.
    </p>
    {#if readable}
      <p>Reads and writes {readable}.</p>
    {/if}
  </div>
</div>

{#if previewed?.output}
  {@const row = previewed}
  {@const output = previewed.output}
  <Compare
    title={output.name}
    beforeLabel={`Original · ${row.source?.name ?? "?"} ${formatSize(row.file.size)}`}
    afterLabel={`Output · ${output.format.name} ${formatSize(output.size)}`}
    load={() => views(row)}
    onclose={() => {
      if (previewed === row) previewed = null;
    }}
  />
{/if}

<style>
  .tool {
    min-height: 16rem;
  }

  .toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 0.75rem;
  }

  .controls {
    display: flex;
    flex-wrap: wrap;
    gap: 1.25rem;
  }

  .toolbar label {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-weight: 600;
  }

  input[type="range"] {
    width: 8rem;
    accent-color: var(--accent, currentColor);
  }

  output {
    min-width: 2ch;
    font-variant-numeric: tabular-nums;
  }

  select {
    font: inherit;
    padding: 0.35rem 0.5rem;
    border: 1px solid var(--line);
    border-radius: 0.5rem;
    background: var(--surface);
    color: var(--fg);
  }

  .link {
    font: inherit;
    border: none;
    background: none;
    color: var(--muted);
    cursor: pointer;
    text-decoration: underline;
  }

  .drop {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.25rem;
    padding: 3rem 1rem;
    border: 2px dashed var(--line);
    border-radius: 1rem;
    background: var(--surface);
    cursor: pointer;
    transition:
      border-color 120ms,
      background 120ms;
  }

  .drop:hover,
  .drop.dragging,
  .drop:focus-within {
    border-color: var(--accent);
  }

  .drop input {
    position: absolute;
    width: 1px;
    height: 1px;
    opacity: 0;
  }

  .drop span {
    color: var(--muted);
    font-size: 0.9375rem;
  }

  .error {
    color: #dc2626;
  }

  .results {
    list-style: none;
    margin: 1.5rem 0 0;
    padding: 0;
    border-top: 1px solid var(--line);
  }

  .results li {
    display: grid;
    grid-template-columns: minmax(0, 1fr) auto auto;
    gap: 1rem;
    align-items: baseline;
    padding: 0.75rem 0;
    border-bottom: 1px solid var(--line);
  }

  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .detail {
    color: var(--muted);
    font-size: 0.9375rem;
    font-variant-numeric: tabular-nums;
  }

  .change {
    color: var(--fg);
    font-weight: 600;
  }

  .actions {
    display: flex;
    gap: 1rem;
  }

  .preview {
    padding: 0;
    color: var(--accent);
    font-weight: 600;
    text-decoration: none;
  }

  .download {
    color: var(--accent);
    font-weight: 600;
  }

  .notes {
    margin-top: 1.5rem;
    font-size: 0.875rem;
    color: var(--muted);
  }

  .notes p {
    margin: 0.25rem 0;
  }

</style>
