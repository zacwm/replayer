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
  import { api } from './api';
  import { canDrop, drag, endDrag, parentOf, startDrag } from './drag.svelte';
  import { showMenu, type MenuItem } from './menu.svelte';
  import { removeFolder } from './remove';

  let {
    clips,
    folders,
    choice = $bindable(),
    current,
    openClip,
    onopen,
    onmove,
    onchange,
    notify,
  }: {
    clips: Clip[];
    folders: string[];
    choice: Choice;
    /** False while another page, such as Settings, is on screen. */
    current: boolean;
    /** The clip in the editor, which has to stay where it is. */
    openClip: Clip | null;
    /** A folder was clicked, so show its clips. */
    onopen: () => void;
    /** Clips were dropped on a folder. */
    onmove: (clips: Clip[], folder: string) => void;
    /** Reload the folders. */
    onchange: () => Promise<void>;
    notify: (text: string, bad?: boolean) => void;
  } = $props();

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

  /** The name box: renaming `path`, or making a folder in `parent` if there is no path. */
  let editing = $state<{ parent: string; path: string | null; name: string } | null>(null);
  /** The folder under the pointer during a drag. */
  let over = $state<string | null>(null);

  function create(parent: string) {
    closed.delete(parent);
    editing = { parent, path: null, name: '' };
  }

  async function finish() {
    const edit = editing;
    editing = null; // also stops the blur that follows from saving twice
    const name = edit?.name.trim();
    if (!edit || !name) return;
    if (edit.path !== null) return relocate(edit.path, edit.parent, name);
    try {
      await api.createFolder(edit.parent, name);
    } catch (e) {
      notify(String(e), true);
    }
    await onchange();
  }

  /** Say so if the clip in the editor is in this folder. */
  function busy(folder: string): boolean {
    const yes = !!openClip && inFolder(openClip, folder);
    if (yes) notify('Close the open clip before changing its folder', true);
    return yes;
  }

  /** Rename or move a folder, and keep showing it if it was on screen. */
  async function relocate(from: string, parent: string, name: string) {
    if (from === (parent ? `${parent}/${name}` : name) || busy(from)) return;
    const shown = choice; // reloading resets it, because the old folder is gone
    try {
      const to = await api.moveFolder(from, parent, name);
      await onchange();
      if (shown === from || shown?.startsWith(from + '/')) choice = to + shown.slice(from.length);
    } catch (e) {
      notify(String(e), true);
      await onchange();
    }
  }

  async function remove(f: Folder) {
    if (busy(f.path)) return;
    try {
      if (!(await removeFolder(f.path, f.count))) return;
      notify('Folder moved to the Recycle Bin');
    } catch (e) {
      notify(String(e), true);
    }
    await onchange();
  }

  function context(e: MouseEvent, f: Folder) {
    e.stopPropagation();
    const items: MenuItem[] = [
      { label: 'New folder inside', run: () => create(f.path) },
      { label: 'Rename', key: 'F2', run: () => rename(f) },
    ];
    if (parentOf(f.path)) items.push({ label: 'Move to top level', run: () => relocate(f.path, '', f.name) });
    showMenu(e, [...items, { label: 'Delete', danger: true, line: true, run: () => remove(f) }]);
  }

  function rename(f: Folder) {
    editing = { parent: parentOf(f.path), path: f.path, name: f.name };
  }

  function dragover(e: DragEvent, to: string) {
    if (!drag.clips && drag.folder === null) return; // a file from outside
    e.stopPropagation();
    over = canDrop(to) ? to : null;
    if (over !== null) e.preventDefault();
  }

  function drop(e: DragEvent, to: string) {
    e.preventDefault();
    e.stopPropagation();
    const { clips, folder } = drag;
    const ok = canDrop(to);
    over = null;
    endDrag();
    if (!ok) return;
    if (clips) onmove(clips, to);
    else if (folder !== null) void relocate(folder, to, folder.split('/').pop()!);
  }

  function toggle(path: string) {
    if (!closed.delete(path)) closed.add(path);
  }
</script>

{#snippet namebox()}
  <input
    class="edit"
    type="text"
    maxlength="80"
    placeholder="Folder name"
    aria-label="Folder name"
    spellcheck="false"
    bind:value={editing!.name}
    onblur={finish}
    onkeydown={(e) => {
      e.stopPropagation();
      if (e.key === 'Enter') void finish();
      else if (e.key === 'Escape') editing = null;
    }}
    {@attach (el) => {
      el.focus();
      el.select();
    }}
  />
{/snippet}

{#snippet item(name: string, value: Choice, count: number, f?: Folder)}
  <button
    class={['quiet name', { on: current && choice === value, over: value !== null && over === value }]}
    draggable={!!f}
    ondragstart={(e) => f && startDrag(e, { folder: f.path }, f.name)}
    ondragend={endDrag}
    ondragover={(e) => value !== null && dragover(e, value)}
    ondrop={(e) => value !== null && drop(e, value)}
    oncontextmenu={(e) => f && context(e, f)}
    onkeydown={(e) => {
      if (f && e.key === 'F2') rename(f);
    }}
    aria-current={current && choice === value ? 'true' : undefined}
    title={value || name}
    onclick={() => {
      choice = value;
      onopen();
    }}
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

{#snippet list(folders: Folder[], parent: string)}
  <ul>
    {#if editing?.path === null && editing.parent === parent}
      <li class="row"><span class="arrow"></span>{@render namebox()}</li>
    {/if}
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
          {#if editing?.path === f.path}{@render namebox()}{:else}{@render item(f.name, f.path, f.count, f)}{/if}
        </div>
        {#if !closed.has(f.path)}{@render list(f.children, f.path)}{/if}
      </li>
    {/each}
  </ul>
{/snippet}

<!-- A folder dropped beside the others goes to the top level. -->
<nav
  aria-label="Folders"
  class={{ over: over === '' && drag.folder !== null }}
  ondragover={(e) => drag.folder !== null && dragover(e, '')}
  ondragleave={(e) => {
    if (!e.currentTarget.contains(e.relatedTarget as Node | null)) over = null;
  }}
  ondrop={(e) => drag.folder !== null && drop(e, '')}
  oncontextmenu={(e) => showMenu(e, [{ label: 'New folder', run: () => create('') }])}
>
  <div class="all">{@render item('All clips', null, clips.length)}</div>
  {@render list(tree, '')}
  {#if tree.length}{@render item('Not in a folder', '', loose)}{/if}
  <button class="quiet new" onclick={() => create('')}>+ New folder</button>
</nav>

<style>
  nav {
    flex: 1;
    min-height: 0;
    /* Reaches the edges of the sidebar, so the scrollbar sits beside the names. */
    margin: 0 -12px 12px;
    padding: 0 2px 0 12px;
    overflow-y: auto;
    scrollbar-gutter: stable;
  }
  /* Inside the buttons, because the edges of the list would cut it off. */
  nav :focus-visible {
    outline-offset: -2px;
  }
  nav::-webkit-scrollbar-thumb {
    border-color: var(--panel);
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
  .name.over,
  nav.over {
    outline: 2px solid var(--accent);
    outline-offset: -2px;
  }
  .edit {
    flex: 1;
    min-height: 32px;
    padding: 0 6px;
  }
  .new {
    justify-content: flex-start;
    width: 100%;
    min-height: 32px;
    margin-top: 6px;
    padding: 0 10px;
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
