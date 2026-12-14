import { fireEvent, render, screen } from '@testing-library/svelte';
import { describe, expect, it, vi } from 'vitest';
import ConfirmDialog from './ConfirmDialog.svelte';

describe('ConfirmDialog', () => {
  it('abre el diálogo (fallback de jsdom incluido) y confirma', async () => {
    const onconfirm = vi.fn();
    const oncancel = vi.fn();
    render(ConfirmDialog, {
      props: {
        open: true,
        title: 'Borrar playlist',
        message: '¿Seguro?',
        confirmLabel: 'Borrar',
        onconfirm,
        oncancel
      }
    });

    const dialog = screen.getByRole('dialog') as HTMLDialogElement;
    expect(dialog.hasAttribute('open')).toBe(true);
    expect(dialog.getAttribute('aria-describedby')).toBe('dialog-message');
    expect(document.getElementById('dialog-message')?.textContent).toBe('¿Seguro?');
    await fireEvent.click(screen.getByRole('button', { name: 'Borrar' }));
    expect(onconfirm).toHaveBeenCalledOnce();
    expect(oncancel).not.toHaveBeenCalled();
  });

  it('Escape cancela el cierre nativo', async () => {
    const oncancel = vi.fn();
    render(ConfirmDialog, { props: { open: true, title: 'Borrar', oncancel } });

    const event = new Event('cancel', { cancelable: true });
    await fireEvent(screen.getByRole('dialog'), event);
    expect(event.defaultPrevented).toBe(true);
    expect(oncancel).toHaveBeenCalledOnce();
  });

  it('no se muestra cerrado', () => {
    render(ConfirmDialog, { props: { open: false, title: 'Borrar' } });
    expect(document.querySelector('dialog')?.hasAttribute('open')).toBe(false);
  });
});
