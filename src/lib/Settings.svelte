<script module lang="ts">
  // To add a page, name it here and draw it in the list of pages below.
  const pages = {
    replay: 'Replay',
    files: 'Clip files',
    audio: 'Audio tracks',
    video: 'Video',
    folders: 'Folders',
    updates: 'Updates',
  };
  type Page = keyof typeof pages;

  // Kept while the app is open, so Settings reopens on the page you left.
  let page = $state<Page>('replay');
</script>

<script lang="ts">
  import { onMount } from 'svelte';
  import { api, type Devices, type Settings } from './api';
  import Audio from './settings/Audio.svelte';
  import Files from './settings/Files.svelte';
  import Folders from './settings/Folders.svelte';
  import Replay from './settings/Replay.svelte';
  import Updates from './settings/Updates.svelte';
  import Video from './settings/Video.svelte';
  import { updates } from './updates.svelte';

  let {
    settings,
    notify,
    onsaved,
  }: { settings: Settings; notify: (text: string, bad?: boolean) => void; onsaved: () => Promise<void> } = $props();

  // Every page edits this one copy, so nothing changes until Save.
  // svelte-ignore state_referenced_locally
  let draft = $state($state.snapshot(settings.config));
  // svelte-ignore state_referenced_locally
  let label = $state(settings.hotkeyLabel);
  // svelte-ignore state_referenced_locally
  let autostart = $state(settings.autostart);
  let devices = $state<Devices>({ monitors: [], inputs: [], apps: [], codecs: [] });
  let saving = $state(false);

  const dirty = $derived(JSON.stringify(draft) !== JSON.stringify(settings.config));

  function loadDevices() {
    api.devices(draft.monitor).then(
      (d) => (devices = d),
      (e) => notify(String(e), true),
    );
  }
  onMount(loadDevices);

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
</script>

<div class="page">
  <div class="columns">
    <nav aria-label="Settings">
      {#each Object.entries(pages) as [id, name]}
        <button class={['quiet', { on: page === id }]} aria-current={page === id ? 'page' : undefined} onclick={() => (page = id as Page)}>
          {name}
          {#if id === 'updates' && updates.release}<span class="dot" title="An update is available"></span>{/if}
        </button>
      {/each}
    </nav>
    {#key page}
      <div class="scroll">
        <div class="body">
          {#if page === 'replay'}
            <Replay bind:draft bind:label bind:autostart {notify} />
          {:else if page === 'files'}
            <Files bind:draft />
          {:else if page === 'audio'}
            <Audio bind:draft {devices} />
          {:else if page === 'video'}
            <Video bind:draft {devices} reload={loadDevices} />
          {:else if page === 'folders'}
            <Folders bind:draft saved={settings.config} />
          {:else if page === 'updates'}
            <Updates bind:draft />
          {/if}
        </div>
      </div>
    {/key}
  </div>
  {#if dirty}
    <footer>
      <span class="dim">If you changed audio sources or video settings, saving clears the current replay.</span>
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
  .columns {
    flex: 1;
    min-height: 0;
    display: grid;
    grid-template-columns: 168px minmax(0, 1fr);
  }
  nav {
    display: flex;
    flex-direction: column;
    gap: 2px;
    padding: 20px 10px;
    border-right: 1px solid var(--line);
    overflow-y: auto;
  }
  nav button {
    flex: none;
    justify-content: flex-start;
  }
  nav .on {
    background: var(--raised);
    color: var(--text);
  }
  .dot {
    width: 8px;
    height: 8px;
    margin-left: auto;
    border-radius: 50%;
    background: var(--accent);
  }
  .scroll {
    overflow-y: auto;
    padding: 20px 24px 40px;
  }
  .body {
    max-width: 720px;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    container-type: inline-size;
    justify-items: start;
    gap: 14px;
  }
  /* Shared by the pages in settings/. */
  .body :global(h1) {
    margin-bottom: 4px;
  }
  .body :global(.field) {
    display: grid;
    grid-template-columns: 130px minmax(0, 1fr);
    align-items: center;
    width: 100%;
  }
  .body :global(:is(.slide, .path)) {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .body :global(:is(.slide, .path) input) {
    flex: 1;
  }
  .body :global(.slide output) {
    width: 72px;
  }
  .body :global(.check) {
    display: flex;
    align-items: center;
    gap: 10px;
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
