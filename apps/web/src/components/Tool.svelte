<script lang="ts">
  import type { Effort, Format, FormatInfo } from "@rupamotion/image";
  import { onMount, type Snippet } from "svelte";
  import { FORMAT_NAMES, type ModeId, modesFor, type Output, type ToolConfig } from "../data/tools";
  import { convertInWorker, detectInWorker } from "../lib/converter";
  import { formatSize, stem } from "../lib/format";
  import { encodeOptions, keepsOriginal } from "../lib/options";
  import { announcement, summary } from "../lib/status";
  import { uniqueNames } from "../lib/zip";
  import { zipInWorker } from "../lib/zipper";
  import Compare, { type Views } from "./Compare.svelte";
  import DropZone from "./DropZone.svelte";
  import ResultRow, { type Row, type View } from "./ResultRow.svelte";
  import Segmented from "./Segmented.svelte";

  type Props = {
    /** The page's tool: output, modes, effort and the formats it names first. */
    config: ToolConfig;
    /**
     * What `formats()` of `@rupamotion/image` lists, passed in at build time:
     * importing the package here would ship every codec a second time, next to
     * the worker's.
     */
    formats: FormatInfo[];
    /** Shown inside the drop zone, above its text: the page's illustration. */
    children?: Snippet;
  };

  let { config, formats, children }: Props = $props();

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
  /** The ZIP of all results: being built, or why that failed. */
  let zipping = $state(false);
  let zipNote = $state("");
  let zipError = $state("");
  /** The row shown in the preview, while it is open. */
  let previewed = $state<Row | null>(null);
  let nextId = 0;

  const outputs = $derived(
    (Object.keys(FORMAT_NAMES) as Output[])
      .filter((id) => formats.some((f) => f.id === id && f.encode))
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
  /** The one text screen readers hear: the latest about the ZIP, else the batch. */
  const status = $derived(zipError || zipNote || announcement(rows));

  onMount(() => clear);

  function message(error: unknown): string {
    const text = error instanceof Error ? error.message : String(error);
    return text.charAt(0).toUpperCase() + text.slice(1);
  }

  /** TGA has no signature, so fall back to the file extension. */
  function byExtension(name: string): FormatInfo | undefined {
    const extension = name.split(".").pop()?.toLowerCase() ?? "";
    return formats.find((f) => f.extensions.includes(extension));
  }

  /** A URL the browser can show for `blob` in `format`. */
  function viewable(blob: Blob, format: Format | undefined): View {
    const stop = new AbortController();
    const make = async () => {
      if (format && VIEWABLE.has(format)) return URL.createObjectURL(blob);
      const png = await convertInWorker(blob, "png", { from: format, effort: "fast" }, stop.signal);
      return URL.createObjectURL(new Blob([png], { type: "image/png" }));
    };
    return { url: make(), stop };
  }

  /** Frees one side of a row's preview, and stops making it if it is not ready. */
  function dropView(row: Row, side: "before" | "after") {
    const view = row.views[side];
    if (!view) return;
    row.views[side] = undefined;
    view.stop.abort();
    void view.url.then(URL.revokeObjectURL, () => {});
  }

  /** Frees what the row's last run made: the output, its thumbnail and preview. */
  function release(row: Row) {
    if (row.output) URL.revokeObjectURL(row.output.url);
    if (row.thumb) URL.revokeObjectURL(row.thumb);
    dropView(row, "after");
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
    zipNote = zipError = "";
    row.error = undefined;
    row.status = "working";
    try {
      const detected = await detectInWorker(row.file, signal);
      if (row.runId !== id) return;
      row.source = formats.find((f) => f.id === detected) ?? byExtension(row.file.name);
      const source = row.source?.id;
      if (source && VIEWABLE.has(source)) setThumb(row, row.file);
      const format = formats.find((f) => f.id === to);
      if (!format) throw new Error(`unknown output format ${to}`);
      const encoded = await convertInWorker(
        row.file,
        to,
        encodeOptions(to, options.mode, source, options.quality, options.effort),
        signal,
      );
      if (row.runId !== id) return;
      // The same format never comes back larger: the original is kept, name and all.
      const original = keepsOriginal(source, to, encoded.length, row.file.size);
      const blob = original
        ? new Blob([row.file], { type: format.mime })
        : new Blob([encoded], { type: format.mime });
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
      rows.unshift({
        id: nextId++,
        file,
        runId: 0,
        source: undefined,
        status: "working",
        views: {},
      });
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
    zipNote = zipError = "";
    for (const row of rows) {
      row.runId++;
      cancel(row);
      release(row);
      dropView(row, "before");
    }
    rows = [];
  }

  /** One side of a row's preview. A failure is forgotten, so opening it again retries. */
  async function openView(row: Row, side: "before" | "after", blob: Blob, format?: Format) {
    row.views[side] ??= viewable(blob, format);
    const made = row.views[side];
    try {
      return await made.url;
    } catch (error) {
      if (row.views[side] === made) row.views[side] = undefined;
      throw error;
    }
  }

  /** Both sides of a row's preview, converted for viewing where needed. */
  async function views(row: Row): Promise<Views> {
    const output = row.output;
    if (!output) throw new Error("the file is not ready");
    const [before, after] = await Promise.all([
      openView(row, "before", row.file, row.source?.id),
      openView(row, "after", output.blob, output.format.id),
    ]);
    return { before, after };
  }

  async function downloadAll() {
    if (zipping) return;
    const ready = done.flatMap((row) => (row.output ? [row.output] : []));
    const names = uniqueNames(ready.map((output) => output.name));
    zipping = true;
    zipError = "";
    zipNote = "Preparing the ZIP…";
    try {
      const zip = await zipInWorker(ready.map(({ blob }, i) => ({ name: names[i]!, blob })));
      save(zip, "rupamotion-images.zip");
      zipNote = "The ZIP is ready.";
    } catch (error) {
      zipNote = "";
      zipError = `Could not make the ZIP: ${error instanceof Error ? error.message : String(error)}`;
    } finally {
      zipping = false;
    }
  }

  function save(blob: Blob, name: string) {
    const url = URL.createObjectURL(blob);
    const link = document.createElement("a");
    link.href = url;
    link.download = name;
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
      <Segmented
        legend="Mode"
        name="mode"
        options={modeOptions}
        bind:value={mode}
        onchange={retarget}
      />
    {/if}
    {#if config.effort && (target === "png" || target === "webp")}
      <Segmented
        legend="Effort"
        name="effort"
        options={EFFORTS}
        bind:value={effort}
        onchange={retarget}
      />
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

  <!-- Always here, also while empty: screen readers only announce changes to a region they know. -->
  <p class="sr" role="status">{status}</p>

  {#if rows.length > 0}
    <section class="results" aria-label="Results">
      <ul>
        {#each rows as row (row.id)}
          <ResultRow {row} onpreview={() => (previewed = row)} />
        {/each}
      </ul>
      <div class="footer">
        <p>{summary(rows)}</p>
        {#if done.length >= 2}
          <!-- Not `disabled`, which would drop the keyboard focus. -->
          <button type="button" class="zip" aria-disabled={zipping} onclick={downloadAll}>
            {zipping ? "Preparing ZIP…" : "Download all (ZIP)"}
          </button>
        {/if}
        {#if zipError}
          <p class="error">{zipError}</p>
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

  .footer .error {
    flex-basis: 100%;
    color: #b42318;
  }

  .zip[aria-disabled="true"] {
    opacity: 0.6;
    cursor: progress;
  }

  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: 0;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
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
