<script lang="ts">
    type Option = { value: string; label: string };
  type Props = { options: Option[]; value: string; onselect?: (value: string) => void; label?: string };
  let { options, value, onselect = () => {}, label = '' }: Props = $props();
  </script>

  <div class="segmented" role="group" aria-label={label}>
    {#each options as option}
      <button class:active={option.value === value} onclick={() => onselect(option.value)} aria-pressed={option.value === value}>
        {option.label}
      </button>
    {/each}
  </div>

  <style>
    .segmented { display: inline-flex; background: #15120f; border: 1px solid var(--line); border-radius: 9px; padding: 3px; gap: 2px; }
    button { border: 0; background: transparent; color: var(--muted); padding: 6px 12px; border-radius: 7px; cursor: pointer; font-size: 0.85rem; }
    button.active { background: var(--accent); color: #1a0f05; font-weight: 600; }
    button:focus-visible { outline: 2px solid var(--accent); outline-offset: 1px; }
  </style>