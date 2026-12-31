<script lang="ts">
  import type { Config } from '../api';
  import AddButton from './AddButton.svelte';
  import Catalogs from './Catalogs.svelte';
  import RemoveButton from './RemoveButton.svelte';

  let { draft = $bindable(), saved }: { draft: Config; saved: Config } = $props();
</script>

<h1>Folders</h1>
<label class="check"><input type="checkbox" bind:checked={draft.sortByGame} /> Sort clips into folders by game</label>
{#if draft.sortByGame}
  <p class="dim">Replayer names each folder after the game in the fullscreen window. Clips of anything else go in Desktop.</p>
  <h2>Your rules</h2>
  <p class="dim">A rule picks the folder by window title. Rules win over the catalogs below.</p>
  {#each draft.folderRules as rule, i}
    <div class="rule">
      <span class="dim">Title contains</span>
      <input type="text" bind:value={rule.contains} aria-label="Window title contains" />
      <span class="dim">save in</span>
      <input type="text" bind:value={rule.folder} aria-label="Folder name" />
      <RemoveButton what="rule" onremove={() => draft.folderRules.splice(i, 1)} />
    </div>
  {/each}
  <AddButton label="Add rule" onclick={() => draft.folderRules.push({ contains: '', folder: '' })} />
  <Catalogs bind:draft {saved} />
{/if}

<style>
  h2 {
    margin-top: 14px;
  }
  .rule {
    display: grid;
    grid-template-columns: auto 1fr auto 1fr auto;
    align-items: center;
    gap: 10px;
    width: 100%;
  }
</style>
