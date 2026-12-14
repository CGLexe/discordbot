<script lang="ts">
    type Props = { value: number; min?: number; max?: number; label?: string; oninput?: (value: number) => void };
  let { value, min = 0, max = 100, label = '', oninput = () => {} }: Props = $props();
  </script>

  <label>
    {#if label}<span>{label} <strong>{value}</strong></span>{/if}
    <input type="range" {min} {max} {value} oninput={(e) => oninput(Number((e.currentTarget as HTMLInputElement).value))} />
  </label>

  <style>
    label { display: block; font-size: 0.85rem; color: var(--muted); }
    strong { color: var(--text); font-weight: 600; }
    input { width: 100%; accent-color: var(--accent); margin-top: 4px; }
  </style>