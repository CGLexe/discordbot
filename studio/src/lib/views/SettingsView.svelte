<script lang="ts">
  import { invoke } from '@tauri-apps/api/core';
  import { Card, Field, Switch, Segmented, Slider, Skeleton, ErrorState } from '../components';
  import { explain, unauthorized } from '../api';
  import { toast } from '../toasts.svelte';

  let { baseUrl = '', token = '', guild = '', onexpired = () => {} } = $props();
  type Settings = { dj_role: string | null; volume: number; loop_mode: string; mode_247: boolean; autoplay: boolean; locale: string | null };
  let settings = $state<Settings | null>(null);
  let error = $state('');
  let saving = $state(false);
  let loadedGuild = $state('');

  const loopOptions = [{ value: 'off', label: 'Off' }, { value: 'track', label: 'Track' }, { value: 'queue', label: 'Queue' }];
  const localeOptions = [{ value: 'default', label: 'Default' }, { value: 'es', label: 'Español' }, { value: 'en', label: 'English' }];

  function fail(e: unknown) {
    const message = String(e);
    if (unauthorized(message)) { onexpired(); return; }
    error = explain(message);
  }

  async function load() {
    const target = guild;
    error = '';
    settings = null;
    try {
      const data = await invoke<Settings>('api_call', { baseUrl, token, method: 'GET', path: '/api/v1/guilds/' + target + '/settings', body: null });
      if (target !== guild) return;
      settings = data;
      loadedGuild = target;
    } catch (e) {
      if (target === guild) fail(e);
    }
  }

  async function save() {
    // Nunca envíes el formulario de un servidor que ya no está seleccionado.
    if (!settings || loadedGuild !== guild) return;
    const target = guild;
    saving = true;
    try {
      const data = await invoke<Settings>('api_call', {
        baseUrl, token, method: 'PUT', path: '/api/v1/guilds/' + target + '/settings',
        body: {
          dj_role: settings.dj_role, volume: settings.volume, loop_mode: settings.loop_mode,
          mode_247: settings.mode_247, autoplay: settings.autoplay, locale: settings.locale
        }
      });
      if (target !== guild) return;
      settings = data;
      toast('Ajustes guardados.', { tone: 'success' });
    } catch (e) {
      const message = String(e);
      if (unauthorized(message)) onexpired();
      else toast(explain(message), { tone: 'error' });
    } finally { saving = false; }
  }

  // Recarga al cambiar de servidor (load lee guild, baseUrl y token).
  $effect(() => {
    void load();
  });
</script>

<Card title="Ajustes del servidor">
  {#if error}
    <ErrorState message={error} onretry={load} />
  {:else if !settings}
    <Skeleton lines={5} />
  {:else}
    <Field label="Rol DJ (id o vacío)">
      <input bind:value={settings.dj_role} placeholder="123456789012345678" />
    </Field>
    <Field label="Volumen por defecto">
      <Slider value={settings.volume} min={0} max={150} oninput={(value) => settings && (settings.volume = value)} />
    </Field>
    <Field label="Repetición">
      <Segmented options={loopOptions} value={settings.loop_mode} onselect={(value) => settings && (settings.loop_mode = value)} />
    </Field>
    <Field label="Idioma">
      <Segmented options={localeOptions} value={settings.locale ?? 'default'} onselect={(value) => settings && (settings.locale = value === 'default' ? null : value)} />
    </Field>
    <div class="toggles">
      <Switch checked={settings.mode_247} label="Modo 24/7" onchange={(checked) => settings && (settings.mode_247 = checked)} />
      <Switch checked={settings.autoplay} label="Autoplay" onchange={(checked) => settings && (settings.autoplay = checked)} />
    </div>
    <button onclick={save} disabled={saving || loadedGuild !== guild}>{saving ? 'Guardando…' : 'Guardar cambios'}</button>
  {/if}
</Card>

<style>
  input { width: 100%; padding: 9px 11px; border-radius: 9px; border: 1px solid var(--line); background: #15120f; color: var(--text); }
  .toggles { display: flex; flex-wrap: wrap; gap: 18px; margin: 6px 0 16px; }
  button { border: 0; border-radius: 9px; padding: 9px 14px; background: var(--accent); color: #1a0f05; font-weight: 600; cursor: pointer; }
  button:disabled { opacity: 0.6; }
</style>