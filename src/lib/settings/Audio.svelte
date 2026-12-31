<script lang="ts">
  import type { Config, Devices } from '../api';
  import TrackEditor from '../TrackEditor.svelte';
  import AddButton from './AddButton.svelte';

  let { draft = $bindable(), devices }: { draft: Config; devices: Devices } = $props();

  function move(i: number, by: number) {
    const [t] = draft.tracks.splice(i, 1);
    draft.tracks.splice(i + by, 0, t);
  }
</script>

<h1>Audio tracks</h1>
<p class="dim">Clips keep these tracks separate, so you can change the volume of one or leave it out when you trim.</p>
{#each draft.tracks as _, i}
  <TrackEditor
    bind:track={draft.tracks[i]}
    index={i}
    count={draft.tracks.length}
    {devices}
    onmove={(by) => move(i, by)}
    onremove={() => draft.tracks.splice(i, 1)}
  />
{/each}
<AddButton
  label="Add track"
  disabled={draft.tracks.length >= 8}
  onclick={() => draft.tracks.push({ name: `Track ${draft.tracks.length + 1}`, volume: 1, sources: [{ kind: 'app', apps: [] }] })}
/>
