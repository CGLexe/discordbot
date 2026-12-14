<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { Card, Skeleton, EmptyState, ErrorState, ConfirmDialog, Icon } from '../components';
  import { explain, unauthorized } from '../api';
  import { finishOperation, startOperation } from '../pending';
  import { toast } from '../toasts.svelte';

  let { baseUrl = '', token = '', userId = '', guild = '', onexpired = () => {} } = $props();
  type Track = { title: string; author: string; uri: string };
  let names = $state<string[] | null>(null);
  let open = $state('');
  let tracks = $state<Track[]>([]);
  let error = $state('');
  let pendingDelete = $state('');
  let newName = $state('');
  let pending = $state<string | null>(null);
  let loadingTracks = $state(false);
  let loadSeq = 0;

  function call(method: string, path: string, body: unknown = null) {
    return invoke<unknown>('api_call', { baseUrl, token, method, path, body });
  }

  function fail(e: unknown) {
    const message = String(e);
    if (unauthorized(message)) { onexpired(); return; }
    error = explain(message);
  }

  function warn(e: unknown) {
    const message = String(e);
    if (unauthorized(message)) { onexpired(); return; }
    toast(explain(message), { tone: 'error' });
  }

  async function load() {
    const seq = ++loadSeq;
    error = '';
    try {
      const data = await call('GET', '/api/v1/users/' + userId + '/playlists') as string[];
      if (seq === loadSeq) names = data;
    } catch (e) {
      if (seq === loadSeq) fail(e);
    }
  }

  async function openPlaylist(name: string) {
    // Segundo clic sobre la misma playlist mientras carga: no repetir.
    if (open === name && loadingTracks) return;
    open = name;
    tracks = [];
    loadingTracks = true;
    try {
      const data = await call('GET', '/api/v1/users/' + userId + '/playlists/' + encodeURIComponent(name)) as { tracks: Track[] };
      if (open === name) tracks = data.tracks;
    } catch (e) {
      if (open === name) warn(e);
    } finally {
      if (open === name) loadingTracks = false;
    }
  }

  async function remove(name: string) {
    const operation = 'delete:' + name;
    const next = startOperation(pending, operation);
    pendingDelete = '';
    if (next === null) return;
    pending = next;
    try {
      await call('DELETE', '/api/v1/users/' + userId + '/playlists/' + encodeURIComponent(name));
      toast('Playlist eliminada.', { tone: 'success' });
      if (open === name) { open = ''; tracks = []; }
      await load();
    } catch (e) { warn(e); }
    finally { pending = finishOperation(pending, operation); }
  }

  async function saveQueue() {
    if (!newName.trim()) return;
    const operation = 'save';
    const next = startOperation(pending, operation);
    if (next === null) return;
    pending = next;
    try {
      await call('POST', '/api/v1/users/' + userId + '/playlists', { name: newName, guild_id: guild });
      toast('Cola guardada como playlist.', { tone: 'success' });
      newName = '';
      await load();
    } catch (e) { warn(e); }
    finally { pending = finishOperation(pending, operation); }
  }

  // Recarga al cambiar de servidor o de usuario; load lee userId, baseUrl y token.
  $effect(() => {
    void guild;
    open = '';
    tracks = [];
    names = null;
    void load();
  });
</script>

<Card title="Tus playlists">
  <div class="save">
    <label>Nombre de la playlist
      <input bind:value={newName} placeholder="Nombre para guardar la cola actual" />
    </label>
    <button onclick={saveQueue} disabled={pending !== null || !newName.trim()}>
      <Icon name="plus" size={14} /> {pending === 'save' ? 'Guardando…' : 'Guardar cola'}
    </button>
  </div>
  {#if error && !names}
    <ErrorState message={error} onretry={load} />
  {:else if !names}
    <Skeleton lines={4} />
  {:else}
    {#if error}
      <div class="error-inline" role="alert">
        <p>{error}</p>
        <button class="ghost small" onclick={load}>Reintentar</button>
      </div>
    {/if}
    {#if names.length === 0}
      <EmptyState title="No tienes playlists guardadas" hint="Guarda la cola actual o usa /playlist save en Discord." />
    {:else}
      <ul>
        {#each names as name (name)}
          <li class:active={open === name}>
            <button class="name" onclick={() => openPlaylist(name)} disabled={pending === 'delete:' + name}>{name}</button>
            <button class="danger" onclick={() => (pendingDelete = name)} disabled={pending !== null}>
              {pending === 'delete:' + name ? 'Borrando…' : 'Borrar'}
            </button>
          </li>
        {/each}
      </ul>
      {#if open}
        <h3>{open}</h3>
        {#if loadingTracks}
          <Skeleton lines={2} />
        {:else if tracks.length === 0}
          <p class="hint">Esta playlist no tiene pistas.</p>
        {:else}
          <table>
            <thead><tr><th>Título</th><th>Artista</th></tr></thead>
            <tbody>
              {#each tracks as track, index (index)}
                <tr><td>{track.title}</td><td>{track.author}</td></tr>
              {/each}
            </tbody>
          </table>
        {/if}
      {/if}
    {/if}
  {/if}
</Card>

<ConfirmDialog
  open={pendingDelete !== ''}
  title="Borrar playlist"
  message={'¿Eliminar «' + pendingDelete + '»? No se puede deshacer.'}
  confirmLabel="Borrar"
  onconfirm={() => remove(pendingDelete)}
  oncancel={() => (pendingDelete = '')}
/>

<style>
  .save { display: flex; align-items: flex-end; gap: 8px; margin-bottom: 14px; flex-wrap: wrap; }
  .save label { flex: 1 1 220px; margin: 0; }
  .save input { width: 100%; padding: 9px 11px; border-radius: 9px; border: 1px solid var(--line); background: #15120f; color: var(--text); }
  .save button { border: 0; border-radius: 9px; padding: 9px 14px; background: var(--accent); color: #1a0f05; font-weight: 600; cursor: pointer; }
  ul { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
  li { display: flex; align-items: center; justify-content: space-between; gap: 10px; background: #15120f; border-radius: 8px; padding: 6px 10px; }
  li.active { outline: 1px solid var(--accent); }
  .name { background: none; border: 0; color: var(--text); font-weight: 600; cursor: pointer; padding: 4px 0; }
  .danger { background: none; border: 1px solid var(--line); color: var(--error); border-radius: 7px; padding: 4px 10px; cursor: pointer; }
  button:disabled { opacity: 0.6; cursor: default; }
  .error-inline { display: flex; align-items: center; justify-content: space-between; gap: 10px; color: var(--error); border: 1px solid var(--error); border-radius: 9px; padding: 6px 10px; margin-bottom: 10px; font-size: 0.85rem; }
  .error-inline p { margin: 0; }
  h3 { margin: 16px 0 8px; font-size: 0.95rem; }
  table { width: 100%; border-collapse: collapse; font-size: 0.85rem; table-layout: fixed; }
  th, td { padding: 6px 4px; border-bottom: 1px solid #241f1b; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  th { text-align: left; color: var(--muted); font-weight: 500; border-bottom-color: var(--line); }
  th:first-child, td:first-child { width: 60%; }
</style>