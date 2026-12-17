<script lang="ts">
import { detectFormat, type Format } from "@rupamotion/image";

type Row = { id: number; name: string; size: number; format: Format | null };

/** Bytes read per file: enough for format detection. */
const SNIFF_LEN = 4096;

let rows = $state<Row[]>([]);
let error = $state<string | null>(null);
let dragging = $state(false);
let nextId = 0;

async function inspect(files: FileList | null | undefined) {
  if (!files) return;
  error = null;
  // Read and detect all files in parallel; report failures without dropping the rest.
  const results = await Promise.allSettled(
    Array.from(files, async (file) => {
      const head = new Uint8Array(await file.slice(0, SNIFF_LEN).arrayBuffer());
      return { name: file.name, size: file.size, format: await detectFormat(head) };
    }),
  );
  for (const result of results) {
    if (result.status === "fulfilled") {
      rows.unshift({ id: nextId++, ...result.value });
    } else {
      error = result.reason instanceof Error ? result.reason.message : String(result.reason);
    }
  }
}

function formatSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KiB`;
  return `${(bytes / (1024 * 1024)).toFixed(1)} MiB`;
}

function onDrop(event: DragEvent) {
  event.preventDefault();
  dragging = false;
  inspect(event.dataTransfer?.files);
}
</script>

<main>
  <header>
    <p class="brand">Rupamotion Image</p>
    <h1>Tiny. Fast. Private.</h1>
    <p class="lede">Image tools that never leave your device.</p>
  </header>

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
      onchange={(event) => inspect(event.currentTarget.files)}
    />
    <strong>Drop images here</strong>
    <span>or click to choose files</span>
  </label>

  {#if error}
    <p class="error" role="alert">{error}</p>
  {/if}

  {#if rows.length > 0}
    <ul class="results">
      {#each rows as row (row.id)}
        <li>
          <span class="name">{row.name}</span>
          <span class="format" class:unknown={!row.format}>
            {row.format ? row.format.toUpperCase() : "Unknown"}
          </span>
          <span class="size">{formatSize(row.size)}</span>
        </li>
      {/each}
    </ul>
  {/if}

  <footer>
    <p>
      Everything runs in your browser with WebAssembly. No uploads, no tracking,
      no storage.
    </p>
    <p class="status">
      Early preview: format detection only. Compression and conversion are
      coming.
    </p>
  </footer>
</main>

<style>
  main {
    max-width: 40rem;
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
    margin: 0.5rem 0 2.5rem;
    font-size: 1.125rem;
    color: var(--muted);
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
    transition: border-color 120ms, background 120ms;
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
    grid-template-columns: 1fr auto auto;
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

  .format {
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }

  .format.unknown {
    color: var(--muted);
    font-weight: 400;
  }

  .size {
    min-width: 5rem;
    text-align: right;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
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
