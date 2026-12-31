<script lang="ts">
  import { listen } from '@tauri-apps/api/event';
  import { onMount } from 'svelte';
  import { api, type CatalogState, type Config } from '../api';
  import AddButton from './AddButton.svelte';
  import RemoveButton from './RemoveButton.svelte';

  let { draft = $bindable(), saved }: { draft: Config; saved: Config } = $props();

  let states = $state<CatalogState[]>([]);
  let syncing = $state(false);

  const refresh = async () => (states = await api.catalogStates());

  onMount(() => {
    const stop = listen('catalog-synced', refresh);
    const timer = setInterval(refresh, 60_000); // keeps "5 min ago" right
    return () => {
      clearInterval(timer);
      void stop.then((f) => f());
    };
  });
  // Saving can add or remove catalogs.
  $effect(() => {
    void saved.catalogs;
    void refresh();
  });

  async function sync() {
    syncing = true;
    try {
      await api.syncCatalogs();
      await refresh();
    } finally {
      syncing = false;
    }
  }

  function move(i: number, by: number) {
    const [c] = draft.catalogs.splice(i, 1);
    draft.catalogs.splice(i + by, 0, c);
  }

  /** An emptied box gives null, and people can type numbers the arrows won't reach. */
  function fixCount() {
    draft.syncEvery.count = Math.min(999, Math.max(1, Math.round(draft.syncEvery.count || 1)));
  }

  function ago(secs: number): string {
    if (secs < 60) return 'just now';
    if (secs < 3600) return `${Math.floor(secs / 60)} min ago`;
    if (secs < 86400) return `${Math.floor(secs / 3600)} h ago`;
    const days = Math.floor(secs / 86400);
    return days === 1 ? '1 day ago' : `${days} days ago`;
  }

  function about(url: string): { text: string; error?: string | null } {
    if (!url.trim()) return { text: 'Enter the address of a catalog.' };
    const on = saved.catalogs.find((c) => c.url === url.trim())?.enabled;
    const s = states.find((s) => s.url === url.trim());
    const text = s?.info ? `${s.info.programs.toLocaleString()} programs, synced ${ago(s.info.age)}` : '';
    if (on === undefined) return { text: 'Syncs when you save.' };
    if (!on) return { text: text || 'Not synced yet' };
    return { text: text || (s?.error ? '' : 'Not synced yet'), error: s?.error };
  }
</script>

<h2>Game catalogs</h2>
<p class="dim">
  A catalog is an online list of games and their exe names. If no rule matches, Replayer uses the first catalog that knows the
  game. If none does, it uses the window title.
</p>
<div class="every">
  <label for="sync-count">Sync every</label>
  <input id="sync-count" type="number" min="1" max="999" step="1" bind:value={draft.syncEvery.count} onblur={fixCount} />
  <select bind:value={draft.syncEvery.unit} aria-label="Unit of time">
    {#each ['minute', 'hour', 'day'] as unit}
      <option value={unit + 's'}>{draft.syncEvery.count === 1 ? unit : unit + 's'}</option>
    {/each}
  </select>
  <button onclick={sync} disabled={syncing || !saved.catalogs.some((c) => c.enabled)}>{syncing ? 'Syncing…' : 'Sync now'}</button>
</div>
{#each draft.catalogs as catalog, i}
  {const status = $derived(about(catalog.url))}
  <div class="catalog">
    <input type="checkbox" bind:checked={catalog.enabled} aria-label="Use this catalog" title="Use this catalog" />
    <input type="text" bind:value={catalog.url} placeholder="https://" spellcheck="false" aria-label="Catalog address" />
    <button class="quiet icon" disabled={i === 0} onclick={() => move(i, -1)} aria-label="Move up">↑</button>
    <button class="quiet icon" disabled={i === draft.catalogs.length - 1} onclick={() => move(i, 1)} aria-label="Move down">↓</button>
    <RemoveButton what="catalog" onremove={() => draft.catalogs.splice(i, 1)} />
    <p class="dim">
      {status.text}
      {#if status.error}<span class="error">{status.error}</span>{/if}
    </p>
  </div>
{/each}
<AddButton label="Add catalog" onclick={() => draft.catalogs.push({ url: '', enabled: true })} />

<style>
  h2 {
    margin-top: 14px;
  }
  .every {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .every input {
    width: 80px;
  }
  .catalog {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto auto auto;
    align-items: center;
    gap: 4px 8px;
    width: 100%;
  }
  .catalog p {
    grid-column: 2 / -1;
    font-size: 12px;
    overflow-wrap: anywhere;
  }
</style>
