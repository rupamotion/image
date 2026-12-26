<script module lang="ts">
  /** Two views of one image, as URLs the browser can show. */
  export type Views = { before: string; after: string };
</script>

<script lang="ts">
  import { onMount } from "svelte";

  type Props = {
    /** File name shown in the title bar. */
    title: string;
    /** Labels over the left (original) and right (output) side. */
    beforeLabel: string;
    afterLabel: string;
    /** Resolves to the URLs to compare. */
    load: () => Promise<Views>;
    onclose: () => void;
  };

  let { title, beforeLabel, afterLabel, load, onclose }: Props = $props();

  const MIN_SCALE = 1 / 32;
  const MAX_SCALE = 64;
  const STEP = 1.5;

  let dialog: HTMLDialogElement;
  let stage: HTMLDivElement;
  let views = $state<Views | null>(null);
  let failure = $state<string | null>(null);
  /** The image's size in pixels and the stage's size in CSS pixels. */
  let image = $state({ width: 0, height: 0 });
  let view = $state({ width: 0, height: 0 });
  /** Image scale and the position of its top-left corner on the stage. */
  let scale = $state(1);
  let x = $state(0);
  let y = $state(0);
  /** Zoom to fit: kept while the stage is resized, until the user zooms. */
  let fitted = $state(true);
  /** Where the divider is, as a share of the stage width. */
  let split = $state(0.5);
  let panning = $state(false);

  const shown = $derived({ width: image.width * scale, height: image.height * scale });
  const overflows = $derived(shown.width > view.width + 0.5 || shown.height > view.height + 0.5);
  const percent = $derived(Math.round(scale * 100));

  onMount(() => {
    dialog.showModal();
    load().then(
      (loaded) => (views = loaded),
      (error) => (failure = error instanceof Error ? error.message : String(error)),
    );
    const observer = new ResizeObserver(([entry]) => {
      view = { width: entry.contentRect.width, height: entry.contentRect.height };
      if (fitted) fit();
      else keepInView();
    });
    observer.observe(stage);
    // Wheel zoom needs a listener that may cancel scrolling.
    const wheel = (event: WheelEvent) => {
      event.preventDefault();
      const box = stage.getBoundingClientRect();
      zoomAt(event.deltaY < 0 ? STEP : 1 / STEP, event.clientX - box.left, event.clientY - box.top);
    };
    stage.addEventListener("wheel", wheel, { passive: false });
    return () => {
      observer.disconnect();
      stage.removeEventListener("wheel", wheel);
    };
  });

  function measure(event: Event) {
    const img = event.currentTarget as HTMLImageElement;
    image = { width: img.naturalWidth, height: img.naturalHeight };
    fit();
  }

  /** An image the browser cannot decode would otherwise leave an empty stage. */
  function undecodable(side: string) {
    views = null;
    failure = `this browser cannot show the ${side}`;
  }

  /** The whole image in view, never enlarged past its own size. */
  function fit() {
    if (image.width === 0 || view.width === 0) return;
    scale = Math.min(view.width / image.width, view.height / image.height, 1);
    fitted = true;
    keepInView();
  }

  /** Zooms by `factor`, keeping the image point under (px, py) where it is. */
  function zoomAt(factor: number, px = view.width / 2, py = view.height / 2) {
    const next = Math.min(MAX_SCALE, Math.max(MIN_SCALE, scale * factor));
    x = px - ((px - x) / scale) * next;
    y = py - ((py - y) / scale) * next;
    scale = next;
    fitted = false;
    keepInView();
  }

  /** Centers what fits on the stage and keeps larger images covering it. */
  function keepInView() {
    const width = image.width * scale;
    const height = image.height * scale;
    x =
      width <= view.width ? (view.width - width) / 2 : Math.min(0, Math.max(view.width - width, x));
    y =
      height <= view.height
        ? (view.height - height) / 2
        : Math.min(0, Math.max(view.height - height, y));
  }

  /** Drags the image when it is larger than the stage. */
  function startPan(event: PointerEvent) {
    if (!overflows || event.button !== 0) return;
    const start = { px: event.clientX, py: event.clientY, x, y };
    stage.setPointerCapture(event.pointerId);
    panning = true;
    const move = (moved: PointerEvent) => {
      x = start.x + moved.clientX - start.px;
      y = start.y + moved.clientY - start.py;
      keepInView();
    };
    const end = () => {
      panning = false;
      stage.removeEventListener("pointermove", move);
      stage.removeEventListener("pointerup", end);
      stage.removeEventListener("pointercancel", end);
    };
    stage.addEventListener("pointermove", move);
    stage.addEventListener("pointerup", end);
    stage.addEventListener("pointercancel", end);
  }

  /** Moves the divider; only its handle starts this. */
  function startSlide(event: PointerEvent) {
    if (event.button !== 0) return;
    event.stopPropagation();
    const handle = event.currentTarget as HTMLElement;
    handle.setPointerCapture(event.pointerId);
    const end = () => {
      handle.removeEventListener("pointermove", slideTo);
      handle.removeEventListener("pointerup", end);
      handle.removeEventListener("pointercancel", end);
    };
    handle.addEventListener("pointermove", slideTo);
    handle.addEventListener("pointerup", end);
    handle.addEventListener("pointercancel", end);
  }

  /** Puts the divider under the pointer. */
  function slideTo(event: PointerEvent) {
    const box = stage.getBoundingClientRect();
    split = Math.min(1, Math.max(0, (event.clientX - box.left) / box.width));
  }

  function slideKeys(event: KeyboardEvent) {
    const step = event.shiftKey ? 0.1 : 0.02;
    const moves: Record<string, number> = {
      ArrowLeft: split - step,
      ArrowRight: split + step,
      Home: 0,
      End: 1,
    };
    if (event.key in moves) {
      event.preventDefault();
      split = Math.min(1, Math.max(0, moves[event.key]));
    }
  }

  function zoomKeys(event: KeyboardEvent) {
    if (event.target instanceof HTMLElement && event.target.closest(".handle")) return;
    if (event.key === "+" || event.key === "=") zoomAt(STEP);
    else if (event.key === "-") zoomAt(1 / STEP);
    else if (event.key === "0") fit();
  }

  const transform = $derived(`translate(${x}px, ${y}px) scale(${scale})`);
</script>

<svelte:window onkeydown={zoomKeys} />

<dialog
  bind:this={dialog}
  aria-label={`Preview of ${title}`}
  {onclose}
  onclick={(event) => {
    // A click on the backdrop lands on the dialog itself.
    if (event.target === dialog) dialog.close();
  }}
>
  <div class="frame">
    <div class="bar">
      <h2 {title}>{title}</h2>
      <div class="zoom" role="group" aria-label="Zoom">
        <button
          type="button"
          onclick={() => zoomAt(1 / STEP)}
          aria-label="Zoom out"
          title="Zoom out (-)"
        >
          −
        </button>
        <span class="percent" aria-live="polite">{percent}%</span>
        <button type="button" onclick={() => zoomAt(STEP)} aria-label="Zoom in" title="Zoom in (+)">
          +
        </button>
        <button
          type="button"
          class="fit"
          aria-pressed={fitted}
          onclick={fit}
          title="Zoom to fit (0)"
        >
          Fit
        </button>
      </div>
      <button type="button" class="close" onclick={() => dialog.close()} aria-label="Close preview">
        ×
      </button>
    </div>

    <div
      class="stage"
      class:grab={overflows}
      class:panning
      bind:this={stage}
      onpointerdown={startPan}
      role="presentation"
    >
      {#if views}
        <div class="layer">
          <img
            src={views.before}
            alt={`Original of ${title}`}
            draggable="false"
            class:pixels={scale > 1}
            onload={measure}
            onerror={() => undecodable("original")}
            style:width={`${image.width}px`}
            style:transform
          />
        </div>
        <div class="layer" style:clip-path={`inset(0 0 0 ${split * view.width}px)`}>
          <img
            src={views.after}
            alt={`Output of ${title}`}
            draggable="false"
            class:pixels={scale > 1}
            onerror={() => undecodable("output")}
            style:width={`${image.width}px`}
            style:transform
          />
        </div>
        <span class="tag before">{beforeLabel}</span>
        <span class="tag after">{afterLabel}</span>
        <div class="divider" style:left={`${split * 100}%`}>
          <div
            class="handle"
            role="slider"
            tabindex="0"
            aria-label="Divider between original and output"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={Math.round(split * 100)}
            onpointerdown={startSlide}
            onkeydown={slideKeys}
          ></div>
        </div>
      {/if}
      <!-- Always here, so that screen readers announce what appears in it. The
           page's own status region is silent while this dialog is open. -->
      <div role="status">
        {#if failure}
          <p class="message"><span class="error">Could not show the preview: {failure}</span></p>
        {:else if !views}
          <p class="message"><span>Preparing preview…</span></p>
        {/if}
      </div>
    </div>
  </div>
</dialog>

<style>
  dialog {
    width: min(96vw, 90rem);
    height: min(92vh, 60rem);
    max-width: none;
    max-height: none;
    padding: 0;
    border: 1px solid var(--line);
    border-radius: var(--radius-lg);
    background: var(--surface);
    color: var(--ink);
    overflow: hidden;
  }

  dialog::backdrop {
    background: rgb(19 34 58 / 0.6);
  }

  .frame {
    display: flex;
    flex-direction: column;
    height: 100%;
  }

  .bar {
    display: flex;
    align-items: center;
    gap: 1rem;
    padding: 0.625rem 0.75rem 0.625rem 1rem;
    border-bottom: 1px solid var(--line);
  }

  h2 {
    flex: 1;
    min-width: 0;
    margin: 0;
    font-size: 1rem;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .zoom {
    display: flex;
    align-items: center;
    gap: 0.25rem;
  }

  button {
    min-width: 2.25rem;
    height: 2.25rem;
    padding: 0 0.625rem;
    font: inherit;
    font-weight: 600;
    border: 1px solid var(--line);
    border-radius: var(--radius-sm);
    background: var(--bg);
    color: var(--ink);
    cursor: pointer;
  }

  button:hover {
    border-color: var(--brand);
  }

  .fit[aria-pressed="true"] {
    border-color: var(--brand);
    color: var(--ink);
  }

  .percent {
    min-width: 4.5ch;
    text-align: center;
    font-variant-numeric: tabular-nums;
    color: var(--muted);
  }

  .close {
    font-size: 1.25rem;
    line-height: 1;
  }

  .stage {
    position: relative;
    flex: 1;
    overflow: hidden;
    touch-action: none;
    user-select: none;
    /* A checkerboard shows transparent areas. */
    background-color: var(--bg);
    background-image:
      linear-gradient(45deg, var(--line) 25%, transparent 25%),
      linear-gradient(-45deg, var(--line) 25%, transparent 25%),
      linear-gradient(45deg, transparent 75%, var(--line) 75%),
      linear-gradient(-45deg, transparent 75%, var(--line) 75%);
    background-size: 20px 20px;
    background-position:
      0 0,
      0 10px,
      10px -10px,
      -10px 0;
  }

  .stage.grab {
    cursor: grab;
  }

  .stage.panning {
    cursor: grabbing;
  }

  .layer {
    position: absolute;
    inset: 0;
    pointer-events: none;
  }

  img {
    position: absolute;
    top: 0;
    left: 0;
    max-width: none;
    transform-origin: 0 0;
  }

  img.pixels {
    image-rendering: pixelated;
  }

  .tag {
    position: absolute;
    top: 0.75rem;
    padding: 0.25rem 0.5rem;
    border-radius: 0.375rem;
    background: rgb(0 0 0 / 0.65);
    color: #fff;
    font-size: 0.8125rem;
    font-weight: 600;
    pointer-events: none;
  }

  .tag.before {
    left: 0.75rem;
  }

  .tag.after {
    right: 0.75rem;
  }

  .divider {
    position: absolute;
    top: 0;
    bottom: 0;
    width: 2px;
    margin-left: -1px;
    background: #fff;
    box-shadow: 0 0 0 1px rgb(0 0 0 / 0.35);
    pointer-events: none;
  }

  .handle {
    position: absolute;
    top: 50%;
    left: 50%;
    width: 2.5rem;
    height: 2.5rem;
    transform: translate(-50%, -50%);
    border: 2px solid #fff;
    border-radius: 50%;
    background: var(--brand);
    box-shadow: 0 2px 8px rgb(0 0 0 / 0.4);
    cursor: ew-resize;
    pointer-events: auto;
    touch-action: none;
  }

  .handle::before,
  .handle::after {
    content: "";
    position: absolute;
    top: 50%;
    border: 0.35rem solid transparent;
    transform: translateY(-50%);
  }

  .handle::before {
    left: 0.25rem;
    border-right-color: #fff;
  }

  .handle::after {
    right: 0.25rem;
    border-left-color: #fff;
  }

  .handle:focus-visible {
    outline: 3px solid var(--focus);
    outline-offset: 2px;
  }

  .message {
    position: absolute;
    inset: 0;
    display: grid;
    place-items: center;
    margin: 0;
  }

  /* On a pill, so the text keeps its contrast over the checkerboard. */
  .message span {
    max-width: calc(100% - 2rem);
    padding: 0.5rem 0.875rem;
    border-radius: var(--radius-sm);
    background: var(--surface);
    color: var(--muted);
  }

  .message .error {
    color: #b42318;
  }
</style>
