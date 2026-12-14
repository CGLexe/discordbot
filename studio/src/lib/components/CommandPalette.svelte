<script lang="ts">
  import { filterPalette, nextFocusIndex, type PaletteAction } from '../palette';

  type Props = { open?: boolean; actions?: PaletteAction[]; onclose?: () => void };
  let { open = false, actions = [], onclose = () => {} }: Props = $props();

  let query = $state('');
  let active = $state(0);
  let input: HTMLInputElement | null = $state(null);
  let panel: HTMLDivElement | null = $state(null);
  let previousFocus: HTMLElement | null = null;
  let wasOpen = false;

  const results = $derived(filterPalette(actions, query, 9));

  $effect(() => {
    if (open) {
      if (!wasOpen) {
        previousFocus = document.activeElement instanceof HTMLElement ? document.activeElement : null;
        query = '';
        active = 0;
      }
      wasOpen = true;
      input?.focus();
    } else if (wasOpen) {
      wasOpen = false;
      previousFocus?.focus();
      previousFocus = null;
    }
  });

  $effect(() => {
    if (active >= results.length) active = Math.max(0, results.length - 1);
  });

  // Mantén visible la opción activa al navegar con flechas.
  $effect(() => {
    const id = results[active]?.id;
    if (id) document.getElementById('palette-option-' + id)?.scrollIntoView?.({ block: 'nearest' });
  });

  function move(delta: number) {
    if (results.length === 0) return;
    active = (active + delta + results.length) % results.length;
  }

  function focusableElements(): HTMLElement[] {
    if (!panel) return [];
    return Array.from(panel.querySelectorAll<HTMLElement>('input, button[role="option"]')).filter(
      (element) => !element.hasAttribute('disabled')
    );
  }

  // Mantén el foco dentro del panel: Tab (y Ctrl+Tab) ciclan los elementos
  // enfocables en vez de escapar al fondo de la app.
  function cycleFocus(event: KeyboardEvent) {
    const items = focusableElements();
    if (items.length === 0) return;
    event.preventDefault();
    const current = items.indexOf(document.activeElement as HTMLElement);
    const next = nextFocusIndex(current, items.length, event.shiftKey);
    items[next]?.focus();
    if (next > 0) active = next - 1;
  }

  function handleBackdropKeydown(event: KeyboardEvent) {
    if (event.key === 'Tab') cycleFocus(event);
    else if (event.key === 'Escape') onclose();
  }

  function choose(item: PaletteAction) {
    onclose();
    item.run();
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.key === 'ArrowDown') {
      event.preventDefault(); event.stopPropagation(); move(1);
    } else if (event.key === 'ArrowUp') {
      event.preventDefault(); event.stopPropagation(); move(-1);
    } else if (event.key === 'Enter') {
      event.preventDefault(); event.stopPropagation();
      const item = results[active];
      if (item) choose(item);
    } else if (event.key === 'Escape') {
      event.preventDefault(); event.stopPropagation(); onclose();
    }
  }
</script>

{#if open}
  <div
    class="backdrop"
    role="presentation"
    onclick={(event) => { if (event.target === event.currentTarget) onclose(); }}
    onkeydown={handleBackdropKeydown}
  >
    <div class="palette" bind:this={panel} role="dialog" aria-modal="true" aria-label="Comandos">
      <input
        bind:this={input}
        bind:value={query}
        placeholder="Buscar un comando…"
        aria-label="Buscar un comando"
        role="combobox"
        aria-expanded="true"
        aria-controls="palette-list"
        aria-activedescendant={results[active] ? 'palette-option-' + results[active].id : undefined}
        onkeydown={handleKeydown}
      />
      <div id="palette-list" role="listbox" aria-label="Comandos disponibles">
        {#each results as item, index (item.id)}
          <button
            id={'palette-option-' + item.id}
            type="button"
            role="option"
            tabindex="-1"
            aria-selected={index === active}
            class:active={index === active}
            onclick={() => choose(item)}
            onmouseenter={() => (active = index)}
          >
            <span>{item.label}</span>
            {#if item.hint}<kbd>{item.hint}</kbd>{/if}
          </button>
        {/each}
      </div>
      {#if actions.length === 0}
        <p class="empty">Conecta con el bot para usar comandos.</p>
      {:else if results.length === 0}
        <p class="empty">Sin comandos que coincidan.</p>
      {/if}
      <p class="keys"><kbd>↑</kbd><kbd>↓</kbd> mover · <kbd>Enter</kbd> ejecutar · <kbd>Tab</kbd> ciclar · <kbd>Esc</kbd> cerrar</p>
    </div>
  </div>
{/if}

<style>
  .backdrop {
    position: fixed; inset: 0; z-index: 90;
    display: flex; align-items: flex-start; justify-content: center;
    padding-top: 12vh; background: rgba(0, 0, 0, 0.5);
  }
  .palette {
    width: min(560px, calc(100vw - 32px));
    background: var(--panel); border: 1px solid var(--line);
    border-radius: 14px; padding: 12px;
    box-shadow: 0 20px 60px rgba(0, 0, 0, 0.5);
    animation: palette-in 140ms ease-out;
  }
  @keyframes palette-in { from { opacity: 0; transform: translateY(-6px); } to { opacity: 1; transform: none; } }
  input {
    width: 100%; padding: 10px 12px; border-radius: 9px;
    border: 1px solid var(--line); background: #15120f; color: var(--text);
  }
  #palette-list { display: grid; gap: 2px; margin-top: 8px; max-height: 320px; overflow: auto; }
  [role='option'] {
    display: flex; align-items: center; justify-content: space-between; gap: 10px;
    width: 100%; text-align: left; background: transparent; color: var(--text);
    border: 1px solid transparent; border-radius: 8px; padding: 8px 10px; cursor: pointer;
  }
  [role='option'].active { background: #15120f; border-color: var(--line); }
  [role='option'] span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  kbd {
    background: #15120f; border: 1px solid var(--line); border-radius: 5px;
    padding: 1px 6px; font-size: 0.72rem; color: var(--muted);
  }
  .keys { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; margin: 8px 4px 0; color: var(--muted); font-size: 0.75rem; }
  .empty { margin: 10px 4px; color: var(--muted); font-size: 0.85rem; }
</style>
