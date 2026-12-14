<script lang="ts">
    let { lines = 3 } = $props();
  </script>

  <div aria-busy="true" aria-label="Cargando">
    {#each Array(lines) as _, i}
      <span style="width: {100 - i * 12}%"></span>
    {/each}
  </div>

  <style>
    div { display: grid; gap: 8px; }
    span { display: block; height: 12px; border-radius: 6px; background: var(--line); animation: pulse 1.2s ease-in-out infinite alternate; }
    @keyframes pulse { from { opacity: 0.5; } to { opacity: 1; } }
    @media (prefers-reduced-motion: reduce) { span { animation: none; } }
  </style>