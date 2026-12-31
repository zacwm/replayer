<script lang="ts">
  import { open } from '@tauri-apps/plugin-dialog';
  import { tick } from 'svelte';
  import type { Config } from '../api';

  let { draft = $bindable() }: { draft: Config } = $props();

  let input = $state<HTMLInputElement>();

  const now = new Date();
  const two = (n: number) => String(n).padStart(2, '0');
  // The app fills these in when it saves a clip. See `file_name` in game.rs.
  const parts = [
    { token: '{game}', about: 'The name its folder would have', example: 'Rocket League' },
    { token: '{program}', about: 'The exe name, without .exe', example: 'RocketLeague' },
    { token: '{date}', about: 'Year, month and day', example: `${now.getFullYear()}-${two(now.getMonth() + 1)}-${two(now.getDate())}` },
    { token: '{time}', about: 'Hours, minutes and seconds', example: [now.getHours(), now.getMinutes(), now.getSeconds()].map(two).join('-') },
  ];
  const example = $derived(
    parts
      .reduce((name, p) => name.replaceAll(p.token, p.example), draft.clipName)
      .replace(/[<>:"/\\|?*™®©]/g, '')
      .trim()
      .replace(/[. ]+$/, ''),
  );

  async function browse() {
    const dir = await open({ directory: true, defaultPath: draft.clipsDir, title: 'Choose where clips are saved' });
    if (dir) draft.clipsDir = dir;
  }

  /** Put a part where the text cursor is. */
  async function insert(token: string) {
    if (!input) return;
    const start = input.selectionStart ?? draft.clipName.length;
    const end = input.selectionEnd ?? start;
    draft.clipName = draft.clipName.slice(0, start) + token + draft.clipName.slice(end);
    await tick();
    input.focus();
    input.setSelectionRange(start + token.length, start + token.length);
  }
</script>

<h1>Clip files</h1>
<div class="field">
  <span>Save clips to</span>
  <div class="path">
    <input type="text" bind:value={draft.clipsDir} spellcheck="false" aria-label="Clips folder" />
    <button onclick={browse}>Browse</button>
  </div>
</div>
<div class="field">
  <label class="top" for="clip-name">File name</label>
  <div class="name">
    <input id="clip-name" type="text" maxlength="120" bind:this={input} bind:value={draft.clipName} spellcheck="false" />
    <div class="parts">
      <span class="dim">Add</span>
      {#each parts as p}
        <button title={p.about} onclick={() => insert(p.token)}>{p.token}</button>
      {/each}
    </div>
    <span class="dim example">{example ? `Example: ${example}.mp4` : 'With no name set, Replayer uses the default.'}</span>
  </div>
</div>
<label class="check"><input type="checkbox" bind:checked={draft.storeExe} /> Store the program's exe name inside new clips</label>
<p class="dim">
  You can see it when you open the clip, even after you rename or move the file. People you send the clip to can read it.
  Trimmed clips keep the name if the original has it.
</p>

<style>
  .top {
    align-self: start;
    padding-top: 7px;
  }
  .name {
    display: grid;
    gap: 8px;
  }
  .name input {
    width: 100%;
  }
  .parts {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 6px;
  }
  .parts button {
    min-height: 28px;
    padding: 0 8px;
    font-size: 13px;
  }
  .example {
    overflow-wrap: anywhere;
  }
</style>
