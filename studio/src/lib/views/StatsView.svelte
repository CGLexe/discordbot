<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { onMount, untrack } from 'svelte';
  import { Card, Skeleton, EmptyState, ErrorState } from '../components';
  import { explain, unauthorized } from '../api';
  import { formatListeningTime, normalizeStats, type UserStats } from '../stats';

  let { baseUrl = '', token = '', userId = '', onexpired = () => {} } = $props();
  // Prefill con el usuario de la sesión, pero editable para consultar a otros.
  let target = $state(untrack(() => userId));
  let stats = $state<UserStats | null>(null);
  let error = $state('');
  let loading = $state(false);
  let loadSeq = 0;

  let kpis = $derived(
    stats
      ? [
          { label: 'Pistas', value: String(stats.tracksPlayed) },
          { label: 'Tiempo escuchado', value: formatListeningTime(stats.secondsListened) },
          { label: 'Completadas', value: String(stats.completed) },
          { label: 'Saltadas', value: String(stats.skipped) },
          { label: 'Racha', value: String(stats.streak) }
        ]
      : []
  );

  function fail(e: unknown) {
    const message = String(e);
    if (unauthorized(message)) { onexpired(); return; }
    error = explain(message);
  }

  async function load() {
    const id = target.trim();
    if (!id) return;
    const seq = ++loadSeq;
    error = '';
    stats = null;
    loading = true;
    try {
      const data = await invoke<unknown>('api_call', {
        baseUrl,
        token,
        method: 'GET',
        path: '/api/v1/users/' + encodeURIComponent(id) + '/stats',
        body: null
      });
      if (seq === loadSeq) stats = normalizeStats(data);
    } catch (e) {
      if (seq === loadSeq) fail(e);
    } finally {
      if (seq === loadSeq) loading = false;
    }
  }

  onMount(() => {
    if (!target && userId) target = userId;
    void load();
  });
</script>

<Card title="Estadísticas de escucha">
  <div class="toolbar">
    <label>ID de usuario de Discord
      <input
        bind:value={target}
        placeholder="123456789012345678"
        inputmode="numeric"
        onkeydown={(event) => { if (event.key === 'Enter') void load(); }}
      />
    </label>
    <button onclick={load} disabled={loading || !target.trim()}>
      {loading ? 'Consultando…' : 'Consultar'}
    </button>
  </div>

  {#if error}
    <ErrorState message={error} onretry={load} />
  {:else if loading}
    <Skeleton lines={5} />
  {:else if !stats}
    <EmptyState
      title="Consulta las estadísticas de un usuario"
      hint="Escribe su ID de Discord y pulsa Consultar."
    />
  {:else if stats.tracksPlayed === 0 && stats.topArtists.length === 0}
    <EmptyState
      title="Sin estadísticas todavía"
      hint="Este usuario aún no ha escuchado música con el bot."
    />
  {:else}
    <div class="kpis" aria-label="Resumen">
      {#each kpis as kpi (kpi.label)}
        <div class="kpi">
          <span class="label">{kpi.label}</span>
          <strong>{kpi.value}</strong>
        </div>
      {/each}
    </div>

    <h3>Top artistas</h3>
    {#if stats.topArtists.length === 0}
      <p class="hint">Todavía no hay artistas registrados.</p>
    {:else}
      <ol class="artists">
        {#each stats.topArtists as artist, index (index)}
          <li>
            <span class="rank">{index + 1}</span>
            <span class="name">{artist.name}</span>
            <span class="plays">{artist.plays} {artist.plays === 1 ? 'reproducción' : 'reproducciones'}</span>
          </li>
        {/each}
      </ol>
    {/if}
  {/if}
</Card>

<style>
  .toolbar { display: flex; align-items: flex-end; gap: 8px; margin-bottom: 14px; flex-wrap: wrap; }
  .toolbar label { flex: 1 1 240px; margin: 0; }
  .toolbar input { width: 100%; margin-top: 4px; }
  .kpis {
    display: grid; gap: 10px; margin-bottom: 18px;
    grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
  }
  .kpi {
    display: grid; gap: 4px; padding: 12px 14px;
    background: #15120f; border: 1px solid var(--line); border-radius: 10px;
  }
  .kpi .label { color: var(--muted); font-size: 0.78rem; text-transform: uppercase; letter-spacing: 0.04em; }
  .kpi strong { font-size: 1.35rem; font-variant-numeric: tabular-nums; }
  h3 { margin: 0 0 8px; font-size: 0.95rem; font-weight: 600; }
  .artists { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
  .artists li {
    display: flex; align-items: center; gap: 10px;
    background: #15120f; border-radius: 8px; padding: 8px 10px; font-size: 0.9rem;
  }
  .artists .rank { min-width: 20px; color: var(--muted); text-align: right; font-variant-numeric: tabular-nums; }
  .artists .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .artists .plays { color: var(--muted); font-size: 0.8rem; white-space: nowrap; }
</style>