<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount } from 'svelte';
  import { api, type Clip, type Settings } from './lib/api';
  import Clips from './lib/Clips.svelte';
  import ContextMenu from './lib/ContextMenu.svelte';
  import Editor from './lib/Editor.svelte';
  import Recorder from './lib/Recorder.svelte';
  import SettingsPage from './lib/Settings.svelte';
  import Setup from './lib/Setup.svelte';
  import UpdateNotice from './lib/UpdateNotice.svelte';
  import { watchUpdates } from './lib/updates.svelte';

  let page = $state<'clips' | 'settings'>('clips');
  let clips = $state<Clip[] | null>(null);
  let folders = $state<string[]>([]);
  let open = $state<Clip | null>(null);
  let settings = $state<Settings | null>(null);
  let toast = $state<{ text: string; bad: boolean } | null>(null);
  let timer = 0;
  const listShown = $derived(!open && page === 'clips');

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
  <nav>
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
    </div>
    <button class={['quiet tab', { on: page === 'clips' }]} onclick={() => go('clips')}>Clips</button>
    <button class={['quiet tab', { on: page === 'settings' }]} onclick={() => go('settings')}>Settings</button>
    <div class="fill"></div>
    <UpdateNotice />
    {#if settings}
      <Recorder {settings} />
    {/if}
  </nav>
  <main>
    <!-- Hidden rather than removed, so it keeps its scroll position, filter and search. -->
    <div class={['layer', { hidden: !listShown }]} inert={!listShown}>
      <Clips active={listShown} {clips} {folders} hotkey={settings?.hotkeyLabel ?? ''} {notify} onopen={(c) => (open = c)} onchange={refresh} />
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
    grid-template-columns: 224px 1fr;
    height: 100%;
  }
  nav {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 16px 12px 12px;
    background: var(--panel);
    border-right: 1px solid var(--line);
    min-height: 0;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 2px 8px 16px;
    font-size: 16px;
    font-weight: 600;
  }
  .tab {
    justify-content: flex-start;
  }
  .tab.on {
    background: var(--raised);
    color: var(--text);
  }
  .fill {
    flex: 1;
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
