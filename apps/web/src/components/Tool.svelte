<script lang="ts">
import { type Effort, type Format, type FormatInfo, formats } from "@rupamotion/image";
import { onMount, type Snippet } from "svelte";
import {
  FORMAT_NAMES,
  type ModeId,
  modesFor,
  type Output,
  type ToolConfig,
} from "../data/tools";
import { convertInWorker, detectInWorker } from "../lib/converter";
import { formatSize, stem, total } from "../lib/format";
import { encodeOptions, keepsOriginal } from "../lib/options";
import { uniqueNames, zip } from "../lib/zip";
import Compare, { type Views } from "./Compare.svelte";
import DropZone from "./DropZone.svelte";
import ResultRow, { type Row } from "./ResultRow.svelte";
import Segmented from "./Segmented.svelte";

type Props = {
  /** The page's tool: output, modes, effort and the formats it names first. */
  config: ToolConfig;
  /** Shown inside the drop zone, above its text: the page's illustration. */
  children?: Snippet;
};

let { config, children }: Props = $props();

/** Formats browsers show without help; others are previewed as PNG. */
const VIEWABLE = new Set<Format>(["png", "bmp", "jpeg", "gif", "webp", "avif", "ico"]);
/** Outputs whose own file serves as the thumbnail. */
const THUMBED = new Set<Format>(["png", "jpeg", "webp", "bmp"]);

type Moded = "png" | "jpeg" | "webp";
const MODE_LABELS: Record<Moded, Record<ModeId, string>> = {
  png: { lossless: "Lossless", lossy: "256 colors" },
  jpeg: { lossy: "Smaller", lossless: "Lossless" },
  webp: { lossy: "Smaller", lossless: "Lossless" },
};

const EFFORTS: { value: Effort; label: string }[] = [
  { value: "fast", label: "Fast" },
  { value: "default", label: "Default" },
  { value: "max", label: "Max" },
];

// Pages pass a fixed config: only its first value is wanted.
// svelte-ignore state_referenced_locally
const choose = config.output === "choose";
// svelte-ignore state_referenced_locally
let target = $state<Output>(config.output === "choose" ? "png" : config.output);
const modes = $derived(choose ? modesFor(target) : config.modes);
// svelte-ignore state_referenced_locally
let mode = $state<ModeId>((choose ? modesFor("png") : config.modes)[0] ?? "lossless");
let effort = $state<Effort>("default");
let quality = $state(80);
let rows = $state<Row[]>([]);
let loadError = $state<string | null>(null);
let formatList = $state<FormatInfo[]>([]);
/** The row shown in the preview, while it is open. */
let previewed = $state<Row | null>(null);
let nextId = 0;

const outputs = $derived(
  (Object.keys(FORMAT_NAMES) as Output[])
    .filter((id) => formatList.length === 0 || formatList.some((f) => f.id === id && f.encode))
    .map((id) => ({ value: id, label: FORMAT_NAMES[id] })),
);
const modeOptions = $derived(
  target in MODE_LABELS
    ? modes.map((id) => ({ value: id, label: MODE_LABELS[target as Moded][id] }))
    : [],
);
const showQuality = $derived(
  target === "jpeg" || ((target === "png" || target === "webp") && mode === "lossy"),
);

const done = $derived(rows.filter((row) => row.status === "done"));
const summary = $derived.by(() => {
  const before = done.reduce((sum, row) => sum + row.file.size, 0);
  const after = done.reduce((sum, row) => sum + (row.output?.size ?? 0), 0);
  return `${done.length} ${done.length === 1 ? "image" : "images"} · ${total(before, after)}`;
});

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

/** TGA has no signature, so fall back to the file extension. */
function byExtension(list: FormatInfo[], name: string): FormatInfo | undefined {
  const extension = name.split(".").pop()?.toLowerCase() ?? "";
  return list.find((f) => f.extensions.includes(extension));
}

/** A URL the browser can show for `blob` in `format`. */
async function viewable(blob: Blob, format: Format | undefined): Promise<string> {
  if (format && VIEWABLE.has(format)) return URL.createObjectURL(blob);
  const png = await convertInWorker(new Uint8Array(await blob.arrayBuffer()), "png", {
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

/** Frees what the row's last run made: the output, its thumbnail and preview. */
function release(row: Row) {
  if (row.output) URL.revokeObjectURL(row.output.url);
  if (row.thumb) URL.revokeObjectURL(row.thumb);
  dropViews(row, "after");
  row.output = undefined;
  row.thumb = undefined;
}

function setThumb(row: Row, blob: Blob) {
  if (row.thumb) URL.revokeObjectURL(row.thumb);
  row.thumb = URL.createObjectURL(blob);
}

/** Each row's run in the worker, so a newer run or a clear can cancel it. */
const running = new Map<number, AbortController>();

/** Cancels the row's run in the worker, if it has one. */
function cancel(row: Row) {
  running.get(row.id)?.abort();
  running.delete(row.id);
}

async function run(row: Row) {
  // A newer run, or a clear, makes this one stale: it then writes nothing.
  const id = ++row.runId;
  cancel(row);
  const controller = new AbortController();
  running.set(row.id, controller);
  const { signal } = controller;
  const to = target;
  const options = { mode: modes.length > 0 ? mode : undefined, quality, effort };
  release(row);
  row.error = undefined;
  row.status = "working";
  try {
    const list = await formats();
    if (row.runId !== id) return;
    const bytes = new Uint8Array(await row.file.arrayBuffer());
    if (row.runId !== id) return;
    const detected = await detectInWorker(bytes, signal);
    if (row.runId !== id) return;
    row.source = list.find((f) => f.id === detected) ?? byExtension(list, row.file.name);
    const source = row.source?.id;
    if (source && VIEWABLE.has(source)) setThumb(row, row.file);
    const format = list.find((f) => f.id === to);
    if (!format) throw new Error(`unknown output format ${to}`);
    // The bytes move to the worker; the file itself stays for the original.
    const encoded = await convertInWorker(
      bytes,
      to,
      encodeOptions(to, options.mode, source, options.quality, options.effort),
      signal,
    );
    if (row.runId !== id) return;
    // The same format never comes back larger: the original is kept, name and all.
    const original = keepsOriginal(source, to, encoded.length, row.file.size);
    const blob = original ? new Blob([row.file], { type: format.mime }) : new Blob([encoded], { type: format.mime });
    const name = original ? row.file.name : `${stem(row.file.name)}.${format.extensions[0]}`;
    row.output = { url: URL.createObjectURL(blob), name, size: blob.size, format, to, blob };
    if (THUMBED.has(to)) setThumb(row, blob);
    row.status = "done";
  } catch (e) {
    if (row.runId !== id) return;
    row.error = message(e);
    row.status = "error";
  } finally {
    if (running.get(row.id) === controller) running.delete(row.id);
  }
}

function add(files: FileList | null | undefined) {
  const list = [...(files ?? [])];
  for (const file of list) {
    rows.unshift({ id: nextId++, file, runId: 0, source: undefined, status: "working" });
    const row = rows[0]!;
    void run(row).then(() => {
      // A single file opens its preview as soon as it is ready.
      if (list.length === 1 && row.status === "done" && rows.includes(row)) previewed = row;
    });
  }
}

function retarget() {
  for (const row of rows) void run(row);
}

function chooseOutput() {
  mode = modesFor(target)[0] ?? "lossless";
  retarget();
}

function clear() {
  previewed = null;
  for (const row of rows) {
    row.runId++;
    cancel(row);
    release(row);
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

async function downloadAll() {
  const ready = done.flatMap((row) => (row.output ? [row.output] : []));
  const names = uniqueNames(ready.map((output) => output.name));
  const files = await Promise.all(
    ready.map(async (output, i) => ({
      name: names[i]!,
      data: new Uint8Array(await output.blob.arrayBuffer()),
    })),
  );
  // Every part is backed by a plain ArrayBuffer: the file data above, and the headers zip() makes.
  const parts = zip(files) as Uint8Array<ArrayBuffer>[];
  const url = URL.createObjectURL(new Blob(parts, { type: "application/zip" }));
  const link = document.createElement("a");
  link.href = url;
  link.download = "rupamotion-images.zip";
  document.body.append(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 60_000);
}
</script>

<div class="tool">
  <DropZone accept={config.accept} onfiles={add} {children} />

  <div class="settings" role="group" aria-label="Settings">
    {#if choose}
      <Segmented
        legend="Output"
        name="output"
        options={outputs}
        bind:value={target}
        onchange={chooseOutput}
      />
    {/if}
    {#if modeOptions.length >= 2}
      <Segmented legend="Mode" name="mode" options={modeOptions} bind:value={mode} onchange={retarget} />
    {/if}
    {#if config.effort && (target === "png" || target === "webp")}
      <Segmented legend="Effort" name="effort" options={EFFORTS} bind:value={effort} onchange={retarget} />
    {/if}
    {#if showQuality}
      <label class="quality">
        {target === "jpeg" && mode === "lossless" ? "Quality for non-JPEG files" : "Quality"}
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
    <div class="end">
      {#if config.output !== "choose"}
        <p class="fixed">Output: <strong>{FORMAT_NAMES[config.output]}</strong></p>
      {/if}
      {#if rows.length > 0}
        <button type="button" class="clear" onclick={clear}>Clear</button>
      {/if}
    </div>
  </div>

  {#if loadError}
    <p class="error" role="alert">Could not start the converter: {loadError}</p>
  {/if}

  {#if rows.length > 0}
    <section class="results" aria-label="Results">
      <ul>
        {#each rows as row (row.id)}
          <ResultRow {row} onpreview={() => (previewed = row)} />
        {/each}
      </ul>
      <div class="footer">
        <p aria-live="polite">{summary}</p>
        {#if done.length >= 2}
          <button type="button" class="zip" onclick={downloadAll}>Download all (ZIP)</button>
        {/if}
      </div>
    </section>
  {/if}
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
    font-size: 0.9375rem;
  }

  .settings {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.75rem 1.25rem;
    font-size: 0.875rem;
    margin-top: 0.875rem;
    padding: 0.75rem 1rem;
    border-radius: var(--radius);
    background: var(--surface);
  }

  .quality {
    display: flex;
    align-items: center;
    gap: 0.625rem;
    color: var(--muted);
  }

  .quality input {
    width: 8rem;
    accent-color: var(--ink);
  }

  .quality output {
    min-width: 3ch;
    color: var(--ink);
    font-weight: 600;
    font-variant-numeric: tabular-nums;
  }

  .end {
    display: flex;
    align-items: center;
    gap: 1rem;
    margin-left: auto;
  }

  .fixed {
    margin: 0;
    color: var(--muted);
  }

  .fixed strong {
    color: var(--ink);
  }

  .clear {
    padding: 0;
    border: 0;
    background: none;
    color: var(--muted);
    font: inherit;
    text-decoration: underline;
    cursor: pointer;
  }

  .clear:hover {
    color: var(--ink);
  }

  .error {
    color: #b42318;
  }

  .results {
    margin-top: 0.75rem;
    overflow: hidden;
    border-radius: var(--radius);
    background: var(--surface);
  }

  .results ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .footer {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem 1rem;
    padding: 0.75rem 0.875rem;
    border-top: 1px solid var(--line);
    background: var(--soft);
  }

  .footer p {
    margin: 0;
  }

  .zip {
    padding: 0.5rem 0.875rem;
    border: 0;
    border-radius: var(--radius-sm);
    background: var(--brand);
    color: var(--ink);
    font: inherit;
    font-weight: 600;
    cursor: pointer;
  }

  .zip:hover {
    background: #f47a73;
  }
</style>
