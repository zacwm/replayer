<script lang="ts">
  import { installUpdate, updates } from './updates.svelte';
</script>

{#if updates.release}
  <section>
    <strong>Version {updates.release.version} is available</strong>
    {#if updates.error}<p class="error">{updates.error}</p>{/if}
    {#if updates.progress === null}
      <button onclick={installUpdate}>Update</button>
    {:else}
      <div class="bar"><i style:width="{updates.progress * 100}%"></i></div>
      <p class="dim num">{updates.progress < 1 ? `Downloading, ${Math.round(updates.progress * 100)}%` : 'Restarting…'}</p>
    {/if}
  </section>
{/if}

<style>
  section {
    display: grid;
    gap: 8px;
    margin-bottom: 8px;
    padding: 12px;
    border: 1px solid var(--line);
    border-radius: 12px;
    background: var(--raised);
  }
  p {
    font-size: 12px;
    overflow-wrap: anywhere;
  }
  .bar {
    height: 4px;
    border-radius: 2px;
    background: var(--bg);
    overflow: hidden;
  }
  .bar i {
    display: block;
    height: 100%;
    background: var(--accent);
  }
</style>
