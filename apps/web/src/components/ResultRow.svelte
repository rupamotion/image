<script module lang="ts">
  import type { FormatInfo } from "@rupamotion/image";
  import type { Output } from "../data/tools";

  /** A finished file. */
  export type Result = {
    url: string;
    name: string;
    size: number;
    format: FormatInfo;
    /** The page's output it was made for. */
    to: Output;
    blob: Blob;
  };

  /** A browser-viewable version of an image, being made or ready. */
  export type View = { url: Promise<string>; stop: AbortController };

  /** One dropped file and its latest run. */
  export type Row = {
    id: number;
    file: File;
    /** Bumped by every run; a run whose number is no longer current writes nothing. */
    runId: number;
    source: FormatInfo | undefined;
    status: "working" | "done" | "error";
    output?: Result;
    error?: string;
    /** Object URL for the 40 px thumbnail, of the output or the source. */
    thumb?: string;
    /** Browser-viewable versions for the preview, made when first needed. */
    views: { before?: View; after?: View };
  };
</script>

<script lang="ts">
  import { converting } from "../lib/converting";
  import { change, formatSize } from "../lib/format";
  import { hint } from "../lib/hint";

  type Props = {
    row: Row;
    onpreview: () => void;
  };

  let { row, onpreview }: Props = $props();

  /** A thumbnail the browser could not show, such as a damaged file. */
  let broken = $state<string | undefined>();

  const showThumb = $derived(row.thumb !== undefined && row.thumb !== broken);
  const label = $derived(row.output?.format.name ?? row.source?.name ?? "?");
  const percent = $derived(row.output ? change(row.file.size, row.output.size) : "");
  const tip = $derived(
    row.output ? hint(row.source?.id, row.output.to, row.file.size, row.output.size) : null,
  );
</script>

<li class="row">
  <span class="thumb">
    {#if showThumb}
      <img src={row.thumb} alt="" onerror={() => (broken = row.thumb)} />
    {:else}
      <span class="tile">{label}</span>
    {/if}
  </span>
  <span class="name" title={row.file.name}>{row.file.name}</span>
  {#if row.status === "working"}
    <span class="status">
      <span class="loader" aria-hidden="true" {@attach converting}></span>
      <span class="label">Converting…</span>
    </span>
  {:else if row.status === "error"}
    <span class="status error">{row.error}</span>
  {:else if row.output}
    {@const output = row.output}
    <span class="sizes">
      {row.source?.name ?? "?"}
      {formatSize(row.file.size)} → {output.format.name}
      {formatSize(output.size)}
    </span>
    <span class="change" class:gain={percent.startsWith("-")}>{percent}</span>
    <span class="actions">
      <button type="button" class="preview" onclick={onpreview}>
        Preview<span class="sr">{output.name}</span>
      </button>
      <a class="download" href={output.url} download={output.name}>
        Download<span class="sr">{output.name}</span>
      </a>
    </span>
    {#if tip}
      <p class="hint">{tip.text} Try the <a href={tip.href}>{tip.label}</a>.</p>
    {/if}
  {/if}
</li>

<style>
  .row {
    display: grid;
    grid-template-columns: 40px minmax(0, 1fr) auto auto auto;
    grid-template-areas:
      "thumb name sizes change actions"
      ". hint hint hint hint";
    gap: 0.25rem 0.875rem;
    align-items: center;
    padding: 0.625rem 0.875rem;
    border-top: 1px solid var(--line);
    font-size: 0.875rem;
  }

  .row:first-child {
    border-top: 0;
  }

  .thumb {
    grid-area: thumb;
    display: block;
    width: 40px;
    height: 40px;
    overflow: hidden;
    border-radius: 6px;
    background: var(--soft);
  }

  img {
    display: block;
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .tile {
    display: flex;
    align-items: center;
    justify-content: center;
    height: 100%;
    overflow: hidden;
    color: var(--muted);
    font-size: 0.625rem;
    font-weight: 700;
    letter-spacing: 0.02em;
    text-transform: uppercase;
  }

  .name {
    grid-area: name;
    overflow: hidden;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .sizes {
    grid-area: sizes;
    color: var(--muted);
    white-space: nowrap;
  }

  .change {
    grid-area: change;
    min-width: 4ch;
    color: var(--muted);
    text-align: right;
  }

  .change.gain {
    color: var(--gain);
    font-weight: 700;
  }

  .status {
    grid-area: 1 / 3 / 2 / 6;
    color: var(--muted);
    text-align: right;
  }

  .status.error {
    color: #b42318;
  }

  /* The loader shows once its animation is mounted; the text stays for screen readers. */
  .loader {
    display: none;
  }

  /* data-ready is set at run time, so Svelte must not prune it. */
  .loader:global([data-ready]) {
    display: inline-flex;
    justify-content: flex-end;
    width: 112px;
    height: 24px;
    vertical-align: middle;
  }

  .loader :global(svg) {
    display: block;
  }

  .loader:global([data-ready]) + .label {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  .actions {
    grid-area: actions;
    display: flex;
    gap: 0.5rem;
  }

  .preview,
  .download {
    padding: 0.3rem 0.625rem;
    border: 0;
    border-radius: var(--radius-sm);
    font: inherit;
    font-weight: 600;
    text-decoration: none;
    cursor: pointer;
  }

  .preview {
    background: var(--soft);
    color: var(--ink);
  }

  .download {
    background: var(--ink);
    color: var(--surface);
  }

  .preview:hover {
    background: var(--line);
  }

  .hint {
    grid-area: hint;
    margin: 0;
    color: var(--muted);
  }

  .hint a {
    color: var(--ink);
    font-weight: 600;
  }

  .sr {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  @media (max-width: 560px) {
    .row {
      grid-template-columns: 40px minmax(0, 1fr) auto;
      grid-template-areas:
        "thumb name name"
        "thumb sizes change"
        ". actions actions"
        ". hint hint";
      align-items: start;
    }

    .sizes {
      white-space: normal;
    }

    .status {
      grid-area: 2 / 2 / 3 / 4;
      text-align: left;
    }

    .actions {
      margin-top: 0.25rem;
    }
  }
</style>
