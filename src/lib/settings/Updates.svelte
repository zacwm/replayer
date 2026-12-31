<script lang="ts">
  import { bytes, type Config } from '../api';
  import { checkForUpdate, installUpdate, updates } from '../updates.svelte';

  let { draft = $bindable() }: { draft: Config } = $props();
</script>

<h1>Updates</h1>
<p>
  You have version {updates.current}.
  {#if updates.release}
    Version {updates.release.version} is available ({bytes(updates.release.size)}).
  {:else if updates.checked}
    This is the latest version.
  {/if}
</p>
{#if updates.release?.notes}<pre>{updates.release.notes}</pre>{/if}
{#if updates.error}<p class="error">{updates.error}</p>{/if}
<div class="slide">
  {#if updates.release}
    <button class="primary" onclick={installUpdate} disabled={updates.progress !== null}>
      {updates.progress === null ? 'Update and restart' : 'Updating…'}
    </button>
  {/if}
  <button onclick={checkForUpdate} disabled={updates.checking || updates.progress !== null}>
    {updates.checking ? 'Checking…' : 'Check now'}
  </button>
</div>
<label class="check"><input type="checkbox" bind:checked={draft.checkForUpdates} /> Check for updates automatically</label>

<style>
  pre {
    margin: 0;
    padding: 12px;
    width: 100%;
    max-height: 200px;
    overflow: auto;
    border-radius: 8px;
    background: var(--panel);
    font: inherit;
    white-space: pre-wrap;
    user-select: text;
  }
</style>
