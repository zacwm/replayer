<script lang="ts">
  import type { Config } from '../api';

  let { draft = $bindable() }: { draft: Config } = $props();
</script>

<h1>Folders</h1>
<label class="check"><input type="checkbox" bind:checked={draft.sortByGame} /> Sort clips into folders by game</label>
{#if draft.sortByGame}
  <p class="dim">Replayer names each folder after the fullscreen window. Add a rule to use a different name.</p>
  {#each draft.folderRules as rule, i}
    <div class="rule">
      <span class="dim">Title contains</span>
      <input type="text" bind:value={rule.contains} aria-label="Window title contains" />
      <span class="dim">save in</span>
      <input type="text" bind:value={rule.folder} aria-label="Folder name" />
      <button class="quiet" onclick={() => draft.folderRules.splice(i, 1)}>Remove</button>
    </div>
  {/each}
  <button onclick={() => draft.folderRules.push({ contains: '', folder: '' })}>Add rule</button>
{/if}

<style>
  .rule {
    display: grid;
    grid-template-columns: auto 1fr auto 1fr auto;
    align-items: center;
    gap: 10px;
    width: 100%;
  }
</style>
