<script lang="ts" generics="T extends string">
  type Props = {
    /** The group's visible name. */
    legend: string;
    /** The radio group name; unique on the page. */
    name: string;
    options: { value: T; label: string }[];
    value: T;
    /** Called after `value` changes. */
    onchange?: () => void;
  };

  let { legend, name, options, value = $bindable(), onchange }: Props = $props();
</script>

<!-- Native radios keep the arrow keys and the screen reader semantics; the labels are the segments. -->
<fieldset class="segmented">
  <legend>{legend}</legend>
  <div class="track">
    {#each options as option (option.value)}
      <label class="segment">
        <input
          type="radio"
          {name}
          value={option.value}
          checked={value === option.value}
          onchange={() => {
            value = option.value;
            onchange?.();
          }}
        />
        <span>{option.label}</span>
      </label>
    {/each}
  </div>
</fieldset>

<style>
  .segmented {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.375rem 0.625rem;
    min-width: 0;
    margin: 0;
    padding: 0;
    border: 0;
  }

  /* A floated legend is laid out as an ordinary flex item, beside the track. */
  legend {
    float: left;
    padding: 0;
    color: var(--muted);
  }

  .track {
    display: flex;
    flex-wrap: wrap;
    gap: 2px;
    padding: 3px;
    border-radius: 10px;
    background: var(--soft);
  }

  .segment {
    position: relative;
    display: block;
    padding: 0.3rem 0.75rem;
    border-radius: var(--radius-sm);
    color: var(--muted);
    cursor: pointer;
    user-select: none;
  }

  .segment:hover {
    color: var(--ink);
  }

  .segment:has(:checked) {
    background: var(--ink);
    color: var(--surface);
    font-weight: 600;
  }

  .segment:has(:focus-visible) {
    outline: 3px solid var(--focus);
    outline-offset: 2px;
  }

  input {
    position: absolute;
    width: 1px;
    height: 1px;
    margin: 0;
    opacity: 0;
    pointer-events: none;
  }
</style>
