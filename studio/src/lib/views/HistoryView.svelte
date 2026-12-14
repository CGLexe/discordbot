<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { Card, Skeleton, EmptyState, ErrorState } from '../components';
  import { explain, unauthorized } from '../api';

  let { baseUrl = '', token = '', guild = '', onexpired = () => {} } = $props();
  type Entry = { index: number; title: string };
  let entries = $state<Entry[] | null>(null);
  let error = $state('');
  let loading = $state(false);

  function fail(e: unknown) {
    const message = String(e);
    if (unauthorized(message)) { onexpired(); return; }
    error = explain(message);
  }

  async function load() {
    const target = guild;
    error = '';
    entries = null;
    loading = true;
    try {
      const data = await invoke<Entry[]>('api_call', { baseUrl, token, method: 'GET', path: '/api/v1/guilds/' + target + '/history', body: null });
      if (target === guild) entries = data;
    } catch (e) {
      if (target === guild) fail(e);
    } finally {
      loading = false;
    }
  }

  // Recarga al cambiar de servidor (load lee guild, baseUrl y token).
  $effect(() => {
    void load();
  });
</script>

<Card title="Historial reciente">
  <div class="toolbar">
    <button class="ghost small" onclick={load} disabled={loading}>{loading ? 'Cargando…' : 'Actualizar'}</button>
  </div>
  {#if error}
    <ErrorState message={error} onretry={load} />
  {:else if !entries}
    <Skeleton lines={6} />
  {:else if entries.length === 0}
    <EmptyState title="Todavía no se ha reproducido ninguna pista" hint="El historial vive en esta sesión del bot y se pierde al reiniciar." />
  {:else}
    <ol>
      {#each entries as entry (entry.index)}
        <li><span>{entry.index}</span> {entry.title}</li>
      {/each}
    </ol>
  {/if}
</Card>

<style>
  .toolbar { display: flex; justify-content: flex-end; margin-bottom: 8px; }
  ol { margin: 0; padding: 0; list-style: none; display: grid; gap: 6px; }
  li { padding: 8px 10px; background: #15120f; border-radius: 8px; font-size: 0.9rem; }
  li span { color: var(--muted); margin-right: 8px; }
</style>