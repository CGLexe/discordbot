<script lang="ts">
    let { title, hint = '' } = $props();
  </script>

  <div class="empty">
    <p class="title">{title}</p>
    {#if hint}<p class="hint">{hint}</p>{/if}
  </div>

  <style>
    .empty { text-align: center; padding: 24px 12px; color: var(--muted); }
    .title { margin: 0; color: var(--text); font-weight: 600; }
    .hint { margin: 6px 0 0; font-size: 0.85rem; }
  </style>