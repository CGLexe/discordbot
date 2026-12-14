<script lang="ts">
  import { dismissToast, runToastAction, toasts } from '../toasts.svelte';
</script>

<div class="toast-host" aria-live="polite" aria-atomic="false">
  {#each toasts as item (item.id)}
    <div class="toast {item.tone}">
      <p>{item.message}</p>
      {#if item.action}
        <button class="ghost small" onclick={() => runToastAction(item.id)}>{item.action.label}</button>
      {/if}
      <button class="close" aria-label="Cerrar aviso" onclick={() => dismissToast(item.id)}>×</button>
      {#if item.duration > 0}
        <span class="life" style:animation-duration={`${item.duration}ms`} aria-hidden="true"></span>
      {/if}
    </div>
  {/each}
</div>

<style>
  .toast-host {
    position: fixed; right: 18px; top: 18px; z-index: 100;
    display: grid; gap: 8px; width: min(360px, calc(100vw - 36px));
  }
  .toast {
    position: relative; overflow: hidden;
    display: flex; align-items: center; gap: 8px;
    background: var(--panel); border: 1px solid var(--line);
    border-left: 3px solid var(--accent);
    border-radius: 10px; padding: 10px 12px;
    box-shadow: 0 8px 24px rgba(0, 0, 0, 0.35);
  }
  .toast.success { border-left-color: var(--ok); }
  .toast.error { border-left-color: var(--error); }
  .toast p { margin: 0; flex: 1; font-size: 0.85rem; }
  .close {
    background: transparent; border: 0; color: var(--muted);
    padding: 2px 6px; font-size: 1rem; line-height: 1;
  }
  .life {
    position: absolute; left: 0; bottom: 0; height: 3px; width: 100%;
    background: var(--accent); opacity: 0.4; transform-origin: left;
    animation: toast-life linear forwards;
  }
  .toast.success .life { background: var(--ok); }
  .toast.error .life { background: var(--error); }
  @keyframes toast-life { from { transform: scaleX(1); } to { transform: scaleX(0); } }
  @media (prefers-reduced-motion: reduce) { .life { animation: none; } }
</style>
