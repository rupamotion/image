<script lang="ts">
  import type { Snippet } from "svelte";
  import { type Output, READ_ORDER, SOURCE_LABELS } from "../data/tools";

  type Props = {
    /** Formats named first; one entry names it in the title too. */
    accept: Output[];
    onfiles: (files: FileList | null | undefined) => void;
    /** The page's illustration, in a panel above the text. */
    children?: Snippet;
  };

  let { accept, onfiles, children }: Props = $props();

  let dragging = $state(false);

  /** Whether a drag brings files. Dragged text or links are left to the browser. */
  function hasFiles(event: DragEvent): boolean {
    return event.dataTransfer?.types.includes("Files") ?? false;
  }

  function dragover(event: DragEvent) {
    if (!hasFiles(event)) return;
    event.preventDefault();
    dragging = true;
  }

  function dragleave(event: DragEvent) {
    // Moving between elements also fires this; only leaving the window has no target.
    if (event.relatedTarget === null) dragging = false;
  }

  function drop(event: DragEvent) {
    dragging = false;
    if (!hasFiles(event)) return;
    event.preventDefault();
    onfiles(event.dataTransfer?.files);
  }

  // Static, so the server renders it before the formats load.
  const title = $derived(
    accept.length === 1 ? `Drop ${SOURCE_LABELS[accept[0]!]} images here` : "Drop images here",
  );
  const names = $derived(
    [...new Set([...accept, ...READ_ORDER])].map((id) => SOURCE_LABELS[id]).join(", "),
  );
</script>

<!-- The whole page takes drops: a file dropped next to the box would otherwise
     open in the browser, in place of the page and its results. -->
<svelte:window ondragover={dragover} ondragleave={dragleave} ondrop={drop} />

<!-- The whole box is the file input's label: a button for the keyboard and screen readers. -->
<label class="drop" class:dragging>
  <input
    type="file"
    multiple
    onchange={(event) => {
      onfiles(event.currentTarget.files);
      event.currentTarget.value = "";
    }}
  />
  {#if children}
    <span class="panel">{@render children()}</span>
  {/if}
  <strong class="title">{title}</strong>
  <span class="sub">or click to choose files</span>
  <span class="formats">{names}</span>
</label>

<style>
  .drop {
    position: relative;
    display: flex;
    flex-direction: column;
    align-items: center;
    padding: 1.25rem 1.25rem 1.5rem;
    border: 2px dashed var(--ink);
    border-radius: var(--radius-lg);
    background: color-mix(in srgb, var(--surface) 40%, transparent);
    text-align: center;
    cursor: pointer;
    transition: background 120ms;
  }

  .drop:hover,
  .drop.dragging {
    background: var(--surface);
  }

  .drop:has(input:focus-visible) {
    outline: 3px solid var(--focus);
    outline-offset: 3px;
  }

  input {
    position: absolute;
    width: 1px;
    height: 1px;
    opacity: 0;
  }

  .panel {
    display: block;
    width: 100%;
    overflow: hidden;
    border-radius: var(--radius);
    background: var(--soft);
  }

  .title {
    margin-top: 1.125rem;
    font-size: 1.375rem;
    font-weight: 700;
    letter-spacing: -0.01em;
  }

  .sub {
    color: var(--muted);
  }

  .formats {
    margin-top: 0.5rem;
    color: var(--muted);
    font-size: 0.8125rem;
  }
</style>
