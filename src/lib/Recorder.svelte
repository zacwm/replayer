<script lang="ts">
  import { onMount } from 'svelte';
  import { api, clock, type Settings, type Status } from './api';

  let { settings }: { settings: Settings } = $props();
  let status = $state<Status | null>(null);
  let levels = $state<number[]>([]);

  const running = $derived(status?.state === 'running');
  const total = $derived(settings.config.bufferSecs);

  onMount(() => {
    let alive = true;
    (async () => {
      while (alive) {
        if (!document.hidden) {
          try {
            status = await api.status();
            // Fall slowly so short sounds are still visible.
            levels = status.levels.map((l, i) => Math.max(Math.sqrt(Math.min(l, 1)), (levels[i] ?? 0) * 0.8));
          } catch {
            status = null;
          }
        }
        await new Promise((r) => setTimeout(r, 100));
      }
    })();
    return () => (alive = false);
  });
</script>

<section>
  <header>
    <span class={['dot', { on: running, bad: status?.state === 'error' }]}></span>
    <strong>{running ? 'Replay on' : status?.state === 'error' ? 'Replay problem' : 'Replay paused'}</strong>
  </header>
  {#if status?.state === 'error'}
    <p class="error">{status.error}. Trying again…</p>
  {:else if running && status}
    <div class="bar" title="How much of your replay length is ready to save">
      <i style:width="{Math.min(100, (status.bufferedSecs / total) * 100)}%"></i>
    </div>
    <p class="dim num">{clock(status.bufferedSecs)} of {clock(total)} ready</p>
    <ul>
      {#each settings.config.tracks as track, i}
        <li>
          <span title={track.name}>{track.name}</span>
          <div class="meter"><i style:width="{(levels[i] ?? 0) * 100}%" style:background="var(--t{i % 8})"></i></div>
        </li>
      {/each}
    </ul>
  {/if}
  <button class="primary" disabled={!running} onclick={() => api.saveReplay()} title="Shortcut: {settings.hotkeyLabel}">
    Save replay
  </button>
  <button class="quiet" onclick={() => api.setEnabled(status?.state === 'stopped')}>
    {status?.state === 'stopped' ? 'Resume' : 'Pause'}
  </button>
</section>

<style>
  /* Error messages from Rust start in lower case. */
  .error::first-letter {
    text-transform: uppercase;
  }
  section {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 12px;
    border-radius: 12px;
    background: var(--bg);
    border: 1px solid var(--line);
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  p {
    font-size: 12px;
    overflow-wrap: anywhere;
  }
  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
    background: var(--dim);
  }
  .dot.on {
    background: var(--good);
  }
  .dot.bad {
    background: var(--warn);
  }
  .bar,
  .meter {
    height: 4px;
    border-radius: 2px;
    background: var(--raised);
    overflow: hidden;
  }
  .bar i,
  .meter i {
    display: block;
    height: 100%;
    background: var(--text);
  }
  ul {
    list-style: none;
    margin: 4px 0;
    padding: 0;
    display: grid;
    gap: 8px;
  }
  li span {
    display: block;
    font-size: 12px;
    margin-bottom: 3px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
