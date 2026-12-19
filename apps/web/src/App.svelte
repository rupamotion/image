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

type Row = {
  id: number;
  file: File;
  source: FormatInfo | undefined;
  status: "working" | "done" | "error";
  output?: { url: string; name: string; size: number; format: FormatInfo };
  error?: string;
};

let formatList = $state<FormatInfo[]>([]);
let target = $state<Format>("png");
let effort = $state<Effort>("default");
let mode = $state<Mode>("lossless");
let quality = $state(80);
let rows = $state<Row[]>([]);
let dragging = $state(false);
let loadError = $state<string | null>(null);
let nextId = 0;

const writable = $derived(formatList.filter((f) => f.encode));
const readable = $derived(
  formatList
    .filter((f) => f.decode)
    .map((f) => f.name)
    .join(", "),
);

formats().then(
  (list) => (formatList = list),
  (e) => (loadError = message(e)),
);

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

async function run(row: Row) {
  if (row.output) URL.revokeObjectURL(row.output.url);
  row.output = undefined;
  row.error = undefined;
  row.status = "working";
  try {
    const bytes = new Uint8Array(await row.file.arrayBuffer());
    row.source = byId(await detectFormat(bytes)) ?? byExtension(row.file.name);
    const format = byId(target);
    if (!format) throw new Error(`unknown output format ${target}`);
    const lossy = target === "png" && mode === "lossy";
    const encoded = await convert(bytes, target, {
      from: row.source?.id,
      effort,
      ...(lossy ? { mode, quality } : {}),
    });
    const url = URL.createObjectURL(new Blob([encoded], { type: format.mime }));
    const name = `${stem(row.file.name)}.${format.extensions[0]}`;
    row.output = { url, name, size: encoded.length, format };
    row.status = "done";
  } catch (e) {
    row.error = message(e);
    row.status = "error";
  }
}

function add(files: FileList | null | undefined) {
  for (const file of files ?? []) {
    rows.unshift({ id: nextId++, file, source: undefined, status: "working" });
    void run(rows[0]);
  }
}

function retarget() {
  for (const row of rows) void run(row);
}

function clear() {
  for (const row of rows) if (row.output) URL.revokeObjectURL(row.output.url);
  rows = [];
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

<main>
  <header>
    <p class="brand">Rupamotion Image</p>
    <h1>Tiny. Fast. Private.</h1>
    <p class="lede">Image tools that never leave your device.</p>
  </header>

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
        <label>
          Mode
          <select bind:value={mode} onchange={retarget}>
            <option value="lossless">Lossless</option>
            <option value="lossy">Lossy</option>
          </select>
        </label>
        {#if mode === "lossy"}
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
            <a class="download" href={row.output.url} download={row.output.name}>Download</a>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}

  <footer>
    <p>Everything runs in your browser with WebAssembly. No uploads, no tracking, no storage.</p>
    <p>PNG to PNG is optimized: a smaller file, exactly the same pixels.</p>
    <p>
      Lossy mode reduces PNG to at most 256 colors where you cannot tell the difference (quality
      80), often a third of the size. Below the chosen quality, the file stays lossless.
    </p>
    {#if readable}
      <p>Reads and writes {readable}. More formats are coming.</p>
    {/if}
  </footer>
</main>

<style>
  main {
    max-width: 44rem;
    margin: 0 auto;
    padding: 4rem 1.5rem 3rem;
  }

  .brand {
    margin: 0;
    font-size: 0.875rem;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--accent);
  }

  h1 {
    margin: 0.25rem 0 0;
    font-size: clamp(2rem, 6vw, 3rem);
    line-height: 1.1;
    letter-spacing: -0.02em;
  }

  .lede {
    margin: 0.5rem 0 2rem;
    font-size: 1.125rem;
    color: var(--muted);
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

  .download {
    color: var(--accent);
    font-weight: 600;
  }

  footer {
    margin-top: 3rem;
    font-size: 0.875rem;
    color: var(--muted);
  }

  footer p {
    margin: 0.25rem 0;
  }
</style>
