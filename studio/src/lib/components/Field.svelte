<script lang="ts">
    let { label, hint = '', children } = $props();
  </script>

  <label>
    <span class="label">{label}</span>
    {@render children?.()}
    {#if hint}<span class="hint">{hint}</span>{/if}
  </label>

  <style>
    label { display: block; margin-bottom: 12px; }
    .label { display: block; color: var(--muted); font-size: 0.82rem; margin-bottom: 6px; }
    .hint { display: block; color: var(--muted); font-size: 0.78rem; margin-top: 4px; }
  </style>