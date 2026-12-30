<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import { onMount } from 'svelte';
  import { api, bytes, clock, type Codec, type Devices, type Settings } from './api';
  import TrackEditor from './TrackEditor.svelte';
  import { checkForUpdate, installUpdate, updates } from './updates.svelte';

  let {
    settings,
    notify,
    onsaved,
  }: { settings: Settings; notify: (text: string, bad?: boolean) => void; onsaved: () => Promise<void> } = $props();

  // Edit a copy, so nothing changes until Save.
  // svelte-ignore state_referenced_locally
  let draft = $state($state.snapshot(settings.config));
  // svelte-ignore state_referenced_locally
  let label = $state(settings.hotkeyLabel);
  // svelte-ignore state_referenced_locally
  let autostart = $state(settings.autostart);
  let devices = $state<Devices>({ monitors: [], inputs: [], apps: [], codecs: [] });
  let listening = $state(false);
  let saving = $state(false);

  const dirty = $derived(JSON.stringify(draft) !== JSON.stringify(settings.config));
  const memory = $derived((draft.bitrateKbps / 8) * 1000 * draft.bufferSecs + draft.tracks.length * 20000 * draft.bufferSecs);
  const names: Record<Codec, string> = {
    h264: 'H.264 (plays everywhere)',
    hevc: 'HEVC (smaller files)',
    av1: 'AV1 (best quality for its size)',
  };
  const screen = $derived(devices.monitors.find((m) => m.id === draft.monitor) ?? devices.monitors.find((m) => m.primary));
  const heights = $derived([2160, 1440, 1080, 720].filter((h) => h < (screen?.height ?? 0) || h === draft.height));

  const load = async () => (devices = await api.devices(draft.monitor));
  onMount(() => void load().catch((e) => notify(String(e), true)));

  async function save() {
    saving = true;
    try {
      await api.setConfig($state.snapshot(draft));
      await onsaved();
      draft = $state.snapshot(settings.config);
      notify('Settings saved');
    } catch (e) {
      notify(String(e), true);
    } finally {
      saving = false;
    }
  }
  function discard() {
    draft = $state.snapshot(settings.config);
    label = settings.hotkeyLabel;
  }
  async function browse() {
    const dir = await open({ directory: true, defaultPath: draft.clipsDir, title: 'Choose where clips are saved' });
    if (dir) draft.clipsDir = dir;
  }
  async function listen() {
    listening = true;
    try {
      const got = await api.recordHotkey();
      if (got) {
        draft.hotkey = got.hotkey;
        label = got.label;
      }
    } finally {
      listening = false;
    }
  }
  async function toggleAutostart() {
    try {
      await api.setAutostart(autostart);
    } catch (e) {
      autostart = !autostart;
      notify(String(e), true);
    }
  }
  function move(i: number, by: number) {
    const [t] = draft.tracks.splice(i, 1);
    draft.tracks.splice(i + by, 0, t);
  }
</script>

<div class="page">
  <div class="scroll">
    <h1>Settings</h1>

    <section>
      <h2>Replay</h2>
      <label class="field">
        <span>Length</span>
        <div class="slide">
          <input type="range" min="15" max="1200" step="5" bind:value={draft.bufferSecs} />
          <output class="num">{clock(draft.bufferSecs)}</output>
        </div>
      </label>
      <div class="field">
        <span>Shortcut</span>
        <button onclick={listen} disabled={listening}>{listening ? 'Press a key, or Esc…' : label}</button>
      </div>
      <div class="field">
        <span>Save clips to</span>
        <div class="path">
          <input type="text" bind:value={draft.clipsDir} spellcheck="false" aria-label="Clips folder" />
          <button onclick={browse}>Browse</button>
        </div>
      </div>
      <label class="check"><input type="checkbox" bind:checked={draft.clearAfterSave} /> Start fresh after each save, so clips don't overlap</label>
      <label class="check"><input type="checkbox" bind:checked={draft.playSound} /> Play a sound when a clip is saved</label>
      <label class="check"><input type="checkbox" bind:checked={autostart} onchange={toggleAutostart} /> Start with Windows, in the tray</label>
    </section>

    <section>
      <h2>Audio tracks</h2>
      <p class="dim">Each track is saved separately in the clip, so you can balance or drop it later.</p>
      {#each draft.tracks as _, i}
        <TrackEditor
          bind:track={draft.tracks[i]}
          index={i}
          count={draft.tracks.length}
          {devices}
          onmove={(by) => move(i, by)}
          onremove={() => draft.tracks.splice(i, 1)}
        />
      {/each}
      <button
        disabled={draft.tracks.length >= 8}
        onclick={() => draft.tracks.push({ name: `Track ${draft.tracks.length + 1}`, volume: 1, sources: [{ kind: 'app', apps: [] }] })}
      >
        Add track
      </button>
    </section>

    <section>
      <h2>Video</h2>
      <label class="field">
        <span>Monitor</span>
        <select bind:value={draft.monitor} onchange={load}>
          <option value={null}>Primary monitor</option>
          {#each devices.monitors as m}
            <option value={m.id}>{m.name} ({m.width} × {m.height}{m.hdr ? ', HDR' : ''})</option>
          {/each}
        </select>
      </label>
      <label class="field">
        <span>Resolution</span>
        <select bind:value={draft.height}>
          <option value={null}>Same as monitor{screen ? ` (${screen.height}p)` : ''}</option>
          {#each heights as h}<option value={h}>{h}p</option>{/each}
        </select>
      </label>
      <label class="field">
        <span>Frame rate</span>
        <select bind:value={draft.fps}>
          {#each [...new Set([30, 60, 120, draft.fps])].sort((a, b) => a - b) as f}<option value={f}>{f} fps</option>{/each}
        </select>
      </label>
      <label class="field">
        <span>Format</span>
        <select bind:value={draft.codec}>
          {#each ['h264', 'hevc', 'av1'] as Codec[] as c}
            <option value={c} disabled={devices.codecs.length > 0 && !devices.codecs.includes(c)}>{names[c]}</option>
          {/each}
        </select>
      </label>
      <label class="field">
        <span>Quality</span>
        <div class="slide">
          <input type="range" min="4000" max="80000" step="1000" bind:value={draft.bitrateKbps} />
          <output class="num">{draft.bitrateKbps / 1000} Mbps</output>
        </div>
      </label>
      <label class="check"><input type="checkbox" bind:checked={draft.showCursor} /> Show the mouse cursor</label>
      <p class="dim">A full {clock(draft.bufferSecs)} replay uses about {bytes(memory)} of memory, and the same on disk.</p>
    </section>

    <section>
      <h2>Folders</h2>
      <label class="check"><input type="checkbox" bind:checked={draft.sortByGame} /> Sort clips into folders by game</label>
      {#if draft.sortByGame}
        <p class="dim">Folders are named after the fullscreen window. Rules tidy up messy titles, or send an app's clips to Desktop.</p>
        {#each draft.folderRules as rule, i}
          <div class="rule">
            <span class="dim">Title contains</span>
            <input type="text" bind:value={rule.contains} aria-label="Window title contains" />
            <span class="dim">save in</span>
            <input type="text" bind:value={rule.folder} aria-label="Folder name" />
            <button class="quiet" onclick={() => draft.folderRules.splice(i, 1)}>Remove</button>
          </div>
        {/each}
        <button onclick={() => draft.folderRules.push({ contains: '', folder: '' })}>Add rule</button>
      {/if}
    </section>

    <section>
      <h2>Updates</h2>
      <p>
        You have version {updates.current}.
        {#if updates.release}
          Version {updates.release.version} is available ({bytes(updates.release.size)}).
        {:else if updates.checked}
          This is the latest version.
        {/if}
      </p>
      {#if updates.release?.notes}<pre>{updates.release.notes}</pre>{/if}
      {#if updates.error}<p class="error">{updates.error}</p>{/if}
      <div class="slide">
        {#if updates.release}
          <button class="primary" onclick={installUpdate} disabled={updates.progress !== null}>
            {updates.progress === null ? 'Update and restart' : 'Updating…'}
          </button>
        {/if}
        <button onclick={checkForUpdate} disabled={updates.checking || updates.progress !== null}>
          {updates.checking ? 'Checking…' : 'Check now'}
        </button>
      </div>
      <label class="check"><input type="checkbox" bind:checked={draft.checkForUpdates} /> Check for updates automatically</label>
    </section>
  </div>
  {#if dirty}
    <footer>
      <span class="dim">Changing audio sources or video settings restarts the replay.</span>
      <button class="quiet" onclick={discard}>Discard</button>
      <button class="primary" onclick={save} disabled={saving}>Save changes</button>
    </footer>
  {/if}
</div>

<style>
  .page {
    height: 100%;
    display: flex;
    flex-direction: column;
  }
  .scroll {
    flex: 1;
    overflow-y: auto;
    padding: 20px 24px 40px;
  }
  section {
    max-width: 720px;
    display: grid;
    justify-items: start;
    gap: 12px;
    padding: 22px 0;
    border-bottom: 1px solid var(--line);
  }
  section:last-child {
    border: 0;
  }
  .field {
    display: grid;
    grid-template-columns: 130px minmax(0, 1fr);
    align-items: center;
    width: 100%;
  }
  .field > button {
    justify-self: start;
  }
  .slide,
  .path {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .slide input,
  .path input {
    flex: 1;
  }
  .slide output {
    width: 72px;
  }
  pre {
    margin: 0;
    padding: 12px;
    width: 100%;
    max-height: 200px;
    overflow: auto;
    border-radius: 8px;
    background: var(--panel);
    font: inherit;
    white-space: pre-wrap;
    user-select: text;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .rule {
    display: grid;
    grid-template-columns: auto 1fr auto 1fr auto;
    align-items: center;
    gap: 10px;
    width: 100%;
  }
  footer {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 12px 24px;
    background: var(--panel);
    border-top: 1px solid var(--line);
  }
  footer span {
    flex: 1;
  }
</style>
