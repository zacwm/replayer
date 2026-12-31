<script lang="ts">
  import { bytes, clock, type Codec, type Config, type Devices } from '../api';

  let { draft = $bindable(), devices, reload }: { draft: Config; devices: Devices; reload: () => void } = $props();

  const names: Record<Codec, string> = {
    h264: 'H.264, plays in most apps',
    hevc: 'HEVC, better quality at the same file size',
    av1: 'AV1, best quality at the same file size',
  };
  const memory = $derived((draft.bitrateKbps / 8) * 1000 * draft.bufferSecs + draft.tracks.length * 20000 * draft.bufferSecs);
  const screen = $derived(devices.monitors.find((m) => m.id === draft.monitor) ?? devices.monitors.find((m) => m.primary));
  const heights = $derived([2160, 1440, 1080, 720].filter((h) => h < (screen?.height ?? 0) || h === draft.height));

  const presets = [30, 60, 120];
  // Someone who chose Custom keeps the box, even while its number is one of the presets.
  // svelte-ignore state_referenced_locally
  let custom = $state(draft.fps !== null && !presets.includes(draft.fps));
  const rate = $derived(draft.fps === null ? 'match' : custom || !presets.includes(draft.fps) ? 'custom' : draft.fps);

  function setRate(to: number | string) {
    custom = to === 'custom';
    if (to === 'match') draft.fps = null;
    else if (to === 'custom') draft.fps ??= screen?.fps ?? 60;
    else draft.fps = Number(to);
  }
  // The box isn't bound to the setting, because an empty one would mean "match monitor".
  function typeRate(e: Event & { currentTarget: HTMLInputElement }) {
    const n = e.currentTarget.valueAsNumber;
    custom = true;
    if (Number.isInteger(n) && n >= 24 && n <= 240) draft.fps = n;
  }
  function fixRate(e: Event & { currentTarget: HTMLInputElement }) {
    draft.fps = Math.min(240, Math.max(24, Math.round(e.currentTarget.valueAsNumber || draft.fps || 60)));
    e.currentTarget.value = String(draft.fps);
  }
</script>

<h1>Video</h1>
<label class="field">
  <span>Monitor</span>
  <select bind:value={draft.monitor} onchange={reload}>
    <option value={null}>Primary monitor</option>
    {#each devices.monitors as m}
      <option value={m.id}>{m.name} ({m.width} × {m.height}{m.hdr ? ', HDR' : ''})</option>
    {/each}
  </select>
</label>
<label class="field">
  <span>Resolution</span>
  <select bind:value={draft.height}>
    <option value={null}>Same as monitor{screen ? ` (${screen.height}p)` : ''}</option>
    {#each heights as h}<option value={h}>{h}p</option>{/each}
  </select>
</label>
<div class="field">
  <label for="fps">Frame rate</label>
  <div class="rate">
    <select id="fps" bind:value={() => rate, setRate}>
      <option value="match">Match monitor{screen ? ` (${screen.fps} fps)` : ''}</option>
      {#each presets as f}<option value={f}>{f} fps</option>{/each}
      <option value="custom">Custom</option>
    </select>
    {#if rate === 'custom'}
      <input type="number" min="24" max="240" value={draft.fps} oninput={typeRate} onchange={fixRate} aria-label="Frames per second" />
      <span class="dim">fps</span>
    {/if}
  </div>
</div>
<label class="field">
  <span>Format</span>
  <select bind:value={draft.codec}>
    {#each ['h264', 'hevc', 'av1'] as Codec[] as c}
      <option value={c} disabled={devices.codecs.length > 0 && !devices.codecs.includes(c)}>{names[c]}</option>
    {/each}
  </select>
</label>
<label class="field">
  <span>Quality</span>
  <div class="slide">
    <input type="range" min="4000" max="80000" step="1000" bind:value={draft.bitrateKbps} />
    <output class="num">{draft.bitrateKbps / 1000} Mbps</output>
  </div>
</label>
<label class="check"><input type="checkbox" bind:checked={draft.showCursor} /> Show the mouse cursor</label>
<p class="dim">A full {clock(draft.bufferSecs)} replay uses about {bytes(memory)} of memory. The saved clip is about the same size.</p>

<style>
  .rate {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .rate select {
    flex: 1;
  }
  .rate input {
    width: 80px;
  }
</style>
