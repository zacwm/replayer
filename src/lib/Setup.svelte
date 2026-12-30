<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import { api, type Settings } from './api';
  import HotkeyButton from './HotkeyButton.svelte';

  let { settings, ondone }: { settings: Settings; ondone: () => Promise<void> } = $props();

  // svelte-ignore state_referenced_locally
  let config = $state($state.snapshot(settings.config));
  // svelte-ignore state_referenced_locally
  let label = $state(settings.hotkeyLabel);
  // svelte-ignore state_referenced_locally
  let autostart = $state(settings.autostart);
  let saving = $state(false);
  let error = $state('');

  async function browse() {
    const dir = await open({ directory: true, defaultPath: config.clipsDir, title: 'Choose where clips are saved' });
    if (dir) config.clipsDir = dir;
  }

  async function finish(e: SubmitEvent) {
    e.preventDefault();
    saving = true;
    error = '';
    try {
      await api.finishSetup($state.snapshot(config), autostart);
      await ondone();
    } catch (e) {
      error = String(e);
    } finally {
      saving = false;
    }
  }
</script>

<div class="cover" role="dialog" aria-modal="true" aria-labelledby="setup-title">
  <form onsubmit={finish}>
    <div>
      <h1 id="setup-title">Set up Replayer</h1>
      <p class="dim">You can change all of this later in Settings.</p>
    </div>

    <div class="field">
      <label for="setup-folder">Save clips to</label>
      <div class="path">
        <input id="setup-folder" type="text" bind:value={config.clipsDir} spellcheck="false" />
        <button type="button" onclick={browse}>Browse</button>
      </div>
    </div>

    <div class="field">
      <span>Shortcut to save a clip</span>
      <div><HotkeyButton bind:hotkey={config.hotkey} bind:label /></div>
      <p class="dim">Click the button, then press the keys you want.</p>
    </div>

    <label class="check">
      <input type="checkbox" bind:checked={autostart} />
      Start Replayer with Windows, in the tray
    </label>

    {#if error}<p class="error" role="alert">{error}</p>{/if}

    <footer>
      <p class="dim">Replayer starts recording your screen and audio into memory when you click Finish.</p>
      <button class="primary" disabled={saving || !config.clipsDir.trim()}>Finish</button>
    </footer>
  </form>
</div>

<style>
  .cover {
    position: fixed;
    inset: 0;
    display: grid;
    place-items: center;
    padding: 24px;
    background: #08090ccc;
    z-index: 5;
  }
  form {
    display: grid;
    gap: 22px;
    width: 100%;
    max-width: 520px;
    max-height: 100%;
    overflow-y: auto;
    padding: 28px;
    border: 1px solid var(--line);
    border-radius: 14px;
    background: var(--panel);
    box-shadow: 0 24px 60px #000a;
  }
  .field {
    display: grid;
    gap: 6px;
  }
  .field > label,
  .field > span {
    font-weight: 600;
  }
  .field p {
    font-size: 12px;
  }
  .path {
    display: flex;
    gap: 8px;
  }
  .path input {
    flex: 1;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  .error {
    overflow-wrap: anywhere;
    user-select: text;
  }
  footer {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 20px;
  }
  footer p {
    font-size: 12px;
  }
</style>
