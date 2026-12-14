import { fireEvent, render, screen } from '@testing-library/svelte';
import { beforeEach, describe, expect, it, vi } from 'vitest';
import PlaylistsView from './PlaylistsView.svelte';

const { invoke } = vi.hoisted(() => ({ invoke: vi.fn() }));

vi.mock('@tauri-apps/api/core', () => ({ invoke }));

type CallArgs = { method: string; path: string; body?: unknown };

beforeEach(() => {
  invoke.mockReset();
  invoke.mockImplementation((command: string, args: CallArgs) => {
    if (command !== 'api_call') return Promise.reject(new Error('comando inesperado: ' + command));
    if (args.method === 'GET' && args.path === '/api/v1/users/42/playlists') {
      return Promise.resolve(['Favoritas']);
    }
    if (args.method === 'GET' && args.path === '/api/v1/users/42/playlists/Favoritas') {
      return Promise.resolve({
        tracks: [
          { title: 'Primera', author: 'A', uri: 'https://example.com/misma' },
          { title: 'Segunda', author: 'B', uri: 'https://example.com/misma' }
        ]
      });
    }
    return Promise.reject(new Error('petición inesperada: ' + args.method + ' ' + args.path));
  });
});

describe('PlaylistsView', () => {
  it('muestra pistas con la misma URI sin romper la lista', async () => {
    render(PlaylistsView, { props: { baseUrl: 'http://127.0.0.1:8787', token: 't', userId: '42', guild: '7' } });
    const name = await screen.findByRole('button', { name: 'Favoritas' });
    await fireEvent.click(name);
    expect(await screen.findByText('Primera')).toBeTruthy();
    expect(await screen.findByText('Segunda')).toBeTruthy();
  });
});
