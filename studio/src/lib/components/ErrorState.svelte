<script lang="ts">
    type Props = { message: string; onretry?: () => void };
  let { message, onretry = () => {} }: Props = $props();
  </script>

  <div class="error" role="alert">
    <p>{message}</p>
    <button onclick={() => onretry()}>Reintentar</button>
  </div>

  <style>
    .error { display: flex; align-items: center; justify-content: space-between; gap: 12px; color: var(--error); }
    p { margin: 0; font-size: 0.9rem; }
    button { border: 1px solid var(--error); background: transparent; color: var(--error); border-radius: 8px; padding: 6px 12px; cursor: pointer; }
  </style>