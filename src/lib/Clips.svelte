<script lang="ts">
  import { api, bytes, heading, totalSize, type Clip } from './api';
  import FolderTree, { inFolder, type Choice } from './FolderTree.svelte';
  import { SvelteSet } from 'svelte/reactivity';
  import { endDrag, startDrag } from './drag.svelte';
  import { showMenu } from './menu.svelte';
  import { removeClips } from './remove';
  import Thumb from './Thumb.svelte';

  let {
    active: visible,
    clips,
    folders,
    hotkey,
    notify,
    onopen,
    onchange,
  }: {
    /** False while a clip or the settings cover the list. */
    active: boolean;
    clips: Clip[] | null;
    folders: string[];
    hotkey: string;
    notify: (text: string, bad?: boolean) => void;
    onopen: (clip: Clip) => void;
    onchange: () => Promise<void>;
  } = $props();

  let folder = $state<Choice>(null);
  let scroller = $state<HTMLElement>();
  let search = $state('');

  // The chosen folder may be deleted in Explorer.
  const active = $derived(folder && !folders.includes(folder) ? null : folder);
  const shown = $derived(
    (clips ?? []).filter(
      (c) =>
        inFolder(c, active) &&
        `${c.folder} ${c.name}`.toLowerCase().includes(search.trim().toLowerCase()),
    ),
  );
  const selected = new SvelteSet<string>();
  // Only what is on screen counts, so a filter can't hide clips about to be deleted.
  const chosen = $derived(shown.filter((c) => selected.has(c.path)));
  const selecting = $derived(chosen.length > 0);
  let last: string | null = null;
  let deleting = false;

  function choose(to: Choice) {
    folder = to;
    if (scroller) scroller.scrollTop = 0;
  }

  function pick(clip: Clip, range: boolean) {
    const from = shown.findIndex((c) => c.path === last);
    const to = shown.indexOf(clip);
    if (range && from >= 0) {
      for (const c of shown.slice(Math.min(from, to), Math.max(from, to) + 1)) selected.add(c.path);
    } else if (!selected.delete(clip.path)) {
      selected.add(clip.path);
    }
    last = clip.path;
  }

  function click(e: MouseEvent, clip: Clip) {
    if (selecting || e.ctrlKey || e.shiftKey) pick(clip, e.shiftKey);
    else onopen(clip);
  }

  function reveal(clip: Clip) {
    api.reveal(clip.path).catch((e) => notify(String(e), true));
  }

  function context(e: MouseEvent, clip: Clip) {
    const on = selected.has(clip.path);
    // On a selected clip, act on the whole selection. On any other, just that clip.
    const targets = on ? chosen : [clip];
    showMenu(e, [
      { label: 'Open', run: () => onopen(clip) },
      { label: on ? 'Deselect' : 'Select', run: () => pick(clip, false) },
      { label: 'Show file', run: () => reveal(clip) },
      ...(places(targets).length
        ? [{ label: targets.length > 1 ? `Move ${targets.length} clips to…` : 'Move to…', run: () => moveMenu(e, targets) }]
        : []),
      {
        label: targets.length > 1 ? `Delete ${targets.length} clips` : 'Delete',
        key: on ? 'Del' : undefined,
        danger: true,
        line: true,
        run: () => remove(targets),
      },
    ]);
  }

  /** Folders these clips could move to. '' is the clips folder itself. */
  const places = (targets: Clip[]) => ['', ...folders].filter((f) => targets.some((c) => c.folder !== f));

  function moveMenu(e: MouseEvent, targets: Clip[]) {
    const items = places(targets).map((f) => ({
      label: f ? f.replaceAll('/', ' / ') : 'Not in a folder',
      run: () => void move(targets, f),
    }));
    const order = (a: { label: string }, b: { label: string }) => a.label.localeCompare(b.label, undefined, { numeric: true });
    const top = places(targets)[0] === '' ? items.splice(0, 1) : [];
    showMenu(e, [...items.sort(order), ...top.map((t) => ({ ...t, line: items.length > 0 }))]);
  }

  async function move(targets: Clip[], to: string) {
    const where = to ? `"${to.split('/').pop()}"` : 'the clips folder';
    try {
      await api.moveClips(targets.map((c) => c.path), to);
      notify(`${targets.length === 1 ? 'Clip' : `${targets.length} clips`} moved to ${where}`);
      selected.clear();
    } catch (e) {
      notify(String(e), true);
    }
    await onchange();
  }

  function dragClip(e: DragEvent, clip: Clip) {
    const targets = selected.has(clip.path) ? chosen : [clip];
    startDrag(e, { clips: targets }, targets.length === 1 ? clip.name : `${targets.length} clips`);
  }

  function key(e: KeyboardEvent) {
    if (!visible || (e.target as HTMLElement).matches('input:not([type=checkbox])')) return;
    if (e.key === 'Escape') selected.clear();
    else if (e.key === 'Delete' && selecting) void remove(chosen);
    else if (e.ctrlKey && e.key.toLowerCase() === 'a') shown.forEach((c) => selected.add(c.path));
    else return;
    e.preventDefault();
  }

  const days = $derived.by(() => {
    const out: { label: string; clips: Clip[] }[] = [];
    for (const c of shown) {
      const label = day(c.modified);
      if (out.at(-1)?.label !== label) out.push({ label, clips: [] });
      out.at(-1)!.clips.push(c);
    }
    return out;
  });

  function day(ms: number) {
    const d = new Date(ms);
    const start = (x: Date) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
    const ago = Math.round((start(new Date()) - start(d)) / 864e5);
    if (ago === 0) return 'Today';
    if (ago === 1) return 'Yesterday';
    return d.toLocaleDateString(undefined, { weekday: 'long', day: 'numeric', month: 'long', year: 'numeric' });
  }
  const time = (ms: number) => new Date(ms).toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' });

  async function remove(targets: Clip[]) {
    if (deleting) return;
    deleting = true;
    try {
      if (!(await removeClips(targets))) return;
      targets.forEach((c) => selected.delete(c.path));
      notify(targets.length === 1 ? 'Clip moved to the Recycle Bin' : `${targets.length} clips moved to the Recycle Bin`);
      onchange();
    } catch (e) {
      notify(String(e), true);
      onchange(); // some may have gone
    } finally {
      deleting = false;
    }
  }
</script>

<svelte:window onkeydown={key} />

<div class="page">
  <FolderTree clips={clips ?? []} {folders} choice={active} onchoose={choose} onmove={move} {onchange} {notify} />
  <div class="list">
    <header>
      {#if selecting}
        <div class="picked">
          <h1 class="num">{chosen.length} selected</h1>
          <span class="dim num">{totalSize(chosen)}<span class="wide">{' of '}{totalSize(shown)}</span></span>
        </div>
        <span class="gap"></span>
        <button class="quiet" onclick={() => shown.forEach((c) => selected.add(c.path))} disabled={chosen.length === shown.length}>
          Select all <span class="wide num">{shown.length}</span>
        </button>
        {#if places(chosen).length}<button class="quiet" onclick={(e) => moveMenu(e, chosen)}>Move to…</button>{/if}
        <button class="quiet" onclick={() => selected.clear()}>Cancel</button>
        <button class="danger" onclick={() => remove(chosen)}>Delete {chosen.length}</button>
      {:else}
        <h1 title={active}>{active === null ? 'All clips' : active.split('/').pop() || 'Not in a folder'}</h1>
        {#if shown.length}
          <span class="dim num">{shown.length} {shown.length === 1 ? 'clip' : 'clips'} · {totalSize(shown)}</span>
        {/if}
        <span class="gap"></span>
        <input type="search" placeholder="Search clips" aria-label="Search clips" bind:value={search} />
      {/if}
    </header>
    <div class="scroll" bind:this={scroller}>
      {#if clips === null}
        <p class="empty dim">Loading clips…</p>
      {:else if clips.length === 0}
        <div class="empty">
          <h2>No clips yet</h2>
          <p class="dim">Press {hotkey || 'your shortcut'} to save one.</p>
        </div>
      {:else if shown.length === 0}
        <p class="empty dim">{search.trim() ? `No clips match "${search}".` : 'No clips here.'}</p>
      {/if}
      {#each days as d (d.label)}
        <h2>{d.label}</h2>
        <div class="grid">
          {#each d.clips as clip (clip.path)}
            <article
              class={{ on: selected.has(clip.path), selecting }}
              draggable="true"
              ondragstart={(e) => dragClip(e, clip)}
              ondragend={endDrag}
              oncontextmenu={(e) => context(e, clip)}
            >
              <button class="open" onclick={(e) => click(e, clip)} aria-label="{selecting ? 'Select' : 'Open'} {clip.name}">
                <Thumb {clip} />
              </button>
              <label class="pick" title="Select (Shift-click for a range)">
                <input
                  type="checkbox"
                  checked={selected.has(clip.path)}
                  aria-label="Select {clip.name}"
                  onclick={(e) => {
                    e.preventDefault();
                    // Let the browser finish its own click handling before we set the box.
                    const range = e.shiftKey;
                    setTimeout(() => pick(clip, range));
                  }}
                />
              </label>
              <div class="row">
                <div class="about">
                  <strong title={clip.name}>{heading(clip)}</strong>
                  <span class="dim num">{time(clip.modified)} · {bytes(clip.size)}</span>
                </div>
                <div class="actions">
                  <button class="quiet" onclick={() => reveal(clip)}>Show file</button>
                  <button class="quiet" onclick={() => remove([clip])}>Delete</button>
                </div>
              </div>
            </article>
          {/each}
        </div>
      {/each}
    </div>
  </div>
</div>

<style>
  .page {
    display: grid;
    height: 100%;
    grid-template-columns: 200px minmax(0, 1fr);
  }
  .list {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    container-type: inline-size;
  }
  header {
    display: flex;
    align-items: center;
    gap: 10px;
    min-height: 68px;
    padding: 20px 24px 14px;
  }
  header > * {
    white-space: nowrap;
  }
  .picked {
    display: flex;
    flex: none;
    align-items: center;
    gap: 10px;
  }
  header h1 {
    overflow: hidden;
    text-overflow: ellipsis;
  }
  header .num,
  header button {
    flex: none;
  }
  header input {
    /* Grows to 240px if there is room, but never at the cost of the title. */
    flex: 1000 0 130px;
    max-width: 240px;
  }
  .gap {
    flex: 1;
  }
  /* The smallest window. The header keeps its height, so clips don't move as you select them. */
  @container (max-width: 560px) {
    .wide {
      display: none;
    }
    .picked {
      flex-direction: column;
      align-items: flex-start;
      gap: 0;
      line-height: 17px;
    }
    .picked h1 {
      font-size: 15px;
    }
    .picked > span {
      font-size: 12px;
    }
    .picked ~ button {
      padding: 0 9px;
    }
  }
  .scroll {
    flex: 1;
    overflow-y: auto;
    padding: 0 24px 24px;
  }
  .scroll > h2 {
    margin: 14px 0 10px;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(200px, 1fr));
    gap: 18px 16px;
  }
  article {
    position: relative;
    content-visibility: auto;
    contain-intrinsic-size: 236px 190px;
  }
  .open {
    display: block;
    width: 100%;
    padding: 0;
    border-radius: 10px;
    overflow: hidden;
  }
  .on .open {
    outline: 3px solid var(--accent);
    outline-offset: -3px;
  }
  .pick {
    position: absolute;
    top: 0;
    left: 0;
    padding: 9px;
    opacity: 0;
    cursor: pointer;
  }
  .pick input {
    display: block;
    width: 20px;
    height: 20px;
    cursor: pointer;
  }
  article:hover .pick,
  .selecting .pick,
  .pick:focus-within {
    opacity: 1;
  }
  .selecting .actions {
    display: none;
  }
  .row {
    position: relative;
    padding: 8px 2px 0;
  }
  .about {
    display: grid;
  }
  .about strong {
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .about span {
    font-size: 12px;
  }
  .actions {
    position: absolute;
    right: 0;
    bottom: -2px;
    display: flex;
    background: var(--bg);
    opacity: 0;
  }
  .actions button {
    min-height: 26px;
    padding: 0 8px;
    font-size: 12px;
  }
  article:hover .actions,
  .actions:focus-within {
    opacity: 1;
  }
  .empty {
    padding: 80px 0;
    text-align: center;
  }
</style>
