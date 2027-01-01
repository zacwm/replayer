<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount } from 'svelte';
  import { api, type Clip, type Settings } from './lib/api';
  import Clips from './lib/Clips.svelte';
  import ContextMenu from './lib/ContextMenu.svelte';
  import Editor from './lib/Editor.svelte';
  import FolderTree, { type Choice } from './lib/FolderTree.svelte';
  import Recorder from './lib/Recorder.svelte';
  import SettingsPage from './lib/Settings.svelte';
  import Setup from './lib/Setup.svelte';
  import UpdateNotice from './lib/UpdateNotice.svelte';
  import { updates, watchUpdates } from './lib/updates.svelte';

  let page = $state<'clips' | 'settings'>('clips');
  let clips = $state<Clip[] | null>(null);
  let folders = $state<string[]>([]);
  let folder = $state<Choice>(null);
  let list = $state<Clips>();
  let open = $state<Clip | null>(null);
  let settings = $state<Settings | null>(null);
  let toast = $state<{ text: string; bad: boolean } | null>(null);
  let timer = 0;
  const listShown = $derived(!open && page === 'clips');
  // The chosen folder may be deleted in Explorer.
  const active = $derived(folder && !folders.includes(folder) ? null : folder);

  function notify(text: string, bad = false) {
    toast = { text, bad };
    clearTimeout(timer);
    timer = window.setTimeout(() => (toast = null), bad ? 8000 : 4000);
  }

  async function refresh() {
    try {
      ({ clips, folders } = await api.clips());
    } catch (e) {
      notify(String(e), true);
    }
  }
  const loadSettings = async () => (settings = await api.settings());

  onMount(() => {
    void refresh();
    void loadSettings();
    const stopUpdates = watchUpdates();
    const stop = [
      listen('clip-saved', () => {
        notify('Clip saved');
        void refresh();
      }),
      listen<string>('save-failed', (e) => notify(e.payload, true)),
    ];
    // Pick up clips that were moved or deleted in Explorer.
    window.addEventListener('focus', refresh);
    return () => {
      stopUpdates();
      window.removeEventListener('focus', refresh);
      stop.forEach((s) => s.then((f) => f()));
    };
  });

  function go(to: typeof page) {
    open = null;
    page = to;
  }
</script>

<!-- Never show the browser's own right-click menu. -->
<!-- Refuse files dropped from outside, or the window would open them. -->
<svelte:window
  oncontextmenu={(e) => e.preventDefault()}
  ondragover={(e) => {
    if (e.defaultPrevented) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'none';
  }}
  ondrop={(e) => e.preventDefault()}
/>
<ContextMenu />

{#if settings?.firstRun}
  <Setup
    {settings}
    ondone={async () => {
      await loadSettings();
      await refresh();
    }}
  />
{/if}

<div class="shell" inert={settings?.firstRun}>
  <aside>
    <div class="brand">
      <svg viewBox="58 58 396 396" width="26" height="26" aria-hidden="true">
        <path d="M282.4 106.3A152 152 0 0 1 372.4 158.3" fill="none" stroke="var(--accent)" stroke-width="84" opacity="0.24" />
        <path d="M398.8 204A152 152 0 0 1 398.8 308" fill="none" stroke="var(--accent)" stroke-width="84" opacity="0.32" />
        <path d="M372.4 353.7A152 152 0 0 1 282.4 405.7" fill="none" stroke="var(--accent)" stroke-width="84" opacity="0.45" />
        <path d="M229.6 405.7A152 152 0 0 1 139.6 353.7" fill="none" stroke="var(--accent)" stroke-width="84" opacity="0.61" />
        <path d="M113.2 308A152 152 0 0 1 113.2 204" fill="none" stroke="var(--accent)" stroke-width="84" opacity="0.8" />
        <path d="M139.6 158.3A152 152 0 0 1 229.6 106.3" fill="none" stroke="var(--accent)" stroke-width="84" opacity="1" />
        <circle cx="256" cy="256" r="64" fill="currentColor" />
      </svg>
      Replayer
      <button
        class={['quiet icon gear', { on: page === 'settings' }]}
        aria-label={updates.release ? 'Settings, an update is available' : 'Settings'}
        aria-current={page === 'settings' ? 'page' : undefined}
        title={updates.release ? 'Settings (an update is available)' : 'Settings'}
        onclick={() => go('settings')}
      >
        <svg viewBox="0 0 24 24" width="18" height="18" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round" aria-hidden="true">
          <path d="M10.1 5.0L10.4 2.1L13.6 2.1L13.9 5.0L15.6 5.8L17.9 3.9L20.1 6.1L18.2 8.4L19.0 10.1L21.9 10.4L21.9 13.6L19.0 13.9L18.2 15.6L20.1 17.9L17.9 20.1L15.6 18.2L13.9 19.0L13.6 21.9L10.4 21.9L10.1 19.0L8.4 18.2L6.1 20.1L3.9 17.9L5.8 15.6L5.0 13.9L2.1 13.6L2.1 10.4L5.0 10.1L5.8 8.4L3.9 6.1L6.1 3.9L8.4 5.8z" />
          <circle cx="12" cy="12" r="3" />
        </svg>
        {#if updates.release}<span class="badge"></span>{/if}
      </button>
    </div>
    <FolderTree
      clips={clips ?? []}
      {folders}
      bind:choice={() => active, (to) => (folder = to)}
      current={page === 'clips'}
      openClip={open}
      onopen={() => go('clips')}
      onmove={(targets, to) => list?.move(targets, to)}
      onchange={refresh}
      {notify}
    />
    <UpdateNotice />
    {#if settings}
      <Recorder {settings} />
    {/if}
  </aside>
  <main>
    <!-- Hidden rather than removed, so it keeps its scroll position, filter and search. -->
    <div class={['layer', { hidden: !listShown }]} inert={!listShown}>
      <Clips bind:this={list} visible={listShown} {clips} {folders} {active} hotkey={settings?.hotkeyLabel ?? ''} {notify} onopen={(c) => (open = c)} onchange={refresh} />
    </div>
    {#if open}
      <div class="layer">
        {#key open.path}
          <Editor clip={open} {notify} onclose={() => (open = null)} onsaved={refresh} />
        {/key}
      </div>
    {:else if page === 'settings' && settings}
      <div class="layer">
        <SettingsPage
          {settings}
          {notify}
          onsaved={async () => {
            await loadSettings();
            await refresh();
          }}
        />
      </div>
    {/if}
  </main>
  {#if toast}
    <div class={['toast', { bad: toast.bad }]} role="status">{toast.text}</div>
  {/if}
</div>

<style>
  .shell {
    display: grid;
    grid-template-columns: 240px 1fr;
    height: 100%;
  }
  aside {
    display: flex;
    flex-direction: column;
    padding: 16px 12px 12px;
    background: var(--panel);
    border-right: 1px solid var(--line);
    min-height: 0;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 0 0 12px 8px;
    font-size: 16px;
    font-weight: 600;
  }
  .gear {
    position: relative;
    margin-left: auto;
  }
  .gear .badge {
    position: absolute;
    top: 5px;
    right: 5px;
    /* A gap, so the dot stands out from the gear. */
    outline: 2px solid var(--panel);
  }
  .gear:is(.on, :hover) .badge {
    outline-color: var(--raised);
  }
  .gear.on {
    background: var(--raised);
    color: var(--text);
  }
  main {
    position: relative;
    min-width: 0;
    min-height: 0;
    overflow: hidden;
  }
  .layer {
    position: absolute;
    inset: 0;
  }
  /* Not display: none, which would throw the scroll position away. */
  .hidden {
    visibility: hidden;
  }
  .toast {
    position: fixed;
    right: 20px;
    bottom: 20px;
    max-width: 420px;
    padding: 12px 16px;
    border-radius: 10px;
    border: 1px solid var(--line);
    border-left: 3px solid var(--good);
    background: var(--raised);
    box-shadow: 0 10px 30px #0008;
    user-select: text;
    z-index: 10;
  }
  .toast.bad {
    border-left-color: var(--accent);
  }
</style>
