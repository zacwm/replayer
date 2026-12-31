<script module lang="ts">
  import type { Clip } from './api';

  interface Folder {
    name: string;
    /** Relative to the clips folder, such as "Games/Minecraft". */
    path: string;
    /** Clips in this folder and every folder inside it. */
    count: number;
    children: Folder[];
  }

  /** `null` is all clips, and '' is the clips that are not in any folder. */
  export type Choice = string | null;

  export function inFolder(clip: Clip, choice: Choice): boolean {
    return choice === null || clip.folder === choice || (choice !== '' && clip.folder.startsWith(choice + '/'));
  }
</script>

<script lang="ts">
  import { SvelteSet } from 'svelte/reactivity';

  let {
    clips,
    folders,
    choice,
    onchoose,
  }: { clips: Clip[]; folders: string[]; choice: Choice; onchoose: (choice: Choice) => void } = $props();

  const closed = new SvelteSet<string>();
  const loose = $derived(clips.filter((c) => !c.folder).length);
  const tree = $derived.by(() => {
    const top: Folder[] = [];
    const add = (full: string, count: number) => {
      let level = top;
      let path = '';
      for (const name of full.split('/').filter(Boolean)) {
        path = path ? `${path}/${name}` : name;
        let folder = level.find((f) => f.name === name);
        if (!folder) level.push((folder = { name, path, count: 0, children: [] }));
        folder.count += count;
        level = folder.children;
      }
    };
    folders.forEach((f) => add(f, 0));
    clips.forEach((c) => add(c.folder, 1));
    const sort = (list: Folder[]) => {
      list.sort((a, b) => a.name.localeCompare(b.name, undefined, { numeric: true, sensitivity: 'base' }));
      list.forEach((f) => sort(f.children));
    };
    sort(top);
    return top;
  });

  function toggle(path: string) {
    if (!closed.delete(path)) closed.add(path);
  }
</script>

{#snippet item(name: string, value: Choice, count: number)}
  <button
    class={['quiet name', { on: choice === value }]}
    aria-current={choice === value ? 'true' : undefined}
    title={value || name}
    onclick={() => onchoose(value)}
  >
    {#if value === null}
      <svg viewBox="0 0 16 16" width="16" height="16" aria-hidden="true">
        <path
          d="M2 2h5v5H2zM9 2h5v5H9zM2 9h5v5H2zM9 9h5v5H9z"
          fill="currentColor"
          stroke="currentColor"
          stroke-width="1"
          stroke-linejoin="round"
        />
      </svg>
    {/if}
    <span class="text">{name}</span>
    <span class="count num">{count}</span>
  </button>
{/snippet}

{#snippet list(folders: Folder[])}
  <ul>
    {#each folders as f (f.path)}
      <li>
        <div class="row">
          {#if f.children.length}
            <button
              class="quiet arrow"
              aria-expanded={!closed.has(f.path)}
              aria-label="Folders in {f.name}"
              onclick={() => toggle(f.path)}
            >
              <svg viewBox="0 0 10 10" width="10" height="10" aria-hidden="true">
                <path d="M3 1.5 7 5 3 8.5" fill="none" stroke="currentColor" stroke-width="1.6" />
              </svg>
            </button>
          {:else}
            <span class="arrow"></span>
          {/if}
          {@render item(f.name, f.path, f.count)}
        </div>
        {#if f.children.length && !closed.has(f.path)}{@render list(f.children)}{/if}
      </li>
    {/each}
  </ul>
{/snippet}

<nav aria-label="Folders">
  <div class="all">{@render item('All clips', null, clips.length)}</div>
  {@render list(tree)}
  {#if loose && tree.length}{@render item('Not in a folder', '', loose)}{/if}
</nav>

<style>
  nav {
    padding: 20px 10px;
    border-right: 1px solid var(--line);
    overflow-y: auto;
  }
  ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }
  nav > ul {
    margin: 6px 0;
  }
  ul ul {
    padding-left: 14px;
  }
  .row {
    display: flex;
    align-items: center;
  }
  .name {
    flex: 1;
    width: 100%;
    min-width: 0;
    min-height: 32px;
    padding: 0 10px;
    justify-content: space-between;
  }
  .row .name {
    padding-left: 6px;
  }
  .text {
    flex: 1;
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .all {
    margin-bottom: 12px;
    padding-bottom: 12px;
    border-bottom: 1px solid var(--line);
  }
  .all .name {
    min-height: 38px;
    color: var(--text);
    font-weight: 600;
  }
  .all svg {
    flex: none;
    color: var(--dim);
  }
  .all .on svg {
    color: var(--accent);
  }
  .name.on {
    background: var(--raised);
    color: var(--text);
  }
  .count {
    color: var(--dim);
    font-size: 12px;
  }
  .arrow {
    flex: none;
    width: 18px;
    min-height: 32px;
    padding: 0;
  }
  .arrow svg {
    transition: transform 0.1s;
  }
  .arrow[aria-expanded='true'] svg {
    transform: rotate(90deg);
  }
</style>
