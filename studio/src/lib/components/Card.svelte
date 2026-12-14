<script lang="ts">
    let { title = '', children } = $props();
  </script>

  <section>
    {#if title}<h2>{title}</h2>{/if}
    {@render children?.()}
  </section>

  <style>
    section { background: var(--panel); border: 1px solid var(--line); border-radius: 14px; padding: 18px; }
    h2 { margin: 0 0 12px; font-size: 1rem; font-weight: 600; }
  </style>