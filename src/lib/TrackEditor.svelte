<script lang="ts">
  import type { Devices, Source, Track } from './api';
  import AppList from './AppList.svelte';

  let {
    track = $bindable(),
    index,
    count,
    devices,
    onmove,
    onremove,
  }: {
    track: Track;
    index: number;
    count: number;
    devices: Devices;
    onmove: (by: number) => void;
    onremove: () => void;
  } = $props();

  function blank(kind: Source['kind']): Source {
    if (kind === 'desktop') return { kind, exclude: [] };
    if (kind === 'app') return { kind, apps: [] };
    return { kind, device: null, mono: false };
  }
</script>

<article style:border-left-color="var(--t{index % 8})">
  <header>
    <input type="text" class="title" bind:value={track.name} aria-label="Track name" />
    <label title="Recording volume">
      <span class="dim word">Volume</span>
      <input type="range" min="0" max="2" step="0.05" bind:value={track.volume} />
      <output class="num">{Math.round(track.volume * 100)}%</output>
    </label>
    <button class="quiet icon" disabled={index === 0} onclick={() => onmove(-1)} aria-label="Move up">↑</button>
    <button class="quiet icon" disabled={index === count - 1} onclick={() => onmove(1)} aria-label="Move down">↓</button>
    <button class="quiet" onclick={onremove}>Remove</button>
  </header>
  {#each track.sources as source, i}
    <div class="source">
      <select
        value={source.kind}
        onchange={(e) => (track.sources[i] = blank(e.currentTarget.value as Source['kind']))}
        aria-label="Source"
      >
        <option value="desktop">Desktop audio</option>
        <option value="app">Specific apps</option>
        <option value="input">Microphone</option>
      </select>
      <div class="detail">
        {#if source.kind === 'desktop'}
          <span class="dim">Everything except</span>
          <AppList bind:apps={source.exclude} running={devices.apps} />
        {:else if source.kind === 'app'}
          <AppList bind:apps={source.apps} running={devices.apps} />
        {:else}
          <select bind:value={source.device} aria-label="Microphone">
            <option value={null}>Windows default</option>
            {#each devices.inputs as d}<option value={d.id}>{d.name}</option>{/each}
            {#if source.device && !devices.inputs.some((d) => d.id === source.device)}
              <option value={source.device}>Not connected</option>
            {/if}
          </select>
          <label title="Use this if you only hear the microphone on one side">
            <input type="checkbox" bind:checked={source.mono} /> Center
          </label>
        {/if}
      </div>
      {#if track.sources.length > 1}
        <button class="quiet" onclick={() => track.sources.splice(i, 1)}>Remove</button>
      {/if}
    </div>
  {/each}
  <button class="quiet add" onclick={() => track.sources.push(blank('app'))}>+ Mix in another source</button>
</article>

<style>
  article {
    width: 100%;
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: 10px;
    padding: 12px 12px 8px 14px;
    border: 1px solid var(--line);
    border-left-width: 4px;
    border-radius: 10px;
    background: var(--panel);
  }
  header,
  .source,
  .detail,
  label {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .title {
    flex: 1;
    font-weight: 600;
  }
  header input[type='range'] {
    width: 90px;
  }
  output {
    width: 42px;
  }
  .source {
    align-items: flex-start;
  }
  .detail {
    flex: 1;
    flex-wrap: wrap;
    min-height: 34px;
    min-width: 0;
  }
  .detail select {
    max-width: 300px;
  }
  .add {
    justify-self: start;
    min-height: 28px;
    padding: 0 8px;
    font-size: 13px;
  }
  /* The smallest window has no room for the word next to the slider. */
  @container (max-width: 560px) {
    .word {
      display: none;
    }
  }
</style>
