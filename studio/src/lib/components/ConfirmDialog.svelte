<script lang="ts">
  type Props = { open?: boolean; title?: string; message?: string; confirmLabel?: string; onconfirm?: () => void; oncancel?: () => void };
  let { open = false, title = '', message = '', confirmLabel = 'Confirmar', onconfirm = () => {}, oncancel = () => {} }: Props = $props();
  let dialog: HTMLDialogElement | null = $state(null);

  // <dialog> nativo: showModal() da focus trap, Escape y backdrop gratis.
  // El fallback al atributo cubre entornos sin HTMLDialogElement (jsdom).
  $effect(() => {
    const element = dialog;
    if (!element) return;
    const isOpen = element.hasAttribute('open');
    if (open && !isOpen) {
      if (typeof element.showModal === 'function') element.showModal();
      else element.setAttribute('open', '');
    } else if (!open && isOpen) {
      if (typeof element.close === 'function') element.close();
      else element.removeAttribute('open');
    }
  });

  function handleCancel(event: Event) {
    event.preventDefault();
    oncancel();
  }
</script>

<dialog
  bind:this={dialog}
  aria-labelledby="dialog-title"
  aria-describedby="dialog-message"
  oncancel={handleCancel}
  onclose={() => { if (open) oncancel(); }}
  onclick={(e) => { if (e.target === dialog) oncancel(); }}
>
  <h2 id="dialog-title">{title}</h2>
  <p id="dialog-message">{message}</p>
  <div class="actions">
    <button class="ghost" onclick={() => oncancel()}>Cancelar</button>
    <button class="danger" onclick={() => onconfirm()}>{confirmLabel}</button>
  </div>
</dialog>

<style>
  dialog {
    background: var(--panel); color: var(--text); border: 1px solid var(--line);
    border-radius: 14px; padding: 20px; width: min(420px, 90vw);
  }
  dialog::backdrop { background: rgba(0, 0, 0, 0.55); }
  h2 { margin: 0 0 8px; font-size: 1.05rem; }
  p { margin: 0 0 16px; color: var(--muted); font-size: 0.9rem; }
  .actions { display: flex; justify-content: flex-end; gap: 8px; }
  button { border-radius: 8px; padding: 8px 14px; cursor: pointer; border: 0; font-weight: 600; }
  .ghost { background: transparent; color: var(--text); border: 1px solid var(--line); }
  .danger { background: var(--error); color: #1a0505; }
</style>
