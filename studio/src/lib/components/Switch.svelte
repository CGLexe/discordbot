<script lang="ts">
    type Props = { checked?: boolean; label: string; onchange?: (checked: boolean) => void };
  let { checked = false, label, onchange = () => {} }: Props = $props();
  </script>

  <label class="switch">
    <input type="checkbox" {checked} onchange={(e) => onchange((e.currentTarget as HTMLInputElement).checked)} />
    <span class="track" aria-hidden="true"><span class="thumb"></span></span>
    <span>{label}</span>
  </label>

  <style>
    .switch { display: inline-flex; align-items: center; gap: 8px; cursor: pointer; font-size: 0.9rem; }
    input { position: absolute; opacity: 0; }
    .track { width: 36px; height: 20px; border-radius: 999px; background: var(--line); position: relative; transition: background 150ms; }
    .thumb { position: absolute; top: 2px; left: 2px; width: 16px; height: 16px; border-radius: 50%; background: var(--text); transition: transform 150ms; }
    input:checked + .track { background: var(--accent); }
    input:checked + .track .thumb { transform: translateX(16px); }
    input:focus-visible + .track { outline: 2px solid var(--accent); outline-offset: 2px; }
  </style>