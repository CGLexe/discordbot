<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { listen, type UnlistenFn } from '@tauri-apps/api/event';
  import { onDestroy, tick } from 'svelte';
  import { fade } from 'svelte/transition';
  import SettingsView from './lib/views/SettingsView.svelte';
  import HistoryView from './lib/views/HistoryView.svelte';
  import PlaylistsView from './lib/views/PlaylistsView.svelte';
  import StatsView from './lib/views/StatsView.svelte';
  import { CommandPalette, Cover, Icon, Skeleton, ToastHost } from './lib/components';
  import { clearedQuery, explain, formatDuration, playerEventData, sessionExpired, unauthorized } from './lib/api';
  import { seekDeltaSeconds } from './lib/player';
  import { TABS, nextTab, shortcut, type Tab } from './lib/shortcuts';
  import type { PaletteAction } from './lib/palette';
  import { dismissAllToasts, toast } from './lib/toasts.svelte';
  import { loadPreferences, savePreferences } from './lib/preferences';
  import { rememberSearch } from './lib/search';

  type Status = { version: string; uptime_secs: number; guilds: number; lavalink_connected: boolean };
  type Guild = { id: string; name: string | null; queued: number; playing: boolean };
  type Player = {
    title: string; author: string; requester: string; position_ms: number; length_ms: number | null;
    volume: number; loop_mode: string; filter: string; paused: boolean; connected: boolean; queued: number;
  };
  type QueueEntry = { index: number; title: string; author: string; uri: string; duration_ms: number | null; requester: string };
  type Station = { id: string; name: string; genre: string };

  const savedPreferences = loadPreferences();
  let baseUrl = savedPreferences.baseUrl;
  let token = '';
  let status: Status | null = null;
  let guilds: Guild[] = [];
  let selected: string | null = null;
  let player: Player | null = null;
  let queue: QueueEntry[] = [];
  let stations: Station[] = [];
  let station = '';
  let query = '';
  let error = '';
  let busy = false;
  let connected = false;
  let timer: ReturnType<typeof setInterval> | null = null;
  let refreshing = false;
  let refreshSeq = 0;
  let wsActive = false;
  let unlistenEvent: UnlistenFn | null = null;
  let unlistenClosed: UnlistenFn | null = null;
  let reconnectTimer: ReturnType<typeof setTimeout> | null = null;
  let reconnectDelay = 1000;
  let wsState: 'off' | 'live' | 'reconnecting' = 'off';
  type LoginSession = {
    token: string; user_id: string; expires_at: number;
    username?: string | null; global_name?: string | null;
  };
  const TAB_LABELS: Record<Tab, string> = {
    player: 'Reproductor', settings: 'Ajustes', history: 'Historial', playlists: 'Playlists',
    stats: 'Estadísticas'
  };
  let tab: Tab = 'player';
  let userId = savedPreferences.userId;
  let clientId = savedPreferences.clientId;
  let loginUser = '';
  let loginName = '';
  let showToken = false;
  let paletteOpen = false;
  let radioSelect: HTMLSelectElement | null = null;
  let volume = 50;
  let volumeTimer: ReturnType<typeof setTimeout> | null = null;
  let sessionExpires: number | null = null;
  let wsError = '';
  let loadingGuild = false;
  let eventsStopped = false;
  let searchInput: HTMLInputElement | null = null;
  let searchHistory: string[] = [];

  const motionQuery = typeof window !== 'undefined' && typeof window.matchMedia === 'function'
    ? window.matchMedia('(prefers-reduced-motion: reduce)')
    : null;
  let reduceMotion = motionQuery?.matches ?? false;

  function updateReduceMotion(event: MediaQueryListEvent) {
    reduceMotion = event.matches;
  }
  motionQuery?.addEventListener('change', updateReduceMotion);

  $: selectedGuild = guilds.find((guild) => guild.id === selected) ?? null;
  $: savePreferences({ baseUrl, clientId, userId });

  function uptime(secs: number): string {
    const h = Math.floor(secs / 3600);
    const m = Math.floor((secs % 3600) / 60);
    return h > 0 ? `${h} h ${m} min` : `${m} min`;
  }

  async function discordLogin() {
    busy = true;
    error = '';
    loginUser = '';
    loginName = '';
    sessionExpires = null;
    try {
      const session = await invoke<LoginSession>('oauth_login', { baseUrl, clientId: clientId.trim() });
      token = session.token;
      loginUser = session.user_id;
      loginName = session.global_name ?? session.username ?? session.user_id;
      userId = session.user_id;
      sessionExpires = session.expires_at;
      if (sessionExpired(sessionExpires)) expireSession();
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function connect() {
    if (sessionExpired(sessionExpires)) { expireSession(); return; }
    busy = true;
    error = '';
    try {
      status = await invoke<Status>('api_status', { baseUrl, token });
      guilds = await invoke<Guild[]>('api_guilds', { baseUrl, token });
      stations = await invoke<Station[]>('api_call', {
        baseUrl, token, method: 'GET', path: '/api/v1/radio/stations', body: null
      });
      connected = true;
      if (selected === null && guilds.length > 0) await selectGuild(guilds[0].id);
    } catch (e) {
      connected = false;
      status = null;
      guilds = [];
      player = null;
      queue = [];
      handleError(e);
    } finally {
      busy = false;
    }
  }

  async function selectGuild(id: string) {
    if (id !== selected) {
      // La cola y el reproductor del servidor anterior no valen aquí.
      player = null;
      queue = [];
      if (volumeTimer) { clearTimeout(volumeTimer); volumeTimer = null; }
    }
    selected = id;
    reconnectDelay = 1000;
    // Invalida cualquier refresco en vuelo del servidor anterior.
    refreshSeq += 1;
    refreshing = false;
    loadingGuild = true;
    try {
      await refresh();
    } finally {
      loadingGuild = false;
    }
    await startEvents();
  }

  async function stopEvents() {
    wsActive = false;
    if (reconnectTimer) { clearTimeout(reconnectTimer); reconnectTimer = null; }
    wsState = 'off';
    try { await invoke('api_events_stop'); } catch { /* the bot may be gone */ }
    unlistenEvent?.();
    unlistenClosed?.();
    unlistenEvent = null;
    unlistenClosed = null;
    wsActive = false;
  }

  async function startEvents() {
    if (!selected) return;
    await stopEvents();
    try {
      unlistenEvent = await listen<string>('bot-event', (event) => {
        const data = playerEventData(event.payload, selected);
        if (data) player = data as Player;
      });
      unlistenClosed = await listen('bot-events-closed', () => {
        if (!wsActive) return;
        wsActive = false;
        wsState = 'reconnecting';
        wsError = 'El canal de eventos se cerró.';
        scheduleReconnect();
      });
      await invoke('api_events_start', { baseUrl, token, guilds: [selected] });
      wsActive = true;
      wsState = 'live';
      wsError = '';
      eventsStopped = false;
      reconnectDelay = 1000;
    } catch (e) {
      wsActive = false;
      wsState = 'reconnecting';
      wsError = String(e);
      scheduleReconnect();
    }
  }

  function retryEvents() {
    eventsStopped = false;
    reconnectDelay = 1000;
    if (reconnectTimer) { clearTimeout(reconnectTimer); reconnectTimer = null; }
    void startEvents();
  }

  /** Detiene los eventos a petición del usuario, sin ocultar cómo reactivarlos. */
  function stopEventsManually() {
    eventsStopped = true;
    wsError = '';
    void stopEvents();
  }

  function scheduleReconnect() {
    if (!connected || !selected || reconnectTimer) return;
    const delay = reconnectDelay;
    reconnectDelay = Math.min(reconnectDelay * 2, 30000);
    reconnectTimer = setTimeout(() => {
      reconnectTimer = null;
      if (!connected || !selected) return;
      void startEvents();
    }, delay);
  }

  async function call(method: string, path: string, body: unknown = null) {
    if (!selected) return null;
    return invoke<unknown>('api_call', {
      baseUrl, token, method,
      path: path.replace('{guild}', encodeURIComponent(selected)),
      body
    });
  }

  async function refresh() {
    if (!selected || refreshing) return;
    refreshing = true;
    const guild = selected;
    const seq = ++refreshSeq;
    try {
      const p = await invoke<unknown>('api_call', {
        baseUrl, token, method: 'GET',
        path: '/api/v1/guilds/' + encodeURIComponent(guild) + '/player', body: null
      }) as Player;
      const q = await invoke<unknown>('api_call', {
        baseUrl, token, method: 'GET',
        path: '/api/v1/guilds/' + encodeURIComponent(guild) + '/queue', body: null
      }) as QueueEntry[];
      if (seq === refreshSeq && guild === selected && connected) {
        player = p;
        queue = q;
      }
    } catch (e) {
      if (seq === refreshSeq && guild === selected && connected) {
        handleError(e);
      }
    } finally {
      refreshing = false;
    }
  }

  async function action(method: string, path: string, body: unknown = null): Promise<boolean> {
    busy = true;
    error = '';
    try {
      await call(method, path, body);
      await refresh();
      return true;
    } catch (e) {
      handleError(e);
      return false;
    } finally {
      busy = false;
    }
  }

  async function play() {
    const sent = query;
    if (!sent.trim()) return;
    const ok = await action('POST', '/api/v1/guilds/{guild}/player/play', { query: sent });
    if (ok) searchHistory = rememberSearch(searchHistory, sent);
    query = clearedQuery(sent, ok);
  }

  async function enqueue() {
    const sent = query;
    if (!sent.trim()) return;
    const ok = await action('POST', '/api/v1/guilds/{guild}/queue', { query: sent });
    if (ok) searchHistory = rememberSearch(searchHistory, sent);
    query = clearedQuery(sent, ok);
  }

  function submitSearch(event: KeyboardEvent) {
    if (event.key !== 'Enter') return;
    event.preventDefault();
    if (event.shiftKey) void enqueue();
    else void play();
  }

  async function tune() {
    if (!station) return;
    await action('POST', '/api/v1/guilds/{guild}/radio', { station });
  }

  async function seekBy(seconds: number) {
    // The bot parses a bare offset as seconds, not milliseconds.
    await action('POST', '/api/v1/guilds/{guild}/player/seek', { position: seconds > 0 ? `+${seconds}` : `${seconds}` });
  }

  async function setVolume(value: number) {
    await action('PUT', '/api/v1/guilds/{guild}/player/volume', { volume: value });
  }

  // Aplica el volumen tras una pausa de 250 ms y mantiene el valor optimista
  // del slider hasta que el bot confirma el cambio.
  function previewVolume(value: number) {
    volume = value;
    if (volumeTimer) clearTimeout(volumeTimer);
    const timer = setTimeout(() => {
      void setVolume(value).finally(() => {
        if (volumeTimer === timer) {
          volumeTimer = null;
          if (player) volume = player.volume;
        }
      });
    }, 250);
    volumeTimer = timer;
  }

  $: if (player && !volumeTimer) volume = player.volume;

  function progressPercent(p: Player): number {
    return p.length_ms ? Math.min(100, (p.position_ms / p.length_ms) * 100) : 0;
  }

  async function togglePlay() {
    if (!player) return;
    await action('POST', player.paused ? '/api/v1/guilds/{guild}/player/resume' : '/api/v1/guilds/{guild}/player/pause');
  }

  async function skipTrack() {
    await action('POST', '/api/v1/guilds/{guild}/player/skip');
  }

  async function shuffleQueue() {
    await action('POST', '/api/v1/guilds/{guild}/queue/shuffle');
  }

  async function removeFromQueue(entry: QueueEntry) {
    // El servidor se captura ahora: si se cambia de guild antes de pulsar
    // «Re-encolar», la ruta debe seguir apuntando al servidor original.
    const guild = selected;
    if (!guild) return;
    const ok = await action('DELETE', '/api/v1/guilds/{guild}/queue/' + entry.index);
    if (!ok) return;
    toast('Pista quitada de la cola.', {
      tone: 'success',
      action: entry.uri
        ? {
            label: 'Re-encolar',
            run: async () => {
              try {
                await invoke('api_call', {
                  baseUrl, token, method: 'POST',
                  path: '/api/v1/guilds/' + encodeURIComponent(guild) + '/queue',
                  body: { query: entry.uri }
                });
                if (selected === guild) await refresh();
                toast('Pista re-encolada.', { tone: 'success' });
              } catch (e) {
                toast(explain(String(e)), { tone: 'error' });
              }
            }
          }
        : undefined
    });
  }

  /** Busca en la pista actual a partir del clic en la barra de progreso. */
  function seekFromClick(event: MouseEvent) {
    if (!player?.length_ms) return;
    const rect = (event.currentTarget as HTMLElement).getBoundingClientRect();
    if (rect.width === 0) return;
    const fraction = (event.clientX - rect.left) / rect.width;
    const delta = seekDeltaSeconds(fraction, player.length_ms, player.position_ms);
    if (delta !== 0) void seekBy(delta);
  }

  async function focusSearch() {
    tab = 'player';
    await tick();
    searchInput?.focus();
    searchInput?.select();
  }

  function initial(name: string): string {
    return name.trim().charAt(0).toUpperCase() || '?';
  }

  function handleTabKeydown(event: KeyboardEvent) {
    const next = nextTab(tab, event.key);
    if (!next) return;
    event.preventDefault();
    tab = next;
    void tick().then(() => document.getElementById('tab-' + next)?.focus());
  }

  /** Acciones del command palette, construidas desde el estado actual. */
  function paletteActions(): PaletteAction[] {
    if (!connected || !selected) return [];
    const actions: PaletteAction[] = [
      {
        id: 'play',
        label: 'Reproducir la búsqueda',
        hint: 'Enter',
        keywords: ['play', 'musica'],
        run: () => { if (query.trim()) void play(); else void focusSearch(); }
      },
      {
        id: 'enqueue',
        label: 'Encolar la búsqueda',
        hint: 'Shift+Enter',
        keywords: ['cola', 'queue'],
        run: () => { if (query.trim()) void enqueue(); else void focusSearch(); }
      },
      {
        id: 'refresh',
        label: 'Actualizar estado',
        keywords: ['refrescar', 'recargar'],
        run: () => { void refreshAll(); }
      },
      {
        id: 'radio',
        label: station ? 'Sintonizar la emisora elegida' : 'Elegir emisora de radio',
        keywords: ['radio', 'sintonizar'],
        run: () => {
          if (station) { void tune(); return; }
          tab = 'player';
          void tick().then(() => radioSelect?.focus());
        }
      }
    ];
    for (const item of TABS) {
      actions.push({
        id: 'tab:' + item,
        label: 'Ir a ' + TAB_LABELS[item],
        hint: String(TABS.indexOf(item) + 1),
        keywords: ['pestana', 'tab'],
        run: () => { tab = item; }
      });
    }
    for (const item of guilds) {
      actions.push({
        id: 'guild:' + item.id,
        label: 'Cambiar a ' + (item.name ?? item.id),
        keywords: ['servidor', 'guild'],
        run: () => { void selectGuild(item.id); }
      });
    }
    actions.push({
      id: 'disconnect',
      label: 'Desconectar',
      keywords: ['salir', 'cerrar'],
      run: () => { disconnect(); }
    });
    return actions;
  }

  function isEditing(target: EventTarget | null): boolean {
    return target instanceof HTMLElement
      && target.closest('input, textarea, select, button, a, [contenteditable="true"]') !== null;
  }

  function handleKeydown(event: KeyboardEvent) {
    // Mantener pulsada una tecla no debe encadenar acciones (Space alternaría).
    if (event.repeat) return;
    const command = shortcut(event.key, {
      ctrl: event.ctrlKey, meta: event.metaKey, alt: event.altKey, editing: isEditing(event.target)
    });
    if (!command) return;
    switch (command) {
      case 'toggle':
        if (!connected || !player) return;
        event.preventDefault();
        void togglePlay();
        break;
      case 'seek-back':
      case 'seek-forward':
        if (!connected || !selected) return;
        event.preventDefault();
        void seekBy(command === 'seek-back' ? -10 : 10);
        break;
      case 'volume-up':
      case 'volume-down':
        if (!connected || !player) return;
        event.preventDefault();
        previewVolume(Math.min(150, Math.max(0, volume + (command === 'volume-up' ? 5 : -5))));
        break;
      case 'tab-player':
      case 'tab-settings':
      case 'tab-history':
      case 'tab-playlists':
      case 'tab-stats':
        if (!connected || !selected) return;
        tab = command.replace('tab-', '') as Tab;
        break;
      case 'search':
        event.preventDefault();
        void focusSearch();
        break;
      case 'palette':
        event.preventDefault();
        paletteOpen = !paletteOpen;
        break;
      case 'escape':
        if (document.querySelector('dialog[open]')) return;
        if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
        break;
    }
  }

  /** Avisa de que la sesión ya no vale y vuelve al formulario de conexión. */
  function expireSession() {
    const wasOAuth = loginUser !== '';
    disconnect();
    if (wasOAuth) userId = '';
    error = wasOAuth
      ? 'Tu sesión de Discord caducó. Vuelve a iniciar sesión.'
      : 'El token de la API no es válido o caducó. Vuelve a conectar.';
  }

  /** Traduce un error del bot; si el token ya no vale, expira la sesión. */
  function handleError(e: unknown) {
    const message = String(e);
    if (unauthorized(message)) { expireSession(); return; }
    error = explain(message);
  }

  /** Actualiza estado y servidores además del reproductor. */
  async function refreshAll() {
    busy = true;
    try {
      status = await invoke<Status>('api_status', { baseUrl, token });
      guilds = await invoke<Guild[]>('api_guilds', { baseUrl, token });
      await refresh();
    } catch (e) {
      handleError(e);
    } finally {
      busy = false;
    }
  }

  function disconnect() {
    void stopEvents();
    connected = false;
    status = null;
    guilds = [];
    player = null;
    queue = [];
    selected = null;
    token = '';
    loginUser = '';
    loginName = '';
    paletteOpen = false;
    sessionExpires = null;
    wsError = '';
    loadingGuild = false;
    eventsStopped = false;
    dismissAllToasts();
    tab = 'player';
    reconnectDelay = 1000;
    error = '';
  }

  // Live updates arrive over the websocket; polling is only a safety net.
  timer = setInterval(() => {
    if (connected && selected && !busy && !wsActive) void refresh();
  }, 2000);
  onDestroy(() => {
    if (timer) clearInterval(timer);
    if (volumeTimer) clearTimeout(volumeTimer);
    motionQuery?.removeEventListener('change', updateReduceMotion);
    void stopEvents();
  });
</script>

<svelte:window onkeydown={handleKeydown} />

<main class:with-dock={connected && selected !== null}>
  <header>
    <h1>Discord Bot <span>Studio</span></h1>
    <p class="tagline">Panel de escritorio para tu bot de música.</p>
  </header>

  {#if !connected}
    <section class="card">
      <h2>Conectar con el bot</h2>
      <label>URL del bot
        <input bind:value={baseUrl} placeholder="http://127.0.0.1:8787" />
      </label>
      <div class="token-row">
        <label>Token de la API
          <input bind:value={token} type={showToken ? 'text' : 'password'} placeholder="data/api_token" />
        </label>
        <button class="ghost small" aria-pressed={showToken} onclick={() => (showToken = !showToken)}>
          {showToken ? 'Ocultar' : 'Mostrar'}
        </button>
      </div>
      <p class="hint">El token se usa solo en esta sesión; no se guarda en disco.</p>
      <div class="remote">
        <h3>Modo remoto</h3>
        <label>Client ID de la app OAuth de Discord
          <input bind:value={clientId} placeholder="123456789012345678" />
        </label>
        <p class="hint">Registra <code>http://127.0.0.1:3117/callback</code> como redirect en tu app de Discord.</p>
        <button class="ghost" onclick={discordLogin} disabled={busy || !clientId.trim()}>Iniciar sesión con Discord</button>
        {#if loginUser}
          <p class="hint">Sesión iniciada como {loginName || loginUser}. Pulsa Conectar para usarla.</p>
        {/if}
      </div>
      {#if !loginUser}
        <label>ID de usuario de Discord (para playlists, opcional)
          <input bind:value={userId} placeholder="123456789012345678" />
        </label>
      {/if}
      <button onclick={connect} disabled={busy}>{busy ? 'Conectando…' : 'Conectar'}</button>
      {#if error}<p class="error" role="alert">{error}</p>{/if}
    </section>
  {:else}
    <section class="card">
      <div class="row">
        <h2>Estado</h2>
        <div class="actions">
          <button class="ghost" onclick={() => (paletteOpen = true)} title="Comandos (Ctrl+K)">Comandos</button>
          <button class="ghost" onclick={refreshAll} disabled={busy}>Actualizar</button>
          <button class="ghost" onclick={disconnect}>Desconectar</button>
        </div>
      </div>
      {#if status}
        <dl class="status">
          <div><dt>Versión</dt><dd>{status.version}</dd></div>
          <div><dt>Tiempo activo</dt><dd>{uptime(status.uptime_secs)}</dd></div>
          <div><dt>Servidores</dt><dd>{status.guilds}</dd></div>
          <div><dt>Lavalink</dt><dd class:ok={status.lavalink_connected}>{status.lavalink_connected ? 'Conectado' : 'Desconectado'}</dd></div>
        </dl>
      {/if}
    </section>

    <section class="card guild-card">
      <div class="row">
        <div class="guild-summary">
          {#if selectedGuild}
            <span class="guild-avatar" aria-hidden="true">{initial(selectedGuild.name ?? selectedGuild.id)}</span>
            <h2 title={selectedGuild.name ?? selectedGuild.id}>{selectedGuild.name ?? selectedGuild.id}</h2>
            {#if selectedGuild.playing}
              <span class="badge"><Icon name="play" size={10} /> Sonando</span>
            {/if}
            <span class="badge">{selectedGuild.queued} en cola</span>
          {:else}
            <h2>Servidor</h2>
          {/if}
        </div>
        <select aria-label="Servidor" value={selected ?? ''} onchange={(e) => selectGuild((e.currentTarget as HTMLSelectElement).value)}>
          {#each guilds as guild (guild.id)}
            <option value={guild.id}>{guild.name ?? guild.id}</option>
          {/each}
        </select>
      </div>
      {#if guilds.length === 0}<p class="hint">El bot no está en ningún servidor todavía.</p>{/if}
    </section>

    {#if selected}
      <div class="tabs" role="tablist" aria-label="Secciones" tabindex="-1" onkeydown={handleTabKeydown}>
        <button role="tab" id="tab-player" title="Reproductor (1)" aria-controls={tab === 'player' ? 'panel-player' : undefined} aria-selected={tab === 'player'} tabindex={tab === 'player' ? 0 : -1} class:active={tab === 'player'} onclick={() => (tab = 'player')}><Icon name="play" size={14} /> Reproductor</button>
        <button role="tab" id="tab-settings" title="Ajustes (2)" aria-controls={tab === 'settings' ? 'panel-settings' : undefined} aria-selected={tab === 'settings'} tabindex={tab === 'settings' ? 0 : -1} class:active={tab === 'settings'} onclick={() => (tab = 'settings')}><Icon name="settings" size={14} /> Ajustes</button>
        <button role="tab" id="tab-history" title="Historial (3)" aria-controls={tab === 'history' ? 'panel-history' : undefined} aria-selected={tab === 'history'} tabindex={tab === 'history' ? 0 : -1} class:active={tab === 'history'} onclick={() => (tab = 'history')}><Icon name="history" size={14} /> Historial</button>
        <button role="tab" id="tab-playlists" title="Playlists (4)" aria-controls={tab === 'playlists' ? 'panel-playlists' : undefined} aria-selected={tab === 'playlists'} tabindex={tab === 'playlists' ? 0 : -1} class:active={tab === 'playlists'} onclick={() => (tab = 'playlists')}><Icon name="playlist" size={14} /> Playlists</button>
        <button role="tab" id="tab-stats" title="Estadísticas (5)" aria-controls={tab === 'stats' ? 'panel-stats' : undefined} aria-selected={tab === 'stats'} tabindex={tab === 'stats' ? 0 : -1} class:active={tab === 'stats'} onclick={() => (tab = 'stats')}><Icon name="chart" size={14} /> Estadísticas</button>
      </div>

      {#if error}
        <div class="error-bar" role="alert">
          <p>{error}</p>
          <button class="ghost small" onclick={() => (error = '')}>Cerrar</button>
        </div>
      {/if}

      {#if wsState === 'reconnecting'}
        <div class="ws-warning" role="alert">
          <p>Eventos en vivo desconectados{wsError ? `: ${wsError}` : ''}. El panel sigue actualizándose por sondeo.</p>
          <button class="ghost small" onclick={retryEvents} disabled={busy}>Reintentar</button>
          <button class="ghost small" onclick={stopEventsManually}>Detener</button>
        </div>
      {:else if eventsStopped}
        <div class="ws-warning" role="status">
          <p>Eventos en vivo detenidos. El panel sigue actualizándose por sondeo.</p>
          <button class="ghost small" onclick={retryEvents}>Reactivar</button>
        </div>
      {/if}

      {#key tab}
      <div class="tab-content" role="tabpanel" id={'panel-' + tab} aria-labelledby={'tab-' + tab} in:fade={{ duration: reduceMotion ? 0 : 160 }}>
      {#if tab === 'player'}
      <section class="card">
        <div class="row">
          <h2>Reproduciendo</h2>
          <span class="badge">{player ? (!player.connected ? 'Sin voz' : player.paused ? 'En pausa' : 'En directo') : loadingGuild ? 'Cargando…' : 'Sin reproductor'}</span>
        </div>
        {#if loadingGuild && !player}
          <Skeleton lines={4} />
        {:else if player}
          <div class="now-playing">
            <Cover title={player.title} author={player.author} size={44} />
            <div>
              <p class="track"><strong>{player.title}</strong> <span class="muted">· {player.author}</span></p>
              <p class="hint">{player.queued} en cola · repetición {player.loop_mode} · filtro {player.filter}</p>
            </div>
          </div>
        {:else}
          <p class="hint">No hay nada sonando. Únete a un canal de voz desde Discord con /join y reproduce algo.</p>
        {/if}
      </section>

      <section class="card">
        <h2>Reproducir o encolar</h2>
        <div class="inline">
          <label>Buscar o encolar
            <input bind:this={searchInput} bind:value={query} title="Buscar (/) · Comandos (Ctrl+K)" placeholder="URL de YouTube o búsqueda (Shift+Enter encola)" onkeydown={submitSearch} />
          </label>
          <button class="ghost small" aria-label="Limpiar búsqueda" title="Limpiar" onclick={() => (query = '')} disabled={!query}>×</button>
          <button onclick={play} disabled={busy}>Reproducir</button>
          <button class="ghost" onclick={enqueue} disabled={busy}>Encolar</button>
        </div>
        {#if searchHistory.length > 0}
          <div class="search-history" aria-label="Búsquedas recientes">
            {#each searchHistory as item (item)}
              <button class="ghost small" title="Reutilizar búsqueda" onclick={() => (query = item)}>{item}</button>
            {/each}
          </div>
        {/if}
      </section>

      <section class="card">
        <div class="row">
          <h2>Radio</h2>
          <div class="inline">
            <select aria-label="Emisora" bind:this={radioSelect} bind:value={station}>
              <option value="">Elige una emisora</option>
              {#each stations as s (s.id)}<option value={s.id}>{s.name} · {s.genre}</option>{/each}
            </select>
            <button onclick={tune} disabled={busy || !station}><Icon name="radio" size={14} /> Sintonizar</button>
          </div>
        </div>
      </section>

      <section class="card">
        <div class="row">
          <h2>Cola ({queue.length})</h2>
          <button class="ghost" onclick={shuffleQueue} disabled={busy || queue.length < 2}><Icon name="shuffle" size={14} /> Barajar</button>
        </div>
        {#if loadingGuild}
          <Skeleton lines={3} />
        {:else}
          <ul class="queue">
            {#if player}
              <li class="playing">
                <span class="index"><Icon name="play" size={12} /></span>
                <span class="name">{player.title}<small>{player.author} · {player.length_ms === null ? 'EN VIVO' : formatDuration(player.length_ms)} · {player.requester} · Sonando ahora</small></span>
              </li>
            {/if}
            {#each queue as entry (entry.index)}
              <li>
                <span class="index">{entry.index}</span>
                <span class="name">{entry.title}<small>{entry.author} · {formatDuration(entry.duration_ms)} · {entry.requester}</small></span>
                <span class="actions">
                  <button class="ghost small" aria-label={'Ir a ' + entry.title} title="Ir a esta pista" onclick={() => action('POST', '/api/v1/guilds/{guild}/queue/' + entry.index + '/jump')} disabled={busy}><Icon name="play" size={12} /></button>
                  <button class="ghost small" aria-label={'Quitar ' + entry.title} title="Quitar de la cola" onclick={() => removeFromQueue(entry)} disabled={busy}><Icon name="trash" size={12} /></button>
                </span>
              </li>
            {/each}
          </ul>
          {#if queue.length === 0}
            <div class="queue-empty">
              <p class="hint">{player ? 'No hay más pistas en cola.' : 'La cola está vacía.'}</p>
              <button class="ghost small" onclick={focusSearch}><Icon name="search" size={14} /> Buscar algo para encolar</button>
            </div>
          {/if}
        {/if}
      </section>
      {:else if tab === 'settings'}
        <SettingsView baseUrl={baseUrl} token={token} guild={selected} onexpired={expireSession} />
      {:else if tab === 'history'}
        <HistoryView baseUrl={baseUrl} token={token} guild={selected} onexpired={expireSession} />
      {:else if tab === 'stats'}
        <StatsView baseUrl={baseUrl} token={token} userId={userId} onexpired={expireSession} />
      {:else if userId}
        <PlaylistsView baseUrl={baseUrl} token={token} userId={userId} guild={selected} onexpired={expireSession} />
      {:else}
        <p class="hint">Escribe tu ID de usuario de Discord al conectar para ver tus playlists.</p>
      {/if}
      </div>
      {/key}
    {/if}

    {#if selected}
      <aside class="dock" class:expanded={tab === 'player'} aria-label="Reproductor">
        {#if player}
          <Cover title={player.title} author={player.author} size={38} />
          <div class="dock-info">
            <span class="dock-title" title={player.title}>{player.title}</span>
            <span class="dock-sub">{player.author}</span>
          </div>
          <div class="progress dock-progress">
            {#if tab === 'player'}<span class="time">{formatDuration(player.position_ms)}</span>{/if}
            <!-- La barra es un progressbar informativo; el seek por clic es una mejora de puntero y el teclado usa las flechas globales. -->
            <!-- svelte-ignore a11y_click_events_have_key_events a11y_no_noninteractive_element_interactions -->
            <div
              class="bar"
              class:seekable={player.length_ms !== null}
              role="progressbar"
              aria-label="Progreso de la pista"
              aria-valuemin={player.length_ms === null ? undefined : 0}
              aria-valuemax={player.length_ms ?? undefined}
              aria-valuenow={player.length_ms ? Math.min(player.position_ms, player.length_ms) : undefined}
              aria-valuetext={player.length_ms === null ? 'EN VIVO' : undefined}
              title={player.length_ms !== null ? 'Clic para buscar' : 'En directo'}
              onclick={seekFromClick}
            >
              <div class="fill" style:width={`${progressPercent(player)}%`}></div>
            </div>
            {#if tab === 'player'}<span class="time">{player.length_ms === null ? 'EN VIVO' : formatDuration(player.length_ms)}</span>{/if}
          </div>
          <div class="controls dock-controls">
            <button class="icon" aria-label={player.paused ? 'Reanudar' : 'Pausar'} title={player.paused ? 'Reanudar (Space)' : 'Pausar (Space)'} onclick={togglePlay} disabled={busy}>
              <Icon name={player.paused ? 'play' : 'pause'} size={18} />
            </button>
            <button class="icon" aria-label="Saltar pista" title="Saltar" onclick={skipTrack} disabled={busy}>
              <Icon name="skip" size={18} />
            </button>
            {#if tab === 'player'}
              <button class="ghost small" title="Retroceder 10 s (←)" onclick={() => seekBy(-10)} disabled={busy}>−10 s</button>
              <button class="ghost small" title="Avanzar 10 s (→)" onclick={() => seekBy(10)} disabled={busy}>+10 s</button>
              <button class="icon" aria-label="Barajar la cola" title="Barajar" onclick={shuffleQueue} disabled={busy || queue.length < 2}>
                <Icon name="shuffle" size={16} />
              </button>
              <button class="ghost small" onclick={() => action('POST', '/api/v1/guilds/{guild}/player/stop')} disabled={busy}>Parar</button>
            {/if}
            <label class="volume dock-volume" title="Volumen (↑/↓)">
              <Icon name="volume" size={16} />
              <input type="range" min="0" max="150" aria-label="Volumen" value={volume}
                oninput={(e) => previewVolume(Number((e.currentTarget as HTMLInputElement).value))} />
            </label>
          </div>
        {:else}
          <p class="hint">Nada sonando ahora mismo.</p>
          <button class="ghost small" onclick={() => (tab = 'player')}>Abrir reproductor</button>
        {/if}
      </aside>
    {/if}
  {/if}

  <CommandPalette open={paletteOpen} actions={paletteActions()} onclose={() => (paletteOpen = false)} />
  <ToastHost />
</main>

<style>
  .tabs { display: flex; gap: 6px; margin-bottom: 4px; flex-wrap: wrap; }
  .tabs button {
    background: transparent; color: var(--muted); border: 1px solid transparent;
    padding: 7px 12px; border-radius: 8px; font-weight: 500;
  }
  .tabs button.active { color: var(--text); background: #15120f; border-color: var(--line); }
  .remote { border-top: 1px solid var(--line); margin-top: 16px; padding-top: 14px; }
  .remote h3 { margin: 0 0 10px; font-size: 0.95rem; font-weight: 600; }
  code { background: #15120f; padding: 1px 5px; border-radius: 5px; }

  .track { margin: 0 0 4px; font-size: 1.05rem; }
  .muted { color: var(--muted); font-weight: 400; }
  .badge {
    display: inline-flex; align-items: center; gap: 4px;
    border: 1px solid var(--line); border-radius: 999px; padding: 3px 10px;
    color: var(--muted); font-size: 0.75rem; white-space: nowrap;
  }

  .progress { display: flex; align-items: center; gap: 10px; margin: 8px 0 14px; color: var(--muted); font-size: 0.8rem; font-variant-numeric: tabular-nums; }
  .bar { flex: 1; height: 8px; background: #15120f; border: 1px solid var(--line); border-radius: 999px; overflow: hidden; }
  .fill { height: 100%; background: var(--accent); border-radius: 999px; transition: width 0.2s linear; }

  .controls { display: flex; flex-wrap: wrap; gap: 8px; margin-bottom: 12px; }
  .volume { display: flex; align-items: center; gap: 10px; margin-bottom: 10px; }
  .volume input { flex: 1; margin: 0; }

  .inline { display: flex; align-items: flex-end; gap: 8px; flex-wrap: wrap; }
  .inline label { flex: 1 1 220px; margin: 0; }
  .inline input { margin-top: 4px; }
  .inline select { flex: 1 1 200px; }

  .queue { list-style: none; margin: 0; padding: 0; display: grid; gap: 6px; }
  .queue li { display: flex; align-items: center; gap: 10px; background: #15120f; border-radius: 8px; padding: 6px 10px; }
  .index { min-width: 22px; text-align: right; color: var(--muted); font-variant-numeric: tabular-nums; }
  .queue .name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .queue .name small { display: block; color: var(--muted); font-size: 0.78rem; }
  .queue .actions { display: flex; gap: 6px; flex-shrink: 0; }
  .small { padding: 4px 10px; font-size: 0.8rem; }

  .error-bar {
    display: flex; align-items: center; justify-content: space-between; gap: 8px;
    border: 1px solid var(--error); border-radius: 10px; padding: 8px 12px;
    margin-bottom: 12px; color: var(--error); font-size: 0.9rem;
  }
  .error-bar p { margin: 0; }
  .ws-warning {
    display: flex; align-items: center; gap: 8px; flex-wrap: wrap;
    border: 1px solid var(--line); border-radius: 10px; padding: 8px 12px;
    margin-bottom: 12px; color: var(--muted); font-size: 0.85rem;
  }
  .ws-warning p { margin: 0; flex: 1 1 240px; }

  main.with-dock { padding-bottom: 180px; }
  .tab-content { display: block; }
  .tabs button { display: inline-flex; align-items: center; gap: 6px; }

  .queue li.playing { border-left: 3px solid var(--accent); background: #201a16; }
  .queue .actions { opacity: 0; transition: opacity 150ms ease; }
  .queue li:hover .actions, .queue li:focus-within .actions { opacity: 1; }
  .queue-empty { display: flex; align-items: center; justify-content: space-between; gap: 10px; flex-wrap: wrap; }
  .queue-empty .hint { margin: 0; }

  .dock {
    position: fixed; left: 50%; bottom: 12px; transform: translateX(-50%);
    z-index: 40; width: min(832px, calc(100vw - 24px));
    display: flex; align-items: center; gap: 12px; flex-wrap: wrap;
    padding: 10px 14px; border: 1px solid var(--line); border-radius: 14px;
    background: rgba(29, 25, 22, 0.96); box-shadow: 0 12px 32px rgba(0, 0, 0, 0.45);
    backdrop-filter: blur(8px);
  }
  .dock.expanded { padding: 14px 18px; }
  .dock-info { flex: 1 1 160px; min-width: 0; display: grid; }
  .dock-title { font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .dock-sub { color: var(--muted); font-size: 0.78rem; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .dock-progress { margin: 0; flex: 2 1 240px; font-size: 0.75rem; }
  .dock-progress .bar { height: 6px; }
  .dock-progress .bar.seekable { cursor: pointer; }
  .dock-progress .bar.seekable:hover { border-color: var(--accent); }
  .dock-progress .fill { transition: width 150ms linear; }
  .dock-controls { margin: 0; align-items: center; }
  .dock-volume { margin: 0; flex: 0 1 auto; }
  .dock-volume input { width: 110px; }
  .dock.expanded .dock-volume input { width: 140px; }
  .icon {
    display: inline-flex; align-items: center; justify-content: center;
    min-width: 34px; height: 34px; padding: 0 8px;
    background: transparent; color: var(--text); border: 1px solid var(--line);
  }
  .icon:hover:not(:disabled) { border-color: var(--accent); color: var(--accent-soft); }
  @media (hover: none) { .queue .actions { opacity: 1; } }

  .guild-summary { display: flex; align-items: center; gap: 8px; min-width: 0; }
  .guild-summary h2 { margin: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .guild-avatar {
    display: grid; place-items: center; width: 28px; height: 28px;
    border-radius: 50%; background: #15120f; border: 1px solid var(--line);
    color: var(--accent-soft); font-weight: 700; flex-shrink: 0;
  }
  .guild-card select { margin: 0; padding: 7px 10px; font-size: 0.85rem; max-width: 220px; }
  .search-history { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 10px; }
  .token-row { display: flex; align-items: flex-end; gap: 8px; }
  .token-row label { flex: 1; margin-bottom: 0; }
  .now-playing { display: flex; align-items: center; gap: 12px; }
  .now-playing .hint { margin: 2px 0 0; }
</style>